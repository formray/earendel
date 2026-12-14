//! `Reference` is untagged: each kind is told apart by its keys alone. Each comes back as itself
//! from its JSON, and none is read as another.

use earendel_chat::model::Reference;
use serde_json::{json, Value};

fn read(v: Value) -> Reference {
    serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"))
}

#[test]
fn each_reference_comes_back_as_itself() {
    for (r, wire) in [
        (Reference::Conversation { conversation_id: "c1".into() }, json!({"conversation_id": "c1"})),
        (Reference::Path { path: "src/main.rs".into() }, json!({"path": "src/main.rs"})),
        (
            Reference::OpenWebUi { kind: "note".into(), id: "n1".into(), name: "Shopping".into() },
            json!({"kind": "note", "id": "n1", "name": "Shopping"}),
        ),
    ] {
        assert_eq!(serde_json::to_value(&r).unwrap(), wire);
        assert_eq!(read(wire), r);
    }
}

#[test]
fn no_reference_is_read_as_another() {
    assert!(matches!(read(json!({"kind": "chat", "id": "c1", "name": "A"})), Reference::OpenWebUi { .. }), "an Open WebUI chat item is not a cited conversation");
    assert!(matches!(read(json!({"kind": "file", "id": "src/main.rs", "name": "main.rs"})), Reference::OpenWebUi { .. }));
    assert!(matches!(read(json!({"conversation_id": "c1"})), Reference::Conversation { .. }));
    assert!(matches!(read(json!({"path": "a.txt"})), Reference::Path { .. }));
    // An Open WebUI item lacking a key is not a reference at all.
    for half in [json!({"kind": "note", "id": "n1"}), json!({"id": "n1", "name": "x"}), json!({"kind": "note", "name": "x"})] {
        assert!(serde_json::from_value::<Reference>(half.clone()).is_err(), "{half}");
    }
}
