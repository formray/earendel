//! The Ollama API as the host, the chat and Open WebUI speak it, translated to llama-server's
//! OpenAI-compatible chat endpoint and back. What must not change for callers: tool calls
//! (arguments as objects), thinking in `message.thinking`, sampling defaults from the model's
//! params, `format`, images, and the done frame with its counts.

use earendel_engine::translate::{chat_request, embed_request, embed_response, generate_request, Mode, Stream};
use serde_json::{json, Map, Value};

fn defaults() -> Map<String, Value> {
    json!({"temperature": 0.6, "top_k": 20, "top_p": 0.95, "min_p": 0, "repeat_penalty": 1, "presence_penalty": 0, "draft_num_predict": 2})
        .as_object()
        .unwrap()
        .clone()
}

#[test]
fn chat_request_keeps_tools_thinking_sampling_and_format() {
    let body = json!({
        "model": "qwen3.6:35b-coding",
        "messages": [
            {"role": "system", "content": "sys"},
            {"role": "user", "content": "list"},
            {"role": "assistant", "content": "", "thinking": "plan", "tool_calls": [{"function": {"name": "list_files", "arguments": {"path": "."}}}]},
            {"role": "tool", "content": "a.rs", "tool_name": "list_files"}
        ],
        "tools": [{"type": "function", "function": {"name": "list_files", "parameters": {"type": "object"}}}],
        "think": true,
        "format": {"type": "object", "properties": {"x": {"type": "string"}}},
        "options": {"num_ctx": 65536, "num_predict": 900, "temperature": 0},
        "keep_alive": -1
    });
    let out = chat_request(&body, &defaults(), "qwen3.6:35b-coding").unwrap();
    assert_eq!(out["model"], "qwen3.6:35b-coding");
    assert_eq!(out["stream"], true, "Ollama streams when `stream` is absent");
    assert_eq!(out["stream_options"]["include_usage"], true);
    // The request's options win over the model's params; the params fill the rest.
    assert_eq!(out["temperature"].as_f64(), Some(0.0));
    assert_eq!(out["top_k"].as_f64(), Some(20.0));
    assert_eq!(out["top_p"].as_f64(), Some(0.95));
    assert_eq!(out["repeat_penalty"].as_f64(), Some(1.0));
    assert_eq!(out["max_tokens"].as_f64(), Some(900.0));
    assert!(out.get("draft_num_predict").is_none(), "MTP depth is the preset's, not a sampling field");
    assert!(out.get("num_ctx").is_none());
    assert_eq!(out["chat_template_kwargs"]["enable_thinking"], true);
    assert_eq!(out["tools"], body["tools"]);
    assert_eq!(out["response_format"]["type"], "json_schema");
    assert_eq!(out["response_format"]["json_schema"]["schema"], body["format"]);
    let msgs = out["messages"].as_array().unwrap();
    assert_eq!(msgs[2]["reasoning_content"], "plan");
    let call = &msgs[2]["tool_calls"][0];
    assert_eq!(call["type"], "function");
    assert_eq!(call["function"]["name"], "list_files");
    // OpenAI carries arguments as a JSON string.
    let args: Value = serde_json::from_str(call["function"]["arguments"].as_str().unwrap()).unwrap();
    assert_eq!(args, json!({"path": "."}));
    // The tool reply is tied to the call it answers.
    assert_eq!(msgs[3]["tool_call_id"], call["id"]);
    assert_eq!(msgs[3]["role"], "tool");
}

#[test]
fn think_false_and_json_format_and_unlimited_predict() {
    let body = json!({"model": "m", "messages": [{"role": "user", "content": "hi"}], "think": false, "format": "json",
                      "stream": false, "options": {"num_predict": -1, "stop": ["</x>"], "seed": 7}});
    let out = chat_request(&body, &Map::new(), "m").unwrap();
    assert_eq!(out["chat_template_kwargs"]["enable_thinking"], false);
    assert_eq!(out["response_format"], json!({"type": "json_object"}));
    assert_eq!(out["stream"], false);
    assert!(out.get("stream_options").is_none());
    // Ollama's -1 meant unlimited; since task 28804 (2026-10-30) every answer is bounded.
    assert_eq!(out["max_tokens"].as_i64(), Some(earendel_engine::translate::DEFAULT_OUTPUT_TOKENS), "num_predict -1 gets the default bound");
    assert_eq!(out["stop"], json!(["</x>"]));
    assert_eq!(out["seed"].as_i64(), Some(7));
}

