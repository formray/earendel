//! A chat's key and the saved slots' folder (see `slots`; the facade's use is in facade.rs).

mod common;

use common::scratch;
use earendel_engine::slots::{prefix_key, SlotCache};
use serde_json::json;
use std::time::{Duration, SystemTime};

#[test]
fn every_turn_of_a_chat_has_the_key_of_its_start() {
    let system = json!({"role": "system", "content": "Arc.\n<context>registro</context>"});
    let first = json!({"messages": [system, {"role": "user", "content": "Chi amministra?"}]});
    let later = json!({"messages": [system, {"role": "user", "content": "Chi amministra?"},
        {"role": "assistant", "content": "Venturi", "reasoning_content": "cerco"}, {"role": "user", "content": "E il tetto?"}]});
    let key = prefix_key("heavy", &first).unwrap();
    assert_eq!(prefix_key("heavy", &later).unwrap(), key);
    let other_question = json!({"messages": [system, {"role": "user", "content": "Quanto costa?"}]});
    let other_doc = json!({"messages": [{"role": "system", "content": "Arc.\n<context>contratto</context>"}, {"role": "user", "content": "Chi amministra?"}]});
    let with_tools = json!({"messages": first["messages"], "tools": [{"type": "function", "function": {"name": "search_web"}}]});
    for other in [&other_question, &other_doc, &with_tools] {
        assert_ne!(prefix_key("heavy", other).unwrap(), key);
    }
    assert_ne!(prefix_key("light", &first).unwrap(), key, "one file per model");
    assert!(prefix_key("heavy", &json!({"messages": [system]})).is_none(), "no question, no chat");
}

#[test]
fn the_folder_stays_under_its_limit_dropping_the_least_recently_used() {
    let dir = scratch("slot-prune");
    let cache = SlotCache::new(dir.clone(), 25, 0);
    let now = SystemTime::now();
    for (i, name) in ["old.bin", "mid.bin", "new.bin"].iter().enumerate() {
        let f = std::fs::File::create(dir.join(name)).unwrap();
        f.set_len(10).unwrap();
        f.set_modified(now - Duration::from_secs(300 - 100 * i as u64)).unwrap();
    }
    std::fs::write(dir.join("notes.txt"), [0u8; 100]).unwrap();
    cache.prune();
    assert!(!dir.join("old.bin").exists());
    assert!(dir.join("mid.bin").exists() && dir.join("new.bin").exists());
    assert!(dir.join("notes.txt").exists(), "only saved slots are removed");
}

/// Parallel slots (2026-10-30, builder subagents): each request takes a free slot, preferring the
/// one that already holds its chat; with every slot busy it waits for llama-server's queue; with one
/// slot the engine behaves as before (slot 0, restored when it holds another chat).
#[test]
fn requests_take_a_free_slot_preferring_the_one_that_holds_their_chat() {
    use earendel_engine::slots::{pick, Pick};
    use std::collections::HashMap;
    let empty: HashMap<usize, String> = HashMap::new();
    assert_eq!(pick(1, &empty, &[], "a"), Some(Pick { slot: 0, holds_key: false }));
    let holds_a: HashMap<usize, String> = [(0, "a".to_string())].into();
    assert_eq!(pick(1, &holds_a, &[], "a"), Some(Pick { slot: 0, holds_key: true }));
    assert_eq!(pick(1, &holds_a, &[], "b"), Some(Pick { slot: 0, holds_key: false }), "one slot: the other chat is restored into it");
    assert_eq!(pick(1, &holds_a, &[0], "b"), None, "busy: llama-server queues it");
    // Two slots: a second chat at the same time takes the other slot.
    assert_eq!(pick(2, &holds_a, &[0], "b"), Some(Pick { slot: 1, holds_key: false }));
    let both: HashMap<usize, String> = [(0, "a".to_string()), (1, "b".to_string())].into();
    assert_eq!(pick(2, &both, &[], "b"), Some(Pick { slot: 1, holds_key: true }), "its own slot, nothing to restore");
    assert_eq!(pick(2, &both, &[1], "b"), Some(Pick { slot: 0, holds_key: false }), "its slot is busy: another free one");
    assert_eq!(pick(3, &both, &[], "c"), Some(Pick { slot: 2, holds_key: false }), "an empty slot before one holding another chat");
    assert_eq!(pick(2, &both, &[0, 1], "c"), None);
}

#[test]
fn a_lease_marks_its_slot_busy_until_released_and_remembers_what_it_holds() {
    let dir = scratch("slot-lease");
    let cache = SlotCache::new(dir.clone(), 1 << 30, i64::MAX);
    cache.set_slots("heavy", 2);
    assert_eq!(cache.slots("heavy"), 2);
    assert_eq!(cache.slots("light"), 1, "one slot unless set");
    // Port 1: nothing listens, so restores and saves fail quietly (none happen here: no files, short prompts).
    let a = cache.acquire(1, "heavy", "a");
    let b = cache.acquire(1, "heavy", "b");
    assert_eq!((a.slot, b.slot), (Some(0), Some(1)));
    assert_eq!(cache.acquire(1, "heavy", "c").slot, None, "both busy");
    cache.release(1, "heavy", &a, 10);
    cache.release(1, "heavy", &b, 10);
    let again = cache.acquire(1, "heavy", "b");
    assert_eq!(again.slot, Some(1), "back to the slot that holds its chat");
    cache.release(1, "heavy", &again, 10);
    cache.forget("heavy");
    assert_eq!(cache.acquire(1, "heavy", "b").slot, Some(0), "after a reload every slot is empty");
}

/// final22, long document: a request that ended without an answer left its slot unknown, and every
/// later question saved the slot and restored the file it had just written. The slot still holds the
/// chat not saved since its last answer: nothing is saved or restored.
#[test]
fn a_chat_whose_request_ended_without_an_answer_is_not_saved_and_restored_into_itself() {
    let dir = scratch("slot-abandon");
    let cache = SlotCache::new(dir.clone(), 1 << 30, 100);
    std::fs::write(dir.join(SlotCache::file_name("heavy", "doc")), b"old").unwrap();
    let first = cache.acquire(1, "heavy", "doc");
    cache.release(1, "heavy", &first, 65_000);
    let cut = cache.acquire(1, "heavy", "doc");
    assert!(cut.note.is_none(), "the slot holds the chat: {:?}", cut.note);
    cache.abandon("heavy", &cut);
    let next = cache.acquire(1, "heavy", "doc");
    assert!(next.note.is_none(), "neither saved nor restored: {:?}", next.note);
    cache.release(1, "heavy", &next, 65_100);
    // Another chat still saves this one before taking the slot (port 1: the save fails quietly, the line says so).
    let other = cache.acquire(1, "heavy", "other");
    assert!(other.note.as_deref().is_some_and(|n| n.starts_with("save heavy-doc.bin")), "{:?}", other.note);
}

/// final25's day: 790 saves of Heavy's slot (1.5-2.9 GB each) in engine.log. A chat's file is written
/// again only with RESAVE_TOKENS new tokens, or a tenth more, than the file on disk holds.
#[test]
fn a_chat_is_saved_again_only_with_enough_new_tokens() {
    use earendel_engine::slots::{worth_saving, RESAVE_TOKENS};
    assert!(worth_saving(500, None), "no file yet: saved");
    assert!(!worth_saving(10_000 + RESAVE_TOKENS - 1, Some(10_000)), "a few new tokens: reread after a restore instead");
    assert!(worth_saving(10_000 + RESAVE_TOKENS, Some(10_000)));
    assert!(!worth_saving(65_000 + 5_000, Some(65_000)), "a long chat needs a tenth more (6,500)");
    assert!(worth_saving(65_000 + 6_500, Some(65_000)));
}

