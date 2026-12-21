//! Earendel's optional global thinking budget (founder 2026-12-05).
//! `EARENDEL_THINKING_BUDGET=<tokens>` or `"thinking_budget": <tokens>` in
//! developer-settings.json (the file wins when it names one) caps the reasoning of every request that
//! thinks. With no setting, only a local developer job's main actor at High has a fallback.
//!
//! The cap is llama-server's own budget sampler (`thinking_budget_tokens`, already forwarded by
//! [`crate::translate`]): it closes the reasoning at the budget and the model answers in the same
//! call. Measured on Inkling 2 Mini Q8_0 (s3, 2026-12-05): a timesheet job at 8192 passed in 13.7 min
//! against 18.1 uncapped; its one capped turn still ended with a valid tool call and kept the cache.
//! A request that sets its own budget keeps it; the host's internal calls and turns that do not think
//! are left alone.

use serde_json::Value;
use std::path::Path;

/// The developer-settings key.
pub const KEY: &str = "thinking_budget";
/// The environment variable.
pub const ENV: &str = "EARENDEL_THINKING_BUDGET";
/// Inkling 2 Mini Q8 on llama.cpp b12649 never answered under a sampler budget of 0, 8 or 16 tokens;
/// 64 did (LEARNINGS 2026-11-24). A smaller value is no budget.
pub const MIN_TOKENS: u64 = 64;

/// Families the budget is not applied to, with the reason the log gives.
pub const EXCLUDED: &[(&str, &str)] = &[];

/// The budget from the settings file's value (`settings`, the parsed developer-settings.json) and the
/// environment's (`env`). The file decides when it has the key: a number from [`MIN_TOKENS`] is the
/// budget, anything else (0, null, "off") turns it off. Without the key, the environment's number.
pub fn configured(settings: Option<&Value>, env: Option<&str>) -> Option<u64> {
    configured_or(settings, env, None)
}

fn configured_or(settings: Option<&Value>, env: Option<&str>, fallback: Option<u64>) -> Option<u64> {
    match settings.and_then(|s| s.get(KEY)) {
        Some(v) => v.as_u64().filter(|n| *n >= MIN_TOKENS),
        None if env.is_none() => fallback,
        None => env.and_then(|e| e.trim().parse::<u64>().ok()).filter(|n| *n >= MIN_TOKENS),
    }
}

/// [`configured`] from `support`'s developer-settings.json and the process environment, read at each
/// request (a small file: a change in Settings holds from the next turn).
pub fn current(support: &Path) -> Option<u64> {
    current_or(support, None)
}

pub(crate) fn current_or(support: &Path, fallback: Option<u64>) -> Option<u64> {
    let settings = std::fs::read_to_string(support.join("developer-settings.json")).ok()
        .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok());
    configured_or(settings.as_ref(), std::env::var(ENV).ok().as_deref(), fallback)
}

/// In the 163-turn Inkling sample ordinary turns used about 3,800 reasoning tokens or less.
/// At 8,192 the long turn still called a tool and reused its cache (docs/0.5.0/s3-thin-harness-progress.md).
/// Only the actor has `finish`. Helpers report instead, and native chat shares the job marker.
/// On both families `true` leaves the template at High. Use GGUF metadata, never a slot alias.
pub(crate) fn actor_default(body: &Value, family: &str) -> Option<u64> {
    use earendel_job::ollama::{JOB_MARK, PERSON_MARK};
    if !matches!(family, "inkling2" | "qwen4")
        || (body["think"] != "high" && body["think"] != true)
        || body[JOB_MARK] != true || body["stream"] != true
        || body["options"][PERSON_MARK] == true || body[PERSON_MARK] == true
        || body["earendel_internal"] == true
        || !body["format"].is_null() || body["model"].as_str()?.starts_with(crate::cloud::PREFIX)
    {
        return None;
    }
    body["tools"].as_array()?.iter().any(|t| t["function"]["name"] == "finish").then_some(8192)
}

