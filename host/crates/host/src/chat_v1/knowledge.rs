//! «#» knowledge in a turn (contract 1.37.0): Open WebUI's knowledge bases and their files, named on
//! the branch's questions (`Reference::OpenWebUi`, kind `collection` or `file`), searched by Open WebUI itself through the Earendel
//! bridge (`retrieve`: `chat_completion_files_handler` with the person's Documents settings), so the
//! passages are today's (oracle-b17 case 20, `bridge-retrieve-20.json`). How they go in the prompt
//! (numbered `<source … resource-type="collection" resource-id="…">`) is the sources template's.
//! A cloud model never gets them (its `knowledge` built-in is off, `cloud_gate`).

use earendel_chat::model::{KnowledgeKind, Message, Reference, Role};
use earendel_chat::service::{BridgeCall, BridgeError, OpenWebUi};
use earendel_chat_tools::context::Index;
use earendel_chat::TurnSink;
use serde_json::{json, Map, Value};
use std::time::Duration;

/// A search of Open WebUI's knowledge embeds the question and reads its vector store.
const RETRIEVE_TIMEOUT: Duration = Duration::from_secs(120);

/// One knowledge the turn read: what it is, its id and name, and its passages in Open WebUI's order.
#[derive(Clone, Debug, PartialEq)]
pub struct KnowledgeSource {
    pub kind: KnowledgeKind,
    pub id: String,
    pub name: String,
    pub pieces: Vec<String>,
}

/// A «#» knowledge file as Earendel's filter reads it in b17 (`context_budget.py` `file_record`): its
/// text and Open WebUI's index status. b17 chooses for it as for an attached file (`choose_file_context`;
/// the host's `chat_tools::context::choose`): whole when it fits, else its first pages or a search
/// (`sources`). Case 22: b17 gave `sites.txt` whole, exactly this record's text, with no search. Not
/// covered: a knowledge table's own text (`original`), which b17 reads from the stored file.
#[derive(Clone, Debug, PartialEq)]
pub struct KnowledgeFile {
    pub name: String,
    pub content: String,
    pub index: Index,
}

/// The record of the knowledge file `id` from Open WebUI (`GET /api/v1/files/{id}`, as the person).
/// An error (Open WebUI not answering, no such file, a record past the host's 16 MiB read limit) is
/// the caller's to place: b17, when it cannot read a record, marks the item whole and lets Open WebUI
/// give what it has (`choose_file_context`: `content is None`).
pub fn file_record(webui: &dyn OpenWebUi, id: &str) -> Result<KnowledgeFile, String> {
    let record = webui.get(&format!("/api/v1/files/{id}"))?;
    let index = match record["data"]["status"].as_str() {
        Some("completed") => Index::Ready,
        Some("failed") => Index::Failed,
        Some("pending" | "processing") => Index::Pending,
        _ => Index::None,
    };
    Ok(KnowledgeFile {
        name: record["filename"].as_str().unwrap_or_default().to_string(),
        content: record["data"]["content"].as_str().unwrap_or_default().to_string(),
        index,
    })
}

/// The knowledge the branch's questions name, in the order first named, each once.
pub fn named(history: &[Message]) -> Vec<(KnowledgeKind, String, String)> {
    let mut out: Vec<(KnowledgeKind, String, String)> = Vec::new();
    for m in history.iter().filter(|m| m.role == Role::User) {
        for r in &m.references {
            let Reference::OpenWebUi { kind, id, name } = r else { continue };
            let kind = match kind.as_str() {
                "collection" => KnowledgeKind::Collection,
                "file" => KnowledgeKind::File,
                _ => continue, // a note, a folder, a web page: not knowledge
            };
            if !out.iter().any(|(k, known, _)| *k == kind && known == id) {
                out.push((kind, id.clone(), name.clone()));
            }
        }
    }
    out
}

/// What the turn asks Open WebUI to read (b17's composer items): a knowledge base or a knowledge file
/// (1.48.0), a folder by its Open WebUI id (1.49.0), which Open WebUI expands into its files and
/// searches (`get_sources_from_items`, oracle-b17 case 31). A web page is not asked at a turn: it is
/// read once, when attached (1.50.0).
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Knowledge(KnowledgeKind, String, String),
    Folder(String, String),
}

impl Asked {
    /// The item as Open WebUI's files handler reads it.
    fn item(&self) -> Value {
        match self {
            Asked::Knowledge(kind, id, name) => json!({"type": kind, "id": id, "name": name}),
            Asked::Folder(id, name) => json!({"type": "folder", "id": id, "name": name}),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Asked::Knowledge(_, _, name) | Asked::Folder(_, name) => name,
        }
    }
}

