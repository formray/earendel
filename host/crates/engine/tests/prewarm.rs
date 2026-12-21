//! Reading an attached document while the person types (see `prewarm`; the facade's use is in
//! facade.rs, the host's trigger in task_loop/prewarm.rs).

mod common;

use common::scratch;
use earendel_engine::prewarm::{self, Progress, Warming, Yield, MARK};
use earendel_engine::slots::{Shape, SlotCache, Usage};
use earendel_engine::translate::chat_request;
use serde_json::{json, Map, Value};
use std::time::Duration;

/// A request as Open WebUI sends it with RAG_SYSTEM_CONTEXT: Arc's system message with the document,
/// Open WebUI's tools, the question last. The prewarm goes through the same pipeline with [`MARK`]
/// for the question; think and options may differ (the question decides them).
fn sent(question: &str, think: bool) -> Value {
    let document = "Il faro di Capo Sorbo fu acceso nel 1891. ".repeat(2000);
    json!({
        "model": "qwen3.6:35b-coding",
        "messages": [
            {"role": "system", "content": format!("Sei Arc su questo Mac.\nOggi è lunedì 2 novembre 2026.\n<earendel>A document is attached.</earendel>\n### Task:\nRespond using the context.\n<context>\n<source id=\"1\" name=\"cronaca-faro.txt\">{document}</source>\n</context>\n")},
            {"role": "user", "content": question}
        ],
        "tools": [{"type": "function", "function": {"name": "search_web", "parameters": {"type": "object", "properties": {"query": {"type": "string"}}}}},
                  {"type": "function", "function": {"name": "fetch_url", "parameters": {"type": "object", "properties": {"url": {"type": "string"}}}}}],
        "think": think,
        "options": {"num_ctx": 262144, "temperature": 0.6},
        "stream": true
    })
}

/// The chat template's text as llama-server renders it for Qwen (ChatML, tools in the system turn):
/// enough to compare where two prompts part. Thinking only changes the generation prompt.
fn rendered(request: &Value) -> String {
    let mut out = String::from("<|im_start|>system\n");
    let messages = request["messages"].as_array().unwrap();
    if messages[0]["role"] == "system" {
        out.push_str(messages[0]["content"].as_str().unwrap());
    }
    if let Some(tools) = request["tools"].as_array() {
        out.push_str("\n\n# Tools\n<tools>");
        for t in tools {
            out.push('\n');
            out.push_str(&t.to_string());
        }
        out.push_str("\n</tools>");
    }
    out.push_str("<|im_end|>\n");
    for m in messages.iter().skip(1) {
        out.push_str(&format!("<|im_start|>{}\n{}<|im_end|>\n", m["role"].as_str().unwrap(), m["content"].as_str().unwrap()));
    }
    let think = request["chat_template_kwargs"]["enable_thinking"] != false;
    out.push_str(if think { "<|im_start|>assistant\n<think>\n" } else { "<|im_start|>assistant\n<think>\n\n</think>\n\n" });
    out
}

fn common_prefix(a: &str, b: &str) -> usize {
    a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count()
}

/// The prewarm must read exactly the start the question will send: same tools, same system message
/// with the document, byte for byte up to the first user message's start, where llama-server keeps a
/// checkpoint. It writes nothing and is cached.
#[test]
fn the_prewarm_reads_exactly_the_start_the_question_will_send() {
    let defaults = Map::new();
    let question = chat_request(&sent("Chi accese il faro e in che anno?", true), &defaults, "heavy").unwrap();
    let warm = prewarm::request(&chat_request(&sent(MARK, false), &defaults, "heavy").unwrap());
    assert!(prewarm::is_prewarm(&sent(MARK, false)) && !prewarm::is_prewarm(&sent("Chi accese il faro?", true)));
    assert_eq!(warm["n_predict"], 0);
    assert_eq!(warm["cache_prompt"], true);
    assert_eq!((&warm["stream"], &warm["return_progress"]), (&json!(true), &json!(true)), "its reading shows if the question waits for it");
    assert!(warm.get("max_tokens").is_none());
    assert_eq!(warm["tools"], question["tools"]);
    assert_eq!(prewarm::tool_names(&warm), "search_web, fetch_url", "named in the log");
    assert_eq!(prewarm::tool_names(&json!({})), "none");
    assert_eq!(warm["messages"][0], question["messages"][0]);

    let (q, w) = (rendered(&question), rendered(&warm));
    let user_start = q.find("<|im_start|>user\n").unwrap() + "<|im_start|>user\n".len();
    let shared = common_prefix(&q, &w);
    assert!(shared >= user_start, "the prompts part at byte {shared}, before the question starts at {user_start}");
    assert!(shared < user_start + 4, "only the question differs");
    assert!(user_start > 80_000, "the document is in the shared start");

    // The slot cache sees the same: every message before the question shared.
    let (sq, sw) = (Shape::of("heavy", &question), Shape::of("heavy", &warm));
    assert_eq!(sq.stable, 1);
    assert_eq!(sq.marks[..=sq.stable], sw.marks[..=sw.stable]);
}