/// rc.20 game job (2026-12-13, engine.log): the job's view was compacted at 178K tokens (its old
/// exchanges folded, message 2 rewritten), so the slot held a chat shorter than its file on disk
/// (174,849 tokens). Each view_image (another chat: «tools changed») took the slot, the shorter chat was
/// never saved (not 10 % more than the file, and the file was recent), and the job's next turn restored
/// the pre-compaction file: 2 messages shared, 0 tokens reused, 91K-164K tokens read again four times
/// (about 30 minutes). A substantial rewrite replaces the stale file even while it is recent.
#[test]
fn a_chat_rewritten_shorter_than_its_file_is_saved_before_another_chat_takes_the_slot() {
    use earendel_engine::slots::Usage;
    let dir = scratch("slot-rewritten");
    let (port, calls) = fake_slots(dir.clone(), 174_849);
    let cache = SlotCache::new(dir.clone(), 1 << 40, 4096);
    let long = chat("Arc.", &["Build the game", "step 1", "step 2", "step 3"]);
    let name = SlotCache::file_name("heavy", &prefix_key("heavy", &long).unwrap());
    let look = || {
        let mut r = chat("Look.", &["What is in the picture?"]);
        r["tools"] = json!([]);
        r
    };
    let lease = cache.acquire_request(port, "heavy", &long).unwrap();
    cache.release_with(port, "heavy", &lease, Usage { prompt: 174_753, cached: Some(174_000) });
    let other = cache.acquire_request(port, "heavy", &look()).unwrap();
    cache.release_with(port, "heavy", &other, Usage { prompt: 1_157, cached: Some(0) });
    let saves = |calls: &std::sync::Mutex<Vec<String>>| calls.lock().unwrap().iter().filter(|c| **c == format!("save {name}")).count();
    assert_eq!(saves(&calls), 1, "the long chat is saved before the look: {:?}", calls.lock().unwrap());
    // Compacted: the same chat, its second message rewritten, much shorter than the file.
    let compacted = chat("Arc.", &["Build the game", "summary of steps 1-3", "step 4"]);
    assert_eq!(prefix_key("heavy", &compacted).unwrap(), prefix_key("heavy", &long).unwrap(), "the same chat's key");
    let lease = cache.acquire_request(port, "heavy", &compacted).unwrap();
    cache.release_with(port, "heavy", &lease, Usage { prompt: 90_993, cached: Some(0) });
    calls.lock().unwrap().clear();
    let other = cache.acquire_request(port, "heavy", &look()).unwrap();
    cache.release_with(port, "heavy", &other, Usage { prompt: 1_507, cached: Some(0) });
    assert_eq!(saves(&calls), 1, "the compacted chat replaces the file it no longer continues: {:?} {:?}", other.note, calls.lock().unwrap());
    // Growing the same compacted chat by a few tokens still waits for enough new ones (final25's rule).
    let lease = cache.acquire_request(port, "heavy", &compacted).unwrap();
    cache.release_with(port, "heavy", &lease, Usage { prompt: 91_318, cached: Some(90_000) });
    calls.lock().unwrap().clear();
    let other = cache.acquire_request(port, "heavy", &look()).unwrap();
    cache.release_with(port, "heavy", &other, Usage { prompt: 1_492, cached: Some(0) });
    assert_eq!(saves(&calls), 0, "{:?}", calls.lock().unwrap());
}

/// A saved slot also contains generated tokens. A small negative delta can be the last
/// answer, or a short tool result omitted from the next turn, rather than a compaction.
#[test]
fn a_small_rewrite_does_not_replace_a_recent_file() {
    let dir = scratch("slot-small-rewrite");
    let (port, calls) = fake_slots(dir.clone(), 10_400);
    let cache = SlotCache::new(dir, 1 << 40, 4096);
    let other = chat("Other.", &["New request"]);
    for end in ["with tool result", "next question"] {
        let request = chat("Arc.", &["Start", end]);
        let lease = cache.acquire_request(port, "heavy", &request).unwrap();
        cache.release(port, "heavy", &lease, 10_000);
        let alternate = cache.acquire_request(port, "heavy", &other).unwrap();
        cache.release(port, "heavy", &alternate, 100);
    }
    assert_eq!(calls.lock().unwrap().iter().filter(|c| c.starts_with("save ")).count(), 1);
}

