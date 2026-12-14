//! «#» lists Open WebUI's knowledge (1.37.0) as b17's composer does (`Commands/Knowledge.svelte`):
//! the knowledge bases whose name or description has the typed text (`GET
//! /api/v1/knowledge/search?query=`), then the files of the person's knowledge
//! (`/api/v1/knowledge/search/files?query=`), each file with the name of its knowledge base. A send
//! names one with `Reference::OpenWebUi` (S2's since 1.40.0: Open WebUI's `type`, id and label).

use earendel_chat::composer::knowledge;
use earendel_chat::model::{KnowledgeItem, KnowledgeKind, Reference};
use earendel_chat::service::OpenWebUi;
use serde_json::{json, Value};
use std::sync::Mutex;

struct Fake(Mutex<Vec<String>>);

impl OpenWebUi for Fake {
    fn get(&self, path: &str) -> Result<Value, String> {
        self.0.lock().unwrap().push(path.to_string());
        if path.starts_with("/api/v1/knowledge/search/files") {
            return Ok(json!({"items": [{"id": "f1", "filename": "codes.txt", "meta": {"name": "codes.txt"},
                "collection": {"id": "k1", "name": "Warehouses", "description": "Warehouse codes"}},
                {"id": "f2", "filename": "loose.txt", "meta": {}}], "total": 2}));
        }
        if path.starts_with("/api/v1/knowledge/search") {
            return Ok(json!({"items": [{"id": "k1", "name": "Warehouses", "description": "Warehouse codes", "file_count": 1}], "total": 1}));
        }
        Err("HTTP Error 404: Not Found".into())
    }
}

#[test]
fn knowledge_bases_come_first_then_their_files() {
    let webui = Fake(Mutex::new(Vec::new()));
    let list = knowledge(&webui, Some("ware house")).unwrap();
    assert_eq!(
        list.items,
        vec![
            KnowledgeItem { kind: KnowledgeKind::Collection, id: "k1".into(), name: "Warehouses".into(), description: Some("Warehouse codes".into()) },
            KnowledgeItem { kind: KnowledgeKind::File, id: "f1".into(), name: "codes.txt".into(), description: Some("Warehouses".into()) },
            KnowledgeItem { kind: KnowledgeKind::File, id: "f2".into(), name: "loose.txt".into(), description: None },
        ]
    );
    assert_eq!(*webui.0.lock().unwrap(), ["/api/v1/knowledge/search?query=ware%20house", "/api/v1/knowledge/search/files?query=ware%20house"]);
    knowledge(&webui, None).unwrap();
    assert_eq!(webui.0.lock().unwrap()[2], "/api/v1/knowledge/search?query=", "a blank text asks for all, as the page");
}

#[test]
fn a_send_names_knowledge_by_its_own_fields() {
    let r: Reference = serde_json::from_value(json!({"kind": "collection", "id": "k1", "name": "Warehouses"})).unwrap();
    assert_eq!(r, Reference::OpenWebUi { kind: "collection".into(), id: "k1".into(), name: "Warehouses".into() });
    let path: Reference = serde_json::from_value(json!({"path": "src/main.rs"})).unwrap();
    assert_eq!(path, Reference::Path { path: "src/main.rs".into() });
}
