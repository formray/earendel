//! `/api/chat/completions`: routing first, then commands, developer jobs, file actions and the
//! ordinary chat forward with its watcher.

use earendel_core::developer_contract::Field;
use crate::language::tr;
use super::http::{reply_json, Exchanged};
use super::recall::{created_text, declare_message, fetch_message, file_proof, Declare};
use super::services::Writer;
use super::state::{lock, turn_busy, Host, TraceRef};
use super::turns::{pin_chat_model, single_forward};
use super::view::{self, auth_from, dumps, dumps_utf8, ids_of, image_facts, is_dict, items, loads_bytes, loads_utf8, messages_of, py_str, step_line, Headers};
use super::{fail_of_string, kind_static, monotonic, web, Fail, Res, COMPLETION_TIMEOUT};
use earendel_core::developer_intent as di;
use earendel_core::file_contract::{self as fc, FILE_FAILURE};
use earendel_core::frontend_prototype::{frontend_prototype, FRONTEND_ID};
use earendel_core::py::{get, truthy};
use earendel_core::reasoning;
use serde_json::{json, Map, Value};
use std::sync::Arc;

fn detail(text: &str) -> String {
    String::from_utf8(dumps(&json!({"detail": text}))).unwrap_or_default()
}

async fn refuse(writer: &Writer, status: i64, text: &str) -> Res<()> {
    writer.write(&reply_json(status, &detail(text))).await
}

/// Choose reasoning before the chat sees the request.
pub fn prepare_completion(host: &Host, raw: &[u8]) -> Res<Vec<u8>> {
    let Ok(mut body) = loads_utf8(raw) else { return Ok(raw.to_vec()) };
    if !is_dict(&body) {
        return Ok(raw.to_vec());
    }
    // Auxiliary generations can continue for minutes after the visible answer, occupying
    // Ollama's single generation slot across window reopenings.
    let background = get(&body, "background_tasks").clone();
    let mut tasks = if is_dict(&background) { background.as_object().cloned().unwrap_or_default() } else { Map::new() };
    tasks.insert("title_generation".into(), json!(false));
    tasks.insert("follow_up_generation".into(), json!(false));
    tasks.insert("tags_generation".into(), json!(false));
    body["background_tasks"] = Value::Object(tasks);
    let routes = host.routes();
    reasoning::apply_request(&mut body, &routes).map_err(|e| fail_of_string(&e))?;
    dumps_utf8(&body)
}

/// Use only the selection resolved at routing, before the draft can acquire a permanent chat ID.
fn cloud_choice(raw: Vec<u8>) -> Res<(Vec<u8>, bool)> {
    let Ok(mut body) = loads_utf8(&raw) else { return Ok((raw, false)) };
    let model = body.get(crate::cloud_projects::JOB_KEY).and_then(Value::as_str)
        .or_else(|| body.get("model").and_then(Value::as_str))
        .filter(|model| model.starts_with("cloud/")).map(str::to_owned);
    let Some(model) = model else { return Ok((raw, false)) };
    super::view::set_completion_model(&mut body, &model);
    crate::cloud_gate::drop_cloud_tools(&mut body);
    Ok((dumps_utf8(&body)?, true))
}

/// The signed-in account's cloud choices per chat; empty when nobody chose one or the login is
/// unknown (one local `/api/v1/auths/` call, only when some choice exists).
async fn cloud_choices(host: &Host, headers: &Headers) -> Res<std::collections::BTreeMap<String, String>> {
    let dir = crate::cloud_gate::support_dir();
    if !crate::cloud_gate::any_choices(&dir) {
        return Ok(Default::default());
    }
    let auth = auth_from(headers);
    let ex = host.exchange("GET", "/api/v1/auths/", &auth, None, 3.0).await?;
    let user = if ex.status == 200 { loads_bytes(&ex.payload).ok().and_then(|v| get(&v, "id").as_str().map(str::to_string)) } else { None };
    let Some(user) = user.filter(|u| !u.is_empty()) else { return Ok(Default::default()) };
    Ok(crate::cloud_gate::load_choices(&dir, &crate::cloud_gate::account_key(&user)))
}

/// The cloud model this turn goes to: the one the request names, or the one the person chose for
/// this chat.
pub(super) async fn cloud_model(host: &Host, body: &Value, headers: &Headers) -> Res<Option<String>> {
    if crate::cloud_gate::names_cloud(body) {
        return Ok(get(body, "model").as_str().map(str::to_string));
    }
    let chat_id = get(body, "chat_id").as_str().unwrap_or("").to_string();
    Ok(crate::cloud_gate::choice_for(&cloud_choices(host, headers).await?, &chat_id).map(str::to_string))
}

/// Resolve elliptical requests from the saved branch used by the native client.
pub async fn file_context(host: &Host, raw: Vec<u8>, headers: &Headers) -> Res<Vec<u8>> {
    let (_message_id, chat_id, body) = ids_of(&raw);
    let Some(mut body) = body.filter(truthy) else { return Ok(raw) };
    if chat_id.is_empty() || !is_dict(get(&body, "user_message")) {
        return Ok(raw);
    }
    let direct = get(&body, "user_message").clone();
    let content = get(&direct, "content");
    let text = if truthy(content) { py_str(content) } else { String::new() };
    if pycompat::pyre!(r"\b(?:salvalo|esportalo|crealo|fallo|save it|export it|create it)\b", pycompat::re::I).search(&text).is_none() {
        return Ok(raw);
    }
    let ex = host.exchange("GET", &format!("/api/v1/chats/{}", web::quote(&chat_id)), headers, None, super::CHAT_TIMEOUT).await?;
    if ex.status != 200 {
        return Ok(raw);
    }
    let saved = match loads_bytes(&ex.payload) {
        Ok(v) => messages_of(&v),
        Err(e) if e.is("ValueError") => return Ok(raw),
        Err(e) => return Err(e),
    };
    let branch = walk_branch(&saved, get(&direct, "parentId"), usize::MAX)?;
    let mut messages = Vec::new();
    for m in items(get(&body, "messages"))? {
        if !is_dict(&m) {
            return Err(Fail::new("AttributeError", format!("'{}' object has no attribute 'get'", earendel_core::developer_context::pyobj::type_name(&m))));
        }
        if get(&m, "role").as_str() == Some("system") {
            messages.push(m);
        }
    }
    messages.extend(branch.into_iter().rev());
    body["messages"] = Value::Array(messages);
    dumps_utf8(&body)
}

/// The saved ancestors of `parent`, nearest first (`while parent and parent not in visited and
/// parent in saved`), at most `limit`.
fn walk_branch(saved: &Value, parent: &Value, limit: usize) -> Res<Vec<Value>> {
    let mut branch = Vec::new();
    let mut visited: Vec<Value> = Vec::new();
    let mut parent = parent.clone();
    while truthy(&parent) && branch.len() < limit {
        if matches!(parent, Value::Array(_)) || is_dict(&parent) {
            return Err(Fail::type_error("unhashable type"));
        }
        if visited.contains(&parent) {
            break;
        }
        let item = match saved {
            Value::Object(map) if is_dict(saved) => match parent.as_str().and_then(|p| map.get(p)) {
                Some(item) => item.clone(),
                None => break,
            },
            Value::String(s) => {
                let Some(p) = parent.as_str() else { return Err(Fail::type_error("'in <string>' requires string as left operand")) };
                if s.contains(p) {
                    return Err(Fail::type_error("string indices must be integers"));
                }
                break;
            }
            Value::Array(list) => {
                if list.contains(&parent) {
                    return Err(Fail::type_error("list indices must be integers or slices, not str"));
                }
                break;
            }
            _ => break,
        };
        visited.push(parent.clone());
        if !is_dict(&item) {
            return Err(Fail::new("AttributeError", "object has no attribute 'get'"));
        }
        let content = get(&item, "content");
        branch.push(json!({"role": get(&item, "role"), "content": if truthy(content) { content.clone() } else { json!("") }}));
        parent = get(&item, "parentId").clone();
    }
    Ok(branch)
}

/// The saved ancestors of the native current turn, for the agent's context.
pub async fn saved_branch(host: &Host, body: &Value, headers: &Headers) -> Res<Option<Value>> {
    let direct = get(body, "user_message");
    let chat_id = get(body, "chat_id");
    if !is_dict(direct) || !truthy(chat_id) || !truthy(get(direct, "parentId")) {
        return Ok(None);
    }
    let attempt = async {
        let ex = host.exchange("GET", &format!("/api/v1/chats/{}", web::quote(&py_str(chat_id))), headers, None, 3.0).await?;
        if ex.status == 200 {
            Ok::<_, Fail>(Some(messages_of(&loads_bytes(&ex.payload)?)))
        } else {
            Ok(None)
        }
    };
    let saved = match attempt.await {
        Ok(v) => v,
        Err(e) if e.is_any(&["OSError", "ValueError", "TimeoutError"]) => return Ok(None),
        Err(e) => return Err(e),
    };
    let Some(saved) = saved.filter(is_dict) else { return Ok(None) };
    let branch = walk_branch(&saved, get(direct, "parentId"), 12)?;
    Ok(Some(Value::Array(branch.into_iter().rev().collect())))
}

/// The first lines of this turn's text attachments, `{file id: lines}`, so the chat agent writes
/// a command for the file's real separator and columns (rc1, 2026-10-29). Unreadable files are left
/// out; the turn goes on without them.
pub async fn attachment_previews(host: &Host, body: &Value, headers: &Headers) -> Res<Option<(Value, Value)>> {
    let Ok(files) = crate::chat_commands::attachments(body) else { return Ok(None) };
    let mut found = Map::new();
    let mut texts = Map::new();
    for file in &files {
        let (Some(id), Some(name)) = (get(file, "id").as_str(), get(file, "sandbox_name").as_str()) else { continue };
        if crate::chat_commands::attachment_preview(name, b"x").is_none() {
            continue;
        }
        let path = format!("/api/v1/files/{}/content", web::quote(id));
        match host.exchange("GET", &path, headers, None, 5.0).await {
            Ok(ex) if ex.status == 200 => {
                if let Some(lines) = crate::chat_commands::attachment_preview(name, &ex.payload) {
                    found.insert(id.to_string(), json!(lines));
                    if let Some(text) = crate::chat_agent::exact_text(&ex.payload) {
                        texts.insert(id.to_string(), json!({"name": name, "text": text}));
                    }
                }
            }
            Ok(_) => {}
            Err(e) if e.is_any(&["OSError", "ValueError", "TimeoutError"]) => {}
            Err(e) => return Err(e),
        }
    }
    Ok((!found.is_empty()).then(|| (Value::Object(found), Value::Object(texts))))
}