/// rc.21 review (2026-12-13): the rule above must not save a chat that only grows. Earendel's own chat
/// ends the person's newest message with a tail (the language reminder, the personality line:
/// chat_v1/context.rs) that the next turn no longer carries, so a file's last message is never the
/// next request's. With another request taking the only slot between turns (the routing classifier on
/// the working model), the growing chat is saved once, as before the rule, with or without that tail.
#[test]
fn a_chat_growing_turn_by_turn_is_saved_no_more_often_than_before() {
    for tail in ["", "\n\n[Earendel: answer in English.]"] {
        let dir = scratch("slot-growing");
        let (port, calls) = fake_slots(dir.clone(), 10_000);
        let cache = SlotCache::new(dir, 1 << 40, 4096);
        let turn = |n: usize| {
            let mut request = chat("Arc.", &(1..=n).map(|i| format!("question {i}")).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
            let last = request["messages"].as_array_mut().unwrap().last_mut().unwrap();
            last["content"] = json!(format!("{}{tail}", last["content"].as_str().unwrap()));
            request
        };
        // From the second turn on (the first question then goes without the tail): one key.
        let name = SlotCache::file_name("heavy", &prefix_key("heavy", &turn(2)).unwrap());
        let other = chat("Route the message.", &["Which tool?"]);
        for n in 1..=6 {
            let lease = cache.acquire_request(port, "heavy", &turn(n)).unwrap();
            cache.release(port, "heavy", &lease, 10_000 + 300 * n as i64);
            let between = cache.acquire_request(port, "heavy", &other).unwrap();
            cache.release(port, "heavy", &between, 5_000);
        }
        let saves = calls.lock().unwrap().iter().filter(|c| **c == format!("save {name}")).count();
        assert_eq!(saves, 1, "tail {tail:?}: {:?}", calls.lock().unwrap());
    }
}

/// rc.21 review (2026-12-13): an answer that called a tool ends its last engine call with the tool round
/// (chat_v1/runner.rs), which the next turn, rebuilt from the chat's messages, no longer carries.
#[test]
fn a_chat_whose_answers_used_tools_is_saved_no_more_often_than_before() {
    let dir = scratch("slot-tool-rounds");
    let (port, calls) = fake_slots(dir.clone(), 10_000);
    let cache = SlotCache::new(dir, 1 << 40, 4096);
    let turn = |n: usize| {
        let mut request = chat("Arc.", &(1..=n).map(|i| format!("question {i}")).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
        let last = request["messages"].as_array_mut().unwrap().last_mut().unwrap();
        last["content"] = json!(format!("{}\n\n[Earendel: answer in English.]", last["content"].as_str().unwrap()));
        request
    };
    let with_round = |n: usize| {
        let mut request = turn(n);
        let messages = request["messages"].as_array_mut().unwrap();
        messages.push(json!({"role": "assistant", "content": "", "tool_calls": [{"id": "1", "type": "function", "function": {"name": "web_search", "arguments": "{}"}}]}));
        messages.push(json!({"role": "tool", "content": "results"}));
        request
    };
    let name = SlotCache::file_name("heavy", &prefix_key("heavy", &turn(2)).unwrap());
    let other = chat("Route the message.", &["Which tool?"]);
    for n in 1..=6 {
        // The answer's first engine call, then its last after a tool round: the slot holds the last.
        for request in [turn(n), with_round(n)] {
            let lease = cache.acquire_request(port, "heavy", &request).unwrap();
            cache.release(port, "heavy", &lease, 10_000 + 300 * n as i64);
        }
        let between = cache.acquire_request(port, "heavy", &other).unwrap();
        cache.release(port, "heavy", &between, 5_000);
    }
    let saves = calls.lock().unwrap().iter().filter(|c| **c == format!("save {name}")).count();
    assert_eq!(saves, 1, "{:?}", calls.lock().unwrap());
}

fn chat(system: &str, turns: &[&str]) -> serde_json::Value {
    let mut messages = vec![json!({"role": "system", "content": system})];
    for (i, q) in turns.iter().enumerate() {
        messages.push(json!({"role": "user", "content": q}));
        if i + 1 < turns.len() {
            messages.push(json!({"role": "assistant", "content": "risposta"}));
        }
    }
    json!({"messages": messages})
}

/// ds4's cache-miss line (2026-11-02): three prefix divergences in LEARNINGS 2026-10-30 were found
/// only by detokenizing slot files by hand. After each answer the engine compares the prompt with
/// what the slot held and names, in one line without any of the chat's text, where they parted.
#[test]
fn a_reply_that_reread_its_prompt_says_where_it_parted_from_the_slot_without_the_chats_text() {
    use earendel_engine::slots::Usage;
    let cache = SlotCache::new(scratch("slot-miss"), 1 << 30, i64::MAX);
    let first = chat("Arc. Oggi è lunedì 2 novembre, 10:01.", &["Riassumi il registro allegato"]);
    let lease = cache.acquire_request(1, "heavy", &first).unwrap();
    let line = cache.release_with(1, "heavy", &lease, Usage { prompt: 20_000, cached: Some(0) }).unwrap();
    assert!(line.contains("cache miss heavy slot 0") && line.contains("cold"), "{line}");

    // The same chat a minute later: the time in the system message changed the prefix.
    let later = chat("Arc. Oggi è lunedì 2 novembre, 10:02.", &["Riassumi il registro allegato", "E il tetto?"]);
    let lease = cache.acquire_request(1, "heavy", &later).unwrap();
    let line = cache.release_with(1, "heavy", &lease, Usage { prompt: 20_100, cached: Some(3) }).unwrap();
    assert!(line.contains("3 of 20100 prompt tokens reused") && line.contains("held 20000 tokens"), "{line}");
    assert!(line.contains("message 0 (system) changed"), "{line}");
    for private in ["Arc", "lunedì", "registro", "tetto", "10:02"] {
        assert!(!line.contains(private), "no chat text in the log: {line}");
    }

    // The document moved from the first question into the last one.
    let sys = "Arc.";
    let doc_first = json!({"messages": [{"role": "system", "content": sys}, {"role": "user", "content": "<doc>registro</doc> Chi amministra?"}]});
    let lease = cache.acquire_request(1, "heavy", &doc_first).unwrap();
    cache.release_with(1, "heavy", &lease, Usage { prompt: 76_000, cached: Some(0) });
    let doc_last = json!({"messages": [{"role": "system", "content": sys}, {"role": "user", "content": "Chi amministra?"},
        {"role": "assistant", "content": "Venturi"}, {"role": "user", "content": "<doc>registro</doc> E il tetto?"}]});
    let lease = cache.acquire_request(1, "heavy", &doc_last).unwrap();
    let line = cache.release_with(1, "heavy", &lease, Usage { prompt: 76_100, cached: Some(20) }).unwrap();
    assert!(line.contains("message 1 (user) changed") && line.contains("1 shared"), "{line}");

    // Continuing the same messages: only the new question is read, no line.
    let next = json!({"messages": [{"role": "system", "content": sys}, {"role": "user", "content": "Chi amministra?"},
        {"role": "assistant", "content": "Venturi"}, {"role": "user", "content": "<doc>registro</doc> E il tetto?"},
        {"role": "assistant", "content": "Sala"}, {"role": "user", "content": "Quanto costava?"}]});
    let lease = cache.acquire_request(1, "heavy", &next).unwrap();
    assert_eq!(cache.release_with(1, "heavy", &lease, Usage { prompt: 77_500, cached: Some(76_096) }), None);
    // The same messages read again from far back: the template rendered earlier text differently.
    let lease = cache.acquire_request(1, "heavy", &next).unwrap();
    let line = cache.release_with(1, "heavy", &lease, Usage { prompt: 77_500, cached: Some(9_000) }).unwrap();
    assert!(line.contains("same messages"), "{line}");

    // Another chat, and the same question with other tools.
    let other = chat("Altro.", &["Scrivi una poesia"]);
    let lease = cache.acquire_request(1, "heavy", &other).unwrap();
    let line = cache.release_with(1, "heavy", &lease, Usage { prompt: 5_000, cached: Some(2) }).unwrap();
    assert!(line.contains("other chat"), "{line}");
    let mut tooled = other.clone();
    tooled["tools"] = json!([{"type": "function", "function": {"name": "search_web"}}]);
    let lease = cache.acquire_request(1, "heavy", &tooled).unwrap();
    let line = cache.release_with(1, "heavy", &lease, Usage { prompt: 5_200, cached: Some(0) }).unwrap();
    assert!(line.contains("tools changed"), "{line}");
    // A small reread is not a miss worth a line.
    let lease = cache.acquire_request(1, "heavy", &other).unwrap();
    assert_eq!(cache.release_with(1, "heavy", &lease, Usage { prompt: 900, cached: Some(0) }), None);
}

#[test]
fn usage_reads_llama_servers_cached_tokens() {
    use earendel_engine::slots::Usage;
    let v = json!({"timings": {"prompt_n": 807, "cache_n": 73_922}});
    assert_eq!(Usage::of(&v), Usage { prompt: 74_729, cached: Some(73_922) });
    let v = json!({"usage": {"prompt_tokens": 50, "prompt_tokens_details": {"cached_tokens": 40}}});
    assert_eq!(Usage::of(&v), Usage { prompt: 50, cached: Some(40) });
    assert_eq!(Usage::of(&json!({"choices": []})), Usage::default());
}

/// The tokens around a divergence are the chat's text: llama-server logs them (its
/// `LLAMA_SERVER_SLOTS_DEBUG`) only when Earendel's own debug setting asks for it.
#[test]
fn the_token_window_of_a_miss_is_logged_only_behind_the_debug_setting() {
    use earendel_engine::slots::debug_env;
    assert!(debug_env(&|_| None).is_empty());
    assert!(debug_env(&|_| Some("0".into())).is_empty());
    let on = debug_env(&|k| (k == "EARENDEL_SLOTS_DEBUG").then(|| "1".to_string()));
    assert_eq!(on, vec![("LLAMA_SERVER_SLOTS_DEBUG".to_string(), "1".to_string())]);
}

/// A llama-server stand-in for `/slots/<n>?action=save|restore`: a save writes the file (10 bytes)
/// and reports `tokens`; a restore answers for any file present. Every call is recorded.
fn fake_slots(dir: std::path::PathBuf, tokens: i64) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    fake_slots_failing(dir, tokens, vec![])
}

/// [`fake_slots`] whose restores of `failing` answer like llama-server on a file of another slot
/// count (`n_stream mismatch` in its log).
fn fake_slots_failing(dir: std::path::PathBuf, tokens: i64, failing: Vec<String>) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let log = calls.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut length = 0;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let file = body["filename"].as_str().unwrap().to_string();
            let action = if path.contains("action=save") { "save" } else { "restore" };
            log.lock().unwrap().push(format!("{action} {file}"));
            let (status, reply) = if action == "save" {
                std::fs::write(dir.join(&file), [0u8; 10]).unwrap();
                ("200 OK", json!({"n_saved": tokens, "n_written": 10}))
            } else if failing.contains(&file) {
                ("400 Bad Request", json!({"error": {"code": 400, "message": "Unable to restore slot: No available space in KV cache or invalid slot save file"}}))
            } else {
                ("200 OK", json!({"n_restored": tokens, "n_read": 10}))
            };
            let b = reply.to_string();
            write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}", b.len()).unwrap();
        }
    });
    (port, calls)
}

fn aged(mut lease: earendel_engine::slots::Lease) -> earendel_engine::slots::Lease {
    lease.started -= Duration::from_secs(120);
    lease
}

