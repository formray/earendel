//! Open WebUI's built-in tools in a Workspace model's turn (contract 1.37.0). Open WebUI itself says
//! which a turn of that model offers, and with which specs (`get_builtin_tools`, through the Earendel
//! bridge: the model's `builtinTools`, capabilities, saved settings and permissions decide, as in
//! today's chat). Each one then runs where the coordinator placed it (2026-12-04):
//! - Arc's own (the time, `view_skill`, web search): already offered by the turn as Arc's; not twice;
//! - `ask_user`: Arc's question card in the chat, under b17's name, spec and answers;
//! - `search_chats`, `view_chat`: over the host's own conversations, with b17's answers;
//! - notes, automations and the calendar: in Open WebUI, through the bridge (`call_tool`);
//! - the knowledge tools of knowledge attached to the model (`meta.knowledge`): through the bridge,
//!   which runs them only then; any other knowledge comes with «#», not as tools;
//! - anything else Open WebUI may offer (memories, the chat's files, tasks, channels, images, code):
//!   not offered (docs/0.5.0/chat-protocol.md §3.8).
//! Arc's own models are not asked: their pinned rows turn these off (`meta.builtinTools`).

use earendel_chat::model::{ApprovalAnswer, ApprovalKind, NoticeLevel};
use earendel_chat::service::{BridgeCall, BridgeError};
use earendel_chat::{Ask, TurnSink};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::time::Duration;

/// How long Open WebUI may take to say which built-ins a turn has: it reads its settings.
const LIST_TIMEOUT: Duration = Duration::from_secs(10);
/// How long one call of a notes, automations or calendar tool may take in Open WebUI.
const CALL_TIMEOUT: Duration = Duration::from_secs(60);

pub const ASK_USER: &str = "ask_user";
pub const SEARCH_CHATS: &str = "search_chats";
pub const VIEW_CHAT: &str = "view_chat";
/// The knowledge tools b17 offers for knowledge attached to the model, kept to it; the bridge runs
/// them only then (version 2).
pub const ATTACHED_KNOWLEDGE: [&str; 6] = ["list_knowledge", "search_knowledge_files", "grep_knowledge_files", "query_knowledge_files", "view_file", "view_knowledge_file"];

/// Where a built-in Open WebUI offers runs in the new chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Arc offers its own of the same name already.
    Arc,
    /// Arc's question card.
    Card,
    /// The host's own conversations.
    Chats,
    /// Open WebUI, through the bridge.
    Bridge,
    /// Not offered: the knowledge comes with «#» (the bridge runs the knowledge tools only for
    /// knowledge attached to the model, and then they are `Bridge`).
    Knowledge,
    /// Not offered.
    Left,
}

/// The place of a built-in Open WebUI offers; `callable`: the bridge runs it.
pub fn place(name: &str, callable: bool) -> Place {
    match name {
        super::time::NOW | super::time::CALCULATE | "view_skill" | "search_web" | "fetch_url" => Place::Arc,
        ASK_USER => Place::Card,
        SEARCH_CHATS | VIEW_CHAT => Place::Chats,
        // The bridge runs them only for knowledge attached to the model (version 2), which Open WebUI
        // keeps them to; otherwise they would search all of the person's knowledge, which comes with «#».
        "list_knowledge_bases" | "search_knowledge_bases" | "query_knowledge_bases" | "grep_knowledge_files" | "search_knowledge_files"
        | "query_knowledge_files" | "view_knowledge_file" | "list_knowledge" | "kb_exec" => {
            if callable {
                Place::Bridge
            } else {
                Place::Knowledge
            }
        }
        _ if callable => Place::Bridge,
        _ => Place::Left,
    }
}

/// The built-ins a Workspace model's turn offers beside the base's tools.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    /// Their tools, in Open WebUI's order: `{"type": "function", "function": spec}`.
    pub tools: Vec<Value>,
    /// The names that run through the bridge.
    pub bridged: BTreeSet<String>,
    /// `ask_user` is offered (in place of Arc's `ask_person`).
    pub ask_user: bool,
}

impl Offer {
    pub fn runs(&self, name: &str) -> bool {
        self.tools.iter().any(|t| t["function"]["name"] == name)
    }
}