/// Inkling 2's template ignores `enable_thinking` and reads the effort from `reasoning_effort`
/// (default 0.9, "none" is off): without it, `think: false` still reasoned.
#[test]
fn think_reaches_templates_that_read_reasoning_effort() {
    let msg = json!([{"role": "user", "content": "hi"}]);
    let off = chat_request(&json!({"model": "m", "messages": msg, "think": false}), &Map::new(), "m").unwrap();
    assert_eq!(off["chat_template_kwargs"]["reasoning_effort"], "none");
    let low = chat_request(&json!({"model": "m", "messages": msg, "think": "low"}), &Map::new(), "m").unwrap();
    assert_eq!(low["chat_template_kwargs"]["reasoning_effort"], "low");
    assert_eq!(low["chat_template_kwargs"]["enable_thinking"], true);
    let on = chat_request(&json!({"model": "m", "messages": msg, "think": true}), &Map::new(), "m").unwrap();
    assert!(on["chat_template_kwargs"].get("reasoning_effort").is_none(), "on: the template's own default effort");
}

#[test]
fn readiness_reserves_room_for_mandatory_reasoning_only_on_internal_probes() {
    use earendel_core::thinking::FAMILIES;
    use earendel_engine::translate::generate_request_with;
    let control = |id| FAMILIES.iter().find(|f| f.id == id).unwrap().control;
    let render = |id, internal, think: Value, bound| {
        let body = json!({"model":"m","prompt":earendel_host::resident_model::TOUCH_PROMPT,
            "think":think,"options":{"num_predict":bound,"earendel_internal":internal}});
        generate_request_with(&body, &Map::new(), "m", control(id)).unwrap().0
    };
    let muse = render("muse-glimmer", true, json!(false), 16);
    assert_eq!(muse["reasoning_effort"], "low");
    assert_eq!(muse["max_tokens"], 256);
    assert_eq!(render("muse-glimmer", false, json!(false), 16)["max_tokens"], 16);
    assert_eq!(render("muse-glimmer", true, json!("high"), 16)["max_tokens"], 16);
    assert_eq!(render("muse-glimmer", true, json!(false), 512)["max_tokens"], 512);
    assert_eq!(render("gemma4", true, json!(false), 16)["max_tokens"], 16);
    let ordinary = json!({"model":"m","prompt":"short","think":false,"options":{"num_predict":16,"earendel_internal":true}});
    assert_eq!(generate_request_with(&ordinary, &Map::new(), "m", control("muse-glimmer")).unwrap().0["max_tokens"], 16);
}

/// A model whose lowest effort still reasons (Inkling 2 Mini at «none»: 200-260 thinking tokens on a short
/// question, 89-706 in IQ4_NL): a call of the host's own that bounds its output and turns thinking off gets
/// the model's lowest level and room for that reasoning beside the answer. As the only model on a 64 GB Mac
/// it routed 58/68, 7 of them cut at exactly the router's 320 tokens (output/ragionamento-2026-11-29,
/// routing/ink-off/llama-server.log). A model that truly turns off keeps the caller's bound.
#[test]
fn a_bounded_call_with_thinking_off_leaves_room_for_a_model_that_always_reasons() {
    use earendel_core::thinking::{Control, FAMILIES};
    use earendel_engine::translate::chat_request_with;
    let msg = json!([{"role": "user", "content": "hi"}]);
    let body = json!({"model": "m", "messages": msg, "think": false, "options": {"num_predict": 320, "earendel_internal": true}});
    let inkling = FAMILIES.iter().find(|f| f.id == "inkling2").unwrap().control;
    let Control::Effort { off_floor, .. } = inkling else { panic!("Inkling reads reasoning_effort") };
    assert!(off_floor >= 706, "room for the longest reasoning measured at «none»: {off_floor}");
    let (out, applied) = chat_request_with(&body, &Map::new(), "m", inkling).unwrap();
    assert_eq!(out["chat_template_kwargs"]["reasoning_effort"], "none", "the model's lowest level");
    assert_eq!(out["max_tokens"].as_u64(), Some(320 + u64::from(off_floor)));
    assert_eq!(applied.level, earendel_core::thinking::OFF);
    let gemma = FAMILIES.iter().find(|f| f.id == "gemma4").unwrap().control;
    let (out, _) = chat_request_with(&body, &Map::new(), "m", gemma).unwrap();
    assert_eq!((out["max_tokens"].as_u64(), out["chat_template_kwargs"]["enable_thinking"].clone()), (Some(320), json!(false)));
    // Thinking on, or an answer the caller did not bound, is not touched.
    let on = json!({"model": "m", "messages": msg, "think": true, "options": {"num_predict": 320}});
    assert_eq!(chat_request_with(&on, &Map::new(), "m", inkling).unwrap().0["max_tokens"].as_u64(), Some(320));
    let free = json!({"model": "m", "messages": msg, "think": false});
    assert_eq!(chat_request_with(&free, &Map::new(), "m", inkling).unwrap().0["max_tokens"].as_i64(), Some(earendel_engine::translate::DEFAULT_OUTPUT_TOKENS));
}

#[test]
fn think_absent_leaves_the_template_default() {
    let body = json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]});
    let out = chat_request(&body, &Map::new(), "m").unwrap();
    assert!(out["chat_template_kwargs"].get("enable_thinking").is_none());
}

