//! OpenAI's Chat Completions API (`POST /v1/chat/completions`, `Authorization: Bearer`).
//!
//! The request starts from [`crate::translate::chat_request`], which already turns Ollama's
//! messages, images and tool calls into OpenAI's shape for llama-server, and keeps only the fields
//! OpenAI documents: llama.cpp's own (`chat_template_kwargs`, `cache_prompt`, thinking budgets),
//! the local models' sampling defaults and the replayed reasoning are dropped. The bound goes in
//! `max_completion_tokens`. The stream is OpenAI's own chunks, which `translate::Stream` reads.

use serde_json::{json, Map, Value};

/// Fields of the translated request that are sent to OpenAI.
const KEPT: [&str; 7] = ["model", "messages", "tools", "tool_choice", "stream", "stream_options", "response_format"];

pub fn request(body: &Value, model: &str) -> Result<Value, String> {
    let empty = Map::new();
    let translated = if body["messages"].is_array() {
        crate::translate::chat_request(body, &empty, model)?
    } else {
        crate::translate::generate_request(body, &empty, model)?
    };
    let mut out = Map::new();
    for k in KEPT {
        if let Some(v) = translated.get(k) {
            out.insert(k.into(), v.clone());
        }
    }
    out.insert("stream".into(), json!(true));
    out.insert("stream_options".into(), json!({"include_usage": true}));
    if let Some(messages) = out.get_mut("messages").and_then(Value::as_array_mut) {
        for m in messages {
            if let Some(o) = m.as_object_mut() {
                o.remove("reasoning_content");
            }
        }
    }
    let bound = body["options"]["num_predict"].as_f64().filter(|n| *n >= 1.0).map(|n| n as i64).unwrap_or(crate::translate::DEFAULT_OUTPUT_TOKENS);
    out.insert("max_completion_tokens".into(), json!(bound.min(crate::translate::MAX_OUTPUT_TOKENS)));
    Ok(Value::Object(out))
}

/// Shared compatibility payload for xAI and custom endpoints. The xAI caller
/// opts in to streamed usage separately, without changing custom servers.
pub fn xai_request(body: &Value, model: &str) -> Result<Value, String> {
    let mut out = request(body, model)?;
    let o = out.as_object_mut().ok_or("request")?;
    o.remove("stream_options");
    if let Some(bound) = o.remove("max_completion_tokens") {
        o.insert("max_tokens".into(), bound);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_documented_fields_leave() {
        let r = request(&json!({"messages": [{"role": "assistant", "content": "a", "thinking": "t"}, {"role": "user", "content": "b"}],
                                "think": true, "options": {"temperature": 0.1, "num_predict": 50, "num_ctx": 8192}, "format": "json"}), "gpt-x").unwrap();
        let keys: Vec<&str> = r.as_object().unwrap().keys().map(String::as_str).collect();
        for k in &keys {
            assert!(KEPT.contains(k) || *k == "max_completion_tokens", "{k}");
        }
        assert_eq!(r["max_completion_tokens"], 50);
        assert_eq!(r["response_format"], json!({"type": "json_object"}));
        assert!(r["messages"][0].get("reasoning_content").is_none());
    }
}