/// The offer from the bridge's `builtin_tools` answer (`{tools: [{name, spec, callable}]}`).
pub fn offer_of(answer: &Value) -> Offer {
    let mut offer = Offer::default();
    for tool in answer["tools"].as_array().into_iter().flatten() {
        let Some(name) = tool["name"].as_str() else { continue };
        let place = place(name, tool["callable"].as_bool() == Some(true));
        if !matches!(place, Place::Card | Place::Chats | Place::Bridge) {
            continue;
        }
        offer.tools.push(json!({"type": "function", "function": tool["spec"]}));
        match place {
            Place::Bridge => {
                offer.bridged.insert(name.to_string());
            }
            Place::Card => offer.ask_user = true,
            _ => {}
        }
    }
    offer
}

/// The bridge's call for this turn: the route with the base (always in Open WebUI's list), the row
/// the Workspace model's (`workspace_model`).
fn call(workspace: &str, base: &str, conversation: &str, message: &str, op: &str, mut fields: Map<String, Value>, timeout: Duration) -> BridgeCall {
    fields.insert("workspace_model".into(), json!(workspace));
    BridgeCall { model: base.into(), conversation: conversation.into(), message: message.into(), op: op.into(), fields, timeout }
}

/// What the turn offers for the Workspace model `workspace` on `base`. Open WebUI not asked, or
/// without its bridge: no built-ins, and the answer says so once, with the reason.
pub fn offer(sink: &TurnSink, workspace: &str, base: &str, conversation: &str, message: &str) -> Offer {
    let Some(webui) = sink.open_webui() else { return Offer::default() };
    match webui.bridge(&call(workspace, base, conversation, message, "builtin_tools", Map::new(), LIST_TIMEOUT)) {
        Ok(answer) => offer_of(&answer),
        Err(why) => {
            let _ = sink.notice(NoticeLevel::Warning, &unavailable(&why));
            Offer::default()
        }
    }
}

/// The notice of a turn without Open WebUI's tools, the reason in the person's words: Open WebUI
/// not answering, its bridge missing (setup pins it), or what it said.
pub fn unavailable(why: &BridgeError) -> String {
    let reason = match why {
        BridgeError::Unreachable(_) => earendel_i18n::tr("Open WebUI non risponde.").to_string(),
        BridgeError::Missing(_) => earendel_i18n::tr("Manca il ponte tra la nuova chat e Open WebUI.").to_string(),
        BridgeError::Failed(r) => r.clone(),
    };
    earendel_i18n::trf!("Questa risposta è senza gli strumenti di Open WebUI (note, calendario, automazioni, conoscenza del modello): {}", reason)
}

/// One call of a bridged tool: (ok, the text the model reads, as today's turn gives it).
pub fn run_bridged(sink: &TurnSink, workspace: &str, base: &str, conversation: &str, message: &str, name: &str, args: &Value) -> (bool, String) {
    let Some(webui) = sink.open_webui() else { return (false, py_dumps(&json!({"error": "Open WebUI is not available"}))) };
    let mut fields = Map::new();
    fields.insert("name".into(), json!(name));
    fields.insert("arguments".into(), args.clone());
    match webui.bridge(&call(workspace, base, conversation, message, "call_tool", fields, CALL_TIMEOUT)) {
        Ok(answer) => {
            let content = answer["content"].as_str().unwrap_or_default().to_string();
            let failed = serde_json::from_str::<Value>(&content).ok().is_some_and(|v| v.get("error").is_some());
            (!failed, content)
        }
        Err(why) => (false, py_dumps(&json!({"error": why.reason()}))),
    }
}