/// After a prewarm the slot holds the question's start: the question takes it as it is (no save of
/// the prewarm, no restore), and its answer logs how many tokens it reused.
#[test]
fn the_question_reuses_the_prewarmed_slot_and_logs_it() {
    let dir = scratch("prewarm-slot");
    let cache = SlotCache::new(dir.clone(), 1 << 30, 4096);
    let defaults = Map::new();
    let warm = prewarm::request(&chat_request(&sent(MARK, false), &defaults, "heavy").unwrap());
    // Port 1: any save or restore would fail and say so in the note.
    let lease = cache.acquire_start(1, "heavy", &warm).unwrap();
    assert!(lease.note.is_none(), "{:?}", lease.note);
    cache.release_with(1, "heavy", &lease, Usage { prompt: 28_840, cached: Some(0) });

    let question = chat_request(&sent("Chi accese il faro e in che anno?", true), &defaults, "heavy").unwrap();
    let real = cache.acquire_request(1, "heavy", &question).unwrap();
    let note = real.note.clone().unwrap_or_default();
    assert!(note.contains("holds this request's start") && !note.contains("save") && !note.contains("restore"), "{note}");
    assert_eq!(real.held.as_ref().map(|h| (h.tokens, h.warm)), Some((28_840, true)));
    let line = earendel_engine::slots::reuse_line("heavy", &real, Usage { prompt: 28_878, cached: Some(28_836) }).unwrap();
    assert!(line.contains("28836 of 28878") && line.contains("prewarm"), "{line}");
    cache.release_with(1, "heavy", &real, Usage { prompt: 28_878, cached: Some(28_836) });
    // The prewarm's start is not saved on its own: the chat holds it now.
    assert!(cache.save_all(1, "heavy").iter().all(|l| !l.contains("anchor")));

    // A prewarm of another document does not count as this chat's start.
    let other = cache.acquire_request(1, "heavy", &chat_request(&json!({"messages": [{"role": "system", "content": "Altro."}, {"role": "user", "content": "ciao"}]}), &defaults, "heavy").unwrap()).unwrap();
    assert!(!other.note.unwrap_or_default().contains("holds this request's start"));
}

#[test]
fn a_request_waits_for_a_prewarm_of_its_start_and_cancels_any_other() {
    let start = vec!["t".to_string(), "s".to_string()];
    let same = vec!["t".to_string(), "s".to_string(), "q".to_string()];
    let other = vec!["t".to_string(), "x".to_string(), "q".to_string()];
    assert_eq!(prewarm::yield_for(None, "heavy", &same), Yield::Go);
    assert_eq!(prewarm::yield_for(Some(("heavy", &start)), "heavy", &same), Yield::Wait);
    assert_eq!(prewarm::yield_for(Some(("heavy", &start)), "heavy", &other), Yield::Cancel);
    assert_eq!(prewarm::yield_for(Some(("heavy", &start)), "light", &other), Yield::Go, "another model has its own slots");

    // The log says where a stopping request parted (live final27z: the defaults had no tools).
    assert_eq!(prewarm::parting(&start, &["u".to_string(), "s".to_string(), "q".to_string()]), "its tools differ");
    assert_eq!(prewarm::parting(&start, &other), "its message 1 differs (of 1 before the question)");

    let warming = std::sync::Arc::new(Warming::default());
    let ticket = warming.begin("heavy", start.clone());
    assert_eq!(warming.running_start("heavy"), Some(start.clone()));
    assert_eq!(warming.running_start("light"), None);
    let w = warming.clone();
    let runner = std::thread::spawn(move || {
        while !w.cancelled(ticket) {
            std::thread::sleep(Duration::from_millis(10));
        }
        w.end(ticket);
    });
    assert_eq!(warming.make_way("heavy", &other, Duration::from_secs(5)), Yield::Cancel);
    runner.join().unwrap();
    assert!(warming.cancelled(ticket));
    assert_eq!(warming.make_way("heavy", &same, Duration::from_secs(1)), Yield::Go, "nothing runs any more");
}