/// LEARNINGS 2026-10-29: a 212 KB attachment was still being read at 52K tokens when the 120 s
/// limit cut it, and that prefill was lost. A long request that ends without an answer leaves its
/// prompt in the slot: it is saved like an answered chat, when another chat takes the slot.
#[test]
fn a_long_prompt_cut_before_its_answer_is_saved_before_another_chat_takes_the_slot() {
    let dir = scratch("slot-cut");
    let (port, calls) = fake_slots(dir.clone(), 52_000);
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let doc = format!("<doc>{}</doc> Riassumi", "riga del registro\n".repeat(12_000));
    let long = chat("Arc.", &[&doc]);
    let key = prefix_key("heavy", &long).unwrap();
    // Cut by the time limit (no answer): abandoned after two minutes.
    let lease = aged(cache.acquire_request(port, "heavy", &long).unwrap());
    cache.abandon("heavy", &lease);
    // The same chat again: the slot still holds its prompt, nothing to save or restore.
    let again = cache.acquire_request(port, "heavy", &long).unwrap();
    assert!(again.note.is_none() && calls.lock().unwrap().is_empty(), "{:?}", again.note);
    // A stream cut while reading: released with no prompt counted.
    let again = aged(again);
    cache.release_with(port, "heavy", &again, earendel_engine::slots::Usage::default());
    let other = cache.acquire_request(port, "heavy", &chat("Arc.", &["ciao"])).unwrap();
    let name = SlotCache::file_name("heavy", &key);
    assert_eq!(*calls.lock().unwrap(), vec![format!("save {name}")], "{:?}", other.note);
    assert!(dir.join(&name).is_file());

    // A short request that failed at once saves nothing.
    let dir = scratch("slot-cut-short");
    let (port, calls) = fake_slots(dir.clone(), 10);
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let lease = aged(cache.acquire_request(port, "heavy", &chat("Arc.", &["ciao"])).unwrap());
    cache.abandon("heavy", &lease);
    let quick = cache.acquire_request(port, "heavy", &long).unwrap();
    cache.abandon("heavy", &quick);
    cache.acquire_request(port, "heavy", &chat("Arc.", &["altro"])).unwrap();
    assert!(calls.lock().unwrap().is_empty(), "{:?}", calls.lock().unwrap());
}

/// ds4's anchors (2026-11-02): routing took 7-13 s with Light cold, rereading the same system and
/// tools each time. A short prompt with a stable start (system + tools) no file holds yet is kept
/// as that start's anchor, saved when needed, and restored into an empty slot for any request with
/// the same start. llama-server keeps a checkpoint at each user message's start, also in the file,
/// so the hybrid models' recurrent state is reusable exactly there.
#[test]
fn an_anchor_of_the_stable_start_is_saved_once_and_restored_into_an_empty_slot() {
    let dir = scratch("slot-anchor");
    let (port, calls) = fake_slots(dir.clone(), 1_500);
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let route = |q: &str| {
        let mut r = chat("Sei il router di Arc.", &[q]);
        r["tools"] = json!([{"type": "function", "function": {"name": "start_project"}}]);
        r
    };
    let first = cache.acquire_request(port, "light", &route("che ore sono?")).unwrap();
    cache.release_with(port, "light", &first, earendel_engine::slots::Usage { prompt: 1_500, cached: Some(0) });
    // The model is unloaded: the anchor is saved.
    let saved = cache.save_all(port, "light");
    assert!(saved.len() == 1 && saved[0].starts_with("save light-anchor-"), "{saved:?}");
    cache.forget("light");
    let anchor = calls.lock().unwrap()[0].trim_start_matches("save ").to_string();
    assert!(dir.join(&anchor).is_file());
    // Loaded again: another question with the same start restores the anchor.
    let second = cache.acquire_request(port, "light", &route("scrivi un programma")).unwrap();
    assert_eq!(second.note.as_deref().map(|n| n.starts_with(&format!("restore {anchor} into slot 0"))), Some(true), "{:?}", second.note);
    cache.release_with(port, "light", &second, earendel_engine::slots::Usage { prompt: 1_520, cached: Some(1_400) });
    // The slot shares the start already: nothing restored, and the anchor is not written again.
    let third = cache.acquire_request(port, "light", &route("cerca sul web")).unwrap();
    assert!(third.note.is_none(), "{:?}", third.note);
    cache.release_with(port, "light", &third, earendel_engine::slots::Usage { prompt: 1_510, cached: Some(1_400) });
    assert!(cache.save_all(port, "light").is_empty());
    // Another start (other tools) does not take this anchor.
    cache.forget("light");
    let mut other = route("ciao");
    other["tools"] = json!([]);
    assert!(cache.acquire_request(port, "light", &other).unwrap().note.is_none());
    // Prompts too short to be worth it leave no anchor.
    let tiny = cache.acquire_request(port, "light", &chat("Breve.", &["ciao"])).unwrap();
    cache.release_with(port, "light", &tiny, earendel_engine::slots::Usage { prompt: 200, cached: Some(0) });
    assert!(cache.save_all(port, "light").is_empty());
}

/// The longest saved start wins: the chat's own file first, else the file sharing the most messages
/// (at least the whole stable start), the smaller one on a tie; another model's files never.
#[test]
fn an_empty_slot_takes_the_saved_file_sharing_the_longest_start() {
    let dir = scratch("slot-longest");
    let (port, calls) = fake_slots(dir.clone(), 9_000);
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let doc = "Arc.\n<context>registro</context>";
    // A long chat on this start, saved when the model unloads.
    let long = chat(doc, &["Chi amministra?"]);
    let lease = cache.acquire_request(port, "heavy", &long).unwrap();
    cache.release_with(port, "heavy", &lease, earendel_engine::slots::Usage { prompt: 9_000, cached: Some(0) });
    cache.save_all(port, "heavy");
    cache.forget("heavy");
    let chat_file = SlotCache::file_name("heavy", &prefix_key("heavy", &long).unwrap());
    assert!(dir.join(&chat_file).is_file());
    // A new question on the same document: that chat's file shares the system message.
    let new_q = cache.acquire_request(port, "heavy", &chat(doc, &["Quanto costa il tetto?"])).unwrap();
    assert!(new_q.note.as_deref().is_some_and(|n| n.contains(&format!("restore {chat_file}"))), "{:?}", new_q.note);
    cache.abandon("heavy", &new_q);
    cache.forget("heavy");
    // A smaller file sharing as much is preferred (cheaper to read).
    std::fs::write(dir.join("heavy-small.bin"), [0u8; 3]).unwrap();
    let marks = earendel_engine::slots::marks("heavy", &chat(doc, &["altro"]));
    std::fs::write(dir.join("heavy-small.marks"), json!({"model": "heavy", "marks": marks, "topic": "x", "tokens": 8_000}).to_string()).unwrap();
    let again = cache.acquire_request(port, "heavy", &chat(doc, &["Chi è il fornitore?"])).unwrap();
    assert!(again.note.as_deref().is_some_and(|n| n.contains("restore heavy-small.bin")), "{:?}", again.note);
    cache.abandon("heavy", &again);
    // Another model's files and another document: nothing.
    cache.forget("light");
    assert!(cache.acquire_request(port, "light", &chat(doc, &["x"])).unwrap().note.is_none());
    cache.forget("heavy");
    assert!(cache.acquire_request(port, "heavy", &chat("Arc.\n<context>contratto</context>", &["x"])).unwrap().note.is_none());
    assert!(!calls.lock().unwrap().iter().any(|c| c.contains("light")));
}

/// ds4 keeps anchors over chats when its disk budget is short: an anchor serves every chat on its
/// start. The marks beside a removed file go with it, and stray ones too.
#[test]
fn the_budget_drops_chats_before_anchors_and_their_marks_with_them() {
    let dir = scratch("slot-budget");
    let now = SystemTime::now();
    for (i, name) in ["heavy-anchor-a.bin", "heavy-old.bin", "heavy-new.bin"].iter().enumerate() {
        let f = std::fs::File::create(dir.join(name)).unwrap();
        f.set_len(10).unwrap();
        f.set_modified(now - Duration::from_secs(300 - 100 * i as u64)).unwrap();
        std::fs::write(dir.join(name.replace(".bin", ".marks")), "{}").unwrap();
    }
    std::fs::write(dir.join("heavy-gone.marks"), "{}").unwrap();
    // Built on a folder over its budget: pruned at once.
    let _cache = SlotCache::new(dir.clone(), 20, 0);
    assert!(dir.join("heavy-anchor-a.bin").exists(), "the oldest, but an anchor");
    assert!(!dir.join("heavy-old.bin").exists() && !dir.join("heavy-old.marks").exists());
    assert!(dir.join("heavy-new.bin").exists() && dir.join("heavy-new.marks").exists());
    assert!(!dir.join("heavy-gone.marks").exists(), "marks without their file");
}