/// `ask_user`'s checks and normalized questions (b17 `tools/builtin.py ask_user`), or its error.
fn questions(args: &Value) -> Result<Vec<Value>, String> {
    let list = args["questions"].as_array().filter(|q| (1..=3).contains(&q.len())).ok_or("ask_user requires 1-3 questions.")?;
    let allow_other = args.get("allow_other").map_or(true, |v| truthy(v));
    let cut = |v: &Value, n: usize| -> String { text_of(v).trim().chars().take(n).collect::<String>().trim().to_string() };
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (index, q) in list.iter().enumerate() {
        if !q.is_object() {
            return Err("Each question must be an object.".into());
        }
        let id = cut(&q["id"], 64);
        if id.is_empty() {
            return Err("Each question requires a non-empty id.".into());
        }
        if !seen.insert(id.clone()) {
            return Err(format!("Duplicate question id: {id}"));
        }
        let options = q["options"].as_array().filter(|o| (2..=3).contains(&o.len())).ok_or("Each question requires 2-3 options.")?;
        let mut normalized = Vec::new();
        for o in options {
            if !o.is_object() {
                return Err("Each option must be an object.".into());
            }
            let (label, description) = (cut(&o["label"], 80), cut(&o["description"], 240));
            if label.is_empty() || description.is_empty() {
                return Err("Each option requires a label and description.".into());
            }
            normalized.push(json!({"label": label, "description": description}));
        }
        let question = cut(&q["question"], 500);
        if question.is_empty() {
            return Err("Each question requires question text.".into());
        }
        let header = Some(cut(&q["header"], 48)).filter(|h| !h.is_empty()).unwrap_or_else(|| format!("Question {}", index + 1));
        let allow = q.get("allow_other").map_or(allow_other, truthy);
        out.push(json!({"id": id, "header": header, "question": question, "options": normalized, "allow_other": allow}));
    }
    Ok(out)
}

/// Python's `str(value)` of a JSON value, for the texts `ask_user` reads (`str(x or '')`).
fn text_of(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(false) => String::new(),
        other => other.to_string(),
    }
}

/// Python's `bool(value)`.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// The card of one question: its header and text, each option's label and what it means; the
/// options are the labels. The chat's question card always has «Decidi tu» and a free field, so
/// `allow_other: false` is kept by `answer_of`, which reads either one as no answer.
fn card(q: &Value) -> Ask {
    let mut text = format!("{}\n\n{}", q["header"].as_str().unwrap_or_default(), q["question"].as_str().unwrap_or_default());
    for o in q["options"].as_array().into_iter().flatten() {
        text.push_str(&format!("\n- {}: {}", o["label"].as_str().unwrap_or_default(), o["description"].as_str().unwrap_or_default()));
    }
    Ask {
        kind: Some(ApprovalKind::Question),
        question: Some(text),
        options: Some(q["options"].as_array().into_iter().flatten().map(|o| o["label"].as_str().unwrap_or_default().to_string()).collect()),
        job_id: None,
        command: None,
        reason: None,
        outside_sandbox: None,
        text: None,
        delegation: None,
    }
}

/// One question's answer as b17's dialog gives it, None when it is not one (no answer in time, the
/// card withdrawn, «Decidi tu», or another answer where the question allows none).
pub fn answer_of(q: &Value, answer: Option<&ApprovalAnswer>) -> Option<Value> {
    let answer = answer?;
    if let Some(text) = answer.text.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        return (q["allow_other"] == true).then(|| json!({"type": "other", "text": text}));
    }
    let index = answer.choice.flatten()?;
    let option = q["options"].get(usize::try_from(index).ok()?)?;
    Some(json!({"type": "option", "option_index": index, "label": option["label"], "description": option["description"]}))
}

/// `ask_user`: one card per question, in order, as b17's dialog asks them; all answered gives
/// `{"status": "answered", "answers": {id: …}}`, one left gives `{"status": "cancelled", …}`, as
/// b17's dialog when it is cancelled or times out.
pub fn ask_user(sink: &TurnSink, args: &Value) -> (bool, String) {
    let questions = match questions(args) {
        Ok(q) => q,
        Err(e) => return (false, py_dumps(&json!({"status": "error", "error": e}))),
    };
    let mut answers = Map::new();
    for q in &questions {
        let answer = earendel_job::bridge::block_on(sink.ask(card(q))).ok().flatten();
        match answer_of(q, answer.as_ref()) {
            Some(a) => {
                answers.insert(q["id"].as_str().unwrap_or_default().to_string(), a);
            }
            None => return (true, py_dumps(&json!({"status": "cancelled", "answers": {}}))),
        }
    }
    (true, py_dumps(&json!({"status": "answered", "answers": answers})))
}