/// The Open WebUI user of this request's login, `None` when Open WebUI does not accept it.
async fn login_user(host: &Host, headers: &Headers) -> Res<Option<String>> {
    let who = match host.exchange("GET", "/api/v1/auths/", &auth_from(headers), None, 3.0).await {
        Ok(ex) if ex.status == 200 => loads_bytes(&ex.payload)?,
        Ok(_) => return Ok(None),
        Err(e) if e.is_any(&["OSError", "ValueError", "TimeoutError"]) => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok(get(&who, "id").as_str().filter(|u| !u.is_empty()).map(str::to_string))
}

/// The message names one existing project of this user by its id (rc1 trial row 38): the turn
/// goes to that project as with the Progetto switch.
pub async fn names_owned_project(host: &Host, body: &Value, headers: &Headers) -> Res<bool> {
    let current = di::current(body);
    if di::named_project_ids(&current).is_empty() {
        return Ok(false);
    }
    let who = match host.exchange("GET", "/api/v1/auths/", headers, None, 3.0).await {
        Ok(ex) if ex.status == 200 => loads_bytes(&ex.payload)?,
        Ok(_) => return Ok(false),
        Err(e) if e.is_any(&["OSError", "ValueError", "TimeoutError"]) => return Ok(false),
        Err(e) => return Err(e),
    };
    let Some(user) = get(&who, "id").as_str().filter(|u| !u.is_empty()) else { return Ok(false) };
    let owner = super::services::projects_dir().join(&pycompat::text::sha256_hex(user.as_bytes())[..24]);
    Ok(crate::chat_agent::names_existing_project(&current, &|id| owner.join(id).is_dir()))
}

/// The program delivered on this chat's saved branch, by the nearest host receipt:
/// `{"root": project folder, "files": its sources}`, or None. A question about "the script you
/// fixed" must run that version, not the original attachment (S4 row 20, 2026-10-29).
pub async fn delivered_program(host: &Host, body: &Value, headers: &Headers) -> Res<Option<Value>> {
    let direct = get(body, "user_message");
    let chat_id = get(body, "chat_id");
    if !is_dict(direct) || !truthy(chat_id) || !truthy(get(direct, "parentId")) || !truthy(get(direct, "id")) {
        return Ok(None);
    }
    let request = di::current(body);
    let inline_request = crate::chat_commands::attachments(body).is_ok_and(|files| files.is_empty()).then_some(request.as_str());
    let (root, receipt) = match branch_delivery(host, chat_id, Some(direct), headers, inline_request, None).await? {
        Some(BranchDelivery::Inline(cards)) => return Ok(Some(json!({"cards":cards}))),
        Some(BranchDelivery::Project(root, receipt)) => (root, receipt),
        None => return Ok(None),
    };
    let cards = &receipt["cards"];
    let mut program = program_for_route(&root, &receipt);
    if cards.as_array().is_some_and(|cards| !cards.is_empty()) {
        program.get_or_insert_with(|| json!({"root":root,"files":[]}))["cards"] = cards.clone();
    }
    Ok(program)
}

/// The sentence above the project's ZIP: its name and how many files it holds, one file in the
/// singular (C9, bug-060: «the project's 1 files», «con i 1 file»). The 0.6 chat says it too.
pub(crate) fn archive_sentence(name: &str, count: usize) -> String {
    if count == 1 {
        earendel_i18n::trf!("Ecco `{}`, con l'unico file del progetto: scaricalo dall'allegato qui sotto ed estrailo", name)
    } else {
        earendel_i18n::trf!("Ecco `{}`, con i {} file del progetto: scaricalo dall'allegato qui sotto ed estrailo", name, count)
    }
}

pub(crate) fn program_for_route(root: &std::path::Path, receipt: &Value) -> Option<Value> {
    let files = crate::chat_commands::delivered_sources(root);
    if let Some(request) = receipt["unfinished"]["request"].as_str() {
        let contract = di::typed_contract(request);
        return Some(json!({"root":root,"files":files,"unfinished":true,"unfinished_state":receipt["unfinished"]["state"],"runtime":contract.field(Field::Runtime),
            "graphical":di::asks_for_window(request),"desktop":contract.field(Field::ExportDesktop)}));
    }
    (!files.is_empty()).then(|| json!({"root":root,"files":files}))
}

/// The project folder of this chat's saved branch: the one the nearest host receipt before `direct`
/// (`{"id", "parentId"}`) names. `None` for `direct`: before the message being written, which
/// follows the chat's current message (the composer's "@" picker, `/earendel/chat-files`). One rule
/// for the turn and the picker, so the files offered are the files read (at_references).
pub async fn delivered_root(host: &Host, chat_id: &Value, direct: Option<&Value>, headers: &Headers) -> Res<Option<std::path::PathBuf>> {
    Ok(match branch_delivery(host, chat_id, direct, headers, None, None).await? {
        Some(BranchDelivery::Project(root, _)) => Some(root),
        _ => None,
    })
}

enum BranchDelivery {
    Project(std::path::PathBuf, Value),
    Inline(Value),
}

async fn branch_delivery(host: &Host, chat_id: &Value, direct: Option<&Value>, headers: &Headers, inline_request: Option<&str>, saved_reply: Option<&str>) -> Res<Option<BranchDelivery>> {
    let attempt = async {
        let who = host.exchange("GET", "/api/v1/auths/", headers, None, 3.0).await?;
        let user = if who.status == 200 { loads_bytes(&who.payload)? } else { return Ok(None) };
        let Some(user) = get(&user, "id").as_str().filter(|u| !u.is_empty()).map(str::to_string) else { return Ok(None) };
        let chat = host.exchange("GET", &format!("/api/v1/chats/{}", web::quote(&py_str(chat_id))), headers, None, 3.0).await?;
        if chat.status != 200 {
            return Ok(None);
        }
        let saved = loads_bytes(&chat.payload)?;
        let current = get(get(get(&saved, "chat"), "history"), "currentId").clone();
        let messages = messages_of(&saved);
        if let Some(reply) = saved_reply {
            // A receipt-only response must already have an authenticated destination.
            let Some(turn) = direct else { return Ok(None) };
            let Some(id) = turn["id"].as_str() else { return Ok(None) };
            if saved["user_id"] != user || current != reply || messages[reply]["role"] != "assistant"
                || messages[reply]["done"] == true || messages[reply]["parentId"] != id || messages[id]["role"] != "user"
                || messages[id]["parentId"] != turn["parentId"] || messages[id]["content"] != turn["content"] {
                return Ok(None);
            }
        }
        Ok::<_, Fail>(Some((user, messages, current)))
    };
    let (user, messages, current) = match attempt.await {
        Ok(Some(found)) => found,
        Ok(None) => return Ok(None),
        Err(e) if e.is_any(&["OSError", "ValueError", "TimeoutError"]) => return Ok(None),
        Err(e) => return Err(e),
    };
    if !is_dict(&messages) {
        return Ok(None);
    }
    let composing = json!({"id": "earendel-composer", "parentId": current});
    let direct = match direct {
        Some(direct) => direct,
        None if truthy(&current) => &composing,
        None => return Ok(None),
    };
    let owner = super::services::projects_dir().join(&pycompat::text::sha256_hex(user.as_bytes())[..24]);
    let records = crate::developer_runtime::py::path_value(&owner.join(".earendel-jobs").to_string_lossy());
    let support = |v: &Value| Ok(crate::developer_runtime::support_receipt(v));
    // An invalid or forged receipt names nothing: the turn goes on without a delivered program.
    let Ok(mut found) = crate::developer_runtime::ancestor_project(&records, chat_id, &messages, direct, &host.routes(), &support) else {
        return Ok(None);
    };
    if let Some(request) = inline_request {
        if let Some(cards) = inline_delivery(request, &messages, direct, found["assistant_message_id"].as_str()) {
            return Ok(Some(BranchDelivery::Inline(cards)));
        }
    }
    let Some(slug) = get(&found, "workspace_slug").as_str() else { return Ok(None) };
    let root = owner.join(slug);
    let cards = original_cards(&found, &messages, |user| {
        crate::developer_runtime::ancestor_project(&records, chat_id, &messages, user, &host.routes(), &support).ok()
    });
    if !cards.is_empty() { found["cards"] = json!(cards); }
    Ok(Some(BranchDelivery::Project(root, found)))
}

/// The nearest assistant attachment on the authenticated branch, up to the latest
/// project receipt. Only explicit handovers may use this context without a workspace.
pub(super) fn inline_delivery(request: &str, messages: &Value, direct: &Value, project_message: Option<&str>) -> Option<Value> {
    if let Some(saved) = direct["id"].as_str().and_then(|id| messages.get(id)) {
        if saved["role"] != "user" || saved["parentId"] != direct["parentId"] { return None; }
    }
    let mut parent = direct["parentId"].as_str();
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = parent {
        if Some(id) == project_message || !seen.insert(id) { return None; }
        let message = messages.get(id)?;
        if message["id"].as_str().is_some_and(|actual| actual != id) { return None; }
        if message["role"] == "user" && (message["content"].as_str().is_some_and(di::ends_project)
            || message["files"].as_array().is_some_and(|files| !files.is_empty())) { return None; }
        if message["role"] == "assistant" {
            let cards: Vec<_> = message["files"].as_array().into_iter().flatten().filter_map(saved_file_card).collect();
            if !cards.is_empty() {
                let cards = Value::Array(cards);
                crate::chat_agent::original_handover(request, &cards)?;
                return Some(cards);
            }
        }
        parent = message["parentId"].as_str();
    }
    None
}

/// An interrupted edit still has the preceding successful delivery on this branch. Each lookup
/// uses the same server-side receipt validation as the initial project binding.
pub(super) fn original_cards(receipt: &Value, messages: &Value, mut ancestor: impl FnMut(&Value) -> Option<Value>) -> Vec<Value> {
    let mut prior = receipt.clone();
    let mut visited = std::collections::HashSet::new();
    while prior["workspace_slug"] == receipt["workspace_slug"] {
        if prior["unfinished"].is_null() {
            if let Some(id) = prior["assistant_message_id"].as_str() {
                return messages[id]["files"].as_array().into_iter().flatten().filter_map(saved_file_card).collect();
            }
            break;
        }
        let Some(user_id) = prior["user_message_id"].as_str() else { break };
        if !visited.insert(user_id.to_owned()) { break; }
        let Some(next) = ancestor(&messages[user_id]) else { break };
        prior = next;
    }
    Vec::new()
}

/// `GET /earendel/chat-files?chat=<id>`: the files the composer's "@" picker offers for this chat,
/// `{"project": slug or null, "files": [...], "truncated"}` (at_references::list_files).
pub async fn chat_files(host: &Host, chat_id: &str, headers: &Headers) -> Res<Value> {
    let Some(root) = delivered_root(host, &json!(chat_id), None, headers).await? else {
        return Ok(json!({"project": null, "files": [], "truncated": false}));
    };
    let project = root.file_name().map(|n| n.to_string_lossy().into_owned());
    let listed = tokio::task::spawn_blocking(move || crate::at_references::list_files(&root)).await.map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
    Ok(match listed {
        Ok((files, truncated)) => json!({"project": project, "files": files, "truncated": truncated}),
        Err(_) => json!({"project": null, "files": [], "truncated": false}),
    })
}

/// The answer to a project's open questions continues that project (M1.8), by host receipt.
pub fn clarification_route(host: &Host, body: &mut Value, receipt: &Value) -> Res<Value> {
    let current = di::current(body);
    let routes = host.routes();
    let keyword = crate::chat_agent::keyword_opinion(body, &routes).map_err(|e| Fail::new(kind_static(&e.kind), e.message))?;
    let runtime = receipt.get("runtime").ok_or_else(|| Fail::new("KeyError", "'runtime'"))?.clone();
    let request = receipt.get("request").ok_or_else(|| Fail::new("KeyError", "'request'"))?.clone();
    let direct = get(body, "user_message");
    let direct = if truthy(direct) { direct.clone() } else { json!({}) };
    let mut route = json!({
        "route": "develop", "runtime": runtime, "graphical": truthy(get(receipt, "graphical")),
        "desktop": truthy(get(receipt, "desktop")), "file_format": "", "task": "", "clarifies": request,
        "source": "clarification", "model": "", "text_sha256": crate::chat_agent::text_sha256(Some(&current)),
        "elapsed_ms": 0, "keyword": keyword,
        "parent_id": if is_dict(&direct) { get(&direct, "parentId").clone() } else { return Err(Fail::new("AttributeError", "object has no attribute 'get'")) },
    });
    if let Some(slug) = receipt["workspace_slug"].as_str() {
        route["clarification_workspace"] = json!(slug);
    }
    // Only in this body: never in the text-keyed memo, where another message with the same
    // words ("Sì") could pick up this person's original request (security review).
    body[crate::chat_agent::ROUTE_KEY] = route.clone();
    Ok(route)
}

/// Persist the native page's message before the routing model can queue behind a job.
/// Temporary chats and direct API calls without a native history stay on their original path.
async fn save_routing_turn(host: &Host, body: &Value, message: &str, chat: &str, headers: &Headers) -> Res<String> {
    let user = &body["user_message"];
    if super::learn_source::refusal(headers).is_some() || body.get("parent_id").is_none() || user["role"] != "user" || !super::workspace::chat_id_ok(message)
        || !user["id"].as_str().is_some_and(|id| id != message && super::workspace::chat_id_ok(id))
    {
        return Ok(chat.to_string());
    }
    if !chat.is_empty() {
        if super::workspace::chat_id_ok(chat) {
            let Some(mut history) = super::learn_source::turn_history(body, message) else { return Ok(chat.to_string()) };
            let _guard = host.admission.lock().await;
            let path = format!("/api/v1/chats/{chat}");
            let ex = host.exchange("GET", &path, &auth_from(headers), None, 10.0).await?;
            let saved = loads_utf8(&ex.payload).unwrap_or(Value::Null);
            if ex.status != 200 || !saved["chat"].is_object() { return Err(Fail::value("could not read the chat")); }
            // Open WebUI merges history by message ID and rebuilds parent-child links. Never
            // replace a completed answer, rewind a replay, or post a stale copy of another turn.
            let nodes = history["messages"].as_object_mut().expect("turn history is a message map");
            nodes.retain(|id, _| saved["chat"]["history"]["messages"].get(id).is_none());
            if !nodes.is_empty() {
                let mut auth = auth_from(headers);
                auth.insert("content-type".into(), json!("application/json"));
                let ex = host.exchange("POST", &path, &auth, Some(&dumps(&json!({"chat":{"history":history}}))), 10.0).await?;
                if ex.status != 200 { return Err(Fail::value("could not save the chat message")); }
            }
        }
        return Ok(chat.to_string());
    }
    let Some(mut form) = super::learn_source::new_chat_form(body, message) else { return Ok(String::new()) };
    form["chat"]["title"] = json!(crate::chat_commands::titled(&super::learn_source::user_text(body), crate::language::pick("Nuova sessione", "New session")));
    for (from, to) in [("folder_id", "folder_id"), ("chat_variables", "variables")] {
        if let Some(value) = body.get(from) { form[to] = value.clone(); }
    }
    if let Some(files) = body.get("files") { form["chat"]["files"] = files.clone(); }

    let auth = auth_from(headers);
    let key = pycompat::text::sha256_hex(&dumps(&json!([auth.get("authorization"), auth.get("cookie"), message])));
    let content = pycompat::text::sha256_hex(&dumps(&form));
    let mut recent = host.first_chats.lock().await;
    if let Some((_, first, id)) = recent.iter().find(|(k, _, _)| k == &key) {
        return if first == &content { Ok(id.clone()) } else { Err(Fail::value("conflicting first chat message")) };
    }
    let id = super::learn_source::create_chat(host, headers, &form).await?;
    if !super::workspace::chat_id_ok(&id) { return Err(Fail::value("could not save the new chat")); }
    if recent.len() >= 64 { recent.pop_front(); }
    recent.push_back((key, content, id.clone()));
    Ok(id)
}

/// Let the chosen model take its first action before anything else reads the request.
///
/// The action travels in the body (chat_agent.ROUTE_KEY). A route sent by the client is
/// discarded. Exact formats (REA, frontend prototype, literal TXT) keep their own parsers.
pub async fn route_entry(host: &Arc<Host>, raw: &[u8], headers: &Headers, trace: Option<&TraceRef>) -> Res<Vec<u8>> {
    route_entry_for_destination(host, raw, headers, trace, false, None, false).await
}

async fn route_entry_for_destination(host: &Arc<Host>, raw: &[u8], headers: &Headers, trace: Option<&TraceRef>, project: bool, approved_model: Option<&str>, local_handover_only: bool) -> Res<Vec<u8>> {
    let (message_id, chat_id, body) = ids_of(raw);
    let Some(mut body) = body else { return Ok(raw.to_vec()) };
    if let Value::Object(m) = &mut body {
        m.shift_remove(crate::chat_agent::ROUTE_KEY);
        m.shift_remove(crate::chat_agent::LEAD_KEY);
        m.shift_remove(crate::chat_agent::DELIVERED_KEY);
        m.shift_remove(crate::chat_agent::PREVIEW_KEY);
        m.shift_remove(crate::chat_agent::TEXT_KEY);
        m.shift_remove(crate::at_references::KEY);
        m.shift_remove(crate::chat_agent::THINKING_KEY);
        m.shift_remove(crate::chat_agent::JOB_THINKING_KEY);
        m.shift_remove(crate::chat_agent::CLOUD_KEY);
        m.shift_remove(crate::cloud_projects::JOB_KEY);
    }
    // No credentials, no inference: Open WebUI and the developer runtime reject the request anyway.
    let exact = earendel_core::rea_intent::rea_request(&body).is_some_and(|v| truthy(&v))
        || frontend_prototype(&body).is_some_and(|v| truthy(&v))
        || fc::text_export(&body).is_some_and(|v| truthy(&v));
    let authenticated = !auth_from(headers).is_empty();
    let cloud = if authenticated { cloud_model(host, &body, headers).await? } else { None };
    if let Some(model) = &cloud {
        body[crate::cloud_projects::JOB_KEY] = json!(model);
    }
    let sent = monotonic();
    let chat_id = if authenticated && !exact {
        let saved = save_routing_turn(host, &body, &message_id, &chat_id, headers).await?;
        if !saved.is_empty() { body["chat_id"] = json!(saved); }
        saved
    } else { chat_id };
    let mut choice = body.get(crate::personal_memory::CHAT_SWITCH).and_then(Value::as_bool);
    if authenticated && !chat_id.is_empty() && (choice == Some(false) || crate::personal_memory::chat_switch_dir(&crate::personal_memory::dir(), &chat_id).exists()) {
        let user = login_user(host, headers).await?.ok_or_else(|| Fail::value("could not identify the chat owner"))?;
        let path = crate::personal_memory::path_for_user(&user);
        if let Some(enabled) = choice {
            crate::personal_memory::set_chat_enabled(&path, &chat_id, enabled)
                .map_err(|error| Fail::new("OSError", error.to_string()))?;
        } else if !crate::personal_memory::chat_enabled(&path, &chat_id) {
            choice = Some(false);
            body[crate::personal_memory::CHAT_SWITCH] = json!(false);
        }
    }
    if authenticated && !exact {
        // "Salva in memoria che …" keeps the rest in this person's Memoria before the chat answers,
        // which reads it: only for a login Open WebUI accepts, into that user's own profile.
        let current = earendel_core::developer_intent::current(&body);
        // A routine whose check command saw a different output: what changed, in the context.
        if crate::routines::service::is_routine_text(current.trim_end()) {
            if let Some(user) = login_user(host, headers).await? {
                let account = crate::routines::service::root_dir().join(crate::routines::service::owner_of(&user));
                if let Some(note) = crate::routines::service::monitor_note(&account, current.trim_end(), cloud.is_some()) {
                    crate::personal_memory::add_system_note(&mut body, &note);
                }
            }
        }
        if choice != Some(false) && crate::personal_memory::explicit_statement(&current).or_else(|| crate::personal_memory::proposed_statement(&current)).is_some() {
            if let Some(user) = login_user(host, headers).await? {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                match crate::personal_memory::keep_explicit(&crate::personal_memory::path_for_user(&user), &current, now, Some(chat_id.as_str()).filter(|c| !c.is_empty())) {
                    // Only proposed: the answer must say it waits for confirmation.
                    Ok(Some(entry)) if !entry.confirmed => crate::personal_memory::add_proposed_note(&mut body, &entry.text),
                    Ok(_) => {}
                    Err(error) => {
                        eprintln!("[earendel-host] memoria: {error}");
                        if let Some(note) = crate::personal_memory::refused_note(&error) {
                            crate::personal_memory::add_system_note(&mut body, &note);
                        }
                    }
                }
            }
        }
        let key = host.routing_key(&message_id);
        // The clock starts when the message arrives, before the route is chosen (live test, final5).
        host.sent_set(&message_id, sent);
        host.routing_set(
            key.clone(),
            json!({"kind": "routing", "phase": "instradamento", "started_at": pycompat::json::float(sent),
                   "limit_s": crate::chat_agent::agent_timeout_s().trunc() as i64, "chat_id": chat_id,
                   "message_id": message_id, "window_id": view::window_of(headers), "english": crate::developer_runtime::answer::request_english(&current).unwrap_or_else(crate::language::english),
                   "auth": Value::Object(auth_from(headers))}),
        );
        let mut references: Option<(Value, String)> = None;
        let routed = async {
            // A new or explicitly named project has its own brief. A pending question from
            // the prior branch must not place that project's request into this contract.
            let switches_project = project && (di::asks_for_new_program(&current) || !di::named_project_ids(&current).is_empty());
            if !switches_project && !local_handover_only {
                let pending = host.services.runtime.pending_clarification(host, &body, headers).await?;
                if let Some(pending) = pending.filter(truthy) {
                    return clarification_route(host, &mut body, &pending).map(Some);
                }
            }
            let mut history = None;
            let has_turns = items(get(&body, "messages"))?.iter().any(|m| is_dict(m) && matches!(get(m, "role").as_str(), Some("user" | "assistant")));
            if !has_turns {
                history = saved_branch(host, &body, headers).await?;
            }
            if let Some(delivered) = delivered_program(host, &body, headers).await? {
                body[crate::chat_agent::DELIVERED_KEY] = delivered;
            }
            if local_handover_only {
                // A local preview authorizes only delivery on this exact branch. A stale
                // request must never reach the router, the cloud or project admission.
                let current = di::current(&body);
                return crate::chat_agent::local_handover(&mut body, &current, &host.routes())
                    .map_err(|e| Fail::new(kind_static(&e.kind), e.message));
            }
            // "@path" names files of the project this chat delivered (at_references); a cloud chat's
            // answer gets their text only with the project's cloud consent.
            let current = di::current(&body);
            if !crate::at_references::tokens(&current).is_empty() {
                let root = get(get(&body, crate::chat_agent::DELIVERED_KEY), "root").as_str().map(std::path::PathBuf::from);
                let in_cloud = cloud.is_some();
                let read = tokio::task::spawn_blocking(move || {
                    let found = crate::at_references::resolve(root.as_deref(), &current);
                    let job = crate::at_references::job_value(root.as_deref(), &found);
                    let shown = if in_cloud { crate::at_references::for_cloud_chat(root.as_deref(), found) } else { found };
                    (job, crate::at_references::chat_note(&shown))
                });
                references = Some(read.await.map_err(|e| Fail::new("RuntimeError", e.to_string()))?);
            }
            if let Some((previews, texts)) = attachment_previews(host, &body, headers).await? {
                body[crate::chat_agent::PREVIEW_KEY] = previews;
                if truthy(&texts) {
                    body[crate::chat_agent::TEXT_KEY] = texts;
                }
            }
            let project_mode = project || crate::chat_agent::project_mode_requested(&Value::Object(headers.clone())).map_err(|e| Fail::new(kind_static(&e.kind), e.message))?
                || names_owned_project(host, &body, headers).await?;
            if project && approved_model.is_some() && approved_model == cloud.as_deref() {
                body[crate::chat_agent::CLOUD_KEY] = json!(crate::chat_agent::APPROVED_PROJECT);
            } else if cloud.is_some() && !project_mode {
                body[crate::chat_agent::CLOUD_KEY] = json!(true);
            }
            let moved = std::mem::take(&mut body);
            let host2 = host.clone();
            let (back, route) = tokio::task::spawn_blocking(move || {
                let mut body = moved;
                let route = host2.services.route_model.route_request(&host2, &mut body, project_mode, history.as_ref());
                (body, route)
            })
            .await
            .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
            body = back;
            route
        };
        let route = routed.await;
        if host.routing_pop(&key).is_some_and(|route| route["cancelled"] == true) {
            return Err(Fail::new("RoutingCancelled", chat_id));
        }
        let route = route?;
        if let (Some(route), Some(trace)) = (route.filter(truthy), trace) {
            trace.emit("route", &[("route", get(&route, "route").clone()), ("route_source", get(&route, "source").clone()), ("keyword_route", get(&route, "keyword").clone())]);
        }
        crate::chat_agent::with_exact_texts(&mut body);
        if let Value::Object(m) = &mut body {
            m.shift_remove(crate::chat_agent::TEXT_KEY);
            m.shift_remove(crate::chat_agent::CLOUD_KEY);
        }
        if let Some((job, note)) = references {
            crate::at_references::apply(&mut body, job, &note);
        }
    }
    // A level the person picked (not Automatico) is also how much a job started by this message thinks
    // (earendel_core::thinking; developer_runtime::project_request puts it in the contract).
    if let (Some(level), Value::Object(m)) = (crate::chat_agent::thinking_level(&Value::Object(headers.clone())), &mut body) {
        if level != crate::chat_agent::AUTO_THINKING {
            m.insert(crate::chat_agent::JOB_THINKING_KEY.into(), json!(level));
        }
    }
    // "auto": the person has not chosen a level, so the host picks it from the message.
    let level = crate::chat_agent::thinking_level(&Value::Object(headers.clone())).map(|level| {
        if level == crate::chat_agent::AUTO_THINKING && get(get(&body, crate::chat_agent::ROUTE_KEY), "figures") == &json!(true) {
            // The answer copies the table figures the chat filter computed (live final27k: 2 s of
            // reasoning before them).
            "spento".to_string()
        } else if level == crate::chat_agent::AUTO_THINKING {
            crate::chat_agent::adaptive_thinking_level_for(&body).to_string()
        } else {
            level
        }
    });
    if let (Some(level), Value::Object(m)) = (level, &mut body) {
        m.insert(crate::chat_agent::THINKING_KEY.into(), json!(level));
    }
    dumps_utf8(&body)
}

/// Read actual installed support; repository code alone never advertises readiness.
pub async fn skill_readiness(host: &Arc<Host>, body: &Value, headers: &Headers) -> Res<bool> {
    let pins = &host.services.pins;
    let model = get(body, "model").clone();
    if !model.as_str().is_some_and(|m| pins.chat_models().iter().any(|c| c == m)) || auth_from(headers).is_empty() {
        return Ok(false);
    }
    let model = model.as_str().unwrap_or("").to_string();
    let attempt = async {
        let expected = [(String::from("/api/v1/auths/"), None), ("/api/v1/tools/id/write_file".into(), Some(pins.file_tool_source()?)), ("/api/v1/functions/id/context_budget".into(), Some(pins.budget_source()?))];
        for (endpoint, expected) in expected {
            let ex = host.exchange("GET", &endpoint, headers, None, 3.0).await?;
            let data = loads_bytes(&ex.payload)?;
            if ex.status != 200 || !is_dict(&data) || expected.is_some_and(|e| *get(&data, "content") != json!(e)) {
                return Ok(false);
            }
        }
        let ex = host.exchange("GET", &format!("/api/v1/models/model?id={}", web::quote(&model)), headers, None, 3.0).await?;
        let data = loads_bytes(&ex.payload)?;
        if !is_dict(&data) {
            return Err(Fail::new("AttributeError", "object has no attribute 'get'"));
        }
        let meta = get(&data, "meta");
        let meta = if truthy(meta) { meta.clone() } else { json!({}) };
        if !is_dict(&meta) {
            return Err(Fail::new("AttributeError", "object has no attribute 'get'"));
        }
        let params = data.get("params").cloned().unwrap_or(json!({}));
        if !is_dict(&params) {
            return Err(Fail::new("AttributeError", "object has no attribute 'get'"));
        }
        if ex.status != 200
            || *get(&meta, "builtinTools") != pins.builtin_tools(&model)?
            || truthy(get(&meta, "knowledge"))
            || truthy(get(&meta, "skillIds"))
            || get(&params, "function_calling").as_str() != Some("native")
        {
            return Ok(false);
        }
        let host2 = host.clone();
        let model2 = model.clone();
        let sample = tokio::task::spawn_blocking(move || host2.services.sampler.sample(&model2)).await.map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        Ok(get(&sample, "service_available") == &json!(true) && get(&sample, "model_downloaded") == &json!(true))
    };
    match attempt.await {
        Ok(v) => Ok(v),
        Err(e) if e.is_any(&["OSError", "ValueError", "TypeError", "AttributeError", "TimeoutError"]) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Keep a native host rejection connected without dispatching a provider.
///
/// Only an existing owned chat is supported: a first-turn HTTP400 cannot teach the native
/// client a newly provisioned chat ID. Never invent IDs or repair an unknown parent by
/// reparenting the turn.
pub async fn persist_skill_rejection(host: &Arc<Host>, body: &Value, headers: &Headers, detail_text: &str) -> Res<bool> {
    let (message_id, chat_id, _) = ids_of(&dumps(body));
    let user = get(body, "user_message").clone();
    let auth = auth_from(headers);
    let user_str = |k: &str| get(&user, k).as_str().map(str::to_string);
    let valid = !chat_id.is_empty()
        && !message_id.is_empty()
        && auth.values().any(truthy)
        && is_dict(&user)
        && user_str("id").is_some_and(|i| !i.is_empty() && i != message_id)
        && get(&user, "role").as_str() == Some("user")
        && get(&user, "content").is_string()
        && user_str("parentId").is_some_and(|p| !p.is_empty() && Some(&p) != user_str("id").as_ref() && p != message_id);
    if !valid {
        return Ok(false);
    }
    let user_id = user_str("id").unwrap_or_default();
    let parent_id = user_str("parentId").unwrap_or_default();
    let Some(model) = get(body, "model").as_str().filter(|m| !m.is_empty()).map(str::to_string) else { return Ok(false) };
    let path = format!("/api/v1/chats/{}", web::quote(&chat_id));
    // Share the admission lock with Developer/REA persistence; no inference or workspace work
    // is admitted inside this short authenticated transaction.
    let _admitted = host.admission.lock().await;
    let attempt = async {
        let ex = host.exchange("GET", "/api/v1/auths/", &auth, None, 3.0).await?;
        let account = if ex.status == 200 { loads_bytes(&ex.payload)? } else { Value::Null };
        let Some(account_id) = account.as_object().and_then(|a| a.get("id")).and_then(Value::as_str).filter(|i| !i.is_empty()).map(str::to_string) else {
            return Ok(false);
        };
        let ex = host.exchange("GET", &path, &auth, None, 3.0).await?;
        let mut saved = if ex.status == 200 { loads_bytes(&ex.payload)? } else { Value::Null };
        if !is_dict(&saved) || *get(&saved, "user_id") != json!(account_id) {
            return Ok(false);
        }
        let ok_shape = is_dict(get(&saved, "chat")) && is_dict(get(get(&saved, "chat"), "history")) && is_dict(get(get(get(&saved, "chat"), "history"), "messages"));
        if !ok_shape {
            return Ok(false);
        }
        let error = json!({"content": detail_text});
        {
            let messages = &saved["chat"]["history"]["messages"];
            // An existing parent must lead all the way to a saved root. This rejects cycles
            // and already-broken branches instead of hiding them.
            let mut parent = json!(parent_id);
            let mut seen: Vec<Value> = vec![json!(user_id), json!(message_id)];
            while !parent.is_null() {
                if matches!(parent, Value::Array(_)) || is_dict(&parent) {
                    return Err(Fail::type_error("unhashable type"));
                }
                let node = match parent.as_str() {
                    Some(p) => get(messages, p).clone(),
                    None => Value::Null,
                };
                if seen.contains(&parent) || !is_dict(&node) || *get(&node, "id") != parent {
                    return Ok(false);
                }
                seen.push(parent.clone());
                if !matches!(get(&node, "role").as_str(), Some("user" | "assistant")) || !node.as_object().is_some_and(|n| n.contains_key("parentId")) {
                    return Ok(false);
                }
                parent = node["parentId"].clone();
            }
            if get(get(messages, &parent_id), "role").as_str() != Some("assistant") {
                return Ok(false);
            }
            let existing_user = messages.get(&user_id).cloned();
            if let Some(existing) = &existing_user {
                if !is_dict(existing) || ["id", "role", "content", "parentId"].iter().any(|k| get(existing, k) != get(&user, k)) {
                    return Ok(false);
                }
            }
            let existing_reply = messages.get(&message_id).cloned();
            if let Some(r) = &existing_reply {
                let bad = !is_dict(r)
                    || *get(r, "id") != json!(message_id)
                    || get(r, "role").as_str() != Some("assistant")
                    || *get(r, "parentId") != json!(user_id)
                    || truthy(get(r, "content"))
                    || truthy(get(r, "output"))
                    || truthy(get(r, "files"))
                    || !(get(r, "error").is_null() || *get(r, "error") == error)
                    || (truthy(get(r, "done")) && *get(r, "error") != error);
                if bad {
                    return Ok(false);
                }
            }
            for node in [Some(get(messages, &parent_id).clone()), existing_user.clone(), existing_reply.clone()].into_iter().flatten() {
                let children = node.get("childrenIds").cloned().unwrap_or(json!([]));
                match &children {
                    Value::Array(list) if list.iter().all(Value::is_string) => {}
                    _ => return Ok(false),
                }
            }
        }
        let messages = &mut saved["chat"]["history"]["messages"];
        let existing_user = messages.get(&user_id).cloned();
        let existing_reply = messages.get(&message_id).cloned();
        let mut user_node = existing_user.clone().unwrap_or(user.clone()).as_object().cloned().unwrap_or_default();
        // Client-provided sibling IDs have no authority over saved history.
        let mut user_children: Vec<Value> = match &existing_user {
            Some(e) if truthy(e) => items(get(e, "childrenIds"))?,
            _ => Vec::new(),
        };
        if !user_children.contains(&json!(message_id)) {
            user_children.push(json!(message_id));
        }
        user_node.insert("childrenIds".into(), Value::Array(user_children));
        let parent_node = &mut messages[parent_id.as_str()];
        let mut parent_children = items(get(parent_node, "childrenIds"))?;
        if !parent_children.contains(&json!(user_id)) {
            parent_children.push(json!(user_id));
        }
        parent_node["childrenIds"] = Value::Array(parent_children);
        let user_node = Value::Object(user_node);
        messages[user_id.as_str()] = user_node.clone();
        let mut reply_node = match &existing_reply {
            Some(r) if truthy(r) => r.as_object().cloned().unwrap_or_default(),
            _ => Map::new(),
        };
        let reply_children = items(reply_node.get("childrenIds").unwrap_or(&Value::Null))?;
        for (k, v) in [
            ("id", json!(message_id)),
            ("role", json!("assistant")),
            ("parentId", json!(user_id)),
            ("childrenIds", Value::Array(reply_children)),
            ("model", json!(model)),
            ("content", json!("")),
            ("error", error.clone()),
            ("done", json!(true)),
            ("output", json!([])),
            ("files", json!([])),
        ] {
            reply_node.insert(k.into(), v);
        }
        let reply_node = Value::Object(reply_node);
        messages[message_id.as_str()] = reply_node.clone();
        // Replaying the same rejected request must not rewind a later turn.
        if !existing_reply.as_ref().is_some_and(truthy) || !truthy(get(existing_reply.as_ref().unwrap_or(&Value::Null), "done")) {
            saved["chat"]["history"]["currentId"] = json!(message_id);
        }
        let mut json_auth = auth.clone();
        json_auth.insert("content-type".into(), json!("application/json"));
        let ex = host.exchange("POST", &path, &json_auth, Some(&dumps(&json!({"chat": saved["chat"]}))), 3.0).await?;
        if ex.status != 200 {
            return Ok(false);
        }
        let ex = host.exchange("GET", &path, &auth, None, 3.0).await?;
        let verified = if ex.status == 200 { loads_bytes(&ex.payload)? } else { Value::Null };
        if !is_dict(&verified) || *get(&verified, "user_id") != json!(account_id) {
            return Ok(false);
        }
        let or_empty = |v: &Value| if truthy(v) { v.clone() } else { json!({}) };
        let chat = or_empty(get(&verified, "chat"));
        let history = or_empty(&dget(&chat, "history")?);
        let stored = or_empty(&dget(&history, "messages")?);
        let parent_children = dget(&or_empty(&dget(&stored, &parent_id)?), "childrenIds")?;
        let parent_children = if parent_children.is_null() && !or_empty(&dget(&stored, &parent_id)?).as_object().is_some_and(|m| m.contains_key("childrenIds")) { json!([]) } else { parent_children };
        let contains = match &parent_children {
            Value::Array(list) => list.contains(&json!(user_id)),
            Value::String(s) => s.contains(&user_id),
            Value::Object(m) => m.contains_key(&user_id),
            _ => return Err(Fail::type_error("argument of type is not iterable")),
        };
        Ok(dget(&stored, &user_id)? == user_node && dget(&stored, &message_id)? == reply_node && contains)
    };
    match attempt.await {
        Ok(v) => Ok(v),
        Err(e) if e.is_any(&["OSError", "ValueError", "TypeError", "AttributeError", "TimeoutError"]) => Ok(false),
        Err(e) => Err(e),
    }
}

/// What an answer stopped before its first word says (prova guidata 2026-11-28: an empty bubble).
pub const STOPPED_EMPTY: &str = "Fermata prima della risposta: Arc non aveva ancora scritto niente.";

pub(crate) const STOP_BEFORE_ANSWER: &str = "earendel_stopped_before_answer";

pub(crate) fn stopped_before_answer(reply: &Value) -> bool {
    if reply["role"] != "assistant" || reply["done"] != true { return false; }
    if let Some(marker) = reply.get(STOP_BEFORE_ANSWER) { return marker == true; }
    // Older chats saved only the terminal notice, in the language of that turn.
    reply["content"].as_str().is_some_and(|text| text == STOPPED_EMPTY || earendel_i18n::english_of(STOPPED_EMPTY) == Some(text))
}

/// After a chat's Stop that matched no job: the answer at the chat's end, when Open WebUI saved it
/// empty and without an error, says it was stopped before Arc wrote anything. Under the admission
/// lock, as every whole-chat write. True when it wrote.
pub async fn fill_stopped_answer(host: &Host, chat_id: &str, headers: &Headers, response: Option<&str>) -> Res<bool> {
    if chat_id.is_empty() {
        return Ok(false);
    }
    let _admitted = host.admission.clone().lock_owned().await;
    let path = format!("/api/v1/chats/{}", web::quote(chat_id));
    let ex = host.exchange("GET", &path, headers, None, 10.0).await?;
    let Ok(parsed) = loads_utf8(&ex.payload) else { return Ok(false) };
    if ex.status != 200 {
        return Ok(false);
    }
    let history = get(get(&parsed, "chat"), "history");
    let Some(id) = response.or_else(|| get(history, "currentId").as_str()) else { return Ok(false) };
    let message = get(get(history, "messages"), &id);
    let empty = get(message, "content").as_str().is_none_or(|c| c.trim().is_empty());
    if get(message, "role").as_str() != Some("assistant") || !empty || truthy(get(message, "error")) {
        return Ok(false);
    }
    declare_message(host, chat_id, &id, headers, tr(STOPPED_EMPTY), Declare { stopped_before_answer: true, ..Default::default() }).await
}

/// What the chat answers when the person's message went to the job running in it.
pub const CORRECTION_SENT: &str = "Ricevuto: lo passo al lavoro in corso, che ne tiene conto dal prossimo passo.";

/// How long a message waits for the job of its chat to exist (the request is still being admitted).
const JOB_START_WAIT_S: f64 = 20.0;

/// How long a message waits for a stopped job of its chat to end: the Stop's own wait (10 s), the
/// final facts on the files written so far ([`crate::developer_runtime::STOP_FACTS_S`]) and the last message.
pub const STOPPED_JOB_WAIT_S: f64 = 60.0;

/// The job running in `chat_id`, other than the request `message_id` itself (a retry of the job's
/// own message is that job, not a message to it).
pub fn job_turn_of_chat(host: &Host, chat_id: &str, message_id: &str) -> Option<super::state::TurnRef> {
    if chat_id.is_empty() {
        return None;
    }
    host.active_values().into_iter().find(|t| {
        turn_busy(Some(t)) && t.truthy("developer_contract") && t.get("chat_id") == json!(chat_id) && t.get("message_id") != json!(message_id)
    })
}

/// final2 (2026-11-25): a correction in the job's chat waited until the job ended. A message in the
/// chat of a running job goes to that job's next model turn, and the chat says so. Not handled (false):
/// no job in this chat, a stopped one, no text, or the job never took it.
async fn to_the_running_job(host: &Arc<Host>, writer: &Writer, headers: &Headers, raw: &[u8], trace: &TraceRef) -> Res<bool> {
    let (message_id, chat_id, body) = ids_of(raw);
    if message_id.is_empty() {
        return Ok(false);
    }
    let Some(job) = job_turn_of_chat(host, &chat_id, &message_id) else { return Ok(false) };
    if job.truthy("cancelled") {
        // Stopped, still ending (its final checks, its last message): the message is a new request
        // once it ended, not a refusal (final2: a correction right after a Stop never got through).
        let until = monotonic() + STOPPED_JOB_WAIT_S;
        while turn_busy(Some(&job)) && monotonic() < until {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        return Ok(false);
    }
    let text = body.as_ref().map(super::learn_source::user_text).unwrap_or_default();
    if text.trim().is_empty() {
        return Ok(false);
    }
    let until = monotonic() + JOB_START_WAIT_S;
    loop {
        // A running cloud job's next provider step would include the correction. Legacy
        // clients must also establish the destination and the scope of each new message.
        if job.get("developer_job_model").as_str().is_some_and(|model| model.starts_with("cloud/")) {
            refuse(writer, 409, crate::language::pick("Il lavoro cloud è in corso. Attendine la fine o arrestalo prima di inviare un’altra richiesta.",
                "The cloud job is running. Wait for it to finish or stop it before sending another request.")).await?;
            return Ok(true);
        }
        {
            let mut accepted = lock(&job.correction_ids);
            if accepted.contains(&message_id) { break; }
            if host.services.runtime.correct(&job, &text) {
                accepted.insert(message_id.clone());
                break;
            }
        }
        if monotonic() >= until || job.truthy("cancelled") || !turn_busy(Some(&job)) {
            return Ok(false);
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    eprintln!("[earendel-host] message {message_id} went to the job running in chat {chat_id}");
    let text = tr(CORRECTION_SENT);
    // The job's admission reads the chat, sets up the project and then saves the whole chat with
    // the job's own message (where its delivery is written), under this lock. Saving the
    // correction in between lost one write or the other (prova guidata 2026-11-27: the delivery
    // never reached the chat), so the correction's read and save wait for it. The lock is short:
    // admission lets it go once the job has started.
    let admitted = host.admission.clone().lock_owned().await;
    let saved = save_pair(host, &chat_id, &message_id, headers, body.as_ref().unwrap_or(&Value::Null)).await?
        && declare_message(host, &chat_id, &message_id, headers, text, Declare::default()).await?;
    drop(admitted);
    if saved {
        let mut json_headers = headers.clone();
        json_headers.insert("content-type".into(), json!("application/json"));
        let event = dumps(&json!({"type": "chat:completion", "data": {"content": text, "done": true}}));
        let path = format!("/api/v1/chats/{}/messages/{}/event", web::quote(&chat_id), web::quote(&message_id));
        let _ = host.exchange("POST", &path, &json_headers, Some(&event), 5.0).await;
    }
    trace.finish("succeeded");
    let answer = String::from_utf8(dumps(&json!({"status": true, "chat_id": chat_id, "task_ids": []}))).unwrap_or_default();
    writer.write(&reply_json(200, &answer)).await?;
    Ok(true)
}

/// Puts the person's message and its (empty) answer in the saved chat when they are not there: the
/// page leaves that to Open WebUI's server, which this message never reaches (`_admit` does the same
/// for a job). False: the chat could not be read or saved.
async fn save_pair(host: &Host, chat_id: &str, message_id: &str, headers: &Headers, body: &Value) -> Res<bool> {
    let path = format!("/api/v1/chats/{}", web::quote(chat_id));
    let ex = host.exchange("GET", &path, headers, None, 10.0).await?;
    let Ok(mut parsed) = loads_utf8(&ex.payload) else { return Ok(false) };
    if ex.status != 200 || !is_dict(get(&parsed, "chat")) {
        return Ok(false);
    }
    let chat = &mut parsed["chat"];
    if !is_dict(get(chat, "history")) {
        chat["history"] = json!({"messages": {}});
    }
    if !is_dict(get(&chat["history"], "messages")) {
        chat["history"]["messages"] = json!({});
    }
    if is_dict(get(&chat["history"]["messages"], message_id)) {
        return Ok(true);
    }
    let user = get(body, "user_message");
    let Some(user_id) = get(user, "id").as_str().filter(|id| !id.is_empty() && *id != message_id).map(str::to_string) else { return Ok(false) };
    let messages = &mut chat["history"]["messages"];
    let parent = get(user, "parentId").clone();
    if let Some(parent_id) = parent.as_str() {
        if let Some(children) = messages.get_mut(parent_id).and_then(|m| m.as_object_mut()) {
            let list = children.entry("childrenIds").or_insert(json!([]));
            if let Some(list) = list.as_array_mut().filter(|l| !l.contains(&json!(user_id))) {
                list.push(json!(user_id));
            }
        }
    }
    let mut saved_user = get(messages, &user_id).as_object().cloned().unwrap_or_default();
    for key in ["id", "role", "content", "parentId", "files", "timestamp"] {
        if let Some(v) = user.get(key) {
            saved_user.insert(key.into(), v.clone());
        }
    }
    saved_user.entry("role").or_insert(json!("user"));
    let children = saved_user.entry("childrenIds").or_insert(json!([]));
    if let Some(list) = children.as_array_mut().filter(|l| !l.contains(&json!(message_id))) {
        list.push(json!(message_id));
    }
    messages[user_id.as_str()] = Value::Object(saved_user);
    messages[message_id] = json!({"id": message_id, "parentId": user_id, "childrenIds": [], "role": "assistant",
                                  "model": get(body, "model"), "content": "", "done": false});
    chat["history"]["currentId"] = json!(message_id);
    let mut json_headers = headers.clone();
    json_headers.insert("content-type".into(), json!("application/json"));
    let ex = host.exchange("POST", &path, &json_headers, Some(&dumps(&json!({"chat": parsed["chat"]}))), 10.0).await?;
    Ok(ex.status == 200)
}

/// The fields the host itself publishes. A saved message may contain inline player entries and
/// external URLs; the download always uses the chat's authenticated file endpoint.
fn saved_file_card(card: &Value) -> Option<Value> {
    let id = card["id"].as_str().filter(|id| super::workspace::chat_id_ok(id))?;
    let name = card["name"].as_str().filter(|name| !name.is_empty())?;
    if card["type"] != "file" { return None; }
    Some(json!({"type":"file", "id":id, "name":name, "size":card["size"], "content_type":card["content_type"]}))
}

/// What a request for the delivered file receives (`chat_agent::asks_for_the_delivered_file`), read
/// from the project folder and never written: its one file `file`, else its sources
/// ([`crate::chat_commands::delivered_sources`]) as `progetto.zip`, the name a job's ZIP has. Also how
/// many files it holds and the page to open, if any. None when nothing can be read.
pub(crate) fn hand_over_payload(root: &std::path::Path, file: Option<&str>, as_saved: bool) -> Option<(String, &'static str, Vec<u8>, usize, Option<String>)> {
    const MAX_BYTES: u64 = 32 * 1024 * 1024;
    let page = |relative: &str| matches!(relative.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).as_deref(), Some("html" | "htm"));
    if let Some(relative) = file {
        let name = relative.rsplit('/').next().unwrap_or(relative).to_string();
        let data = if as_saved {
            super::artifacts::project_source_bytes(root, relative, MAX_BYTES)?
        } else {
            super::artifacts::project_attachment(root, relative, MAX_BYTES)?
        };
        return Some((name.clone(), crate::developer_runtime::answer::document_type(&name), data, 1, page(relative).then(|| relative.to_string())));
    }
    let sources = crate::chat_commands::archive_sources(root)?;
    let (data, count) = files_archive(root, &sources)?;
    let first_page = sources.iter().find(|p| p.as_str() == "index.html").or_else(|| sources.iter().find(|p| !p.contains('/') && page(p))).cloned();
    Some((earendel_i18n::project_archive().to_string(), "application/zip", data, count, first_page))
}

/// A ZIP of the project files `sources` (project paths), read from `root` and never written, and how
/// many it holds; None when one cannot be read or there are none.
pub(crate) fn files_archive(root: &std::path::Path, sources: &[String]) -> Option<(Vec<u8>, usize)> {
    const MAX_BYTES: u64 = 32 * 1024 * 1024;
    let mut archive = crate::runtime_diagnostics::zip::ZipWriter::default();
    let stamp = crate::resident_model::io::local_time(crate::resident_model::io::now());
    let (mut total, mut count) = (0u64, 0usize);
    for relative in sources {
        let data = super::artifacts::project_source_bytes(root, relative, MAX_BYTES - total)?;
        total += data.len() as u64;
        archive.writestr(relative, &data, stamp);
        count += 1;
    }
    (count > 0).then(|| (archive.finish(), count))
}

/// One file stored in the chat through Open WebUI's files API and read back, as a job stores its
/// files (`Rt::upload_bytes`): its card, or None when it could not be stored or read back the same.
async fn store_file(host: &Host, headers: &Headers, name: &str, content_type: &str, data: &[u8]) -> Res<Option<Value>> {
    let boundary = format!("earendel-{}", earendel_sandbox::exec::uuid4_hex());
    let raw = crate::chat_commands::multipart(name, content_type, &boundary, data);
    let mut sent = auth_from(headers);
    sent.insert("content-type".into(), json!(format!("multipart/form-data; boundary={boundary}")));
    let Ok(ex) = host.exchange("POST", "/api/v1/files/?process=false", &sent, Some(&raw), 20.0).await else { return Ok(None) };
    let stored = if ex.status == 200 { loads_bytes(&ex.payload).unwrap_or(Value::Null) } else { Value::Null };
    let Some(id) = stored["id"].as_str().filter(|id| !id.is_empty()) else { return Ok(None) };
    let Ok(back) = host.exchange("GET", &format!("/api/v1/files/{}/content", web::quote(id)), &auth_from(headers), None, 20.0).await else { return Ok(None) };
    if back.status != 200 || back.payload != data {
        return Ok(None);
    }
    Ok(Some(json!({"type": "file", "id": id, "name": name, "size": data.len(), "content_type": content_type})))
}

/// «Dammi il file da scaricare» in a chat whose project was delivered (live 2026-12-01: a 42 s route
/// and an 8-minute job for a file that was there): the host attaches the delivered file, or the
/// project's ZIP, to the answer with one sentence in the message's language. No model, no job; the
/// project folder is only read. False when the answer could not be saved.
async fn hand_over(host: &Arc<Host>, writer: &Writer, body: &Value, headers: &Headers, trace: &TraceRef, route: &Value) -> Res<bool> {
    let (message_id, chat_id, _) = ids_of(&dumps(body));
    let root = get(get(body, crate::chat_agent::DELIVERED_KEY), "root").as_str().map(std::path::PathBuf::from);
    if message_id.is_empty() || chat_id.is_empty() {
        return Ok(false);
    }
    let english = get(get(route, "hand_over"), "english").as_bool()
        .or_else(|| crate::developer_runtime::answer::request_english(&di::current(body)))
        .unwrap_or_else(crate::language::english);
    let mut file = get(get(route, "hand_over"), "file").as_str().map(str::to_string);
    let as_saved = route["hand_over"]["as_saved"] == true;
    let mut issue = route["hand_over"]["issue"].as_str();
    if as_saved {
        let Some(name) = file.take() else { return Ok(false) };
        let Some(folder) = root.clone() else { return Ok(false) };
        let paths = tokio::task::spawn_blocking(move || crate::chat_commands::named_sources(&folder, &name))
            .await.map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        match paths.as_slice() {
            [path] => file = Some(path.clone()),
            [] => issue = Some("missing"),
            _ => issue = Some("ambiguous"),
        }
    }
    let (text, files) = if let Some(issue) = issue {
        let text = earendel_i18n::in_language(english, || match issue {
            "receipt_or_change" => tr("Vuoi scaricare di nuovo l’ultimo allegato oppure vuoi prima cambiare il progetto?"),
            "copy_or_change" => tr("Vuoi una copia del file attuale o vuoi modificarlo prima? Per riceverlo subito, scrivi «Allegami» seguito dal percorso."),
            "need_name" => tr("Quale file del progetto vuoi scaricare? Indicami il nome o il percorso relativo."),
            "ambiguous" => tr("Più file in questo progetto hanno quel nome. Indicami il percorso relativo del file che vuoi scaricare."),
            _ => tr("Non ho trovato il file richiesto nel progetto di questa chat."),
        });
        (text.to_owned(), Vec::new())
    } else if route["hand_over"]["original"] == true {
        let mut files = Vec::new();
        for card in body[crate::chat_agent::DELIVERED_KEY]["cards"].as_array().into_iter().flatten() {
            if file.as_deref().is_some_and(|name| card["name"] != name) { continue; }
            let Some(card) = saved_file_card(card) else { continue };
            let id = card["id"].as_str().unwrap();
            let content = host.exchange("GET", &format!("/api/v1/files/{}/content", web::quote(id)), &auth_from(headers), None, 20.0).await?;
            if content.status != 200 || card["size"].as_u64().is_some_and(|size| size != content.payload.len() as u64) {
                return Ok(false);
            }
            files.push(card);
        }
        if files.is_empty() { return Ok(false); }
        let text = earendel_i18n::in_language(english, || match files.len() {
            1 => tr("Scarica l’allegato originale qui sotto."),
            _ => tr("Scarica gli allegati originali qui sotto."),
        });
        (text.to_owned(), files)
    } else {
        let Some(root) = root else { return Ok(false) };
        let folder = root.clone();
        let payload = tokio::task::spawn_blocking(move || earendel_i18n::in_language(english, || hand_over_payload(&folder, file.as_deref(), as_saved)))
            .await
            .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        let card = match &payload {
            Some((name, kind, data, _, _)) => store_file(host, headers, name, kind, data).await?,
            None => None,
        };
        let slug = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text = earendel_i18n::in_language(english, || match (&payload, &card) {
            (Some((name, _, _, count, page)), Some(_)) => {
                let what = if earendel_i18n::is_project_archive(name) {
                    archive_sentence(name, *count)
                } else {
                    earendel_i18n::trf!("Ecco `{}`, il file del progetto: scaricalo dall'allegato qui sotto", name)
                };
                match page {
                    Some(page) => earendel_i18n::trf!("{}, poi apri `{}` nel browser. {}", what, page, crate::developer_runtime::answer::open_page(&slug, page)),
                    None => format!("{what}."),
                }
            }
            (None, _) if as_saved => tr("Non ho trovato il file richiesto nel progetto di questa chat.").to_owned(),
            _ => earendel_i18n::trf!("Non riesco ad allegare il file: è nella cartella del progetto, `{}`.", root.display()),
        });
        (text, card.into_iter().collect())
    };
    if !declare_message(host, &chat_id, &message_id, headers, &text, Declare { files: Some(files), file_event: true, ..Default::default() }).await? {
        return Ok(false);
    }
    trace.finish("succeeded");
    let status = String::from_utf8(dumps(&json!({"status": true, "chat_id": chat_id, "task_ids": []}))).unwrap_or_default();
    writer.write(&reply_json(200, &status)).await?;
    Ok(true)
}

/// Whether a job refuses this chat's message: only in the job's own chat, never in another one.
pub fn blocked_by_job(chat_id: &str, job_chats: &[String]) -> bool {
    !chat_id.is_empty() && job_chats.iter().any(|c| c == chat_id)
}

/// What the chat with Heavy says while a job holds Heavy: Light answers at once instead of a long
/// wait for Heavy's slot (or nothing at all).
pub const BESIDE_A_JOB_NOTE: &str = "<earendel>Arc Heavy is working on a project right now, so Arc Light answers this message. \
Begin the answer with one short sentence in the person's language saying so (Italian: «Heavy sta lavorando a un progetto: rispondo io, con Light.»).</earendel>";

/// A chat request while a job runs: one for Heavy goes to Light with [`BESIDE_A_JOB_NOTE`]; any
/// other request is left as it is.
pub fn beside_a_job(raw: &[u8]) -> Vec<u8> {
    let Ok(mut body) = serde_json::from_slice::<Value>(raw) else { return raw.to_vec() };
    // Routing already resolved the person's cloud choice. Local slot contention does not
    // change that choice or add a note promising an answer from Arc Light to the cloud request.
    if body[crate::cloud_projects::JOB_KEY].as_str().is_some_and(|model| model.starts_with("cloud/")) {
        return raw.to_vec();
    }
    let model = body.get("model").and_then(Value::as_str).unwrap_or("");
    let Some((_, light)) = crate::chat_agent::AGENT_MODELS.iter().find(|(heavy, _)| *heavy == model) else { return raw.to_vec() };
    super::view::set_completion_model(&mut body, light);
    crate::personal_memory::add_system_note(&mut body, BESIDE_A_JOB_NOTE);
    serde_json::to_vec(&body).unwrap_or_else(|_| raw.to_vec())
}

fn dget(v: &Value, key: &str) -> Res<Value> {
    if is_dict(v) {
        Ok(get(v, key).clone())
    } else {
        Err(Fail::new("AttributeError", "object has no attribute 'get'"))
    }
}

/// The whole completion path once the verification runner let it through.
pub async fn complete_traced(host: &Arc<Host>, writer: &Writer, path: &str, headers: &Headers, raw: Vec<u8>, trace: &TraceRef) -> Res<()> {
    let admission_headers = headers;
    let mut clean = headers.clone();
    let local_handover_only = clean.remove("x-earendel-local-handover").is_some();
    let grant = clean.remove("x-earendel-project-grant");
    let expected = clean.remove("x-earendel-expected-cloud-model");
    let headers = &clean;
    let changed = crate::language::pick("Il modello o la destinazione è cambiato. Controlla il composer e invia di nuovo.", "The model or destination changed. Review the composer and send again.");
    if local_handover_only && (expected.is_none() || grant.is_some() ||
        ids_of(&raw).2.as_ref().and_then(|b| crate::chat_agent::requested_copy(&di::current(b))).is_none()) {
        return refuse(writer, 409, changed).await;
    }
    // Native commands stay on this Mac even when the composer also sent a cloud selection.
    // Revoke the signed-in owner's unused grant before the command can complete or fail.
    if let Some(token) = grant.as_ref().and_then(Value::as_str) {
        if super::learn_source::refusal(headers).is_none() && ids_of(&raw).2.as_ref().is_some_and(|body| {
            earendel_job::skill_sources::command(&super::learn_source::user_text(body)).is_some()
        }) {
            if let Some(user) = login_user(host, headers).await? {
                crate::cloud_projects::turn::cancel(&crate::cloud_gate::account_key(&user), token);
            }
        }
    }
    if super::learn_source::handle(host, writer, headers, &raw, trace).await? {
        return Ok(());
    }
    let mut approved_project = None;
    if expected.is_some() || grant.is_some() {
        let (message, _, body) = ids_of(&raw);
        let body = body.unwrap_or(Value::Null);
        let model = cloud_model(host, &body, headers).await?;
        if expected.as_ref().is_some_and(|e| e.as_str().is_none() || e.as_str() != model.as_deref()) {
            return refuse(writer, 409, changed).await;
        }
        if let (Some(token), Some(model)) = (grant.as_ref().and_then(Value::as_str), model) {
            if let Some(user) = login_user(host, headers).await? {
                let account = crate::cloud_gate::account_key(&user);
                let inputs = crate::cloud_projects::turn::has_inputs(&body);
                if let Some(root) = crate::cloud_projects::turn::routing_target(&account, &message, &model, token, &di::current(&body), inputs) {
                    approved_project = Some((model, root, account));
                }
            }
        }
    }
    if grant.is_none() && expected.is_none() && to_the_running_job(host, writer, headers, &raw, trace).await? {
        return Ok(()); // the person's message went to the job running in this chat
    }
    let approved_model = approved_project.as_ref().map(|(model, _, _)| model.as_str());
    let raw = match route_entry_for_destination(host, &raw, headers, Some(trace), grant.is_some(), approved_model, local_handover_only).await {
        Err(err) if matches!(err.kind, "RoutingCancelled" | "RoutingUnavailable") => {
            if let (Some((_, _, account)), Some(token)) = (&approved_project, grant.as_ref().and_then(Value::as_str)) {
                crate::cloud_projects::turn::cancel(account, token);
            }
            if err.kind == "RoutingUnavailable" {
                trace.finish("failed");
                return refuse(writer, 503, &err.msg).await;
            }
            trace.finish("cancelled");
            return writer.write(&reply_json(200, &json!({"status":true,"chat_id":err.msg,"task_ids":[]}).to_string())).await;
        }
        result => result?,
    };
    let (message_id, chat_id, initial) = ids_of(&raw);
    if let Some(expected) = &expected {
        if initial.as_ref().and_then(|b| b.get(crate::cloud_projects::JOB_KEY)) != Some(expected) {
            return refuse(writer, 409, changed).await;
        }
    }
    let route = initial.as_ref().map(|i| get(i, crate::chat_agent::ROUTE_KEY).clone()).unwrap_or(Value::Null);
    if local_handover_only && route["rescued"] != "hand_over" { return refuse(writer, 409, changed).await; }
    if grant.is_none() && is_dict(&route) && get(&route, "route").as_str() == Some("command") {
        // A tool run on the chat's files (M1.4), never a project job or a model reply.
        host.services.commands.dispatch(host, writer, initial.as_ref().unwrap_or(&Value::Null), headers, trace, &route).await?;
        return Ok(());
    }
    if is_dict(&route) && get(&route, "rescued").as_str() == Some("hand_over") {
        if let Some(token) = &grant {
            let Some((model, root, account)) = &approved_project else { return refuse(writer, 409, changed).await };
            let Some(body) = &initial else { return refuse(writer, 409, changed).await };
            let delivered = body[crate::chat_agent::DELIVERED_KEY]["root"].as_str().and_then(|path| std::fs::canonicalize(path).ok());
            if body[crate::cloud_projects::JOB_KEY].as_str() != Some(model) || delivered.as_ref() != Some(root)
                || !token.as_str().is_some_and(|t| crate::cloud_projects::turn::cancel(account, t)) {
                return refuse(writer, 409, changed).await;
            }
        }
        if hand_over(host, writer, initial.as_ref().unwrap_or(&Value::Null), headers, trace, &route).await? {
            return Ok(());
        }
        trace.finish("failed");
        let english = get(get(&route, "hand_over"), "english").as_bool().unwrap_or_else(crate::language::english);
        let text = earendel_i18n::in_language(english, || tr("La chat non è riuscita a salvare l’allegato. Riprova."));
        return refuse(writer, 502, text).await;
    }
    if let Some(initial) = &initial {
        if host.services.runtime.dispatch(host, writer, initial, admission_headers, trace).await? {
            return Ok(());
        }
    }
    if grant.is_some() {
        return refuse(writer, 409, changed).await;
    }
    // A job blocks only its own chat. Any other chat answers: in turn on the engine, or with Light
    // when the job holds Heavy (final25, register 181: a new chat with a CSV was refused because a
    // job of another project was running).
    let mut job_chats = Vec::new();
    let mut local_job = false;
    for turn in host.active_values() {
        if turn_busy(Some(&turn)) && turn.truthy("developer_contract") {
            job_chats.push(turn.get("chat_id").as_str().unwrap_or("").to_string());
            local_job |= crate::developer_runtime::queue::uses_local_inference(&turn.get("developer_job_model"));
        }
    }
    if blocked_by_job(&chat_id, &job_chats) {
        return refuse(writer, 409, tr("Il progetto sta lavorando. Arrestalo o attendi prima di una nuova richiesta.")).await;
    }
    let raw = if local_job { beside_a_job(&raw) } else { raw };
    let routes = host.routes();
    let initial_contract = fc::requested_file(initial.as_ref().unwrap_or(&json!({})), &routes);
    let skill = initial_contract.as_ref().is_some_and(|c| truthy(get(c, "skill_id")));
    if skill {
        let c = initial_contract.clone().unwrap_or(Value::Null);
        trace.set_skill(get(&c, "skill_id"), get(&c, "skill_version"));
        // Python's first suspension of a skill request comes after this point.
        trace.open_prefix();
        let initial_value = initial.clone().unwrap_or(Value::Null);
        let direct = get(&initial_value, "user_message");
        let native_new_chat = is_dict(direct) && truthy(get(direct, "id"));
        if truthy(get(&c, "skill_error")) || message_id.is_empty() || (chat_id.is_empty() && !native_new_chat) {
            persist_skill_rejection(host, &initial_value, headers, fc::skill_input_error(&c)).await?;
            trace.emit("error", &[("skill_reason", json!("input_invalid"))]);
            trace.finish("failed");
            return refuse(writer, 400, fc::skill_input_error(&c)).await;
        }
    }
    let raw = if skill { raw } else { file_context(host, raw, headers).await? };
    let raw = prepare_completion(host, &raw)?;
    // The person chose a cloud model for this chat: the request names it, and the engine's cloud
    // gate answers (or falls back to the local model and says why). Projects and skills never.
    let (raw, cloud_turn) = if skill { (raw, false) } else { cloud_choice(raw)? };
    if !trace.validation_run() && !skill && !cloud_turn {
        pin_chat_model(host, &raw);
    }
    if !skill && !cloud_turn {
        // The settings the next attached document will be read ahead with (prewarm.rs).
        if let Some(body) = ids_of(&raw).2 {
            // Kept under the user Open WebUI names for this login, never a claim of the token.
            let user = login_user(host, headers).await?;
            super::prewarm::remember(user.as_deref(), headers, &body);
        }
    }
    let (message_id, chat_id, body) = ids_of(&raw);
    let (images, image_bytes) = image_facts(&raw);
    let _ = (images, image_bytes);
    let contract = fc::requested_file(body.as_ref().unwrap_or(&json!({})), &routes);
    if let Some(contract) = contract.filter(truthy) {
        if !message_id.is_empty() && !chat_id.is_empty() && !turn_busy(host.active_get(&message_id).as_ref()) {
            let saved = fetch_message(host, &chat_id, &message_id, headers).await?;
            if let Some(saved) = saved.as_ref().filter(|s| truthy(s) && !fc::receipts(s).is_empty()) {
                let proof = file_proof(host, saved, &contract, headers).await?;
                let why = proof.as_ref().err().copied();
                let cards = proof.ok();
                let request = body.as_ref().map(di::current).unwrap_or_default();
                let (text, failure) = crate::developer_runtime::answer::in_request_language(&request, || {
                    let failure = tr(FILE_FAILURE);
                    let text = match &cards {
                        Some(c) if !c.is_empty() => created_text(&c[0]),
                        _ => failure.to_string(),
                    };
                    (text, failure)
                });
                let published = declare_message(
                    host,
                    &chat_id,
                    &message_id,
                    headers,
                    &text,
                    Declare { files: Some(cards.clone().unwrap_or_default()), file_event: skill, ..Default::default() },
                )
                .await?;
                if skill && !published {
                    trace.emit("error", &[("skill_reason", json!("publication_failed"))]);
                    declare_message(host, &chat_id, &message_id, headers, failure, Declare { files: Some(Vec::new()), file_event: true, ..Default::default() }).await?;
                }
                let verified = cards.as_ref().is_some_and(|c| !c.is_empty());
                trace.emit("duplicate", &[]);
                match why {
                    Some(why) => trace.emit("artifact", &[("tool", json!("write_file")), ("tool_outcome", json!("failed")), ("file_reason", json!(why))]),
                    None => trace.emit("artifact", &[("tool", json!("write_file")), ("tool_outcome", json!(if verified { "verified" } else { "failed" }))]),
                }
                trace.finish(if verified && published { "replayed" } else { "failed" });
                let answer = String::from_utf8(dumps(&json!({"status": true, "chat_id": chat_id, "task_ids": []}))).unwrap_or_default();
                writer.write(&reply_json(200, &answer)).await?;
                return Ok(());
            }
            if skill {
                if let Some(saved) = saved.filter(truthy) {
                    if truthy(get(&saved, "output")) || truthy(get(&saved, "content")) || truthy(get(&saved, "error")) {
                        trace.emit("error", &[("skill_reason", json!("interrupted"))]);
                        trace.finish("failed");
                        return refuse(writer, 409, tr("Risultato precedente non verificato. Invia una nuova richiesta esplicita.")).await;
                    }
                }
            }
        }
    }
    host.record(&step_line(0, "inoltro"));
    let body_value = body.clone().unwrap_or(Value::Null);
    let initial_contract_value = initial_contract.clone().unwrap_or(Value::Null);
    let sender = || async {
        if skill {
            let ready = skill_readiness(host, &body_value, headers).await?;
            let turn = host.active_get(&message_id);
            let turn_cancelled = turn.as_ref().is_some_and(|t| t.truthy("cancelled"));
            if !ready || turn_cancelled {
                trace.emit("error", &[("skill_reason", json!("prerequisite_unavailable"))]);
                return Ok(Exchanged { status: 409, headers: Headers::new(), payload: dumps(&json!({"detail": fc::skill_unavailable(&initial_contract_value)})) });
            }
            let now = monotonic();
            let remaining = turn.as_ref().and_then(|t| t.deadline()).unwrap_or(now) - monotonic();
            if remaining <= 0.0 {
                return Ok(Exchanged { status: 408, headers: Headers::new(), payload: dumps(&json!({"detail": tr("Questa richiesta è scaduta.")})) });
            }
            let mut dispatch_raw = raw.clone();
            if chat_id.is_empty() {
                // The native client omits chat_id on its first turn. Provision that
                // authenticated chat through the existing API before any inference/write;
                // single_forward already owns this message.
                let title = if get(&initial_contract_value, "skill_id").as_str() == Some(FRONTEND_ID) { "Prototipo frontend" } else { "Esportazione TXT" };
                let model = body_value.get("model").ok_or_else(|| Fail::new("KeyError", "'model'"))?.clone();
                let timestamp = (crate::resident_model::io::now() * 1000.0).trunc() as i64;
                let new_chat = dumps(&json!({"chat": {"title": title, "models": [model], "messages": [],
                    "history": {"currentId": null, "messages": {}}, "tags": [], "timestamp": timestamp}}));
                let ex = host.exchange("POST", "/api/v1/chats/new", headers, Some(&new_chat), remaining.min(10.0)).await?;
                let new_id = if ex.status == 200 {
                    match loads_bytes(&ex.payload) {
                        Ok(v) if is_dict(&v) => get(&v, "id").clone(),
                        _ => Value::Null,
                    }
                } else {
                    Value::Null
                };
                let Some(new_id) = new_id.as_str().filter(|i| !i.is_empty()).map(str::to_string) else {
                    return Ok(Exchanged { status: 409, headers: Headers::new(), payload: dumps(&json!({"detail": fc::skill_unavailable(&initial_contract_value)})) });
                };
                if turn_cancelled || turn.as_ref().is_some_and(|t| t.truthy("cancelled")) {
                    return Ok(Exchanged { status: 409, headers: Headers::new(), payload: dumps(&json!({"detail": fc::skill_unavailable(&initial_contract_value)})) });
                }
                if let Some(t) = &turn {
                    t.set("chat_id", json!(new_id));
                }
                let mut with_chat = body_value.as_object().cloned().unwrap_or_default();
                with_chat.insert("chat_id".into(), json!(new_id));
                dispatch_raw = dumps(&Value::Object(with_chat));
            }
            let deadline = match &turn {
                Some(t) => t.deadline().ok_or_else(|| Fail::new("KeyError", "'deadline'"))?,
                None => return Err(Fail::new("KeyError", "'deadline'")),
            };
            let remaining = deadline - monotonic();
            if remaining <= 0.0 || turn.as_ref().is_some_and(|t| t.truthy("cancelled")) {
                return Ok(Exchanged { status: 408, headers: Headers::new(), payload: dumps(&json!({"detail": tr("Questa richiesta è scaduta o annullata.")})) });
            }
            if !trace.validation_run() {
                pin_chat_model(host, &dispatch_raw);
            }
            return host.exchange("POST", path, headers, Some(&dispatch_raw), remaining).await;
        }
        host.exchange("POST", path, headers, Some(&raw), COMPLETION_TIMEOUT).await
    };
    let (result, _owned) = single_forward(host, &raw, sender, Some(headers), true, Some(trace.clone())).await?;
    host.record(&step_line(0, "accettato"));
    writer.write(&super::http::forward_response(result.status, &result.headers, &result.payload, None)?).await
}

/// Heavy cannot answer. Only an authenticated, already stored attachment can complete this turn.
async fn serve_saved_receipt(host: &Arc<Host>, writer: &Writer, body: &Value, message: &str, headers: &Headers) -> Res<bool> {
    let auth = auth_from(headers);
    let current = di::current(body);
    if auth.is_empty() || message.is_empty() || !body["chat_id"].is_string() || !body["user_message"]["parentId"].is_string()
        || headers.contains_key("x-earendel-project-grant") || headers.contains_key("x-earendel-local-handover")
        || !crate::chat_commands::attachments(body).is_ok_and(|files| files.is_empty()) {
        return Ok(false);
    }
    let cards = match branch_delivery(host, &body["chat_id"], Some(&body["user_message"]), &auth, Some(&current), Some(message)).await? {
        Some(BranchDelivery::Inline(cards)) => cards,
        Some(BranchDelivery::Project(_, receipt)) => receipt["cards"].clone(),
        None => return Ok(false),
    };
    // A minimal server-owned context permits the ordinary handover code to reuse an ID,
    // but provides neither a filesystem source nor a path to project or model admission.
    let mut trusted = json!({"id":message,"chat_id":body["chat_id"],"user_message":body["user_message"]});
    trusted[crate::chat_agent::DELIVERED_KEY] = json!({"cards":cards});
    let route = crate::chat_agent::local_handover(&mut trusted, &current, &host.routes())
        .map_err(|e| Fail::new(kind_static(&e.kind), e.message))?;
    let Some(route) = route.filter(|r| r["hand_over"]["original"] == true) else { return Ok(false) };
    let trace = host.new_trace(Some(&trusted));
    let _prefix = super::state::OpenPrefixOnDrop(trace.clone());
    let done = hand_over(host, writer, &trusted, &auth, &trace, &route).await?;
    if !done { trace.finish("failed"); }
    Ok(done)
}

/// `handle_completion`: fail closed before file/context tools, residency or provider dispatch.
pub async fn handle_completion(host: &Arc<Host>, writer: &Writer, path: &str, headers: &Headers, raw: Vec<u8>) -> Res<()> {
    // A skill being drafted after the last job yields to any new request: one model job at a time (M1.24).
    crate::developer_runtime::learn::native::yield_learning();
    crate::lessons::yield_writer();
    let (message_id, chat_id, requested) = ids_of(&raw);
    // What the person says after a delivery is that job's outcome (lessons.rs): before anything
    // else, so a correction is recorded before the job it starts.
    if let Some(body) = requested.as_ref().filter(|_| !chat_id.is_empty()) {
        let text = super::learn_source::user_text(body);
        let (host2, scripts) = (host.clone(), host.scripts.clone());
        let idle = Box::new(move || host2.idle());
        let lease = Some(host.admission.clone());
        // A job the person let stand is queued for a learned skill (lessons.rs); it is drafted by the
        // drain the next job's end starts, never ahead of the request that queued it.
        let _ = tokio::task::spawn_blocking(move || crate::lessons::person_spoke(&scripts, &chat_id, &text, idle, lease)).await;
    }
    if let Some(requested) = &requested {
        if !headers.contains_key("x-earendel-expected-cloud-model") && get(requested, "model").as_str() == Some(super::services::heavy_model_name()) && cloud_model(host, requested, headers).await?.is_none() {
            // Skipped for this Mac's memory: listed, never downloading (first start, 32 GB Mac).
            let host3 = host.clone();
            let downloads = tokio::task::spawn_blocking(move || host3.services.heavy.downloads()).await.ok().flatten();
            let mut unavailable = downloads.as_ref().and_then(crate::heavy_model::skipped_heavy_text);
            if unavailable.is_none() {
                let host2 = host.clone();
                let installed = tokio::task::spawn_blocking(move || host2.services.heavy.installed()).await.map_err(|e| Fail::new("RuntimeError", e.to_string()))??;
                if installed != json!(true) {
                    unavailable = Some(tr("Arc Heavy non disponibile. Apri Arc Heavy nell\u{2019}area modelli per scaricarlo; Light e Medium restano utilizzabili.").to_owned());
                }
            }
            if let Some(reason) = unavailable {
                if serve_saved_receipt(host, writer, requested, &message_id, headers).await? { return Ok(()); }
                return refuse(writer, 409, &reason).await;
            }
        }
    }
    let runner = &host.services.verification;
    if runner.unsafe_backend() && !runner.try_backend_stop().await? {
        return refuse(writer, 409, tr("Arresto della verifica non confermato. Riprova tra poco.")).await;
    }
    if runner.busy() {
        let mut stopped = runner.try_stop("user_activity").await?;
        if !runner.wait_task(12.0).await {
            stopped = false;
        }
        if !stopped || runner.unsafe_backend() {
            return refuse(writer, 409, tr("La verifica sta ancora arrestando il proprio lavoro. Riprova tra poco.")).await;
        }
    }
    let trace = host.new_trace(requested.as_ref());
    let skill_request = requested.as_ref().and_then(|r| fc::requested_file(r, &host.routes())).is_some_and(|c| truthy(get(&c, "skill_id")));
    {
        let host2 = host.clone();
        let trace2 = trace.clone();
        tokio::task::spawn_local(async move {
            if skill_request {
                trace2.prefix_done().await;
            }
            let model = trace2.model();
            let host3 = host2.clone();
            if let Ok(mut data) = tokio::task::spawn_blocking(move || host3.services.sampler.sample(&model)).await {
                if let Value::Object(m) = &mut data {
                    m.shift_remove("event");
                }
                let fields: Vec<(&str, Value)> = data.as_object().map(|m| m.iter().map(|(k, v)| (k.as_str(), v.clone())).collect()).unwrap_or_default();
                trace2.emit("sample", &fields);
            }
        });
    }
    let _prefix = super::state::OpenPrefixOnDrop(trace.clone());
    match complete_traced(host, writer, path, headers, raw, &trace).await {
        Ok(()) => Ok(()),
        Err(error) => {
            let timeout = error.kind == "TimeoutError";
            trace.emit("error", &[("error", json!(if timeout { "timeout" } else { "upstream" }))]);
            trace.finish(if timeout { "timed_out" } else { "failed" });
            Err(error)
        }
    }
}

/// `lock` re-exported for the tests.
pub fn locked<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock(m)
}

/// `view` re-exported for the tests.
pub use view::visible as _visible;

#[cfg(test)]
mod beside_a_job_tests {
    use super::*;

    /// final25, register 181: a new chat (a CSV and an analysis question) got "Il progetto sta
    /// lavorando" because a job of another project held Heavy. Only the job's own chat is refused;
    /// another chat for Heavy goes to Light and says why; a chat for Light or Medium is untouched.
    #[test]
    fn a_job_refuses_only_its_own_chat_and_a_heavy_chat_beside_it_goes_to_light() {
        let jobs = vec!["chat-del-job".to_string()];
        assert!(blocked_by_job("chat-del-job", &jobs));
        assert!(!blocked_by_job("chat-nuova", &jobs), "another chat is never refused");
        assert!(!blocked_by_job("", &jobs), "a new chat without id yet is not the job's");
        assert!(!blocked_by_job("chat-del-job", &[]), "no job, no refusal");

        let mut heavy = json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "system", "content": "Arc."}, {"role": "user", "content": "Dammi le somme per anno"}]});
        heavy["message_ids"] = json!([{"model_id":heavy["model"],"message_id":"reply"}]);
        let mut cloud = heavy.clone();
        cloud[crate::cloud_projects::JOB_KEY] = json!("cloud/chatgpt/test-model");
        let cloud = serde_json::to_vec(&cloud).unwrap();
        assert_eq!(beside_a_job(&cloud), cloud, "a cloud turn never promises a local model");
        let sent: Value = serde_json::from_slice(&beside_a_job(&serde_json::to_vec(&heavy).unwrap())).unwrap();
        assert_eq!(sent["model"], json!("qwen3.5:9b"));
        assert_eq!(sent["message_ids"][0]["model_id"], sent["model"]);
        let system = sent["messages"][0]["content"].as_str().unwrap();
        assert!(system.starts_with("Arc.\n") && system.contains("Heavy sta lavorando a un progetto"), "{system}");
        assert_eq!(sent["messages"][1], heavy["messages"][1]);
        for model in ["qwen3.5:9b", "qwen3.8:27b"] {
            let other = serde_json::to_vec(&json!({"model": model, "messages": [{"role": "user", "content": "x"}]})).unwrap();
            assert_eq!(beside_a_job(&other), other, "{model} is not held by the job");
        }
    }
}