/// Audit 2026-11-29: a prewarm still waiting for the engine (a developer job open, another answer
/// running) had not read anything, yet the question of its start waited for it up to five minutes,
/// and the prewarm then gave up. A prewarm that has not started reading stops at once and the
/// question reads its own start; one already reading is still waited for.
#[test]
fn a_question_does_not_wait_for_a_prewarm_that_has_not_started_reading() {
    let start = vec!["t".to_string(), "s".to_string()];
    let same = vec!["t".to_string(), "s".to_string(), "q".to_string()];
    let warming = std::sync::Arc::new(Warming::default());
    let ticket = warming.begin("heavy", start.clone());
    let w = warming.clone();
    let runner = std::thread::spawn(move || {
        while !w.cancelled(ticket) {
            std::thread::sleep(Duration::from_millis(10));
        }
        w.end(ticket);
    });
    let asked = std::time::Instant::now();
    assert_eq!(warming.make_way("heavy", &same, Duration::from_secs(5)), Yield::Ahead);
    assert!(asked.elapsed() < Duration::from_secs(2), "{:?}", asked.elapsed());
    runner.join().unwrap();
    assert!(warming.cancelled(ticket));

    // Reading already (its request to the model is attached): the question waits and reuses it.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let upstream = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let ticket = warming.begin("heavy", start.clone());
    warming.attach(ticket, upstream);
    let w = warming.clone();
    let runner = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        w.end(ticket);
    });
    assert_eq!(warming.make_way("heavy", &same, Duration::from_secs(5)), Yield::Wait);
    assert!(!warming.cancelled(ticket) || warming.running_start("heavy").is_none());
    runner.join().unwrap();
}

#[test]
fn a_long_read_reports_its_progress() {
    let chunk = json!({"choices": [], "prompt_progress": {"total": 29035, "cache": 0, "processed": 12288, "time_ms": 31000}});
    assert_eq!(prewarm::progress_of(&chunk), Some(Progress { total: 29035, cache: 0, processed: 12288 }));
    assert_eq!(prewarm::progress_of(&json!({"choices": [{"delta": {"content": "Il"}}]})), None);
    let reading = prewarm::Reading::default();
    assert_eq!(reading.value(), json!({}));
    reading.set("heavy", Progress { total: 29035, cache: 0, processed: 12288 }, true);
    assert_eq!(reading.value(), json!({"model": "heavy", "total": 29035, "cache": 0, "processed": 12288, "prewarm": true}));
    reading.clear("light");
    assert_eq!(reading.value()["processed"], 12288);
    reading.clear("heavy");
    assert_eq!(reading.value(), json!({}));
}

#[test]
fn the_startup_primer_yields_to_another_reasoning_template_even_with_the_same_tools() {
    let chat = |thinking: bool| json!({
        "messages":[{"role":"system","content":"Shared"},{"role":"user","content":"A question"}],
        "tools":[{"type":"function","function":{"name":"calendar"}}],
        "chat_template_kwargs":{"enable_thinking":thinking}
    });
    let prefix = |r: &Value| prewarm::prefix("model", r);
    let start = prefix(&chat(true));
    let same = prefix(&chat(true));
    let other = prefix(&chat(false));
    assert_eq!(prewarm::yield_for(Some(("model", &start)), "model", &same), Yield::Wait);
    assert_eq!(prewarm::yield_for(Some(("model", &start)), "model", &other), Yield::Cancel);
}

#[test]
fn an_idle_primer_cannot_replace_the_persons_document_prewarm() {
    let warming = prewarm::Warming::default();
    let ticket = warming.begin("model", vec!["document".to_owned()]);
    assert!(warming.begin_if_free("model", vec!["primer".to_owned()]).is_none());
    assert!(!warming.cancelled(ticket));
    warming.end(ticket);
    assert!(warming.begin_if_free("model", vec!["primer".to_owned()]).is_some());
}