/// A follow-up question in a chat with a long document, as Open WebUI sends it with
/// RAG_SYSTEM_CONTEXT: the document in the system message, the first answer with its thinking.
#[test]
fn a_second_turn_keeps_the_first_turns_reasoning_and_prefix() {
    let document = "registro ".repeat(1000);
    let first = vec![
        json!({"role": "system", "content": format!("Arc.\n<context>{document}</context>")}),
        json!({"role": "user", "content": "Chi amministra il condominio?"}),
    ];
    let mut second = first.clone();
    second.push(json!({"role": "assistant", "content": "Il geometra Bassani.", "thinking": "Cerco 'amministratore' nel registro: verbale del 1 marzo 2024."}));
    second.push(json!({"role": "user", "content": "E il tetto, a chi è andato?"}));
    let sent = |messages: &Vec<Value>, think: bool| {
        chat_request(&json!({"model": "m", "messages": messages, "think": think}), &Map::new(), "m").unwrap()
    };
    let (one, two) = (sent(&first, true), sent(&second, false));
    for out in [&one, &two] {
        assert_eq!(out["chat_template_kwargs"]["preserve_thinking"], true, "earlier reasoning stays in the prompt");
        assert_eq!(out["cache_prompt"], true);
    }
    assert_eq!(two["chat_template_kwargs"]["enable_thinking"], false, "thinking still follows the request");
    let (m1, m2) = (one["messages"].as_array().unwrap(), two["messages"].as_array().unwrap());
    assert_eq!(&m2[..m1.len()], &m1[..], "the first turn's messages are a prefix of the second's");
    assert_eq!(m2[2]["reasoning_content"], second[2]["thinking"]);
    assert_eq!(m2[2]["content"], "Il geometra Bassani.");
    assert!(m2[0]["content"].as_str().unwrap().contains(&document), "the document stays where it was");
}

#[test]
fn images_become_data_url_parts() {
    let png = "iVBORw0KGgoAAAANSUhEUg==";
    let jpeg = "/9j/4AAQSkZJRg==";
    let body = json!({"model": "v", "messages": [{"role": "user", "content": "what is it?", "images": [png, jpeg]}]});
    let out = chat_request(&body, &Map::new(), "v").unwrap();
    let parts = out["messages"][0]["content"].as_array().unwrap();
    assert_eq!(parts[0], json!({"type": "text", "text": "what is it?"}));
    assert_eq!(parts[1]["image_url"]["url"], format!("data:image/png;base64,{png}"));
    assert_eq!(parts[2]["image_url"]["url"], format!("data:image/jpeg;base64,{jpeg}"));
}

#[test]
fn bad_request_is_an_error_not_a_panic() {
    assert!(chat_request(&json!({"model": "m"}), &Map::new(), "m").is_err());
    assert!(chat_request(&json!({"model": "m", "messages": "x"}), &Map::new(), "m").is_err());
}

#[test]
fn generate_wraps_prompt_and_system() {
    let body = json!({"model": "m", "prompt": "2+2?", "system": "be brief", "options": {"num_predict": 16}, "think": false});
    let out = generate_request(&body, &Map::new(), "m").unwrap();
    assert_eq!(out["messages"], json!([{"role": "system", "content": "be brief"}, {"role": "user", "content": "2+2?"}]));
    assert_eq!(out["max_tokens"].as_f64(), Some(16.0));
}

fn sse(v: Value) -> Value {
    v
}

#[test]
fn stream_translates_thinking_content_tool_calls_and_done() {
    let mut s = Stream::new("qwen3.6:35b-coding", Mode::Chat);
    let mut frames = vec![];
    frames.extend(s.push(&sse(json!({"choices": [{"index": 0, "delta": {"role": "assistant", "reasoning_content": "hm"}}]}))));
    frames.extend(s.push(&sse(json!({"choices": [{"index": 0, "delta": {"content": "Ok"}}]}))));
    frames.extend(s.push(&sse(json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "c1", "type": "function", "function": {"name": "list_files", "arguments": "{\"pa"}}]}}]}))));
    frames.extend(s.push(&sse(json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "function": {"arguments": "th\": \".\"}"}}]}}]}))));
    frames.extend(s.push(&sse(json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}],
        "timings": {"prompt_n": 120, "prompt_ms": 400.0, "predicted_n": 9, "predicted_ms": 150.0}}))));
    frames.extend(s.push(&sse(json!({"choices": [], "usage": {"prompt_tokens": 120, "completion_tokens": 9}}))));
    frames.push(s.finish());
    assert_eq!(frames[0]["message"]["thinking"], "hm");
    assert_eq!(frames[0]["message"]["content"], "");
    assert_eq!(frames[0]["done"], false);
    assert_eq!(frames[1]["message"]["content"], "Ok");
    // Ollama sends a tool call once, complete, with the arguments as an object.
    let calls: Vec<&Value> = frames.iter().filter(|f| f["message"].get("tool_calls").is_some()).collect();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["message"]["tool_calls"][0]["function"]["arguments"], json!({"path": "."}));
    assert_eq!(calls[0]["message"]["tool_calls"][0]["function"]["name"], "list_files");
    assert_eq!(calls[0]["message"]["tool_calls"][0]["id"], "c1");
    let done = frames.last().unwrap();
    assert_eq!(done["done"], true);
    assert_eq!(done["done_reason"], "stop");
    assert_eq!(done["model"], "qwen3.6:35b-coding");
    assert_eq!(done["prompt_eval_count"].as_i64(), Some(120));
    assert_eq!(done["eval_count"].as_i64(), Some(9));
    assert_eq!(done["eval_duration"].as_i64(), Some(150_000_000));
    assert_eq!(done["prompt_eval_duration"].as_i64(), Some(400_000_000));
    assert!(done["total_duration"].as_i64().is_some());
    assert!(done["created_at"].as_str().unwrap().ends_with('Z'));
}

