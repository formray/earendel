//! The connectors' HTTP routes on the task module. Each is a pure answer (`Reply`); handle.rs
//! decides who may call and runs them off the loop (they may reach a service).
//!
//! The native app (a local Host, no browser origin, a Bearer login checked against Open WebUI):
//! - `GET /earendel/connectors` → the page: every connector, its state, pending confirmations
//! - `POST /earendel/connectors/{id}` `{"on": bool}` → switch it
//! - `POST /earendel/connectors/{id}/token` `{"token": "..."}` → a token kept in the Keychain
//! - `POST /earendel/connectors/{id}/authorize` → `{"url"}` for the person's browser
//! - `POST /earendel/connectors/{id}/disconnect` → forget the credential
//! - `POST /earendel/connectors/{id}/install` → the local program from its pinned release; for an
//!   app on this Mac `{"confirm": token}`, the token of the plan the page showed
//! - `POST /earendel/connectors/{id}/plan` `{"project"}` → Unity's plan for one project; its install
//!   then carries `{"confirm": token, "project": path}`
//! - `POST /earendel/connectors/{id}/uninstall` → an app's add-on out of the app, its server deleted
//! - `GET /earendel/connectors/apps` → which known apps (Blender, Unity, Unreal Engine) are installed
//! - `POST /earendel/connectors/{id}/writes` `{"on": bool}` → writes allowed or not
//! - `POST /earendel/connectors/{id}/tools/{tool}` `{"on": bool}` → one tool offered or not
//! - `POST /earendel/connectors/pending/{pending}` `{"allow": bool, "answer_id"?}` → answer a write
//!   (a repeat with the card's answer id gets the answer taken: person_questions::answer_id)
//!
//! The person's browser, after the service's consent page (only a `state` this host issued):
//! - `GET /earendel/connectors/callback?code=…&state=…` → a short page in Italian
//!
//! Open WebUI, with the local key (`connectors::local_key`):
//! - `POST /earendel/mcp/connectors` → an MCP server (JSON answers) listing two tools: a search
//!   that names the connected services and answers with the schemas of the tools that fit, and
//!   a call of one of them (`service__tool`) under the connectors' policy.

use super::{Origin, Service, SEARCH_TOOL, SEPARATOR, USE_TOOL};
use crate::language::{tr, trf};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub code: u16,
    pub content_type: &'static str,
    pub body: String,
}

impl Reply {
    fn json(code: u16, value: Value) -> Reply {
        Reply { code, content_type: "application/json", body: value.to_string() }
    }

    fn page(code: u16, title: &str, text: &str) -> Reply {
        let escape = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
        let body = format!(
            "<!doctype html><html lang=\"{}\"><meta charset=\"utf-8\"><title>{}</title>\
             <body style=\"font-family:-apple-system,sans-serif;background:#081321;color:#F2F5F7;padding:48px\">\
             <h1 style=\"font-weight:600;color:#C7E6F3\">{}</h1><p>{}</p></body></html>",
            crate::language::pick("it", "en"),
            escape(title),
            escape(title),
            escape(text)
        );
        Reply { code, content_type: "text/html; charset=utf-8", body }
    }

    fn empty(code: u16) -> Reply {
        Reply { code, content_type: "application/json", body: String::new() }
    }
}

fn refusal(code: u16, refusal: super::Refusal) -> Reply {
    Reply::json(code, json!({"reason": refusal.reason, "detail": refusal.detail}))
}

fn text(body: &[u8], key: &str) -> Option<String> {
    serde_json::from_slice::<Value>(body).ok()?.get(key)?.as_str().map(str::to_string)
}

fn flag(body: &[u8], key: &str) -> Option<bool> {
    serde_json::from_slice::<Value>(body).ok()?.get(key)?.as_bool()
}

/// A route of the native app (the caller is already checked).
pub fn app(service: &Service, method: &str, route: &str, body: &[u8]) -> Reply {
    let rest = route.strip_prefix(super::ROUTE).unwrap_or(route);
    if method == "GET" && rest.is_empty() {
        return Reply::json(200, service.listing());
    }
    if method == "GET" && rest == "/apps" {
        return Reply::json(200, service.apps());
    }
    if method != "POST" {
        return Reply::json(404, json!({}));
    }
    let parts: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
    let row = |result: Result<Value, super::Refusal>| match result {
        Ok(value) => Reply::json(200, value),
        Err(r) if r.reason == "unknown_connector" || r.reason == "not_found" => refusal(404, r),
        Err(r) => refusal(400, r),
    };
    match parts.as_slice() {
        ["pending", id] => match flag(body, "allow") {
            Some(allow) => {
                let key = serde_json::from_slice::<Value>(body).ok().and_then(|v| crate::person_questions::answer_id(&v));
                row(service.answer_pending_keyed(id, allow, key.as_deref()))
            }
            None => Reply::json(400, json!({"reason": "allow_required"})),
        },
        [id] => match flag(body, "on") {
            Some(on) => row(service.set_enabled(id, on)),
            None => Reply::json(400, json!({"reason": "on_required"})),
        },
        [id, "tools", tool] => match flag(body, "on") {
            Some(on) => row(service.set_tool(id, tool, on)),
            None => Reply::json(400, json!({"reason": "on_required"})),
        },
        [id, "writes"] => match flag(body, "on") {
            Some(on) => row(service.set_writes(id, on)),
            None => Reply::json(400, json!({"reason": "on_required"})),
        },
        [id, "token"] => {
            let token = serde_json::from_slice::<Value>(body).ok().and_then(|v| v.get("token").and_then(Value::as_str).map(str::to_string));
            match token {
                Some(token) => row(service.set_token(id, &token)),
                None => Reply::json(400, json!({"reason": "token_required"})),
            }
        }
        [id, "authorize"] => match service.authorize(id) {
            Ok(url) => Reply::json(200, json!({"url": url})),
            Err(r) => row(Err(r)),
        },
        [id, "disconnect"] => row(service.disconnect(id)),
        [id, "plan"] => match text(body, "project") {
            Some(project) => row(service.plan_for(id, &project)),
            None => Reply::json(400, json!({"reason": "project_required"})),
        },
        [id, "install"] => {
            let (confirm, project) = (text(body, "confirm"), text(body, "project"));
            match service.install(id, confirm.as_deref(), project.as_deref()) {
                Err(r) if r.reason == "confirmation_required" => refusal(409, r),
                other => row(other),
            }
        }
        [id, "uninstall"] => row(service.uninstall(id)),
        _ => Reply::json(404, json!({})),
    }
}