#[cfg(test)]
mod cloud_composer_tests {
    use super::*;
    use crate::task_loop::{services::{DeveloperRuntime, RouteModel}, state::{LocalFuture, TurnRef}, testing};

    struct ProjectOnly { approved: bool }
    impl RouteModel for ProjectOnly {
        fn route_request(&self, _: &Host, body: &mut Value, project: bool, _: Option<&Value>) -> Res<Option<Value>> {
            assert_eq!(body[crate::chat_agent::CLOUD_KEY].as_str() == Some(crate::chat_agent::APPROVED_PROJECT), self.approved);
            assert!(project, "a project preview must carry the Project destination through routing");
            Ok(None)
        }
    }

    struct AdmissionFixture { clarify: bool, token: String }
    impl DeveloperRuntime for AdmissionFixture {
        fn pending_clarification<'a>(&'a self, _: &'a Arc<Host>, body: &'a Value, headers: &'a Headers) -> LocalFuture<'a, Res<Option<Value>>> {
            assert_eq!(body[crate::cloud_projects::JOB_KEY], "cloud/chatgpt/test");
            assert!(!headers.contains_key("x-earendel-project-grant"));
            assert!(!headers.contains_key("x-earendel-expected-cloud-model"));
            Box::pin(async move { Ok(self.clarify.then(|| json!({"runtime":"python","request":"make a tool","workspace_slug":"prior-project"}))) })
        }
        fn dispatch<'a>(&'a self, _: &'a Arc<Host>, _: &'a Writer, body: &'a Value, headers: &'a Headers, _: &'a TraceRef) -> LocalFuture<'a, Res<bool>> {
            assert_eq!(body[crate::cloud_projects::JOB_KEY], "cloud/chatgpt/test");
            if self.clarify && body["user_message"]["content"] == "Summarize" {
                assert_eq!(body[crate::chat_agent::ROUTE_KEY]["source"], "clarification");
                assert_eq!(body[crate::chat_agent::ROUTE_KEY]["clarification_workspace"], "prior-project");
            } else {
                assert!(body[crate::chat_agent::ROUTE_KEY]["clarifies"].is_null());
            }
            assert_eq!(headers["x-earendel-project-grant"], self.token);
            assert!(body.get(crate::chat_agent::CLOUD_KEY).is_none());
            assert_eq!(headers["x-earendel-expected-cloud-model"], "cloud/chatgpt/test");
            Box::pin(async { Ok(true) })
        }
        fn stop_owned<'a>(&'a self, _: &'a Arc<Host>, _: &'a TurnRef) -> LocalFuture<'a, Res<bool>> { Box::pin(async { Ok(false) }) }
    }

    #[test]
    fn only_admission_sees_the_grant_and_clarification_keeps_the_verified_model() {
        for (clarify, text) in [(false, "Summarize"), (true, "Summarize"), (true, "crea un nuovo gioco")] {
            let path = testing::scratch("composer-scope");
            let mut services = testing::quiet_services();
            services.route_model = Box::new(ProjectOnly { approved: false });
            services.runtime = Box::new(AdmissionFixture { clarify, token: "for-this-turn".into() });
            let (host, calls) = testing::host_with(&path, services, Box::new(|_| testing::ok(404, b"{}")));
            let body = json!({"model":"cloud/chatgpt/test","earendel_cloud_job":"cloud/forged/model","id":"a1","chat_id":"c1",
                "messages":[{"role":"user","content":text}],"user_message":{"id":"user","role":"user","content":text,"parentId":"prior"}});
            let headers = view::header_map("POST / HTTP/1.1\r\nAuthorization: Bearer test\r\nX-Earendel-Project-Grant: for-this-turn\r\nX-Earendel-Expected-Cloud-Model: cloud/chatgpt/test\r\n");
            let trace = host.new_trace(Some(&body));
            testing::run(&host, complete_traced(&host, &Writer::buffer(), "/api/chat/completions", &headers, dumps(&body), &trace)).unwrap();
            if !clarify { assert!(!lock(&calls).is_empty(), "exercise the local metadata lookup"); }
            assert!(lock(&calls).iter().all(|c| !c.headers.contains_key("x-earendel-project-grant") && !c.headers.contains_key("x-earendel-expected-cloud-model")));
            std::fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn only_a_grant_bound_to_this_user_message_model_and_text_skips_local_project_routing() {
        use crate::cloud_projects::turn::{issue, Scope};
        let model = "cloud/chatgpt/test";
        let text = "Prepare the monthly reports";
        let dir = testing::scratch("routing-grant");
        let account = crate::cloud_gate::account_key("owner");
        let owner = dir.join(&account);
        std::fs::create_dir(&owner).unwrap();
        let token = issue(&account, "reply", &owner.join("reports"), model, Scope::New, false, text).unwrap();
        for (user, message, submitted, approved) in [
            ("owner", "reply", text, true), ("other", "reply", text, false),
            ("owner", "new-reply", text, false), ("owner", "reply", "Write a different report", false),
        ] {
            let mut services = testing::quiet_services();
            services.route_model = Box::new(ProjectOnly { approved });
            services.runtime = Box::new(AdmissionFixture { clarify: false, token: token.clone() });
            let (host, calls) = testing::host_with(&dir, services, Box::new(move |call| match call.path.as_str() {
                "/api/v1/auths/" => testing::ok(200, &dumps(&json!({"id":user}))),
                _ => testing::ok(404, b"{}"),
            }));
            let body = json!({"model":model, "id":message,"chat_id":"c1",crate::chat_agent::CLOUD_KEY:"approved_project",
                "messages":[{"role":"user","content":submitted}], "user_message":{"role":"user","id":"u","content":submitted,"parentId":"prior"}});
            let mut headers = view::header_map("POST / HTTP/1.1\r\nAuthorization: Bearer test\r\n");
            headers.insert("x-earendel-project-grant".into(), json!(token));
            headers.insert("x-earendel-expected-cloud-model".into(), json!(model));
            let trace = host.new_trace(Some(&body));
            testing::run(&host, complete_traced(&host, &Writer::buffer(), "/api/chat/completions", &headers, dumps(&body), &trace)).unwrap();
            assert!(lock(&calls).iter().all(|c| !c.headers.contains_key("x-earendel-project-grant") && !c.path.contains("completions")));
        }
        assert!(crate::cloud_projects::turn::target(&account, "reply", model, &token, text).is_ok(), "routing never consumes the grant");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn local_handover_preview_cannot_fall_back_to_a_cloud_or_project_turn() {
        let dir = testing::scratch("local-only-destination");
        for text in ["Edit game.py and attach it.", "I want to inspect game.py. Please attach it unchanged."] {
            let model = "cloud/chatgpt/test";
            let mut services = testing::quiet_services();
            // The classifier and project dispatch would panic on this grant-less request.
            services.route_model = Box::new(ProjectOnly { approved: true });
            services.runtime = Box::new(AdmissionFixture { clarify: false, token: String::new() });
            let (host, calls) = testing::host_with(&dir, services, Box::new(|call| match call.path.as_str() {
                "/api/v1/auths/" => testing::ok(200, br#"{"id":"owner"}"#),
                _ => testing::ok(404, b"{}"),
            }));
            let body = json!({"model":model, "id":"a","chat_id":"gone",
                "messages":[{"role":"user","content":text}],"user_message":{"role":"user","id":"u","content":text,"parentId":"p"}});
            let mut headers = view::header_map("POST / HTTP/1.1\r\nAuthorization: Bearer test\r\n");
            headers.insert("x-earendel-expected-cloud-model".into(), json!(model));
            headers.insert("x-earendel-local-handover".into(), json!("1"));
            let trace = host.new_trace(Some(&body));
            let writer = Writer::buffer();
            let response = testing::run(&host, async {
                complete_traced(&host, &writer, "/api/chat/completions", &headers, dumps(&body), &trace).await.unwrap();
                writer.written().await
            });
            assert!(String::from_utf8_lossy(&response).contains("409"), "{text}");
            assert!(lock(&calls).iter().all(|c| !c.path.contains("completions") && !c.headers.contains_key("x-earendel-local-handover")));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ongoing_cloud_job_does_not_absorb_a_separate_chat_message() {
        let path = testing::scratch("composer-ongoing-cloud");
        let (host, _) = testing::host_with(&path, testing::quiet_services(), Box::new(|_| panic!("no upstream calls")));
        let job = crate::task_loop::state::Turn::new(json!({"chat_id":"chat","message_id":"job","developer_contract":{"runtime":"python"},
            "developer_job_model":"cloud/chatgpt/test","pending_forward":true}), true);
        host.active_set("job", job.clone());
        let body = json!({"chat_id":"chat","id":"other","user_message":{"role":"user","content":"new message"}});
        let trace = host.new_trace(Some(&body));
        let out = Writer::buffer();
        testing::run(&host, async {
            assert!(to_the_running_job(&host, &out, &view::header_map("POST / HTTP/1.1\r\nAuthorization: Bearer test\r\n"), &dumps(&body), &trace).await.unwrap());
            assert!(String::from_utf8_lossy(&out.written().await).contains("409"));
            assert!(lock(&job.correction_ids).is_empty());
        });
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn routed_native_model_survives_a_permanent_chat_id_and_a_nonroot_parent() {
        let body = json!({"model":"arc","chat_id":"permanent","parent_id":"prior","earendel_cloud_job":"cloud/chatgpt/test",
            "message_ids":[{"model_id":"arc","message_id":"reply"}]});
        let (raw, cloud) = cloud_choice(dumps(&body)).unwrap();
        let body = loads_utf8(&raw).unwrap();
        assert!(cloud);
        assert_eq!(body["model"], "cloud/chatgpt/test");
        assert_eq!(body["message_ids"][0]["model_id"], body["model"]);
    }
}