#[test]
fn length_finish_and_whole_response() {
    let mut s = Stream::new("m", Mode::Chat);
    s.push(&json!({"choices": [{"delta": {"content": "a"}}]}));
    s.push(&json!({"choices": [{"delta": {"content": "b"}, "finish_reason": "length"}]}));
    let whole = s.response();
    assert_eq!(whole["message"]["content"], "ab");
    assert_eq!(whole["done_reason"], "length");
    assert_eq!(whole["done"], true);
}

#[test]
fn generate_stream_uses_response_field() {
    let mut s = Stream::new("m", Mode::Generate);
    let f = s.push(&json!({"choices": [{"delta": {"content": "4"}}]}));
    assert_eq!(f[0]["response"], "4");
    assert!(f[0].get("message").is_none());
    let done = s.finish();
    assert_eq!(done["response"], "");
    assert_eq!(done["done"], true);
}

#[test]
fn embeddings_both_shapes() {
    assert_eq!(embed_request(&json!({"model": "e", "input": "x"}), "e").unwrap()["input"], json!(["x"]));
    assert_eq!(embed_request(&json!({"model": "e", "prompt": "x"}), "e").unwrap()["input"], json!(["x"]));
    let up = json!({"data": [{"index": 1, "embedding": [0.3]}, {"index": 0, "embedding": [0.1, 0.2]}], "usage": {"prompt_tokens": 3}});
    let new = embed_response(&up, "e", false);
    assert_eq!(new["embeddings"], json!([[0.1, 0.2], [0.3]]));
    assert_eq!(new["prompt_eval_count"].as_i64(), Some(3));
    let legacy = embed_response(&up, "e", true);
    assert_eq!(legacy, json!({"embedding": [0.1, 0.2]}));
}

/// The chat's filter caps the thinking of a follow-up on an already-read document: the cap reaches
/// llama-server (`thinking_budget_tokens`, then the message that closes the thinking).
#[test]
fn a_thinking_budget_in_the_options_reaches_llama_server() {
    let body = json!({"model": "m", "messages": [{"role": "user", "content": "hi"}], "think": true,
                      "options": {"thinking_budget_tokens": 128, "reasoning_budget_message": "Ora rispondo."}});
    let out = chat_request(&body, &Map::new(), "m").unwrap();
    assert_eq!(out["thinking_budget_tokens"].as_i64(), Some(128));
    assert_eq!(out["reasoning_budget_message"], "Ora rispondo.");
    let plain = chat_request(&json!({"model": "m", "messages": [{"role": "user", "content": "hi"}], "think": true}), &Map::new(), "m").unwrap();
    // Founder, 2026-11-29: no thinking cap of the engine's; only a caller's own reaches llama-server.
    assert!(plain.get("thinking_budget_tokens").is_none(), "{plain}");
    let bounded = chat_request(&json!({"model": "m", "messages": [{"role": "user", "content": "hi"}], "think": true, "options": {"num_predict": 900}}), &Map::new(), "m").unwrap();
    assert!(bounded.get("thinking_budget_tokens").is_none(), "no budget imposed on a caller's own bound");
}

#[test]
fn a_direct_turn_can_disable_thinking_in_the_local_sampler() {
    let mut body = json!({"messages":[{"role":"user","content":"hello"}],"think":false,"options":{"num_predict":1024}});
    assert!(chat_request(&body, &Map::new(), "local").unwrap().get("thinking_budget_tokens").is_none());
    body["thinking_budget_tokens"] = json!(0);
    let direct = chat_request(&body, &Map::new(), "local").unwrap();
    assert_eq!(direct["thinking_budget_tokens"], json!(0));
    assert_eq!(direct["max_tokens"], json!(1024));
    body["options"]["thinking_budget_tokens"] = json!(50);
    assert_eq!(chat_request(&body, &Map::new(), "local").unwrap()["thinking_budget_tokens"], json!(50));
}