/// What Open WebUI read: its knowledge, a folder's files among them, in its order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub knowledge: Vec<KnowledgeSource>,
}

/// The passages Open WebUI finds in what is `asked` for the turn's `messages`: the messages as the turn
/// sends them, its last user message with the tail `context` adds (the language reminder and the
/// rest), because b17's search runs after Earendel's filter and embeds that message whole (case 21:
/// the bare question ranks other passages first). `model`: the id the route takes (the turn's model, a Workspace model's
/// base); `workspace`: the Workspace model, when the turn runs one. Nothing asked: nothing read.
pub fn sources(
    sink: &TurnSink,
    model: &str,
    workspace: Option<&str>,
    conversation: &str,
    message: &str,
    asked: &[Asked],
    messages: &[Value],
) -> Result<Found, BridgeError> {
    if asked.is_empty() {
        return Ok(Found::default());
    }
    let Some(webui) = sink.open_webui() else {
        return Err(BridgeError::Unreachable("this chat has no Open WebUI".into()));
    };
    let items: Vec<Value> = asked.iter().map(Asked::item).collect();
    let mut fields = Map::new();
    fields.insert("items".into(), Value::Array(items));
    fields.insert("messages".into(), Value::Array(messages.to_vec()));
    if let Some(w) = workspace {
        fields.insert("workspace_model".into(), json!(w));
    }
    let call = BridgeCall { model: model.into(), conversation: conversation.into(), message: message.into(), op: "retrieve".into(), fields, timeout: RETRIEVE_TIMEOUT };
    let answer = webui.bridge(&call)?;
    Ok(Found { knowledge: of_answer(&answer) })
}