/// final27 (2026-11-02): Heavy loaded with one slot, then two, and every anchor saved under the
/// other count failed to restore («n_stream mismatch»: llama-server keeps one KV stream per slot),
/// tried again on each request. A file is restored only into a load with the slot count it was
/// saved with; a file whose restore fails is dropped, not tried again.
#[test]
fn a_file_is_restored_only_with_the_slot_count_it_was_saved_with_and_dropped_when_it_fails() {
    let dir = scratch("slot-layout");
    let (port, calls) = fake_slots_failing(dir.clone(), 9_000, vec!["heavy-old.bin".into()]);
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let doc = "Arc.\n<context>registro</context>";
    let long = chat(doc, &["Chi amministra?"]);
    cache.set_slots("heavy", 1);
    let lease = cache.acquire_request(port, "heavy", &long).unwrap();
    cache.release_with(port, "heavy", &lease, earendel_engine::slots::Usage { prompt: 9_000, cached: Some(0) });
    cache.save_all(port, "heavy");
    let name = SlotCache::file_name("heavy", &prefix_key("heavy", &long).unwrap());
    // Loaded again with two slots: neither the chat's file nor its start is restored.
    cache.forget("heavy");
    cache.set_slots("heavy", 2);
    let same = cache.acquire_request(port, "heavy", &long).unwrap();
    assert!(same.note.is_none(), "{:?}", same.note);
    cache.abandon("heavy", &same);
    let other = cache.acquire_request(port, "heavy", &chat(doc, &["Quanto costa il tetto?"])).unwrap();
    assert!(other.note.is_none(), "{:?}", other.note);
    cache.abandon("heavy", &other);
    assert!(dir.join(&name).is_file(), "kept for a load with one slot");
    // One slot again: restored.
    cache.forget("heavy");
    cache.set_slots("heavy", 1);
    let back = cache.acquire_request(port, "heavy", &long).unwrap();
    assert!(back.note.as_deref().is_some_and(|n| n.starts_with(&format!("restore {name} into slot 0: {{"))), "{:?}", back.note);
    cache.abandon("heavy", &back);
    // A file of an older engine (no slot count) that fails is removed with its marks.
    cache.forget("heavy");
    std::fs::write(dir.join("heavy-old.bin"), [0u8; 3]).unwrap();
    let marks = earendel_engine::slots::marks("heavy", &chat(doc, &["altro"]));
    std::fs::write(dir.join("heavy-old.marks"), json!({"model": "heavy", "marks": marks, "topic": "x", "tokens": 9_500}).to_string()).unwrap();
    let q = chat(doc, &["Chi è il fornitore?"]);
    let failed = cache.acquire_request(port, "heavy", &q).unwrap();
    assert!(failed.note.as_deref().is_some_and(|n| n.contains("restore heavy-old.bin") && n.contains("removed")), "{:?}", failed.note);
    cache.abandon("heavy", &failed);
    assert!(!dir.join("heavy-old.bin").exists() && !dir.join("heavy-old.marks").exists());
    cache.forget("heavy");
    cache.acquire_request(port, "heavy", &q).unwrap();
    assert_eq!(calls.lock().unwrap().iter().filter(|c| c.contains("heavy-old")).count(), 1);
}

/// Night of 23-24 Nov 2026: Heavy's router id (`qwen3.6-35b-coding`) stayed the same while its file
/// changed (Qwen3.6 Q4 → Inkling 2 Mini IQ4_NL at 64K → Inkling 2 Mini Q8_0 at 256K), and engine.log
/// ended with «restore qwen3.6-35b-coding-4780f927….bin into slot 0 (1 of 2 messages shared): HTTP 400:
/// … Unable to restore slot: No available space in KV cache or invalid slot save file». A file is
/// restored only into a load of the same model file, context and KV type; a file of another load, or
/// of an engine that did not record it, is never sent to llama-server, and stays for its own load.
#[test]
fn a_file_is_restored_only_into_the_load_of_the_model_that_saved_it() {
    let dir = scratch("slot-load");
    let (port, calls) = fake_slots_failing(dir.clone(), 9_000, vec![]);
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let doc = "Arc.\n<context>registro</context>";
    let long = chat(doc, &["Chi amministra?"]);
    cache.set_load("heavy", "qwen-q4.gguf ctx 262144 kv q8_0");
    let lease = cache.acquire_request(port, "heavy", &long).unwrap();
    cache.release_with(port, "heavy", &lease, earendel_engine::slots::Usage { prompt: 9_000, cached: Some(0) });
    cache.save_all(port, "heavy");
    let name = SlotCache::file_name("heavy", &prefix_key("heavy", &long).unwrap());
    // An older engine's file of the same start, with no load recorded.
    std::fs::write(dir.join("heavy-legacy.bin"), [0u8; 3]).unwrap();
    let marks = earendel_engine::slots::marks("heavy", &chat(doc, &["altro", "x", "y"]));
    std::fs::write(dir.join("heavy-legacy.marks"), json!({"model": "heavy", "marks": marks, "topic": "x", "tokens": 9_500, "slots": 1}).to_string()).unwrap();
    // Another file under the same router id: nothing is restored, nothing is removed.
    cache.forget("heavy");
    cache.set_load("heavy", "inkling-q8.gguf ctx 262144 kv q8_0");
    for q in [long.clone(), chat(doc, &["Quanto costa il tetto?"])] {
        let l = cache.acquire_request(port, "heavy", &q).unwrap();
        assert!(l.note.as_deref().is_none_or(|n| !n.contains("restore")), "{:?}", l.note);
        cache.abandon("heavy", &l);
    }
    assert!(!calls.lock().unwrap().iter().any(|c| c.starts_with("restore")), "{:?}", calls.lock().unwrap());
    assert!(dir.join(&name).is_file(), "kept for its own model");
    // Its own model again: restored.
    cache.forget("heavy");
    cache.set_load("heavy", "qwen-q4.gguf ctx 262144 kv q8_0");
    let back = cache.acquire_request(port, "heavy", &long).unwrap();
    assert!(back.note.as_deref().is_some_and(|n| n.starts_with(&format!("restore {name} into slot 0: {{"))), "{:?}", back.note);
}

/// final27 (2026-11-02): twenty Heavy anchors (5.6 GB) filled the 6 GiB budget, so a 28,920-token
/// chat on an attached document saved at 21:54 was removed by the next saves, and its follow-up
/// read all 29,035 tokens again (45 s). Anchors keep at most half of the budget, and beyond that
/// they only count as half their age against chats.
#[test]
fn many_old_anchors_do_not_push_out_a_recent_chat() {
    let dir = scratch("slot-budget-anchors");
    let now = SystemTime::now();
    let file = |name: &str, len: u64, age: u64| {
        let f = std::fs::File::create(dir.join(name)).unwrap();
        f.set_len(len).unwrap();
        f.set_modified(now - Duration::from_secs(age)).unwrap();
    };
    for i in 0..6 {
        file(&format!("heavy-anchor-{i}.bin"), 10, 1_000 + 100 * i);
    }
    file("heavy-doc.bin", 30, 10);
    file("heavy-stale.bin", 30, 2_000);
    let _cache = SlotCache::new(dir.clone(), 100, 0);
    assert!(dir.join("heavy-doc.bin").exists(), "the recent chat stays");
    assert!(!dir.join("heavy-stale.bin").exists(), "older than any anchor at half its age");
    assert!(!dir.join("heavy-anchor-5.bin").exists(), "anchors over half the budget, oldest first");
    assert!((0..5).all(|i| dir.join(format!("heavy-anchor-{i}.bin")).exists()));
}

/// A router for one test: `/slots/0` saves and restores like [`fake_slots`], `/apply-template`
/// renders the messages with the thinking switch either before the first message (`early`: Inkling 2
/// writes its effort level there, Qwen3.8 drops a system line) or only at the end (Qwen3.6).
fn fake_template_router(dir: std::path::PathBuf, tokens: i64, early: bool) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    fake_template_router_with(dir, tokens, early, None)
}