/// The reused prompt tokens reach the caller (llama-server's `timings.cache_n`), so a job's journal
/// tells a prompt that was not reused from one whose reuse was not reported.
#[test]
fn the_done_frame_reports_the_reused_prompt_tokens() {
    let mut s = Stream::new("m", Mode::Chat);
    s.push(&json!({"choices": [{"index": 0, "delta": {"content": "Ok"}, "finish_reason": "stop"}],
                   "timings": {"cache_n": 7500, "prompt_n": 154, "prompt_ms": 900.0, "predicted_n": 3, "predicted_ms": 90.0}}));
    let done = s.finish();
    assert_eq!(done["prompt_cached_count"].as_i64(), Some(7500), "{done}");
    assert_eq!(done["prompt_eval_count"].as_i64(), Some(154));
    let mut unknown = Stream::new("m", Mode::Chat);
    unknown.push(&json!({"choices": [{"index": 0, "delta": {"content": "Ok"}, "finish_reason": "stop"}]}));
    assert!(unknown.finish().get("prompt_cached_count").is_none(), "not reported is not zero");
}

/// The engine sends each template only the variable it reads, and says the level that ran
/// (earendel_core::thinking, 2026-11-29).
#[test]
fn each_template_gets_only_its_own_reasoning_variable_and_the_level_is_reported() {
    use earendel_core::thinking::{Control, FAMILIES};
    use earendel_engine::translate::chat_request_with;
    let msg = json!([{"role": "user", "content": "hi"}]);
    let qwen = Control::Switch { default_on: true };
    let (off, applied) = chat_request_with(&json!({"model": "m", "messages": msg, "think": false}), &Map::new(), "m", qwen).unwrap();
    assert_eq!(off["chat_template_kwargs"], json!({"preserve_thinking": true, "enable_thinking": false}));
    assert_eq!(applied.level, "spento");
    let inkling = FAMILIES.iter().find(|f| f.id == "inkling2").unwrap().control;
    let (off, _) = chat_request_with(&json!({"model": "m", "messages": msg, "think": false}), &Map::new(), "m", inkling).unwrap();
    assert_eq!(off["chat_template_kwargs"], json!({"preserve_thinking": true, "reasoning_effort": "none"}));
    // On: thinking with no cap of the engine's (founder, 2026-11-29); an old level is On.
    let (on, applied) = chat_request_with(&json!({"model": "m", "messages": msg, "think": "massimo"}), &Map::new(), "m", qwen).unwrap();
    assert!(on.get("thinking_budget_tokens").is_none(), "{on}");
    assert_eq!(on["chat_template_kwargs"]["enable_thinking"], true);
    assert!(on.get("reasoning_effort").is_none());
    assert_eq!(applied.level, "acceso");
    // A caller's own cap (the host's internal calls) holds and is said.
    let body = json!({"model": "m", "messages": msg, "think": true, "options": {"thinking_budget_tokens": 384, "reasoning_budget_message": "x"}});
    let (capped, applied) = chat_request_with(&body, &Map::new(), "m", qwen).unwrap();
    assert_eq!((capped["thinking_budget_tokens"].as_i64(), applied.level.as_str(), applied.tokens), (Some(384), "acceso", Some(384)));
}

/// The done frame says the level that ran, so a job's journal and the bench can name it.
#[test]
fn the_done_frame_names_the_level_that_ran() {
    let mut s = Stream::new("m", Mode::Chat).with_reasoning(Some(json!({"model": "Qwen3.6 35B-A3B", "level": "acceso", "tokens": null, "effort": null})));
    s.push(&json!({"choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}]}));
    let done = s.response();
    assert_eq!(done["earendel_reasoning"]["level"], "acceso");
    assert_eq!(done["earendel_reasoning"]["model"], "Qwen3.6 35B-A3B");
}

/// Audit 2026-11-29: a tool call reached the caller only once complete, so a whole-file rewrite the host
/// refuses was refused after minutes of generation, and a caller could not tell a working engine from
/// a dead one while a long call was written. The call is named (`earendel_call`, with its path) as soon
/// as both are known, once; an empty frame says the engine is still working.
#[test]
fn a_tool_call_is_named_when_it_begins_and_a_heartbeat_is_empty() {
    let mut s = Stream::new("qwen3.6:35b-coding", Mode::Chat);
    let delta = |args: &str, name: Option<&str>| {
        let mut f = json!({"index": 0, "function": {"arguments": args}});
        if let Some(n) = name {
            f["function"]["name"] = json!(n);
        }
        sse(json!({"choices": [{"index": 0, "delta": {"tool_calls": [f]}}]}))
    };
    assert!(s.push(&delta("{\"path\": \"src/ma", Some("write_file"))).is_empty(), "the path is not complete yet");
    let named = s.push(&delta("in.py\", \"content\": \"import os", None));
    assert_eq!(named.len(), 1);
    assert_eq!(named[0]["earendel_call"], json!({"index": 0, "name": "write_file", "path": "src/main.py"}));
    assert_eq!((named[0]["message"]["content"].clone(), named[0]["done"].clone()), (json!(""), json!(false)));
    assert!(s.push(&delta("\\nprint(1)\"}", None)).is_empty(), "named once");
    let end = s.push(&sse(json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]})));
    assert_eq!(end[0]["message"]["tool_calls"][0]["function"]["arguments"]["path"], "src/main.py");
    let beat = s.heartbeat();
    assert_eq!((beat["message"]["content"].clone(), beat["done"].clone(), beat.get("earendel_call")), (json!(""), json!(false), None));
}