/// The bridge's `retrieve` answer (`{sources: [{source: {type, id, name}, document: [...]}]}`) read.
pub fn of_answer(answer: &Value) -> Vec<KnowledgeSource> {
    answer["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let kind = serde_json::from_value(s["source"]["type"].clone()).ok()?;
            let pieces: Vec<String> = s["document"].as_array()?.iter().filter_map(|d| d.as_str().map(str::to_string)).collect();
            Some(KnowledgeSource { kind, id: s["source"]["id"].as_str()?.to_string(), name: s["source"]["name"].as_str().unwrap_or_default().to_string(), pieces })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_name(kind: KnowledgeKind) -> String {
        serde_json::to_value(kind).unwrap().as_str().unwrap().to_string()
    }

    fn evidence(name: &str) -> String {
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17").join(name)).unwrap()
    }

    /// The bridge's answer read, and whether its passages are, in its order, the sources b17's turn
    /// sent the engine (the context block of the system message).
    fn in_b17s_order(bridge: &str, engine: &str) -> (Vec<KnowledgeSource>, bool) {
        let read = of_answer(&serde_json::from_str(&evidence(bridge)).unwrap());
        let system: Value = serde_json::from_str(evidence(engine).lines().next().unwrap()).unwrap();
        let system = system["body"]["messages"][0]["content"].as_str().unwrap().to_string();
        let context = &system[system.rfind("<context>").unwrap()..];
        let tags: Vec<String> = read
            .iter()
            .flat_map(|s| s.pieces.iter().map(move |p| format!("<source id=\"1\" name=\"{}\" resource-type=\"{}\" resource-id=\"{}\">{p}</source>", s.name, kind_name(s.kind), s.id)))
            .collect();
        let sent = context.matches("<source ").count();
        (read, sent == tags.len() && context.contains(&tags.concat().replace("</source><source", "</source>\n<source")))
    }

    #[test]
    fn the_bridges_answer_gives_case_20s_passages_in_order() {
        let (read, same) = in_b17s_order("bridge-retrieve-20.json", "engine-20.jsonl");
        assert_eq!(read.len(), 1);
        assert_eq!((read[0].kind, read[0].name.as_str(), read[0].id.as_str()), (KnowledgeKind::Collection, "Warehouses", "62c1e385-33c8-41ef-ae8c-c4b5c4504adb"));
        assert_eq!(read[0].pieces.len(), 2);
        assert!(same, "case 20's passages, in b17's order");
    }

    #[test]
    fn the_query_is_the_question_with_its_tail_as_b17_embeds_it() {
        // Case 21: embeddings that follow the words, so the ranking is real (record_engine.py).
        let embedded: Value = serde_json::from_str(evidence("embed-21.jsonl").lines().next().unwrap()).unwrap();
        assert_eq!(embedded["texts"], json!(["Which forklifts does Section 41 mention?\n\n[Earendel: answer in English.]"]));
        let (read, same) = in_b17s_order("bridge-retrieve-21.json", "engine-21.jsonl");
        assert_eq!(read[0].pieces.len(), 3);
        assert!(same, "the question with its tail: b17's three passages, in b17's order");
        let (_, same) = in_b17s_order("bridge-retrieve-21-bare.json", "engine-21.jsonl");
        assert!(!same, "the bare question ranks other passages: the tail matters");
    }

    struct Files(Value);
    impl OpenWebUi for Files {
        fn get(&self, path: &str) -> Result<Value, String> {
            assert_eq!(path, format!("/api/v1/files/{}", self.0["id"].as_str().unwrap()));
            Ok(self.0.clone())
        }
    }

    #[test]
    fn a_knowledge_file_that_fits_goes_whole_as_b17_gave_it() {
        use earendel_chat_tools::context::{choose, prompt_budget, FileIn, Shown};
        let record = file_record(&Files(serde_json::from_str(&evidence("file-22.json")).unwrap()), "1e292b24-ce7d-49ac-b467-23a677d51421").unwrap();
        assert_eq!((record.name.as_str(), record.index), ("sites.txt", Index::Ready));
        let file = FileIn { name: &record.name, content: Some(&record.content), original: None, index: record.index, table: false };
        let chosen = choose(&[file], "Which city is the GAMMA site in?", prompt_budget(32_768), &|_| None);
        let system: Value = serde_json::from_str(evidence("engine-22.jsonl").lines().next().unwrap()).unwrap();
        let system = system["body"]["messages"][0]["content"].as_str().unwrap().to_string();
        let whole = format!("<source id=\"1\" name=\"sites.txt\" resource-type=\"file\" resource-id=\"1e292b24-ce7d-49ac-b467-23a677d51421\">{}</source>", record.content);
        assert!(system.contains(&whole), "b17 gave the record's text whole");
        assert_eq!(chosen.shown, vec![Shown::Whole(record.content.clone())]);
        // The bridge's search of the same file without the mark is not what b17 sent.
        let searched = of_answer(&serde_json::from_str(&evidence("bridge-retrieve-22.json")).unwrap());
        assert!(searched[0].pieces.len() > 1 && !searched[0].pieces.contains(&record.content));
        assert_eq!(evidence("embed-22.jsonl"), "", "b17 searched nothing");
    }

    #[test]
    fn a_knowledge_file_past_its_share_is_searched_as_b17_searched_it() {
        use earendel_chat_tools::context::{choose, prompt_budget, FileIn, Shown};
        let record: Value = serde_json::from_str(&evidence("file-23.json")).unwrap();
        let record = file_record(&Files(record), "61439472-e9d9-467f-a325-7fe8bf934a10");
        let record = record.unwrap();
        let file = FileIn { name: &record.name, content: Some(&record.content), original: None, index: record.index, table: false };
        let chosen = choose(&[file], "Which forklifts does Section 41 mention?", prompt_budget(32_768), &|_| None);
        assert_eq!(chosen.shown, vec![Shown::Searched]);
        let embedded: Value = serde_json::from_str(evidence("embed-23.jsonl").lines().next().unwrap()).unwrap();
        assert_eq!(embedded["texts"], json!(["Which forklifts does Section 41 mention?\n\n[Earendel: answer in English.]"]));
        let (read, same) = in_b17s_order("bridge-retrieve-23.json", "engine-23.jsonl");
        assert_eq!((read[0].kind, read[0].pieces.len()), (KnowledgeKind::File, 3));
        assert!(same, "the bridge's search of the file: b17's passages, in b17's order");
    }

    #[test]
    fn the_branch_names_each_knowledge_once_in_order() {
        let q = |refs: Vec<Reference>| -> Message {
            serde_json::from_value(json!({"id": "m", "conversation_id": "c", "parent_id": null, "role": "user", "status": "complete",
                "created_at": 1, "updated_at": 1, "parts": [], "attachments": [], "references": refs})).unwrap()
        };
        let k = |id: &str, kind: &str| Reference::OpenWebUi { kind: kind.into(), id: id.into(), name: id.to_uppercase() };
        let history = vec![q(vec![k("k1", "collection"), Reference::Path { path: "a".into() }, k("n1", "note")]), q(vec![k("f1", "file"), k("k1", "collection")])];
        assert_eq!(named(&history), vec![(KnowledgeKind::Collection, "k1".into(), "K1".into()), (KnowledgeKind::File, "f1".into(), "F1".into())]);
    }
}
