//! The composer's tools menu as 0.5 had it (6a, 2026-12-06, protocol 1.53.0): the file tool and the
//! host's two tool servers, «Connettori» and «Sessioni passate», each switched per turn
//! (`tools.ids`). 0.5's Arc rows had `write_file` and the sessions server on
//! (`cloud_gate::default_arc_tools`), Connectors chosen by the person. Turning the sessions server off
//! takes both its tools, the search and `ricorda`, as in 0.5.
//!
//! In the native turn the two servers are the host's own code, not MCP over HTTP: Connectors through
//! [`crate::connectors::routes::chat_call`], as Open WebUI's client reaches it (a write still waits
//! for the person on the Connectors page), and the sessions search through
//! `crate::session_search::native_call`.

use crate::language::tr;
use earendel_chat::model::{ToolEntry, ToolKind};
use serde_json::{json, Value};

pub const WRITE_FILE: &str = "write_file";
pub const CONNECTORS: &str = crate::connectors::OPEN_WEBUI_ID;
pub const SESSIONS: &str = crate::session_search::OPEN_WEBUI_ID;

/// `GET /tools`, in the person's language.
pub fn entries() -> Vec<ToolEntry> {
    let entry = |id: &str, name: &str, description: &str, kind, default_on, local_only| ToolEntry {
        id: id.into(),
        name: name.into(),
        description: description.into(),
        kind,
        default_on,
        local_only,
    };
    vec![
        entry(WRITE_FILE, tr("Scrivi un file"), tr("Crea un file nella chat, pronto da scaricare."), ToolKind::Tool, true, false),
        // A cloud model has the Connectors, as in 0.5 (a write still waits for the person), never the
        // sessions search, which would send the person's other chats out (cloud_gate::cloud_tool_ids).
        entry(CONNECTORS, tr("Connettori"), tr("I servizi collegati nella pagina Connettori di Earendel."), ToolKind::Server, false, false),
        entry(SESSIONS, tr("Sessioni passate"), tr("Cerca nelle chat e nei lavori passati e propone voci della Memoria, sul Mac."), ToolKind::Server, true, true),
    ]
}

/// Whether the turn's choice (`tools.ids`, None: the defaults) has `id`.
pub fn chosen(ids: Option<&[String]>, id: &str) -> bool {
    match ids {
        Some(ids) => ids.iter().any(|i| i == id),
        None => entries().iter().any(|e| e.id == id && e.default_on),
    }
}

pub(super) fn function(spec: &Value) -> Value {
    json!({"type": "function", "function": {"name": spec["name"], "description": spec["description"], "parameters": spec["inputSchema"]}})
}

/// The connector tools the chat sees (none until the person connects a service).
pub fn connector_tools() -> Vec<Value> {
    connector_tools_of(crate::connectors::shared())
}

pub fn connector_tools_of(service: &crate::connectors::Service) -> Vec<Value> {
    service.chat_tools().iter().map(function).collect()
}

pub fn is_connector_tool(name: &str) -> bool {
    name == crate::connectors::SEARCH_TOOL || name == crate::connectors::USE_TOOL
}

/// A connector tool's call from conversation `chat`: (not an error, the text the model reads).
pub fn connector_call(name: &str, args: &Value, chat: &str) -> (bool, String) {
    connector_call_with(crate::connectors::shared(), name, args, chat)
}

pub fn connector_call_with(service: &crate::connectors::Service, name: &str, args: &Value, chat: &str) -> (bool, String) {
    let result = crate::connectors::routes::chat_call(service, name, args.clone(), Some(chat));
    (result["isError"].as_bool() != Some(true), mcp_text(&result))
}

/// The text of an MCP tool result, its text items joined; another result as its JSON.
fn mcp_text(result: &Value) -> String {
    match result["content"].as_array() {
        Some(items) => items.iter().filter_map(|i| i["text"].as_str()).collect::<Vec<_>>().join("\n"),
        None => result.to_string(),
    }
}

/// The sessions search in the engine's form.
pub fn sessions_tool() -> Value {
    function(&crate::session_search::tool_schema())
}

/// `cerca_sessioni` for the person of this Mac, asked from conversation `chat`.
pub fn sessions_call(args: &Value, chat: &earendel_chat::model::Conversation) -> (bool, String) {
    let user = crate::task_loop::identity::local_id();
    match crate::session_search::native_call(&crate::session_search::Sources::from_env(), &user, chat, args) {
        Ok(text) => (true, text),
        Err(error) => {
            eprintln!("[earendel-host] session search: {error}");
            (false, tr("La ricerca nelle sessioni non è riuscita.").into())
        }
    }
}