#[test]
fn a_file_heartbeat_reports_new_data_once_and_never_its_contents() {
    let mut s = Stream::new("local", Mode::Chat);
    let delta = |function: Value| sse(json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":function}]}}]}));
    let without_time = |mut f: Value| {
        f.as_object_mut().unwrap().remove("created_at");
        f
    };
    let empty = without_time(s.heartbeat());
    s.push(&delta(json!({"name":"write_file","arguments":r#"{"path":"private.js","content":""#})));
    assert_eq!(without_time(s.heartbeat()), empty, "naming a file alone is not progress");
    assert!(s.push(&delta(json!({"arguments":"private code"}))).is_empty());
    let mut beat = without_time(s.heartbeat());
    assert_eq!(beat.as_object_mut().unwrap().remove("earendel_file_advanced"), Some(json!(true)));
    assert_eq!(beat, empty, "no filename, call or argument text");
    assert_eq!(without_time(s.heartbeat()), empty, "a quiet server is not generating");
    s.push(&delta(json!({"arguments":"\"}"})));
    s.push(&sse(json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]})));
    assert_eq!(without_time(s.heartbeat()), empty, "finished calls no longer advance");
}

#[test]
fn an_internal_schema_decision_starts_in_inklings_answer_and_keeps_its_hard_bound() {
    use earendel_core::thinking::{Control, INKLING_LEVELS};
    use earendel_engine::translate::chat_request_with;
    let body = json!({"model":"light","messages":[{"role":"system","content":"Classify."},{"role":"user","content":"Sort the list"}],
        "think":false,"format":{"type":"object"},"options":{"earendel_internal":true,"num_predict":64}});
    let control = Control::Effort { off:"none", off_floor:768, values:&INKLING_LEVELS };
    let (sent, _) = chat_request_with(&body, &serde_json::Map::new(), "heavy", control).unwrap();
    assert_eq!(sent["max_tokens"], 64);
    assert_eq!(sent["continue_final_message"], "content");
    assert_eq!(sent["add_generation_prompt"], false);
    assert_eq!(sent["messages"].as_array().unwrap().last().unwrap(), &json!({"role":"assistant","content":""}));
    assert_eq!(sent["response_format"]["json_schema"]["schema"], body["format"]);
}

#[test]
fn the_selected_classifier_reserves_the_models_minimum_reasoning_before_the_json() {
    use earendel_core::thinking::{Control, INKLING_LEVELS};
    use earendel_engine::translate::chat_request_with;
    let body = json!({"model":"heavy","messages":[{"role":"user","content":"Package the sources"}],
        "think":false,"format":{"type":"object"},"options":{"earendel_internal":true,"earendel_selected_router":true,"num_predict":64}});
    let control = Control::Effort { off:"none", off_floor:768, values:&INKLING_LEVELS };
    let (heavy, _) = chat_request_with(&body, &Map::new(), "heavy", control).unwrap();
    assert_eq!(heavy["max_tokens"], 832);
    assert_eq!(heavy["response_format"]["json_schema"]["schema"], body["format"]);
    let (ordinary, _) = chat_request_with(&body, &Map::new(), "local", Control::Unknown).unwrap();
    assert_eq!(ordinary["max_tokens"], 64);
}

/// rc.13's router payload (3d5537312) carries `thinking_budget_tokens: 0` so Gemma 4 E4B stops reasoning under
/// the schema on b12977. Inkling 2 Mini's sampler at budget 0 runs to the cap with no answer (measured on b12649,
/// the comment in `common`), and in run12 (one model: Inkling routes) the classifier wrote 64 + 768 tokens and no
/// JSON. Inkling's compact route gets the budget measured to give the JSON quickly (64); Gemma keeps the zero.
#[test]
fn the_compact_routes_zero_thinking_budget_reaches_gemma_but_not_inkling() {
    use earendel_core::thinking::{Control, INKLING_LEVELS};
    use earendel_engine::translate::chat_request_with;
    let schema = json!({"type":"object","properties":{"route":{"type":"string"}},"required":["route"]});
    let body = json!({"model":"medium","messages":[{"role":"user","content":"Scrivi soltanto MEDIUM-307."}],"stream":true,"think":false,
        "format":schema,"options":{"temperature":0,"earendel_internal":true,"num_predict":64,"thinking_budget_tokens":0,"earendel_selected_router":true}});
    let inkling = Control::Effort { off: "none", off_floor: 768, values: &INKLING_LEVELS };
    let (sent, _) = chat_request_with(&body, &Map::new(), "medium", inkling).unwrap();
    // Live, run13 (2026-12-09, b12977, the router's real prompt): with no budget Inkling reasoned 772 tokens (78 s)
    // before the JSON; at 1 it ran to the cap; at 64 it answered in 88-111 tokens with the right route.
    assert_eq!(sent["thinking_budget_tokens"], 64, "{sent}");
    assert_eq!(sent["max_tokens"], 832);
    assert_eq!(sent["continue_final_message"], "content");
    let gemma = Control::Switch { default_on: false };
    let (sent, _) = chat_request_with(&body, &Map::new(), "light", gemma).unwrap();
    assert_eq!(sent["thinking_budget_tokens"], 0);
    assert_eq!(sent["max_tokens"], 64);
    // Qwen4 35B-A3B (Heavy, the 64 GB working model) and Qwen3.8: the router's cap of 64 holds, reasoning is off
    // in the template and the sampler's zero stays (Qwen4 answered the same with or without it, rc.13).
    for (name, levels) in [("qwen4", &earendel_core::thinking::QWEN4_LEVELS), ("qwen3.8", &earendel_core::thinking::QWEN38_LEVELS)] {
        let (sent, _) = chat_request_with(&body, &Map::new(), "heavy", Control::SwitchEffort { values: levels }).unwrap();
        assert_eq!(sent["max_tokens"], 64, "{name}: {sent}");
        assert_eq!(sent["thinking_budget_tokens"], 0, "{name}: {sent}");
        assert_eq!(sent["chat_template_kwargs"]["enable_thinking"], false, "{name}: {sent}");
        assert!(sent.get("continue_final_message").is_none(), "{name}: {sent}");
    }
}

#[test]
fn effort_off_omits_only_the_synthetic_zero_sampler_budget() {
    use earendel_core::thinking::{Control, INKLING_LEVELS};
    use earendel_engine::translate::chat_request_with;

    let control = Control::Effort { off: "none", off_floor: 768, values: &INKLING_LEVELS };
    let translate = |body: &Value, control| chat_request_with(body, &Map::new(), "local", control).unwrap().0;
    let direct = json!({"messages":[], "think":false, "thinking_budget_tokens":0, "options":{"num_predict":600}});
    let native = translate(&direct, control);
    assert!(native.get("thinking_budget_tokens").is_none(), "{native}");
    assert_eq!(native["chat_template_kwargs"]["reasoning_effort"], "none");
    assert_eq!(native["max_tokens"], 1368);
    let floorless = Control::Effort { off: "none", off_floor: 0, values: &INKLING_LEVELS };
    assert_eq!(translate(&direct, floorless)["thinking_budget_tokens"], 0);
    for cap in [0, 64] {
        let mut explicit = direct.clone();
        explicit["options"]["thinking_budget_tokens"] = json!(cap);
        assert_eq!(translate(&explicit, control)["thinking_budget_tokens"], cap);
    }
    let mut positive = direct.clone();
    positive["thinking_budget_tokens"] = json!(32);
    assert_eq!(translate(&positive, control)["thinking_budget_tokens"], 32);
    let mut on = direct;
    on["think"] = json!("low");
    assert_eq!(translate(&on, control)["thinking_budget_tokens"], 0);
}

#[test]
fn inkling_starts_the_jobs_structured_brief_in_the_answer_channel() {
    use earendel_core::thinking::{Control, INKLING_LEVELS};
    use earendel_engine::translate::chat_request_with;
    use earendel_job::{developer_brief::{brief_schema, check_schema}, ollama::JOB_MARK};

    let inkling = Control::Effort { off: "none", off_floor: 768, values: &INKLING_LEVELS };
    let messages = json!([{"role":"system","content":"Plan."},{"role":"user","content":"Build a simulator."}]);
    for schema in [brief_schema(), check_schema()] {
        let body = json!({JOB_MARK:true,"messages":messages,"think":false,"tools":[],"format":schema});
        let translate = |body: &Value, control| chat_request_with(body, &Map::new(), "heavy", control).unwrap().0;
        let sent = translate(&body, inkling);
        assert_eq!(sent["continue_final_message"], "content");
        assert_eq!(sent["add_generation_prompt"], false);
        assert_eq!(sent["response_format"]["json_schema"]["schema"], *schema);
        assert_eq!(sent["messages"][2], json!({"role":"assistant","content":""}));
        assert_eq!(translate(&body, Control::Unknown)["messages"], messages);
        for (field, value) in [(JOB_MARK, json!(false)), ("think", json!(true)), ("format", json!({"type":"object"}))] {
            let mut other = body.clone();
            other[field] = value;
            assert_eq!(translate(&other, inkling)["messages"], messages);
        }
    }
}

#[test]
fn inkling_brief_keeps_the_jobs_reasoning_allowance_at_none() {
    use earendel_core::thinking::{Control, INKLING_LEVELS};
    use earendel_engine::translate::chat_request_with;
    use earendel_job::{developer_brief::{brief_schema, BRIEF_THINK_TOKENS}, ollama::JOB_MARK};

    // RC7 b15 on the 64 GB M2: without an allowance the brief reasoned for 31 minutes at «none».
    let inkling = Control::Effort { off: "none", off_floor: 768, values: &INKLING_LEVELS };
    let body = json!({JOB_MARK:true,"messages":[{"role":"user","content":"Plan."}],"think":false,"tools":[],
                      "format":brief_schema(),"thinking_budget_tokens":BRIEF_THINK_TOKENS,"options":{"num_predict":262144}});
    let sent = chat_request_with(&body, &Map::new(), "heavy", inkling).unwrap().0;
    assert_eq!(sent["thinking_budget_tokens"], BRIEF_THINK_TOKENS);
    assert_eq!(sent["continue_final_message"], "content");
}

#[test]
fn a_job_turns_reasoning_allowance_reaches_the_sampler_and_leaves_the_template_alone() {
    use earendel_core::thinking::{Control, INKLING_LEVELS};
    use earendel_engine::translate::chat_request_with;
    use earendel_job::ollama::JOB_MARK;

    // The prompt cache holds only if the template renders the same start (LEARNINGS 2026-11-24): the
    // allowance must live in the sampler, for a reasoning turn and for an act-now turn alike.
    let inkling = Control::Effort { off: "none", off_floor: 768, values: &INKLING_LEVELS };
    let tools = json!([{"type":"function","function":{"name":"run_command","parameters":{"type":"object","properties":{}}}}]);
    for think in [json!(true), json!(false)] {
        let plain = json!({JOB_MARK:true,"messages":[{"role":"user","content":"Go."}],"think":think,"tools":tools,"options":{"num_predict":262144}});
        let mut capped = plain.clone();
        capped["thinking_budget_tokens"] = json!(8192);
        let without = chat_request_with(&plain, &Map::new(), "heavy", inkling).unwrap().0;
        let with = chat_request_with(&capped, &Map::new(), "heavy", inkling).unwrap().0;
        assert_eq!(with["thinking_budget_tokens"], json!(8192), "think {think}: {with}");
        assert!(without.get("thinking_budget_tokens").is_none(), "think {think}: {without}");
        for key in ["chat_template_kwargs", "reasoning_effort", "messages", "tools", "max_tokens"] {
            assert_eq!(with.get(key), without.get(key), "think {think}: {key}");
        }
    }
}

/// A call whose arguments the model wrote with raw line breaks inside a string (`U+000A must be
/// escaped`, S1's quick bench seq 216): llama-server rejects the whole request that carries it back,
/// so every later turn of the job failed. The request carries arguments that parse; the repair keeps
/// what the model meant, and text past repair goes back inside a valid object.
#[test]
fn a_tool_call_with_raw_line_breaks_in_its_arguments_goes_back_as_valid_json() {
    let raw = "{\"path\": \"a.py\", \"content\": \"print(1)\nprint(2)\t# x\r\n\"}";
    let body = json!({
        "model": "qwen3.6:35b-coding",
        "messages": [
            {"role": "user", "content": "write it"},
            {"role": "assistant", "content": "", "tool_calls": [
                {"function": {"name": "write_file", "arguments": raw}},
                {"function": {"name": "write_file", "arguments": "{\"path\": \"b.py\", \"content\": "}}
            ]},
            {"role": "tool", "content": "written", "tool_name": "write_file"},
            {"role": "tool", "content": "error", "tool_name": "write_file"}
        ]
    });
    let out = chat_request(&body, &defaults(), "qwen3.6:35b-coding").unwrap();
    let calls = out["messages"][1]["tool_calls"].as_array().unwrap();
    let first: Value = serde_json::from_str(calls[0]["function"]["arguments"].as_str().unwrap()).expect("repaired arguments parse");
    assert_eq!(first, json!({"path": "a.py", "content": "print(1)\nprint(2)\t# x\r\n"}));
    let second: Value = serde_json::from_str(calls[1]["function"]["arguments"].as_str().unwrap()).expect("arguments past repair still parse");
    assert_eq!(second, json!({"arguments": "{\"path\": \"b.py\", \"content\": "}));
}

/// The same call as it arrives: the job gets the object the model meant, not a string.
#[test]
fn a_streamed_call_with_raw_line_breaks_reaches_the_job_as_an_object() {
    let mut s = Stream::new("qwen3.6:35b-coding", Mode::Chat);
    let mut frames = vec![];
    frames.extend(s.push(&sse(json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "c1", "type": "function", "function": {"name": "write_file", "arguments": "{\"path\": \"a.py\", \"content\": \"x\ny\"}"}}]}}]}))));
    frames.extend(s.push(&sse(json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}))));
    frames.push(s.finish());
    let call = frames.iter().find_map(|f| f["message"]["tool_calls"].as_array().filter(|c| !c.is_empty()).map(|c| c[0].clone())).unwrap();
    assert_eq!(call["function"]["arguments"], json!({"path": "a.py", "content": "x\ny"}));
}
