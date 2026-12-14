//! A Workspace model's turn effect (1.37.0) is today's, byte for byte where the new chat keeps it:
//! what b17's Open WebUI sent the engine (docs/0.5.0/evidence/composer-2026-12-04/oracle-b17,
//! MODELS.md) for the base `qwen3.5:9b` (case 11), the rig's `reviewer` on it (12) and `reviewer` with
//! the chat's own prompt and temperature (13). Its prompt, rendered, comes first and then `\n` and
//! the base's whole system message; its parameters fill what the chat does not set.

use earendel_chat::controls::{merged_params, render, Now, Vars};
use earendel_chat::model::ChatParams;
use serde_json::{json, Value};

fn engine(n: u32) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/engine-{n}.jsonl"));
    let line = std::fs::read_to_string(&path).unwrap();
    serde_json::from_str::<Value>(line.lines().next().unwrap()).unwrap()["body"].clone()
}

fn system(body: &Value) -> String {
    body["messages"][0]["content"].as_str().unwrap().to_string()
}

/// The rig's model row, as MODELS.md records it.
fn reviewer() -> Value {
    json!({"system": "You review code for {{USER_NAME}}. Today is {{CURRENT_WEEKDAY}}.", "temperature": 0.3, "top_k": 20})
}

/// The day the cases were recorded (Friday 2026-12-04, noon), the rig's person «Ada».
fn vars() -> Vars {
    Vars { now: Now::from_local_seconds(1_796_385_600), zone: "Europe/Rome".into(), language: "it".into(), name: "Ada".into(), ..Vars::default() }
}

#[test]
fn the_models_prompt_comes_first_then_the_bases_system() {
    let own = render(reviewer()["system"].as_str().unwrap(), &vars());
    assert_eq!(own, "You review code for Ada. Today is Friday.");
    assert_eq!(system(&engine(12)), format!("{own}\n{}", system(&engine(11))));
    // The chat's prompt stays where the base's Controls prompt goes; the model's still first.
    let chat = render("Chat prompt for {{USER_NAME}}.", &vars());
    let with_chat = system(&engine(13));
    let rest = with_chat.strip_prefix(&format!("{own}\n")).expect("the model's prompt first");
    assert!(rest.contains(&format!("\n\n{chat}\n")), "{rest}");
    assert_eq!(rest.replacen(&format!("\n\n{chat}"), "", 1), system(&engine(11)));
}

#[test]
fn the_models_parameters_fill_what_the_chat_does_not_set() {
    let model = ChatParams::from_open_webui(&reviewer());
    for (n, chat) in [(12, json!({})), (13, json!({"temperature": 0.9}))] {
        let chat: ChatParams = serde_json::from_value(chat).unwrap();
        let options = merged_params(&model, &chat).sampling();
        let recorded = &engine(n)["options"];
        for name in ["temperature", "top_k"] {
            assert_eq!(options.get(name), recorded.get(name), "case {n}: {name}");
        }
        assert_eq!(options.len(), 2, "case {n}: nothing else from the model: {options:?}");
    }
}