/// [`fake_template_router`] whose template is Qwen4-35B-A3B's: it raises on any `reasoning_effort` but
/// `efforts` (off, low, high, xhigh) and on `enable_thinking` true with effort off (`/apply-template`
/// answers 500, as llama-server does when the template raises); `enable_thinking` false or effort off
/// turns reasoning off. Each probe is logged as `apply-template <its template variables>`.
fn fake_template_router_with(dir: std::path::PathBuf, tokens: i64, early: bool, efforts: Option<&'static [&'static str]>) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let log = calls.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut length = 0;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let reply = if path.starts_with("/apply-template") {
                let kwargs = &body["chat_template_kwargs"];
                log.lock().unwrap().push(if efforts.is_some() { format!("apply-template {kwargs}") } else { "apply-template".to_string() });
                let effort = kwargs["reasoning_effort"].as_str().map(str::to_string);
                let switched_on = kwargs["enable_thinking"] != json!(false);
                if let Some(allowed) = efforts {
                    let refused = effort.as_deref().is_some_and(|e| !allowed.contains(&e) || (e == "off" && kwargs["enable_thinking"] == json!(true)));
                    if refused {
                        let b = r#"{"error":{"code":500,"message":"reasoning_effort must be one of off, low, high, xhigh"}}"#;
                        write!(stream, "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}", b.len()).unwrap();
                        continue;
                    }
                }
                let think = match efforts {
                    Some(_) => switched_on && effort.as_deref() != Some("off"),
                    None => switched_on,
                };
                let text: String = body["messages"].as_array().unwrap().iter().map(|m| format!("<{}>{}", m["role"].as_str().unwrap(), m["content"].as_str().unwrap())).collect();
                let switch = if think { "[think]" } else { "[no-think]" };
                let prompt = if early { format!("{switch}{text}<assistant>") } else { format!("{text}<assistant>{switch}") };
                json!({"prompt": prompt})
            } else {
                let file = body["filename"].as_str().unwrap().to_string();
                if path.contains("action=save") {
                    log.lock().unwrap().push(format!("save {file}"));
                    std::fs::write(dir.join(&file), [0u8; 10]).unwrap();
                    json!({"n_saved": tokens, "n_written": 10})
                } else {
                    log.lock().unwrap().push(format!("restore {file}"));
                    json!({"n_restored": tokens, "n_read": 10})
                }
            };
            let b = reply.to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}", b.len()).unwrap();
        }
    });
    (port, calls)
}

fn with_thinking(mut request: serde_json::Value, on: bool) -> serde_json::Value {
    let mut kwargs = json!({"preserve_thinking": true, "enable_thinking": on});
    if !on {
        kwargs["reasoning_effort"] = json!("none");
    }
    request["chat_template_kwargs"] = kwargs;
    request
}