/// `search_chats` over the host's conversations (b17 `tools/builtin.py search_chats`): by title and
/// the words of their messages, without the current one and the archived ones, newest first, at most
/// `count`, the dates in seconds; each with the text around the first place the query is found.
pub fn search_chats(sink: &TurnSink, current: &str, args: &Value) -> (bool, String) {
    let query = text_of(&args["query"]);
    let count = args["count"].as_i64().unwrap_or(5).max(0) as usize;
    let (after, before) = (args["start_timestamp"].as_i64().filter(|t| *t != 0), args["end_timestamp"].as_i64().filter(|t| *t != 0));
    let svc = sink.service();
    let st = svc.store();
    // Every conversation whose title or messages have the query (b17 asks its database the same way,
    // then drops the current chat and the dates outside the window): one row each.
    let ids = match st.read(|c| matching_conversations(c, &query)) {
        Ok(ids) => ids,
        Err(e) => return (false, py_dumps(&json!({"error": format!("{e:?}")}))),
    };
    let mut found = Vec::new();
    for id in ids {
        let Ok(conv) = st.read(|c| earendel_chat::store::get_conversation(c, &id)) else { continue };
        let updated = conv.updated_at / 1000;
        if conv.id == current || conv.archived || after.is_some_and(|t| updated < t) || before.is_some_and(|t| updated > t) {
            continue;
        }
        found.push((updated, conv));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let needles = needles(&query);
    let mut results = Vec::new();
    for (updated, conv) in found.into_iter().take(count) {
        let messages = st.read(|c| earendel_chat::store::messages_of(c, &conv.id)).unwrap_or_default();
        let mut snippet = needles.iter().find_map(|n| messages.iter().find_map(|m| around(&super::context::words_of(m), n))).unwrap_or_default();
        if snippet.is_empty() && needles.iter().any(|n| conv.title.to_lowercase().contains(n.as_str())) {
            snippet = format!("Title match: {}", conv.title);
        }
        results.push(json!({"id": conv.id, "title": conv.title, "snippet": snippet, "updated_at": updated}));
    }
    (true, py_dumps(&Value::Array(results)))
}

/// The conversations whose title has `query` or whose messages have its words (the chat's search
/// index), each once.
fn matching_conversations(c: &rusqlite::Connection, query: &str) -> earendel_chat::store::R<Vec<String>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let mut ids: Vec<String> = Vec::new();
    let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let mut stmt = c.prepare("SELECT id FROM conversations WHERE title LIKE ?1 ESCAPE '\\'")?;
    for id in stmt.query_map([like], |r| r.get::<_, String>(0))? {
        ids.push(id?);
    }
    if let Some(fts) = earendel_chat::documents::words_query(q) {
        let mut stmt = c.prepare("SELECT DISTINCT conversation_id FROM message_text WHERE message_text MATCH ?1")?;
        for id in stmt.query_map([fts], |r| r.get::<_, String>(0))? {
            let id = id?;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    Ok(ids)
}

/// The lowercased query, then its words.
fn needles(query: &str) -> Vec<String> {
    let lower = query.trim().to_lowercase();
    let mut out = vec![];
    if !lower.is_empty() {
        out.push(lower.clone());
    }
    for w in lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        if !out.iter().any(|n| n == w) {
            out.push(w.to_string());
        }
    }
    out
}

/// 50 characters before `needle` in `text` and 100 after it, with `...` where it is cut (b17).
fn around(text: &str, needle: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = text.to_lowercase().chars().collect();
    if lower.len() != chars.len() {
        let at = text.to_lowercase().find(needle)?;
        return Some(text.get(at..).unwrap_or(text).chars().take(needle.chars().count() + 100).collect());
    }
    let n: Vec<char> = needle.chars().collect();
    let idx = (0..=lower.len().checked_sub(n.len())?).find(|&i| lower[i..i + n.len()] == n[..])?;
    let (start, end) = (idx.saturating_sub(50), (idx + n.len() + 100).min(chars.len()));
    Some(format!("{}{}{}", if start > 0 { "..." } else { "" }, chars[start..end].iter().collect::<String>(), if end < chars.len() { "..." } else { "" }))
}

/// `view_chat` over the host's conversations (b17 `view_chat`): the visible branch, oldest first,
/// each message's role and text, the dates in seconds.
pub fn view_chat(sink: &TurnSink, args: &Value) -> (bool, String) {
    let id = text_of(&args["chat_id"]);
    let st = sink.service().store();
    let Ok(conv) = st.read(|c| earendel_chat::store::get_conversation(c, &id)) else {
        return (false, py_dumps(&json!({"error": "Chat not found or access denied"})));
    };
    let all = st.read(|c| earendel_chat::store::messages_of(c, &conv.id)).unwrap_or_default();
    let by_id: std::collections::HashMap<&str, &earendel_chat::model::Message> = all.iter().map(|m| (m.id.as_str(), m)).collect();
    let mut chain = Vec::new();
    let mut seen = BTreeSet::new();
    let mut at = conv.current_message_id.clone().or_else(|| all.last().map(|m| m.id.clone()));
    while let Some(id) = at.filter(|id| seen.insert(id.clone())) {
        let Some(m) = by_id.get(id.as_str()) else { break };
        chain.push(json!({"role": m.role, "content": super::context::words_of(m)}));
        at = m.parent_id.clone();
    }
    chain.reverse();
    (true, py_dumps(&json!({"id": conv.id, "title": conv.title, "messages": chain, "updated_at": conv.updated_at / 1000, "created_at": conv.created_at / 1000})))
}

/// Python's `json.dumps(value, ensure_ascii=False)`: `", "` and `": "` between items, keys in order.
pub fn py_dumps(v: &Value) -> String {
    match v {
        Value::Array(items) => format!("[{}]", items.iter().map(py_dumps).collect::<Vec<_>>().join(", ")),
        Value::Object(map) => {
            format!("{{{}}}", map.iter().map(|(k, v)| format!("{}: {}", serde_json::to_string(k).unwrap_or_default(), py_dumps(v))).collect::<Vec<_>>().join(", "))
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded() -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/bridge-builtins-reviewer.json");
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn every_built_in_b17_offers_has_one_place_and_an_unknown_one_is_not_offered() {
        let answer = recorded();
        let mut places = std::collections::BTreeMap::new();
        for t in answer["tools"].as_array().unwrap() {
            places.entry(format!("{:?}", place(t["name"].as_str().unwrap(), t["callable"] == true))).or_insert_with(Vec::new).push(t["name"].as_str().unwrap().to_string());
        }
        assert_eq!(places["Arc"], ["get_current_timestamp", "calculate_timestamp", "view_skill"]);
        assert_eq!(places["Card"], ["ask_user"]);
        assert_eq!(places["Chats"], ["search_chats", "view_chat"]);
        assert_eq!(places["Knowledge"].len(), 7);
        assert_eq!(places["Bridge"].len(), 13);
        assert!(!places.contains_key("Left"), "{places:?}");
        assert_eq!(place("search_memories", false), Place::Left);
        assert_eq!(place("search_memories", true), Place::Bridge, "the bridge's own list decides what it runs");
    }

    #[test]
    fn the_offer_keeps_b17s_specs_in_its_order() {
        let offer = offer_of(&recorded());
        let names: Vec<&str> = offer.tools.iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
        assert_eq!(names[..3], ["ask_user", "search_chats", "view_chat"]);
        assert_eq!(names.len(), 16);
        assert!(offer.ask_user && offer.bridged.contains("write_note") && !offer.bridged.contains("search_chats"));
        let engine: Value = serde_json::from_str(
            std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/engine-12.jsonl"))
                .unwrap()
                .lines()
                .next()
                .unwrap(),
        )
        .unwrap();
        for tool in &offer.tools {
            let sent = engine["body"]["tools"].as_array().unwrap().iter().find(|t| t["function"]["name"] == tool["function"]["name"]).unwrap();
            assert_eq!(sent, tool, "as case 12 sent it");
        }
    }

    fn evidence(name: &str) -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17").join(name);
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn the_knowledge_tools_of_attached_knowledge_run_through_the_bridge_as_case_25_offered_them() {
        let offer = offer_of(&evidence("bridge-builtins-reviewer-knowledge.json"));
        let knowledge = ["list_knowledge", "search_knowledge_files", "grep_knowledge_files", "query_knowledge_files", "view_file", "view_knowledge_file"];
        for name in knowledge {
            assert!(offer.bridged.contains(name), "{name}: {:?}", offer.bridged);
        }
        let engine: Value = serde_json::from_str(
            std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/engine-25.jsonl"))
                .unwrap()
                .lines()
                .next()
                .unwrap(),
        )
        .unwrap();
        let sent: Vec<&Value> = engine["body"]["tools"].as_array().unwrap().iter().filter(|t| knowledge.contains(&t["function"]["name"].as_str().unwrap())).collect();
        let offered: Vec<&Value> = offer.tools.iter().filter(|t| knowledge.contains(&t["function"]["name"].as_str().unwrap())).collect();
        assert_eq!(offered, sent, "specs and order as case 25 sent them");
        // Without attached knowledge the bridge runs none of them (they would search all of the
        // person's knowledge): that knowledge comes with «#».
        let plain = offer_of(&evidence("bridge-builtins-plain.json"));
        assert!(!plain.tools.iter().any(|t| t["function"]["name"].as_str().unwrap().contains("knowledge")), "{:?}", plain.bridged);
        assert_eq!(place("query_knowledge_files", false), Place::Knowledge);
        assert_eq!(place("list_knowledge_bases", false), Place::Knowledge);
    }

    #[test]
    fn a_cloud_model_keeps_the_card_and_none_of_what_the_person_keeps() {
        assert!(super::super::cloud::keeps(ASK_USER));
        for name in [SEARCH_CHATS, VIEW_CHAT, "write_note", "view_note", "create_calendar_event", "list_automations"] {
            assert!(!super::super::cloud::keeps(name), "{name}");
        }
    }

    #[test]
    fn ask_user_checks_its_questions_as_b17() {
        let opt = |l: &str| json!({"label": l, "description": format!("{l} means this")});
        let ok = json!({"questions": [{"id": "fmt", "question": "Which format?", "options": [opt("CSV"), opt("Excel")]}]});
        let q = questions(&ok).unwrap();
        assert_eq!(q[0], json!({"id": "fmt", "header": "Question 1", "question": "Which format?",
            "options": [{"label": "CSV", "description": "CSV means this"}, {"label": "Excel", "description": "Excel means this"}], "allow_other": true}));
        for (bad, why) in [
            (json!({"questions": []}), "ask_user requires 1-3 questions."),
            (json!({"questions": [{"id": "a", "question": "q", "options": [opt("x")]}]}), "Each question requires 2-3 options."),
            (json!({"questions": [{"id": "a", "question": "q", "options": [opt("x"), {"label": "y"}]}]}), "Each option requires a label and description."),
            (json!({"questions": [{"id": "a", "question": "q", "options": [opt("x"), opt("y")]}, {"id": "a", "question": "q", "options": [opt("x"), opt("y")]}]}), "Duplicate question id: a"),
        ] {
            assert_eq!(questions(&bad).unwrap_err(), why);
        }
    }

    #[test]
    fn an_answer_reads_as_b17s_dialog_gives_it() {
        let q = json!({"id": "fmt", "options": [{"label": "CSV", "description": "d1"}, {"label": "Excel", "description": "d2"}], "allow_other": true});
        let a = |choice: Option<Option<i64>>, text: Option<&str>| ApprovalAnswer { allow: None, always: None, choice, text: text.map(str::to_string), answered_at: 1 };
        assert_eq!(answer_of(&q, Some(&a(Some(Some(1)), None))), Some(json!({"type": "option", "option_index": 1, "label": "Excel", "description": "d2"})));
        assert_eq!(answer_of(&q, Some(&a(Some(None), Some(" both ")))), Some(json!({"type": "other", "text": "both"})));
        assert_eq!(answer_of(&q, Some(&a(Some(None), None))), None, "«Decidi tu» is no answer here");
        assert_eq!(answer_of(&q, None), None);
        let closed = json!({"id": "fmt", "options": q["options"], "allow_other": false});
        assert_eq!(answer_of(&closed, Some(&a(Some(None), Some("both")))), None);
        assert_eq!(py_dumps(&json!({"status": "cancelled", "answers": {}})), r#"{"status": "cancelled", "answers": {}}"#);
    }
}
