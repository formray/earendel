use super::*;
use crate::ollama_stream::{NoSink, REPEATING, TOO_LARGE};

const MODEL: &str = "inkling-2-mini";

/// What the facade relays: llama-server's chunks named for the model asked, its closing chunk, [DONE].
fn relayed(chunks: &[Value], closing: Value) -> Vec<u8> {
    let mut out = String::new();
    for c in chunks {
        let mut c = c.clone();
        c["model"] = json!(MODEL);
        out.push_str(&format!("data: {c}\n\n"));
    }
    out.push_str(&format!("data: {}\n\n", json!({"model": MODEL, "choices": [], "earendel": closing})));
    out.push_str("data: [DONE]\n\n");
    out.into_bytes()
}

fn delta(d: Value) -> Value {
    json!({"choices": [{"index": 0, "finish_reason": null, "delta": d}], "object": "chat.completion.chunk"})
}

fn finish(reason: &str) -> Value {
    json!({"choices": [{"index": 0, "finish_reason": reason, "delta": {}}]})
}

#[derive(Default)]
struct Seen {
    live: Vec<(&'static str, String)>,
    started: Vec<(String, String)>,
    progress: Vec<usize>,
}

impl Sink for Seen {
    fn live(&mut self, kind: &'static str, text: &str) {
        self.live.push((kind, text.to_string()));
    }
    fn progress(&mut self, o: usize, _t: usize) -> Result<(), Fail> {
        self.progress.push(o);
        Ok(())
    }
    fn call_started(&mut self, name: &str, path: &str) -> Result<(), Fail> {
        self.started.push((name.into(), path.into()));
        Ok(())
    }
}

fn decode(body: &[u8], piece: usize, sink: &mut dyn Sink) -> Result<ChatSse, Fail> {
    let mut d = ChatSse::new(MODEL, None, 1 << 20);
    for p in body.chunks(piece) {
        d.feed(p, 1.0, sink)?;
    }
    d.finish(2.0, sink)?;
    Ok(d)
}

fn tool_turn() -> Vec<Value> {
    vec![
        delta(json!({"role": "assistant", "content": null})),
        delta(json!({"reasoning_content": "Look first."})),
        delta(json!({"content": "Writing."})),
        delta(json!({"tool_calls": [{"index": 0, "id": "c0", "type": "function", "function": {"name": "write_file"}}]})),
        delta(json!({"tool_calls": [{"index": 0, "function": {"arguments": "{\"path\": \"src/ma"}}]})),
        delta(json!({"tool_calls": [{"index": 0, "function": {"arguments": "in.rs\", \"content\": \"x\"}"}}]})),
        finish("tool_calls"),
        json!({"choices": [], "usage": {"prompt_tokens": 7000, "completion_tokens": 200}, "timings": {"prompt_n": 300, "cache_n": 6700, "predicted_n": 200, "prompt_ms": 1860.0, "predicted_ms": 8200.0}}),
    ]
}

#[test]
fn a_tool_turn_gives_the_reply_the_ollama_wire_gives() {
    let body = relayed(&tool_turn(), json!({"done_reason": "stop", "reasoning": {"level": "none"}}));
    // Any split of the bytes decodes the same.
    for piece in [1, 7, 4096] {
        let d = decode(&body, piece, &mut NoSink).unwrap();
        assert_eq!(d.base.content, "Writing.");
        assert_eq!(d.base.reasoning, "Look first.");
        assert_eq!(d.base.calls, vec![json!({"id": "c0", "function": {"index": 0, "name": "write_file", "arguments": {"path": "src/main.rs", "content": "x"}}})]);
        let f = d.base.final_frame.as_ref().unwrap();
        assert_eq!(f["done_reason"], "stop");
        assert_eq!(f["earendel_reasoning"], json!({"level": "none"}));
    }
}

/// `usage.prompt_tokens` (7,000) holds the cached prompt too: read with `timings`, the turn's context
/// is 300 + 6,700 + 200, never 7,000 + 6,700 + 200 (a double count fires compaction early).
#[test]
fn the_counts_come_from_timings_so_the_cached_prompt_is_counted_once() {
    let d = decode(&relayed(&tool_turn(), json!({"done_reason": "stop"})), 4096, &mut NoSink).unwrap();
    let mut m = d.base.metrics();
    d.base.final_metrics(&mut m);
    assert_eq!(m["prompt_eval_count"], 300);
    assert_eq!(m["prompt_cached_count"], 6700);
    assert_eq!(m["eval_count"], 200);
    assert_eq!(m["prompt_eval_duration"], 1_860_000_000i64);
    assert_eq!(m["eval_duration"], 8_200_000_000i64);
}

#[test]
fn a_call_is_named_once_its_path_is_known_before_its_arguments_end() {
    let mut seen = Seen::default();
    let d = decode(&relayed(&tool_turn(), json!({"done_reason": "stop"})), 4096, &mut seen).unwrap();
    assert_eq!(seen.started, vec![("write_file".to_string(), "src/main.rs".to_string())]);
    assert_eq!(d.base.calls.len(), 1);
    assert_eq!(seen.live, vec![("thinking", "Look first.".to_string()), ("text", "Writing.".to_string())]);
}

/// The facade's own closing chunk is the answer's end: a stream without it (llama-server or the
/// facade gone mid-answer) is incomplete, [DONE] or not.
#[test]
fn a_stream_without_the_closing_chunk_is_incomplete() {
    let mut body = String::new();
    for c in tool_turn() {
        body.push_str(&format!("data: {c}\n\n"));
    }
    body.push_str("data: [DONE]\n\n");
    let err = decode(body.as_bytes(), 4096, &mut NoSink).unwrap_err();
    assert_eq!(err, code(INCOMPLETE));
}

/// A server stopped at its silence limit: the facade says so in its closing chunk, and a call whose
/// arguments may stop halfway is dropped, never handed on as whole (the Ollama wire's `stall`).
#[test]
fn a_stalled_server_s_half_written_call_is_dropped() {
    let chunks: Vec<Value> = tool_turn().into_iter().take(5).collect();
    let d = decode(&relayed(&chunks, json!({"done_reason": "length", "stalled": true})), 4096, &mut NoSink).unwrap();
    assert!(d.base.calls.is_empty(), "{:?}", d.base.calls);
    assert_eq!(d.base.final_frame.as_ref().unwrap()["done_reason"], "length");
}

#[test]
fn an_error_chunk_fails_the_turn_with_its_message() {
    let body = format!("data: {}\n\n", json!({"error": "llama-server ended the answer early"}));
    let mut d = ChatSse::new(MODEL, None, 1 << 20);
    assert_eq!(d.feed(body.as_bytes(), 1.0, &mut NoSink).unwrap_err(), code(MODEL_FAILED));
    assert_eq!(d.base.metrics()["upstream_error"], "llama-server ended the answer early");
    let body = format!("data: {}\n\n", json!({"error": {"message": "context full", "type": "server_error"}}));
    let mut d = ChatSse::new(MODEL, None, 1 << 20);
    assert_eq!(d.feed(body.as_bytes(), 1.0, &mut NoSink).unwrap_err(), code(MODEL_FAILED));
    assert_eq!(d.base.metrics()["upstream_error"], "context full");
}

#[test]
fn another_model_s_chunk_or_a_chunk_after_the_end_is_invalid() {
    let other = format!("data: {}\n\n", json!({"model": "someone-else", "choices": [{"index": 0, "delta": {"content": "x"}}]}));
    let mut d = ChatSse::new(MODEL, None, 1 << 20);
    assert_eq!(d.feed(other.as_bytes(), 1.0, &mut NoSink).unwrap_err(), code(MODEL_INVALID));
    let mut late = relayed(&[delta(json!({"content": "a"}))], json!({"done_reason": "stop"}));
    late.extend_from_slice(format!("data: {}\n\n", delta(json!({"content": "b"}))).as_bytes());
    assert_eq!(decode(&late, 4096, &mut NoSink).unwrap_err(), code(MODEL_INVALID));
}

#[test]
fn heartbeats_and_blank_lines_are_not_answer() {
    let mut body = b": earendel\n\n: earendel\n\n".to_vec();
    body.extend(relayed(&[delta(json!({"content": "ok"})), finish("stop")], json!({"done_reason": "stop"})));
    let d = decode(&body, 3, &mut NoSink).unwrap();
    assert_eq!(d.base.content, "ok");
    assert!(d.base.calls.is_empty());
}

#[test]
fn bounds_and_repetition_are_the_ollama_wire_s() {
    let big = "x".repeat(600);
    let mut d = ChatSse::new(MODEL, None, 1000);
    let body = relayed(&[delta(json!({"content": big})), delta(json!({"content": big}))], json!({"done_reason": "stop"}));
    assert_eq!(d.feed(&body, 1.0, &mut NoSink).unwrap_err(), code(TOO_LARGE));
    let line = "the same line again and again\n";
    let chunks: Vec<Value> = (0..40).map(|_| delta(json!({"content": line}))).collect();
    let mut d = ChatSse::new(MODEL, None, 1 << 20);
    assert_eq!(d.feed(&relayed(&chunks, json!({"done_reason": "stop"})), 1.0, &mut NoSink).unwrap_err(), code(REPEATING));
}

#[test]
fn arguments_that_do_not_parse_are_kept_as_their_text() {
    let chunks = vec![delta(json!({"tool_calls": [{"index": 0, "id": "c1", "type": "function", "function": {"name": "run", "arguments": "{\"cmd\": \"ls"}}]})), finish("length")];
    let d = decode(&relayed(&chunks, json!({"done_reason": "length"})), 4096, &mut NoSink).unwrap();
    assert_eq!(d.base.calls[0]["function"]["arguments"], json!("{\"cmd\": \"ls"));
}

/// A long tool call shows progress while it is written (the chat's live line, `last_fragment_age_ms`),
/// counted once: at its end the call adds only what its pieces did not already count. Its code is never
/// shown as text nor watched for repetition.
#[test]
fn a_tool_call_being_written_shows_progress_and_counts_once() {
    let line = "    total += value; // the same line again\n";
    let mut chunks = vec![delta(json!({"tool_calls": [{"index": 0, "id": "c0", "type": "function", "function": {"name": "write_file", "arguments": "{\"path\": \"a.rs\", \"content\": \""}}]}))];
    for _ in 0..40 {
        chunks.push(delta(json!({"tool_calls": [{"index": 0, "function": {"arguments": line}}]})));
    }
    chunks.push(delta(json!({"tool_calls": [{"index": 0, "function": {"arguments": "\"}"}}]})));
    chunks.push(finish("tool_calls"));
    let mut seen = Seen::default();
    let d = decode(&relayed(&chunks, json!({"done_reason": "stop"})), 4096, &mut seen).unwrap();
    assert!(seen.progress.len() >= 40, "progress while the call is written: {:?}", seen.progress);
    assert!(seen.progress.windows(2).all(|w| w[0] <= w[1]));
    assert!(seen.live.is_empty(), "the call's code is not live text: {:?}", seen.live);
    let calls = crate::ollama_stream::utf8_len(&crate::ollama_stream::dumps_units(&Value::Array(d.base.calls.clone()))).unwrap();
    assert_eq!(d.base.metrics()["outputbytes"], json!(calls), "counted once");
    assert_eq!(d.base.content, "");
}
