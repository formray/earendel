//! The job's direct wire (`/v1/chat/completions`, llama-server's own chunks relayed) and the Ollama
//! wire (`/api/chat`, the facade's NDJSON frames) give the job the same reply and the same counts for
//! the same llama-server stream: switching wires changes nothing the tool loop reads.
//!
//! The streams are `tests/fixtures/llama-sse/`, written from llama.cpp b12649's source (see the
//! fixtures README), not captured.

use earendel_core::ollama_stream::{ChatStream, NoSink};
use earendel_core::openai_stream::ChatSse;
use earendel_engine::translate::{Mode, SseRelay, Stream};
use serde_json::{json, Map, Value};

const NAME: &str = "inkling-2-mini:q8_0";
const ROUTER: &str = "inkling-2-mini-q8_0";

fn fixture(name: &str) -> Vec<Value> {
    let path = format!("{}/tests/fixtures/llama-sse/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path)
        .unwrap()
        .replace("ROUTER", ROUTER)
        .lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .filter(|d| *d != "[DONE]")
        .map(|d| serde_json::from_str(d).unwrap())
        .collect()
}

fn reasoning() -> Value {
    json!({"level": "none", "model": "Inkling 2 Mini"})
}

/// Without the counts that are clocks (each wire times its own run), and without `outputbytes`: the
/// Ollama wire adds 2 bytes (`[]`, Python's `json.dumps(tool_calls or [])`) for every frame it sends,
/// heartbeats included; the direct wire counts what the model wrote ([`written`]).
fn steady(mut m: Map<String, Value>) -> Map<String, Value> {
    for k in ["total_duration", "firstcontent_ms", "elapsed_ms", "outputbytes"] {
        m.remove(k);
    }
    m
}

/// The direct wire's `outputbytes`: the answer's text, and its tool calls as the job holds them.
fn written(reply: &Value) -> usize {
    let calls = reply["tool_calls"].as_array().filter(|c| !c.is_empty()).map_or(0, |c| earendel_core::ollama_stream::utf8_len(&earendel_core::ollama_stream::dumps_units(&Value::Array(c.clone()))).unwrap());
    reply["content"].as_str().unwrap().len() + calls
}

fn reply(content: &str, reasoning: &str, calls: &[Value], final_frame: &Option<Value>) -> Value {
    json!({"content": content, "thinking": reasoning, "tool_calls": calls, "done_reason": final_frame.as_ref().map(|f| f["done_reason"].clone())})
}

/// What the job reads after the facade relayed `chunks` on the Ollama wire (`stall` after them when set).
fn ollama_wire(chunks: &[Value], stall: bool) -> (Value, Map<String, Value>) {
    let mut s = Stream::new(NAME, Mode::Chat).with_reasoning(Some(reasoning()));
    let mut body = String::new();
    for v in chunks {
        if earendel_engine::prewarm::progress_of(v).is_some() {
            continue;
        }
        for f in s.push(v) {
            body.push_str(&format!("{f}\n"));
        }
    }
    if stall {
        s.stall();
    }
    body.push_str(&format!("{}\n", s.finish()));
    let mut d = ChatStream::new(NAME, None, 1 << 20);
    d.feed(body.as_bytes(), 1.0, &mut NoSink).unwrap();
    d.finish(2.0, &mut NoSink).unwrap();
    let mut m = d.metrics();
    d.final_metrics(&mut m);
    (reply(&d.content, &d.reasoning, &d.calls, &d.final_frame), steady(m))
}

/// The same on the direct wire.
fn direct_wire(chunks: &[Value], stall: bool) -> (Value, Map<String, Value>) {
    let mut s = SseRelay::new(NAME).with_reasoning(Some(reasoning()));
    let mut body = String::new();
    for v in chunks {
        if earendel_engine::prewarm::progress_of(v).is_some() {
            continue;
        }
        for line in s.push(v) {
            body.push_str(&line);
        }
        body.push_str(&s.heartbeat());
    }
    if stall {
        s.stall();
    }
    body.push_str(&s.finish());
    let mut d = ChatSse::new(NAME, None, 1 << 20);
    d.feed(body.as_bytes(), 1.0, &mut NoSink).unwrap();
    d.finish(2.0, &mut NoSink).unwrap();
    let mut m = d.base.metrics();
    d.base.final_metrics(&mut m);
    let r = reply(&d.base.content, &d.base.reasoning, &d.base.calls, &d.base.final_frame);
    if stall {
        // A dropped call's pieces were written all the same, and were counted as they came.
        assert!(m["outputbytes"].as_u64().unwrap() as usize > written(&r), "{m:?}");
    } else {
        assert_eq!(m["outputbytes"], json!(written(&r)), "what the model wrote");
    }
    (r, steady(m))
}

#[test]
fn a_tool_turn_reads_the_same_on_both_wires() {
    let chunks = fixture("tool-turn.sse");
    let (a, am) = ollama_wire(&chunks, false);
    let (b, bm) = direct_wire(&chunks, false);
    assert_eq!(a, b);
    assert_eq!(am, bm);
    assert_eq!(b["tool_calls"][0]["function"]["arguments"]["path"], "src/main.rs");
    // The turn's context (developer_tools::turn_context_tokens): 300 read + 6,700 cached + 200 written.
    assert_eq!((bm["prompt_eval_count"].clone(), bm["prompt_cached_count"].clone(), bm["eval_count"].clone()), (json!(300), json!(6700), json!(200)));
    assert_eq!(bm["earendel_reasoning"], reasoning());
}

#[test]
fn a_cut_answer_reads_the_same_on_both_wires() {
    let chunks = fixture("text-cut.sse");
    let (a, am) = ollama_wire(&chunks, false);
    let (b, bm) = direct_wire(&chunks, false);
    assert_eq!(a, b);
    assert_eq!(am, bm);
    assert_eq!(b["done_reason"], "length");
    assert_eq!(b["content"], "Part one, part two");
}

/// A server stopped at its silence limit while it wrote a tool call: neither wire hands the half call on.
#[test]
fn a_stalled_server_reads_the_same_on_both_wires() {
    let chunks: Vec<Value> = fixture("tool-turn.sse").into_iter().take(6).collect();
    let (a, am) = ollama_wire(&chunks, true);
    let (b, bm) = direct_wire(&chunks, true);
    assert_eq!(a, b);
    assert_eq!(am, bm);
    assert_eq!(b["tool_calls"], json!([]));
    assert_eq!(b["done_reason"], "length");
}

/// The same on streams captured from llama-server b12649 serving Inkling 2 Mini Q8_0 (fixtures README).
#[test]
fn captured_streams_read_the_same_on_both_wires() {
    let chunks = fixture("captured-tool-turn.sse");
    let (a, am) = ollama_wire(&chunks, false);
    let (b, bm) = direct_wire(&chunks, false);
    assert_eq!(a, b);
    assert_eq!(am, bm);
    assert_eq!(b["tool_calls"][0]["function"]["name"], "write_file");
    assert_eq!(b["tool_calls"][0]["function"]["arguments"]["path"], "src/main.rs");
    assert!(b["thinking"].as_str().unwrap().len() > 20, "{b}");
    assert_eq!((bm["prompt_eval_count"].clone(), bm["prompt_cached_count"].clone(), bm["eval_count"].clone()), (json!(160), json!(0), json!(97)));

    let chunks = fixture("captured-text-cut.sse");
    let (a, am) = ollama_wire(&chunks, false);
    let (b, bm) = direct_wire(&chunks, false);
    assert_eq!(a, b);
    assert_eq!(am, bm);
    assert_eq!(b["done_reason"], "length");
    assert_eq!(bm["eval_count"], json!(12));

    // Stopped while the call was half written (the 40th chunk is inside its arguments).
    let chunks: Vec<Value> = fixture("captured-tool-turn.sse").into_iter().take(40).collect();
    let (a, am) = ollama_wire(&chunks, true);
    let (b, bm) = direct_wire(&chunks, true);
    assert_eq!(a, b);
    assert_eq!(am, bm);
    assert_eq!(b["tool_calls"], json!([]));
}

/// The direct wire relays llama-server's chunks as they are, named for the model asked, with the
/// tool call's arguments as the model wrote them (no parse and re-dump on the way).
#[test]
fn the_direct_wire_relays_llama_servers_chunks_untouched_but_for_the_name() {
    let chunks = fixture("tool-turn.sse");
    let mut s = SseRelay::new(NAME);
    let lines: Vec<String> = chunks.iter().filter(|v| earendel_engine::prewarm::progress_of(v).is_none()).flat_map(|v| s.push(v)).collect();
    let sent: Vec<Value> = lines.iter().map(|l| serde_json::from_str(l.strip_prefix("data: ").unwrap().trim_end()).unwrap()).collect();
    let expected: Vec<Value> = chunks
        .iter()
        .filter(|v| earendel_engine::prewarm::progress_of(v).is_none())
        .map(|v| {
            let mut v = v.clone();
            v["model"] = json!(NAME);
            v
        })
        .collect();
    assert_eq!(sent, expected);
    let args: String = sent.iter().filter_map(|v| v["choices"][0]["delta"]["tool_calls"][0]["function"]["arguments"].as_str()).collect();
    assert_eq!(args, "{\"path\": \"src/main.rs\", \"content\": \"fn main() {\\n    println!(\\\"ok\\\");\\n}\\n\"}");
    assert!(lines.iter().all(|l| l.ends_with("\n\n")));
    let end = s.finish();
    assert!(end.ends_with("data: [DONE]\n\n"), "{end}");
    assert!(s.heartbeat().starts_with(':'), "a heartbeat is an SSE comment");
}

/// The request edge for every family's control, not only the facade tests' Qwen: a job's turn on the
/// direct wire becomes the same llama-server request as on the Ollama wire for Inkling 2 (effort control
/// with an off floor), Qwen3.8 (switch and effort) and a template not read; with thinking on and off, the
/// brief's and the check's schemas (Inkling's prefilled answer), and per-turn budgets 0 and 64.
#[test]
fn a_job_turn_becomes_the_same_llama_server_request_on_both_wires_for_every_control() {
    use earendel_engine::translate::{chat_request_with, envelope_of_openai};
    use earendel_job::ollama::{ChatTurn, Wire};
    let family = |arch: &str, name: &str| {
        let mut m = Map::new();
        m.insert("general.architecture".into(), json!(arch));
        m.insert("general.name".into(), json!(name));
        m.insert("tokenizer.chat_template".into(), json!(""));
        earendel_core::thinking::family_of(Some(&m)).control
    };
    let controls = [family("inkling2_loop", "Inkling 2 Mini"), family("qwen38", "Qwen3.8 27B"), earendel_core::thinking::Control::Unknown];
    assert!(matches!(controls[0], earendel_core::thinking::Control::Effort { off_floor: 1.., .. }), "{:?}", controls[0]);
    let defaults: Map<String, Value> = serde_json::from_value(json!({"temperature": 0.6, "top_k": 20})).unwrap();
    let turn = |wire: Wire, think: Value, schema: Option<Value>| ChatTurn {
        model: NAME.into(),
        messages: json!([
            {"role": "system", "content": "You are Arc."},
            {"role": "user", "content": "Make a CLI that sums a column."},
            {"role": "assistant", "content": "", "thinking": "Plan it.", "tool_calls": [{"function": {"name": "write_file", "arguments": {"path": "sum.py", "content": "print(1)\n"}}}]},
            {"role": "tool", "tool_name": "write_file", "content": "written"},
        ]),
        tools: if schema.is_some() { json!([]) } else { json!([{"type": "function", "function": {"name": "write_file"}}]) },
        timeout: None,
        port: 0,
        format_schema: schema,
        think,
        num_predict: json!(4096),
        num_ctx: json!(262144),
        model_sampling: false,
        think_budget: None,
        actor_num_ctx: json!(262144),
        keep_alive: json!("30m"),
        stream_limit: 1 << 26,
        max_plan_bytes: 1 << 20,
        silence_s: None,
        options: Default::default(),
        wire,
    };
    let schemas = [None, Some(earendel_job::developer_brief::brief_schema().clone()), Some(earendel_job::developer_brief::check_schema().clone())];
    let mut compared = 0;
    for control in controls {
        for think in [json!(false), json!(true), json!("high")] {
            for schema in &schemas {
                for budget in [None, Some(0), Some(64)] {
                    let body = |wire| -> Value { serde_json::from_slice(&turn(wire, think.clone(), schema.clone()).request_with_budget(budget, Some("chat-1"), Some("job-1"), Some("m-1"))).unwrap() };
                    let ollama = chat_request_with(&body(Wire::Ollama), &defaults, ROUTER, control);
                    let direct = chat_request_with(&envelope_of_openai(&body(Wire::Direct)).unwrap(), &defaults, ROUTER, control);
                    let case = format!("{control:?} think={think} schema={} budget={budget:?}", schema.is_some());
                    match (ollama, direct) {
                        (Ok((a, aa)), Ok((b, ba))) => {
                            assert_eq!(b, a, "{case}");
                            assert_eq!(ba.record("x"), aa.record("x"), "{case}");
                        }
                        (a, b) => assert_eq!(a.map(|v| v.0), b.map(|v| v.0), "{case}"),
                    }
                    compared += 1;
                }
            }
        }
    }
    assert_eq!(compared, 81);
}