/// Puts `budget` on `body` when the request thinks and has no budget of its own. Returns why it did
/// not when a configured budget was left out for the model's family (for the log), else None.
pub fn apply(body: &mut Value, budget: Option<u64>, family: &str) -> Option<String> {
    let budget = budget?;
    let own = body["thinking_budget_tokens"].is_u64() || body["options"]["thinking_budget_tokens"].is_u64();
    let internal = body["options"]["earendel_internal"] == true;
    let off = matches!(&body["think"], Value::Bool(false))
        || body["think"].as_str().is_some_and(|s| matches!(s.trim().to_lowercase().as_str(), "off" | "none" | "false"));
    if own || internal || off {
        return None;
    }
    if let Some((_, why)) = EXCLUDED.iter().find(|(id, _)| *id == family) {
        return Some(format!("thinking budget {budget} not applied to {family}: {why}"));
    }
    body["thinking_budget_tokens"] = serde_json::json!(budget);
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn actor() -> Value {
        json!({
            earendel_job::ollama::JOB_MARK: true,
            "model":"local-slot", "stream":true, "think":"high",
            "messages":[{"role":"user","content":"Build a small ruler for a typesetter."}],
            "tools":earendel_job::developer_tools::open_tools(),
            "options":{"num_predict":262144}
        })
    }

    #[test]
    fn a_high_actor_can_answer_in_the_same_call_without_changing_effort_or_output_room() {
        for id in ["inkling2", "qwen4"] {
            let family = earendel_core::thinking::FAMILIES.iter().find(|f| f.id == id).unwrap();
            for think in [json!("high"), json!(true)] {
                let mut body = actor();
                body["think"] = think.clone();
                let translate = |b: &Value| crate::translate::chat_request_with(b, &Default::default(), "local", family.control).unwrap();
                let (original, initial) = translate(&body);
                let budget = configured_or(None, None, actor_default(&body, id));
                apply(&mut body, budget, id);
                let (mut sent, actual) = translate(&body);
                assert_eq!(sent["thinking_budget_tokens"], 8192, "{id} {think}");
                assert_eq!(actual.tokens, Some(8192));
                assert_eq!(actual.level, initial.level);
                assert_eq!(sent["max_tokens"], 262144);
                sent.as_object_mut().unwrap().remove("thinking_budget_tokens");
                assert_eq!(sent, original, "only the reasoning sampler may change");
            }
        }
    }

    #[test]
    fn both_local_wires_and_the_jobs_toolsets_identify_the_actor() {
        use earendel_job::developer_tools::{no_shell_tools, open_tools, tools};
        for menu in [tools(), open_tools(), no_shell_tools()] {
            let mut plain = actor();
            plain["tools"] = menu.clone();
            let mut direct = plain.clone();
            direct["max_tokens"] = direct["options"]["num_predict"].take();
            let envelope = crate::translate::envelope_of_openai(&direct).unwrap();
            for body in [plain, envelope] {
                assert_eq!(actor_default(&body, "qwen4"), Some(8192));
            }
        }
    }

    #[test]
    fn only_a_local_high_actor_gets_the_fallback() {
        let unchanged = |mut body: Value, id: &str| {
            let before = body.clone();
            let budget = configured_or(None, None, actor_default(&body, id));
            apply(&mut body, budget, id);
            assert_eq!(body, before);
        };
        for id in ["qwen3.8", "gemma4", ""] {
            unchanged(actor(), id);
        }
        for think in [json!("medium"), json!("low"), json!("max"), json!("xhigh"), json!(false), Value::Null] {
            let mut body = actor();
            body["think"] = think;
            unchanged(body, "inkling2");
        }
        for (key, value) in [
            (earendel_job::ollama::JOB_MARK, json!(false)),
            ("stream", json!(false)),
            ("tools", json!([])),
            ("tools", json!([earendel_job::developer_subagent::report()])),
            ("options", json!({earendel_job::ollama::PERSON_MARK:true})),
            (earendel_job::ollama::PERSON_MARK, json!(true)),
            ("options", json!({"earendel_internal":true})),
            ("earendel_internal", json!(true)),
            ("format", json!({"type":"object"})),
            ("model", json!("cloud/provider/model")),
            ("thinking_budget_tokens", json!(0)),
            ("thinking_budget_tokens", json!(4096)),
            ("options", json!({"thinking_budget_tokens":16384})),
        ] {
            let mut body = actor();
            body[key] = value;
            unchanged(body, "qwen4");
        }
    }

    #[test]
    fn a_persons_budget_including_off_takes_precedence_over_the_actor_default() {
        let fallback = actor_default(&actor(), "inkling2");
        assert_eq!(fallback, Some(8192));
        for (setting, expected) in [(json!(4096), Some(4096)), (json!(16384), Some(16384)), (json!(0), None), (json!("off"), None), (Value::Null, None)] {
            assert_eq!(configured_or(Some(&json!({KEY:setting})), Some("1024"), fallback), expected);
        }
        assert_eq!(configured_or(None, Some("0"), fallback), None);
        assert_eq!(configured_or(Some(&json!({})), Some("12288"), fallback), Some(12288));
    }

    /// Unset, no budget: today's behaviour, unchanged.
    #[test]
    fn without_the_option_no_request_gets_a_budget() {
        assert_eq!(configured(None, None), None);
        assert_eq!(configured(Some(&json!({})), None), None);
        let mut body = json!({"model": "m", "think": true, "messages": []});
        let before = body.clone();
        assert_eq!(apply(&mut body, configured(None, None), "inkling2"), None);
        assert_eq!(body, before);
    }

    /// The environment's number or the file's key is the budget; the file wins when it names one;
    /// a value under the smallest that answers is no budget.
    #[test]
    fn the_option_comes_from_the_environment_or_the_settings_file() {
        assert_eq!(configured(None, Some(" 8192 ")), Some(8192));
        assert_eq!(configured(Some(&json!({"thinking_budget": 4096})), Some("8192")), Some(4096));
        assert_eq!(configured(Some(&json!({"thinking_budget": 0})), Some("8192")), None, "the file turns it off");
        assert_eq!(configured(Some(&json!({"thinking_budget": "off"})), Some("8192")), None);
        assert_eq!(configured(Some(&json!({"toolset": "small"})), Some("8192")), Some(8192), "no key: the environment");
        for small in ["0", "16", "63", "many", "-1"] {
            assert_eq!(configured(None, Some(small)), None, "{small}");
        }
    }

    /// Set, the value reaches the request of a turn that thinks, the job's or the chat's; a request's
    /// own budget, the host's internal calls and turns that do not think keep theirs.
    #[test]
    fn with_the_option_a_thinking_turn_carries_the_budget() {
        for think in [json!(true), json!("low"), Value::Null] {
            let mut body = json!({"model": "m", "messages": [], "think": think});
            assert_eq!(apply(&mut body, Some(8192), "inkling2"), None);
            assert_eq!(body["thinking_budget_tokens"], json!(8192), "{think}");
        }
        let mut own = json!({"think": true, "options": {"thinking_budget_tokens": 128}});
        apply(&mut own, Some(8192), "inkling2");
        assert!(own.get("thinking_budget_tokens").is_none() && own["options"]["thinking_budget_tokens"] == json!(128));
        let mut internal = json!({"think": true, "options": {"earendel_internal": true}});
        apply(&mut internal, Some(8192), "inkling2");
        assert!(internal.get("thinking_budget_tokens").is_none());
        for off in [json!(false), json!("none"), json!("off")] {
            let mut body = json!({"think": off});
            apply(&mut body, Some(8192), "inkling2");
            assert!(body.get("thinking_budget_tokens").is_none(), "{off}");
        }
    }
}