/// The browser's return from the service's consent page.
pub fn callback(service: &Service, query: &[(String, String)]) -> Reply {
    let get = |k: &str| query.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("");
    if !get("error").is_empty() {
        // The state is still consumed: a refused consent cannot be replayed later.
        service.abandon(get("state"));
        return Reply::page(400, tr("Collegamento non riuscito"), tr("Il servizio non ha concesso l'accesso. Puoi riprovare dalla pagina Connettori di Earendel."));
    }
    if get("code").is_empty() || get("state").is_empty() {
        return Reply::page(400, tr("Collegamento non riuscito"), tr("La risposta del servizio è incompleta. Riprova dalla pagina Connettori di Earendel."));
    }
    match service.finish(get("state"), get("code")) {
        Ok(title) => Reply::page(200, tr("Collegamento riuscito"), &trf!("{} è collegato a Earendel. Puoi chiudere questa pagina e tornare all'app.", title)),
        Err(r) => Reply::page(400, tr("Collegamento non riuscito"), &r.detail),
    }
}

/// Open WebUI's chat id from `X-Earendel-Chat` (`{{CHAT_ID}}` in the connection's headers), when
/// it looks like one.
pub fn chat_of(header: &str) -> Option<&str> {
    let id = header.trim();
    (!id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then_some(id)
}

/// One JSON-RPC message from Open WebUI's MCP client; `chat` names the conversation it came from.
pub fn mcp(service: &Service, method: &str, body: &[u8], chat: Option<&str>) -> Reply {
    if method != "POST" {
        // No server-sent stream: the spec lets a server answer GET with 405.
        return Reply::empty(405);
    }
    let Ok(message) = serde_json::from_slice::<Value>(body) else {
        return Reply::json(400, json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}));
    };
    let Some(name) = message.get("method").and_then(Value::as_str) else {
        // A response or an invalid message: nothing to answer.
        return Reply::empty(if message.get("id").is_some() { 202 } else { 400 });
    };
    let Some(id) = message.get("id").cloned() else {
        // A notification.
        return Reply::empty(202);
    };
    let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
    let answer = |result: Value| Reply::json(200, json!({"jsonrpc": "2.0", "id": id, "result": result}));
    match name {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = if ["2025-06-18", "2025-03-26"].contains(&asked) { asked } else { super::mcp_client::PROTOCOL };
            answer(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "earendel-connettori", "version": env!("CARGO_PKG_VERSION")},
                "instructions": tr("Strumenti dei servizi che la persona ha collegato in Earendel: cercali con cerca_strumenti, usali con usa_strumento. Le modifiche richiedono la sua conferma."),
            }))
        }
        "ping" => answer(json!({})),
        "tools/list" => answer(json!({"tools": service.chat_tools()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            answer(chat_call(service, name, params.get("arguments").cloned().unwrap_or_else(|| json!({})), chat))
        }
        other => Reply::json(200, json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("method not found: {other}")}})),
    }
}

/// One call of the chat's connector tools ([`SEARCH_TOOL`], [`USE_TOOL`] or a tool by its full name)
/// from chat `chat`: the MCP result the model reads. Open WebUI's MCP client and the native chat's
/// turn (`chat_v1::tool_menu`) call the same.
pub fn chat_call(service: &Service, name: &str, mut arguments: Value, chat: Option<&str>) -> Value {
    let mut full = name.to_string();
    if full == SEARCH_TOOL {
        let what = arguments.get("cosa").and_then(Value::as_str).unwrap_or("");
        let found = service.search_tools(what, arguments.get("servizio").and_then(Value::as_str).filter(|s| !s.trim().is_empty()));
        return json!({"content": [{"type": "text", "text": found.to_string()}]});
    }
    if full == USE_TOOL {
        full = arguments.get("nome").and_then(Value::as_str).unwrap_or("").to_string();
        let given = arguments.get("argomenti").cloned().unwrap_or_else(|| json!({}));
        // A local model sometimes sends the parameters as JSON text.
        arguments = match given {
            Value::String(text) => serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text)),
            Value::Null => json!({}),
            other => other,
        };
    }
    let Some((connector, tool)) = full.split_once(SEPARATOR) else {
        return tool_error(&format!("Strumento sconosciuto: {full}"));
    };
    match service.call_from(chat, connector, tool, &arguments, Origin::Chat) {
        Ok(result) => result,
        Err(r) => tool_error(&r.detail),
    }
}

/// A refusal the model reads as the tool's result (MCP: tool errors are results, not protocol errors).
fn tool_error(text: &str) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": true})
}