/// Defect 5 (lavori-veloci 2026-11-24): a job turned reasoning off for one turn and on again, and
/// with Inkling 2 Mini and Qwen3.8 27B, whose templates render the switch before the first message,
/// each switch read the whole prompt again (7,567 and 10,469 tokens, none reused). Where the
/// template renders it early, the switch is part of the chat's identity: the turn without reasoning
/// takes the slot as another chat, the chat with reasoning is saved first and restored when it comes
/// back, so only its new tail is read. Where the switch is rendered at the end (Qwen3.6), nothing
/// changes: one chat, no save, no restore.
#[test]
fn a_thinking_switch_the_template_renders_early_keeps_the_reasoning_chat_on_disk() {
    use earendel_engine::slots::Usage;
    let long = "riga del lavoro\n".repeat(2_000);
    let turn = |n: usize| {
        let mut turns: Vec<String> = (0..n).map(|i| format!("passo {i}")).collect();
        turns[0] = format!("{long} passo 0");
        chat("Sei Arc, il costruttore.", &turns.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let thinking_on = with_thinking(turn(1), true);
    for early in [true, false] {
        let dir = scratch(if early { "slot-switch-early" } else { "slot-switch-late" });
        let (port, calls) = fake_template_router(dir.clone(), 8_000, early);
        let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
        let first = cache.acquire_request(port, "heavy", &thinking_on).unwrap();
        cache.release_with(port, "heavy", &first, Usage { prompt: 8_000, cached: Some(0) });
        let off = cache.acquire_request(port, "heavy", &with_thinking(turn(2), false)).unwrap();
        cache.release_with(port, "heavy", &off, Usage { prompt: 8_200, cached: Some(0) });
        let back = cache.acquire_request(port, "heavy", &with_thinking(turn(3), true)).unwrap();
        let reasoning_file = SlotCache::file_name("heavy", &first.key);
        let io: Vec<String> = calls.lock().unwrap().iter().filter(|c| *c != "apply-template").cloned().collect();
        if early {
            assert_ne!(off.key, first.key, "the switch is another chat for this template");
            assert_eq!(back.key, first.key);
            assert_eq!(io.first(), Some(&format!("save {reasoning_file}")), "{io:?}");
            assert_eq!(io.last(), Some(&format!("restore {reasoning_file}")), "{io:?} {:?}", back.note);
        } else {
            assert_eq!(off.key, first.key, "a switch at the end changes nothing");
            assert!(io.is_empty(), "{io:?}");
        }
        assert!(calls.lock().unwrap().iter().filter(|c| *c == "apply-template").count() <= 2, "probed once per model");
    }
}

/// 2026-12-05 (Qwen4 test): the probe's «off» rendering sent `reasoning_effort: "none"`, which Qwen4-35B-A3B's
/// template refuses (it takes off, low, high, xhigh), so llama-server answered 500 and the engine logged «the
/// template could not be probed», giving reasoning on and off one chat cache. A template that refuses «none»
/// is probed again with «off», and its early switch is found.
#[test]
fn a_template_that_refuses_none_is_probed_with_off() {
    let dir = scratch("slot-probe-off");
    let (port, calls) = fake_template_router_with(dir.clone(), 8_000, true, Some(&["off", "low", "high", "xhigh"]));
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let request = with_thinking(chat("Sei Arc, il costruttore.", &["passo 0"]), true);
    assert!(cache.variables_in_start(port, "heavy", &request), "the early switch is found: {:?}", calls.lock().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

/// rc.3 (6a, 2026-12-05): with Qwen4-35B-A3B loaded, llama-server.log showed «Unexpected reasoning effort
/// none» at every load: the probe tried «none» before «off» whatever the model. The engine now tells the
/// cache the family's own «off» (what a request without reasoning sends it: `enable_thinking` false), and
/// the probe sends only that: no rendering of Qwen4's template ever carries «none», and the early switch is
/// still found.
#[test]
fn a_qwen4_probe_never_carries_none() {
    use earendel_core::thinking;
    let dir = scratch("slot-probe-qwen4");
    let (port, calls) = fake_template_router_with(dir.clone(), 8_000, true, Some(&["off", "low", "high", "xhigh"]));
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let qwen4 = thinking::FAMILIES.iter().find(|f| f.id == "qwen4").unwrap().control;
    cache.set_thinking_off("heavy", thinking::apply(qwen4, &json!(false), None).vars);
    let mut request = chat("Sei Arc, il costruttore.", &["passo 0"]);
    request["chat_template_kwargs"] = thinking::apply(qwen4, &json!("high"), None).vars.into();
    assert!(cache.variables_in_start(port, "heavy", &request), "the early switch is found: {:?}", calls.lock().unwrap());
    let probes = calls.lock().unwrap().clone();
    assert_eq!(probes.len(), 2, "one rendering on, one off: {probes:?}");
    assert!(probes.iter().all(|p| !p.contains("\"none\"")), "no probe sends «none» to Qwen4: {probes:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Collaudo 2026-11-25 (Qwen3.6 35B-A3B in the Heavy slot, one slot): a question from another chat
/// arrived while a job's turn wrote for 199 s. It found the only slot busy, went to llama-server with
/// no slot and waited in its queue; when it ran it replaced the job's prompt unseen, nothing was
/// saved, and the job's next turn read its 17,656 tokens again (33 s). A request that finds every
/// slot busy now waits for one in the engine: the chat the slot holds is saved before the question
/// takes it, and restored for the job's next turn.
#[test]
fn a_question_that_finds_the_only_slot_busy_waits_and_the_job_it_waited_for_keeps_its_cache() {
    use earendel_engine::slots::Usage;
    use std::sync::{mpsc, Arc};
    let dir = scratch("slot-wait");
    let (port, calls) = fake_slots(dir.clone(), 17_500);
    let cache = Arc::new(SlotCache::new(dir.clone(), 1 << 30, 4096));
    let job = |turns: &[&str]| chat("Sei Arc, il costruttore.", turns);
    let turn2 = cache.acquire_request(port, "heavy", &job(&["scrivi il gioco", "passo 1"])).unwrap();
    assert_eq!(turn2.slot, Some(0));

    let (tx, rx) = mpsc::channel();
    let waiter = cache.clone();
    std::thread::spawn(move || {
        let lease = waiter.acquire_request_waiting(port, "heavy", &chat("Sei Arc.", &["capital of Australia?"]), &|| true, Duration::from_secs(30));
        tx.send(lease).unwrap();
    });
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "the question waits while the job's turn holds the slot");
    assert_eq!(cache.queued("heavy"), 1, "one request waits for a slot of this model");
    assert!(cache.queued_ms().first().is_some_and(|ms| *ms >= 250), "{:?}", cache.queued_ms());

    cache.release_with(port, "heavy", &turn2, Usage { prompt: 8_132, cached: Some(7_800) });
    let question = rx.recv_timeout(Duration::from_secs(5)).expect("the question takes the slot once it is free").unwrap();
    assert_eq!(question.slot, Some(0));
    assert_eq!(cache.queued("heavy"), 0);
    let job_file = SlotCache::file_name("heavy", &turn2.key);
    assert!(question.note.as_deref().is_some_and(|n| n.starts_with(&format!("save {job_file}"))), "{:?}", question.note);
    cache.release_with(port, "heavy", &question, Usage { prompt: 300, cached: Some(0) });

    let turn3 = cache.acquire_request(port, "heavy", &job(&["scrivi il gioco", "passo 1", "passo 2"])).unwrap();
    assert!(turn3.note.as_deref().is_some_and(|n| n.contains(&format!("restore {job_file}"))), "{:?}", turn3.note);
    assert_eq!(*calls.lock().unwrap(), vec![format!("save {job_file}"), format!("restore {job_file}")]);
}

/// The job's next turn reaches the engine milliseconds after its answer: requests waiting for a slot
/// take it in the order they came, so the question that waited a whole turn goes first.
#[test]
fn requests_waiting_for_a_slot_take_it_in_the_order_they_came() {
    use std::sync::{mpsc, Arc};
    let dir = scratch("slot-wait-order");
    let cache = Arc::new(SlotCache::new(dir, 1 << 30, i64::MAX));
    let first = cache.acquire(1, "heavy", "job");
    let (tx, rx) = mpsc::channel();
    let queued = |n: usize| {
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while cache.queued("heavy") < n && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(cache.queued("heavy"), n);
    };
    for (n, name) in [(1, "question"), (2, "job-next")] {
        let (c, tx) = (cache.clone(), tx.clone());
        std::thread::spawn(move || {
            let request = chat("Arc.", &[name]);
            let lease = c.acquire_request_waiting(1, "heavy", &request, &|| true, Duration::from_secs(30)).unwrap();
            tx.send((name, lease)).unwrap();
        });
        queued(n);
    }
    cache.release(1, "heavy", &first, 10);
    let (name, lease) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(name, "question", "the one that came first");
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "the other still waits");
    cache.release(1, "heavy", &lease, 10);
    let (name, lease) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(name, "job-next");
    cache.abandon("heavy", &lease);
}

/// A caller that left (or a wait past its cap) stops waiting: no slot, nothing left queued.
#[test]
fn a_caller_that_left_stops_waiting_for_a_slot() {
    let dir = scratch("slot-wait-gone");
    let cache = SlotCache::new(dir, 1 << 30, i64::MAX);
    let busy = cache.acquire(1, "heavy", "job");
    let started = std::time::Instant::now();
    let lease = cache.acquire_request_waiting(1, "heavy", &chat("Arc.", &["ciao"]), &|| started.elapsed() < Duration::from_millis(300), Duration::from_secs(30)).unwrap();
    assert_eq!(lease.slot, None);
    assert!(started.elapsed() < Duration::from_secs(3));
    let capped = cache.acquire_request_waiting(1, "heavy", &chat("Arc.", &["ciao"]), &|| true, Duration::from_millis(200)).unwrap();
    assert_eq!(capped.slot, None);
    assert_eq!(cache.queued("heavy"), 0);
    cache.release(1, "heavy", &busy, 10);
}

/// A request that went with no slot (every slot busy and it did not wait, a prewarm) may have
/// replaced what a slot held: after it, no slot is trusted to hold a chat, so the next turn of the
/// chat that was there is restored from its file instead of reading everything again.
#[test]
fn after_a_request_without_a_slot_the_slots_hold_nothing_known() {
    let dir = scratch("slot-slotless");
    let (port, calls) = fake_slots(dir.clone(), 9_000);
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let job = cache.acquire(port, "heavy", "job");
    let slotless = cache.acquire(port, "heavy", "question");
    assert_eq!(slotless.slot, None);
    cache.release(port, "heavy", &job, 9_000);
    // The job's chat is saved by an idle save, then the slotless question runs in the slot.
    std::fs::write(dir.join(SlotCache::file_name("heavy", "job")), b"saved").unwrap();
    cache.release(port, "heavy", &slotless, 300);
    let next = cache.acquire(port, "heavy", "job");
    assert!(next.note.as_deref().is_some_and(|n| n.contains("restore heavy-job.bin")), "{:?} {:?}", next.note, calls.lock().unwrap());
}

#[test]
fn fast_switches_restore_both_conversations_without_rewriting_their_snapshots() {
    let dir = scratch("slot-switch-writes");
    let (port, calls) = fake_slots(dir.clone(), 10_000);
    let cache = SlotCache::new(dir, 1 << 30, 4096);
    let mut keys = vec![];
    for (who, tokens) in [("A",10_000),("B",10_000),("A",18_000),("B",19_000),("A",20_000)] {
        let request = chat("System", &[who]);
        let lease = cache.acquire_request(port, "model", &request).unwrap();
        if keys.len() < 2 {
            keys.push(SlotCache::file_name("model", &lease.key));
        } else {
            let held = lease.held.as_ref().unwrap();
            assert_eq!(held.tokens, 10_000);
            assert_eq!(held.marks, lease.shape.marks);
        }
        cache.release(port, "model", &lease, tokens);
    }
    assert_eq!(*calls.lock().unwrap(), [
        format!("save {}",keys[0]),format!("save {}",keys[1]),format!("restore {}",keys[0]),
        format!("restore {}",keys[1]),format!("restore {}",keys[0]),
    ]);
}

#[test]
fn forgetting_cache_contents_during_a_turn_does_not_give_away_its_slot() {
    let cache = SlotCache::new(scratch("slot-load-inflight"), 1 << 30, 1);
    let held = cache.acquire(1, "heavy", "first");
    cache.forget("heavy");
    assert_eq!(cache.acquire(1, "heavy", "second").slot, None);
    cache.release(1, "heavy", &held, 6000);
    let second = cache.acquire(1, "heavy", "second");
    assert_eq!(second.slot, Some(0));
    assert!(second.held.is_none(), "the previous load's cache was invalidated");
    assert!(second.note.is_none(), "nothing from the previous load is saved");
}

#[test]
fn saving_the_outgoing_chat_does_not_evict_the_incoming_prompt() {
    let dir = scratch("slot-return-eviction");
    let (port, _) = fake_slots(dir.clone(), 10_000);
    let cache = SlotCache::new(dir.clone(), 20, 4096);
    for who in ["returning", "unrelated", "outgoing"] {
        let lease = cache.acquire(port, "heavy", who);
        cache.release(port, "heavy", &lease, 10_000);
    }
    let returning = SlotCache::file_name("heavy", "returning");
    let oldest = std::fs::File::open(dir.join(&returning)).unwrap();
    oldest.set_modified(SystemTime::now() - Duration::from_secs(100)).unwrap();
    let lease = cache.acquire(port, "heavy", "returning");
    assert!(lease.note.unwrap().contains(&format!("restore {returning}")));
    assert!(dir.join(returning).is_file());
    assert!(!dir.join(SlotCache::file_name("heavy", "unrelated")).exists());
}

#[test]
fn a_short_primed_classification_prefix_returns_after_a_job_uses_the_only_slot() {
    let dir = scratch("slot-compact-primer");
    let (port, calls) = fake_template_router(dir.clone(), 110, true);
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let translated = |question: &str| {
        let control = earendel_core::thinking::Control::Effort { off:"none", off_floor:768, values:&earendel_core::thinking::INKLING_LEVELS };
        let body = json!({"model":"light","messages":[{"role":"system","content":"Classify the last user message."},{"role":"user","content":question}],
            "think":false,"format":{"type":"object"},"options":{"earendel_internal":true,"num_predict":64}});
        earendel_engine::translate::chat_request_with(&body, &serde_json::Map::new(), "heavy", control).unwrap().0
    };
    let primer = earendel_engine::prewarm::request(&translated(earendel_engine::prewarm::MARK));
    let warm = cache.acquire_start(port, "heavy", &primer).unwrap();
    cache.release(port, "heavy", &warm, 110);
    let job = cache.acquire_request(port, "heavy", &chat("Build it.", &["First step"])).unwrap();
    cache.release(port, "heavy", &job, 200);
    let route = cache.acquire_request(port, "heavy", &translated("Another question")).unwrap();
    let ops: Vec<_> = calls.lock().unwrap().iter().filter(|op| *op != "apply-template").cloned().collect();
    assert_eq!(ops.len(), 2, "{ops:?}");
    assert_eq!(ops[0], format!("save heavy-{}.bin", warm.key));
    assert_eq!(ops[1], format!("restore heavy-{}.bin", warm.key));
    assert_eq!(route.held.unwrap().tokens, 110);
}

/// Gate 0.5.0 on Qwen4 (2026-12-05): a follow-up on a 55,656-token document read it all again and the line
/// said «other chat», though the slot files showed the start itself had changed (marks[0]: the tools or
/// the template variables, which Qwen4's template renders before the messages). The line now says which,
/// and the variables' values (switches and efforts, never the chat's text).
#[test]
fn a_miss_names_template_variables_that_changed_the_start() {
    use earendel_engine::slots::{miss_line, Held, Shape, Usage};
    let ask = |vars: serde_json::Value| {
        let mut body = chat("Arc.", &["Nel documento: quante navi?"]);
        body["chat_template_kwargs"] = vars;
        body
    };
    let first = ask(json!({"enable_thinking": false, "preserve_thinking": true}));
    let second = ask(json!({"enable_thinking": true, "preserve_thinking": true}));
    let before = Shape::of_with("heavy", &first, true);
    let after = Shape::of_with("heavy", &second, true);
    let held = Held::of(&before, 55_607);
    let line = miss_line("heavy", 0, &after, Some(&held), Usage { prompt: 55_656, cached: Some(0) }).unwrap();
    assert!(line.contains("template variables changed") && line.contains("\"enable_thinking\":false") && line.contains("\"enable_thinking\":true"), "{line}");
    assert!(!line.contains("quante navi"), "never the chat's text: {line}");
    // Other tools on the same variables still read as tools.
    let mut tooled = first.clone();
    tooled["tools"] = json!([{"type": "function", "function": {"name": "search_document"}}]);
    let line = miss_line("heavy", 0, &Shape::of_with("heavy", &tooled, true), Some(&held), Usage { prompt: 55_700, cached: Some(0) }).unwrap();
    assert!(line.contains("tools changed"), "{line}");
}

/// Repeated returns to a long, growing prefix paid for the same tail on every switch.
/// Age the metadata instead of waiting for the real idle interval.
#[test]
fn returning_to_a_growing_prefix_can_refresh_once_between_idle_saves() {
    fn saves(scenario: &str, age: u64, turns: usize, tokens: i64, max_bytes: u64, rewrite: bool) -> usize {
        let dir = scratch(scenario);
        let (port, calls) = fake_slots(dir.clone(), 32_000);
        let cache = SlotCache::new(dir.clone(), max_bytes, 4096);
        let start = chat("System", &["first", "second"]);
        let next = chat("System", &["first", if rewrite { "changed" } else { "second" }, "third"]);
        let other = chat("Different", &["brief"]);
        let name = SlotCache::file_name("model", &prefix_key("model", &start).unwrap());
        for i in 0..=turns {
            let lease = cache.acquire_request(port, "model", if i == 0 { &start } else { &next }).unwrap();
            cache.release(port, "model", &lease, if i == 0 { 32_000 } else { tokens });
            if i > 0 {
                std::fs::File::open(dir.join(&name).with_extension("marks")).unwrap()
                    .set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
            }
            let lease = cache.acquire_request(port, "model", &other).unwrap();
            cache.release(port, "model", &lease, 20);
        }
        let count = calls.lock().unwrap().iter().filter(|c| **c == format!("save {name}")).count();
        count
    }
    assert_eq!(saves("refresh-early", 270, 3, 43_000, 1 << 30, false), 1);
    assert_eq!(saves("refresh-few", 330, 1, 43_000, 1 << 30, false), 1);
    assert_eq!(saves("refresh-small", 330, 3, 34_000, 1 << 30, false), 1);
    assert_eq!(saves("refresh-rewrite", 330, 3, 43_000, 1 << 30, true), 1);
    assert_eq!(saves("refresh-tiny", 330, 3, 43_000, 12, false), 1);
    assert_eq!(saves("refresh-growing", 330, 5, 43_000, 1 << 30, false), 2);
}

/// RC5: a short speculative chat prefix must not trigger a synchronous slot
/// write when the real first request has a different tool menu or template.
#[test]
fn an_unused_short_chat_primer_does_not_delay_a_different_first_request() {
    for different_tools in [true, false] {
        let dir = scratch(if different_tools { "primer-tools" } else { "primer-effort" });
        let (port, calls) = fake_template_router(dir.clone(), 2000, true);
        let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
        let mut start = with_thinking(chat("Assistant", &[earendel_engine::prewarm::MARK]), true);
        start["tools"] = json!([{"type":"function", "function":{"name":"search"}}]);
        let warm = cache.acquire_start(port, "heavy", &start).unwrap();
        cache.release(port, "heavy", &warm, 2000);
        let mut other = with_thinking(chat("Assistant", &["First question"]), different_tools);
        if !different_tools {
            other["tools"] = start["tools"].clone();
        }
        let first = cache.acquire_request(port, "heavy", &other).unwrap();
        assert!(first.note.is_none(), "unused prefix: {:?}", first.note);
        assert!(calls.lock().unwrap().iter().all(|op| op == "apply-template"));
        cache.release(port, "heavy", &first, 2052);
        assert_eq!(cache.save_all(port, "heavy").len(), 1, "keep the real request's anchor");
    }
}

/// A classifier still needed after a job is saved on the first free maintenance
/// tick, so a later incompatible chat does not have to wait for its first save.
#[test]
fn classifier_primer_saves_on_an_idle_tick_and_survives_the_next_chat() {
    let dir = scratch("primer-idle");
    let (port, calls) = fake_template_router(dir.clone(), 207, true);
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let route = |question: &str| {
        let mut r = chat("Classify", &[question]);
        r["format"] = json!({"type":"object"});
        r["think"] = json!(false);
        r["options"] = json!({"earendel_internal":true});
        earendel_engine::translate::chat_request(&r, &serde_json::Map::new(), "heavy").unwrap()
    };
    let warm = cache.acquire_start(port, "heavy", &route(earendel_engine::prewarm::MARK)).unwrap();
    assert!(cache.save_idle(port).is_empty());
    cache.release(port, "heavy", &warm, 207);
    assert_eq!(cache.save_idle(port).len(), 1);
    assert!(cache.save_idle(port).is_empty());
    let first = cache.acquire_request(port, "heavy", &chat("Assistant", &["First question"])).unwrap();
    assert!(first.note.is_none());
    cache.release(port, "heavy", &first, 200);
    let next = cache.acquire_request(port, "heavy", &route("Classify this")).unwrap();
    assert_eq!(next.held.unwrap().tokens, 207);
    let ops: Vec<_> = calls.lock().unwrap().iter().filter(|op| *op != "apply-template").cloned().collect();
    assert_eq!(ops, [format!("save heavy-{}.bin", warm.key), format!("restore heavy-{}.bin", warm.key)]);
}
