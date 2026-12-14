//! The Earendel bridge (1.37.0): the body the host sends Open WebUI's action route and how it reads
//! the answer. The bridge's own behaviour in b17 is recorded in
//! docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/BRIDGE.md.

use earendel_chat::service::{bridge_answer, BridgeCall, BridgeError, BRIDGE_VERSION};
use serde_json::json;
use std::time::Duration;

fn call() -> BridgeCall {
    let mut fields = serde_json::Map::new();
    fields.insert("name".into(), json!("view_note"));
    BridgeCall {
        model: "reviewer".into(),
        conversation: "c-1".into(),
        message: "m-1".into(),
        op: "call_tool".into(),
        fields,
        timeout: Duration::from_secs(5),
    }
}

#[test]
fn the_body_is_what_the_action_route_asks_for_plus_the_operation() {
    assert_eq!(
        call().body(),
        json!({"model": "reviewer", "chat_id": "local:c-1", "id": "m-1", "session_id": "earendel-host", "op": "call_tool", "name": "view_note"})
    );
}

#[test]
fn an_answer_of_this_version_is_read_without_ok_and_version() {
    assert_eq!(bridge_answer(json!({"ok": true, "content": "x", "version": BRIDGE_VERSION})), Ok(json!({"content": "x"})));
    assert_eq!(bridge_answer(json!({"ok": false, "error": "unknown op: x", "version": BRIDGE_VERSION})), Err(BridgeError::Failed("unknown op: x".into())));
}

#[test]
fn another_version_or_no_version_is_a_bridge_to_pin_again() {
    // A bridge older or newer than the host (version 1 could not run the knowledge tools).
    for answer in [json!({"ok": true, "version": BRIDGE_VERSION - 1}), json!({"ok": true, "version": BRIDGE_VERSION + 1}), json!({"ok": true}), json!("Error: x")] {
        assert!(matches!(bridge_answer(answer.clone()), Err(BridgeError::Missing(_))), "{answer}");
    }
}

#[test]
fn the_host_speaks_the_version_setup_pins() {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/earendel_bridge.py");
    let text = std::fs::read_to_string(script).unwrap();
    assert!(text.contains(&format!("\nBRIDGE_VERSION = {BRIDGE_VERSION}\n")), "scripts/earendel_bridge.py names another version");
}
