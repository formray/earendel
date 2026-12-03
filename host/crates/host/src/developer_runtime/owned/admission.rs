//! Admission of a local project, from the authenticated chat to the registered worker.

use super::{continued_contract, interrupted_notes, project_runtimes, unpack_pair};
use crate::chat_agent::support::monotonic;
use crate::developer_runtime::{job_chat_title, kw, py, s, uuid4, uuid4_hex, Rt, RtErr, PREFERENCES_FILE, R};
use crate::language::{tr, trf};
use earendel_core::{developer_context::pyobj, developer_contract::Field, developer_intent as di};
use earendel_job::jobs_py as jp;
use pycompat::json::Dumps;
use serde_json::{json, Map, Value};
use std::ops::ControlFlow;
use std::path::Path;

struct Admission<'a> {
    lp: &'a Value,
    writer: &'a Value,
    body: &'a Value,
    auth: &'a Value,
    trace: &'a Value,
    turn: &'a Value,
    message_id: &'a Value,
    direct: &'a Value,
}

struct AdmissionChat {
    chat_id: Value,
    user: Value,
    user_key: String,
    json_headers: Value,
    path: String,
    saved: Value,
}

struct ProjectBinding {
    slug: Value,
    root: String,
    contract: Value,
}

/// Remove stopped instructions from the executable branch. The saved chat still contains
/// every message and other branches. Keep the assistant ID, which is the child's parent.
fn context_after_stops(body: &Value, chat: &AdmissionChat) -> Option<Value> {
    let rows = body["messages"].as_array()?;
    let saved = &chat.saved["history"]["messages"];
    let mut filtered: Option<Value> = None;
    for (index, row) in rows.iter().enumerate() {
        let Some(id) = row["id"].as_str().filter(|_| row["role"] == "assistant") else { continue };
        let reply = &saved[id];
        let unanswered = reply["role"] == "assistant" && reply["content"].as_str().is_some_and(|s| s.trim().is_empty())
            && reply["files"].as_array().is_none_or(Vec::is_empty) && reply["output"].as_array().is_none_or(Vec::is_empty);
        // Open WebUI can save the empty answer before the delayed Stop notice is written.
        if !unanswered && !crate::task_loop::completion::stopped_before_answer(reply) { continue; }
        let Some(parent) = reply["parentId"].as_str() else { continue };
        if saved[parent]["role"] != "user" || row["parentId"] != parent { continue; }
        if chat.user["parentId"] == id && chat.user["content"].as_str().is_some_and(crate::chat_agent::explicitly_resumes_work) {
            continue;
        }
        let out = filtered.get_or_insert_with(|| body.clone());
        out["messages"][index]["parentId"] = saved[parent]["parentId"].clone();
    }
    filtered
}

/// Chat history is updated in place only for ordinary JSON objects. A bridge tag
/// (also a tagged dictionary) retains the legacy setdefault error at this boundary.
fn saved_chat_object(value: &mut Value) -> R<&mut Map<String, Value>> {
    match (pyobj::kind(value).is_none(), value) {
        (true, Value::Object(map)) => Ok(map),
        (_, other) => Err(RtErr::raise("AttributeError", format!("'{}' object has no attribute 'setdefault'", py::type_name(other)))),
    }
}

fn validate_saved_branch(saved: &mut Value, user_key: &str, user: &Value, message_id: &Value) -> R<()> {
    let history = saved_chat_object(saved)?.entry("history").or_insert_with(|| json!({}));
    let messages = saved_chat_object(history)?.entry("messages").or_insert_with(|| json!({}));
    let messages = saved_chat_object(messages)?;
    let existing_user = messages.get(user_key).unwrap_or(&Value::Null);
    if !existing_user.is_null() {
        let mismatch = !py::is_dict(existing_user) || {
            let mut differs = false;
            for key in ["role", "content", "parentId"] {
                if !py::eq(&py::dget(existing_user, key)?, &py::dget(user, key)?) {
                    differs = true;
                    break;
                }
            }
            differs
        };
        if mismatch {
            return Err(RtErr::value("developer_turn_mismatch"));
        }
    }
    py::hashable(message_id)?;
    let existing_reply = message_id.as_str().and_then(|id| messages.get(id)).unwrap_or(&Value::Null);
    if !existing_reply.is_null()
        && (!py::is_dict(existing_reply)
            || py::dget(existing_reply, "role")? != json!("assistant")
            || !py::eq(&py::dget(existing_reply, "parentId")?, &py::ditem(user, "id")?))
    {
        return Err(RtErr::value("developer_turn_mismatch"));
    }
    let user_parent = py::dget(user, "parentId")?;
    if !user_parent.is_null()
        && (user_parent.as_str().is_none_or(|id| !messages.contains_key(id)) || py::eq(&user_parent, &py::ditem(user, "id")?))
    {
        return Err(RtErr::value("developer_parent_unavailable"));
    }
    Ok(())
}

/// Keep the first occurrence of each saved string ID in order, then add the current reply.
fn reply_children(existing_user: &Value, message_id: &Value) -> Vec<Value> {
    let ids = py::DictRef::from_value(existing_user).and_then(|fields| fields.get("childrenIds")).and_then(jp::items);
    let mut seen = std::collections::HashSet::new();
    let mut children = Vec::new();
    for id in ids.into_iter().flatten().filter_map(Value::as_str) {
        if seen.insert(id) {
            children.push(Value::String(id.to_owned()));
        }
    }
    if message_id.as_str().is_none_or(|id| !seen.contains(id)) {
        children.push(message_id.clone());
    }
    children
}

impl<'e> Rt<'e> {
    /// `_admit(...)`.
    #[allow(clippy::too_many_arguments)]
    pub fn admit(
        &self,
        lp: &Value,
        writer: &Value,
        body: &Value,
        headers: &Value,
        trace: &Value,
        contract: &Value,
        auth: &Value,
        window: &Value,
        message_id: &Value,
        direct: &Value,
        turn: &Value,
    ) -> R<bool> {
        if let Some(g) = self.global("_admit") {
            let args = vec![
                lp.clone(),
                writer.clone(),
                body.clone(),
                headers.clone(),
                trace.clone(),
                contract.clone(),
                auth.clone(),
                window.clone(),
                message_id.clone(),
                direct.clone(),
                turn.clone(),
            ];
            return Ok(py::truthy(&self.awaited(&g, None, args, Map::new())?));
        }
        // A chat set to a cloud model in the selector names it in `model`; the host marked it
        // (cloud_projects::JOB_KEY). Everything here runs as for Arc's own model, and only the job's
        // model is decided, with the project's consent, once the project is known.
        let local_body;
        let body = match self.cloud_body(lp, body)? {
            Some(b) => {
                local_body = b;
                &local_body
            }
            None => body,
        };
        let request = Admission { lp, writer, body, auth, trace, turn, message_id, direct };
        let user_id = match self.admission_account(&request)? {
            ControlFlow::Break(answer) => return Ok(answer),
            ControlFlow::Continue(user_id) => user_id,
        };
        let (owner, records) = self.admission_directories(&user_id)?;
        let rea = self.is_rea(contract)?;
        if rea && self.has_unconfirmed_cleanup(&records)? {
            return self.respond(
                lp,
                writer,
                409,
                &json!({"reason": "cleanup_unconfirmed", "detail":
                    tr("La chiusura di una precedente analisi non è confermata. Usa Stop se il lavoro è ancora visibile; dopo un riavvio serve una verifica delle risorse registrate prima di riprendere.")}),
            );
        }
        let record = py::join(&records, &format!("{}.json", py::sha_text(message_id)?));
        if Path::new(&record).is_symlink() {
            return Err(RtErr::value("unsafe_job_record"));
        }
        let identity = json!({"request_sha256": py::ditem(contract, Field::RequestSha256.name())?, "model": py::ditem(body, "model")?, "window": window});
        if Path::new(&record).exists() {
            return self.replay(lp, writer, body, &record, &identity, auth, message_id, direct, turn);
        }
        let account = crate::cloud_gate::account_key(user_id.as_str().unwrap_or(""));
        let message = message_id.as_str().unwrap_or("");
        let text = di::current(body);
        let token = headers["x-earendel-project-grant"].as_str();
        let cloud = body[crate::cloud_projects::JOB_KEY].as_str();
        let expected = headers["x-earendel-expected-cloud-model"].as_str();
        let refuse = |why: &str| self.respond(lp, writer, 409, &json!({"reason":"cloud_project_not_admitted","detail":why}));
        if (expected.is_some() && expected != cloud) || (token.is_some() && cloud.is_none()) || (rea && cloud.is_some()) {
            return refuse(crate::language::pick("Il modello scelto non è disponibile per questo lavoro.", "The selected model is unavailable for this job."));
        }
        if token.is_none() && expected.is_some() {
            return refuse(crate::language::pick("Controlla la destinazione del progetto prima di inviare.", "Review the project destination before sending."));
        }
        let target = match (token, cloud) {
            (Some(token), Some(model)) => match crate::cloud_projects::turn::target(&account, message, model, token, &text) {
                Ok(target) if target.parent() == Some(Path::new(&owner)) => Some(target),
                Ok(_) => return refuse(crate::language::pick("La cartella del progetto è cambiata.", "The project folder changed.")),
                Err(why) => return refuse(&why),
            },
            _ => None,
        };
        let chat = self.load_admission_chat(&request, contract)?;
        let slug = target.as_deref().and_then(Path::file_name).and_then(|s| s.to_str());
        if token.is_some() && body[crate::chat_agent::ROUTE_KEY]["clarifies"].is_string()
            && body[crate::chat_agent::ROUTE_KEY]["clarification_workspace"].as_str() != slug {
            return refuse(crate::language::pick("Il chiarimento appartiene a un altro progetto. Ricontrolla la cartella.", "The clarification belongs to another project. Review the folder."));
        }
        // A Stop can finish after active_context loaded the branch. Reconcile under
        // the admission lock, preserving the send's original identity for idempotent retries.
        let filtered_body = if rea { None } else { context_after_stops(body, &chat) };
        let filtered = filtered_body.as_ref().map(|b| self.project_request(b)).transpose()?;
        if filtered.as_ref().is_some_and(Value::is_null) { return Ok(false); }
        let project = self.bind_admission_project(&request, filtered.as_ref().unwrap_or(contract), &owner, &records, &chat, rea, slug)?;
        self.set(turn, "developer_request_contract", contract.clone())?;
        let mut reservation = None;
        if let Some(model) = cloud {
            let root = Path::new(&project.root);
            let fresh = !root.exists();
            let inputs = body["earendel_cloud_turn_had_inputs"] == true || crate::cloud_projects::turn::has_inputs(body) || project.contract[Field::NeedsMigration.name()] == true;
            if body[crate::at_references::KEY]["root"].as_str().is_some_and(|p| Path::new(p) != root) {
                return refuse(crate::language::pick("I file indicati appartengono a un altro progetto.", "The referenced files belong to another project."));
            }
            let turns = crate::arc_settings::ArcSettings::current().max_turns.max(1) as u64;
            let decision = match crate::cloud_projects::turn::admit(&account, message, root, model, token, inputs, &text, turns, &|v| self.env.cloud_project_hold(v)) {
                Ok(d) => d,
                Err(why) => return refuse(&why),
            };
            reservation = crate::cloud_projects::CloudHold::new(decision.hold);
            self.set(turn, "developer_job_model", json!(decision.model))?;
            self.set(turn, "developer_cloud_note", json!(decision.note))?;
            self.set(turn, "developer_routing_note", json!(trf!("Modello assegnato nel cloud: {}.", model.rsplit('/').next().unwrap_or(model))))?;
            if fresh {
                use std::os::unix::fs::DirBuilderExt;
                if std::fs::DirBuilder::new().mode(0o700).create(root).is_err() {
                    return refuse(crate::language::pick("La cartella del progetto è cambiata. Controlla la destinazione prima di inviare.", "The project folder changed. Review the destination before sending."));
                }
            }
        }
        let workspace = match self.prepare_admission_workspace(&request, &project, &owner, &user_id, rea)? {
            ControlFlow::Break(answer) => return Ok(answer),
            ControlFlow::Continue(workspace) => workspace,
        };
        let chat_id = self.save_admission_chat(&request, chat)?;
        self.start_admitted_job(&request, &project.contract, &records, &record, identity, chat_id, workspace, rea, reservation)
    }

    fn admission_account(&self, request: &Admission) -> R<ControlFlow<bool, Value>> {
        let &Admission { lp, writer, body, auth, .. } = request;
        let (status, raw) = self.exchange(lp, "GET", "/api/v1/auths/", auth, None, Some(3.0))?;
        let user_id = if py::eq(&status, &json!(200)) {
            match py::loads(&raw) {
                Ok(v) => py::dget(&v, "id")?,
                Err(e) if e.is("ValueError") => Value::Null,
                Err(e) => return Err(e),
            }
        } else {
            Value::Null
        };
        if !py::is_str(&user_id) || !py::contains(&self.chat_models(lp)?, &py::dget(body, "model")?)? {
            return self.respond(lp, writer, 403, &json!({"detail": tr("Utente o modello locale non disponibile.")})).map(ControlFlow::Break);
        }
        let (status, tasks) = self.exchange(lp, "GET", "/api/tasks", auth, None, Some(3.0))?;
        if !py::eq(&status, &json!(200)) || !py::eq(&py::dget(&py::loads(&tasks)?, "tasks")?, &json!([])) {
            return self.respond(lp, writer, 409, &json!({"detail": tr("Il modello sta già lavorando. Attendi il risultato prima del progetto.")})).map(ControlFlow::Break);
        }
        Ok(ControlFlow::Continue(user_id))
    }

    fn admission_directories(&self, user_id: &Value) -> R<(String, String)> {
        let base = self.projects_base()?;
        if Path::new(&base).ancestors().any(Path::is_symlink) {
            return Err(RtErr::value("unsafe_project_directory"));
        }
        py::mkdir(&base, 0o700, true)?;
        let owner = py::join(&base, &py::sha_text(user_id)?[..24]);
        if Path::new(&owner).is_symlink() {
            return Err(RtErr::value("unsafe_project_directory"));
        }
        py::mkdir(&owner, 0o700, false)?;
        let records = py::join(&owner, ".earendel-jobs");
        if Path::new(&records).is_symlink() {
            return Err(RtErr::value("unsafe_job_directory"));
        }
        py::mkdir(&records, 0o700, false)?;
        Ok((owner, records))
    }

    fn has_unconfirmed_cleanup(&self, records: &str) -> R<bool> {
        // A failed ownership cleanup survives backend restart. Never admit a new analysis
        // merely because its former coroutine/CLI disappeared.
        for stale in py::glob_json(records)? {
            if Path::new(&stale).is_symlink() {
                return Err(RtErr::value("unsafe_job_record"));
            }
            if py::size(&stale)? > 1024 * 1024 {
                continue;
            }
            let value = py::loads_file(&py::read_bytes(&stale)?)?;
            if py::dget(&value, "capability")? == json!("rea.static.feature") && py::dget(&value, "cleanup_unconfirmed")? == json!(true) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn load_admission_chat(&self, request: &Admission, contract: &Value) -> R<AdmissionChat> {
        let &Admission { lp, body, auth, direct, turn, message_id, .. } = request;
        let chat_id = py::dget(body, "chat_id")?;
        let mut chat_id = if py::truthy(&chat_id) { chat_id } else { s("") };
        let user = if py::is_dict(direct) {
            direct.clone()
        } else {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            json!({"id": uuid4(), "role": "user", "content": py::ditem(contract, Field::Request.name())?, "parentId": null, "timestamp": now})
        };
        let user_id_value = py::dget(&user, "id")?;
        if !py::is_str(&user_id_value)
            || !py::truthy(&py::ditem(&user, "id")?)
            || py::dget(&user, "role")? != json!("user")
            || !py::is_str(&py::dget(&user, "content")?)
        {
            return Err(RtErr::value("developer_user_invalid"));
        }
        let user_key = user_id_value.as_str().unwrap_or("").to_string();
        let json_headers = self.headers_with(auth, &[("content-type", "application/json")])?;
        if !py::truthy(&chat_id) {
            let mut messages = Map::new();
            messages.insert(user_key.clone(), user.clone());
            let request = py::dget(&user, "content")?;
            let title = crate::chat_commands::titled(request.as_str().unwrap_or(""), tr("Progetto locale"));
            let selected = body[crate::cloud_projects::JOB_KEY].as_str().map(|id| json!(id)).unwrap_or(py::ditem(body, "model")?);
            let chat = json!({"title": title, "models": [selected], "messages": [],
                              "history": {"currentId": user_key, "messages": messages}, "tags": []});
            let request = py::dumps(&json!({"chat": chat}), &Dumps::default())?.into_bytes();
            let (status, raw) = self.exchange(lp, "POST", "/api/v1/chats/new", &json_headers, Some(request), None)?;
            chat_id = if py::eq(&status, &json!(200)) { py::dget(&py::loads(&raw)?, "id")? } else { Value::Null };
            if !py::truthy(&chat_id) {
                return Err(RtErr::value("project_chat_unavailable"));
            }
            self.set(turn, "chat_id", chat_id.clone())?;
        }
        let path = format!("/api/v1/chats/{}", py::quote(&chat_id)?);
        let (status, raw) = self.exchange(lp, "GET", &path, auth, None, None)?;
        if !py::eq(&status, &json!(200)) {
            return Err(RtErr::value("project_chat_unavailable"));
        }
        let mut saved = py::ditem(&py::loads(&raw)?, "chat")?;
        validate_saved_branch(&mut saved, &user_key, &user, message_id)?;
        Ok(AdmissionChat { chat_id, user, user_key, json_headers, path, saved })
    }

    fn bind_admission_project(&self, request: &Admission, contract: &Value, owner: &str, records: &str, chat: &AdmissionChat, rea: bool, approved_slug: Option<&str>) -> R<ProjectBinding> {
        let &Admission { body, message_id, turn, .. } = request;
        let AdmissionChat { chat_id, saved, user, .. } = chat;
        // An explicit current name selects an owned project. Otherwise only a host receipt on
        // this saved branch can select a previous workspace.
        let content = py::ditem(user, "content")?;
        let current = self.project_request(&json!({"user_message": content}))?;
        let current = if py::truthy(&current) { current } else { json!({}) };
        // A development message in a chat that already has a project continues it unless it asks
        // for a new program; the host receipt on the branch, not the router's memory, says which.
        let previous = if !rea
            && (self.project_continuation(&content)?
                || py::truthy(&self.get(&current, Field::ProjectSlug.name())?)
                || py::truthy(&self.get(contract, Field::Continues.name())?)
                || !content.as_str().is_some_and(di::asks_for_new_program))
        {
            self.ancestor_project(&py::path_value(records), chat_id, &saved["history"]["messages"], user)?
        } else {
            Value::Null
        };
        let previous_or = if py::truthy(&previous) { previous.clone() } else { json!({}) };
        let mut slug = match approved_slug { Some(slug) => json!(slug), None => self.get(&current, Field::ProjectSlug.name())? };
        if !py::truthy(&slug) {
            slug = self.get(&previous_or, "workspace_slug")?;
        }
        if !py::truthy(&slug) {
            slug = self.get(contract, Field::ProjectSlug.name())?;
        }
        if !py::truthy(&slug) {
            slug = Value::String(format!("progetto-{}", &py::sha_text(message_id)?[..12]));
        }
        self.set(turn, "chat_id", chat_id.clone())?;
        let receipt_binding = json!({"workspace_slug": slug, "user_message_id": py::ditem(user, "id")?, "assistant_message_id": message_id,
                                     "user_message_sha256": py::sha_text(&content)?, "user_parent_id": py::dget(user, "parentId")?});
        self.set(turn, "developer_receipt", receipt_binding)?;
        let support = if py::truthy(&previous) && py::eq(&py::ditem(&previous, "workspace_slug")?, &slug) {
            self.get(&previous_or, "host_support")?
        } else {
            Value::Null
        };
        self.set(turn, "developer_host_support", support)?;
        // A live preview cannot race the next admitted source write/check. The host stops only
        // previews of this authenticated account's controlled copy.
        let slug_text = match slug.as_str() {
            Some(text) => text.to_string(),
            None => return Err(RtErr::raise("TypeError", format!("unsupported operand type(s) for /: 'PosixPath' and '{}'", py::type_name(&slug)))),
        };
        let root = py::join(owner, &slug_text);
        if !rea { self.set(turn, "developer_project_root", s(&root))?; }
        let reopened = !rea
            && ((py::truthy(&previous) && py::eq(&py::ditem(&previous, "workspace_slug")?, &slug))
                || (py::truthy(&self.get(&current, Field::ProjectSlug.name())?) && !project_runtimes(&root).is_empty()));
        let mut admitted = contract.clone();
        if reopened { admitted = continued_contract(admitted, &root); }
        if reopened && previous["workspace_slug"] == slug && previous["unfinished"].is_object() {
            let unfinished = &previous["unfinished"];
            let current_text = di::text(&content);
            let stopped = unfinished["state"] == "cancelled" && unfinished["reason"] != "window_closed";
            let (request, context) = if stopped && !crate::chat_agent::explicitly_resumes_work(&current_text) {
                // Keep the bound workspace. Only the authenticated new message gives instructions
                // after Stop, even if the router assembled a brief from earlier chat turns.
                (Some(current_text), None)
            } else {
                let path = Path::new(&root);
                let (brief, plan) = interrupted_notes(path, chat_id, &previous)
                    .unwrap_or_else(|| (unfinished["request"].as_str().unwrap_or("").to_owned(), Value::Null));
                let ending = crate::task_loop::recall::project_ending(unfinished["state"].as_str().unwrap_or(""), unfinished["reason"].as_str().unwrap_or(""));
                let context = json!({"ending":ending,"files":crate::task_loop::recall::project_entries(path),"last_plan":plan});
                let request = admitted[Field::Request.name()].as_str().unwrap_or("");
                let combined = (!brief.is_empty() && !request.starts_with(&brief)).then(|| format!("{brief}{}{request}", di::follow_label()));
                (combined, Some(context))
            };
            if let Some(request) = request {
                let mut next = di::routed_contract(&request, &body[crate::chat_agent::ROUTE_KEY]);
                if let Some(thinking) = contract.get(Field::Thinking.name()) { next[Field::Thinking.name()] = thinking.clone(); }
                admitted = continued_contract(next, &root);
            }
            if let Some(context) = context { admitted[Field::ResumeContext.name()] = context; }
        }
        // Both the admission check and the worker construct a job. Give both the same contract.
        admitted["assistant_message_id"] = message_id.clone();
        self.set(turn, "developer_contract", admitted.clone())?;
        Ok(ProjectBinding { slug, root, contract: admitted })
    }

    fn prepare_admission_workspace(&self, request: &Admission, project: &ProjectBinding, owner: &str, user_id: &Value, rea: bool) -> R<ControlFlow<bool, Value>> {
        let &Admission { lp, writer, turn, body, .. } = request;
        let ProjectBinding { root, contract, slug } = project;
        let mut workspace = Value::Null;
        if !rea {
            self.env.sessions_stop_project(root)?;
            workspace = self.env.workspace(root)?;
        }
        if self.get(contract, Field::NeedsMigration.name())? == json!(true) {
            let selected = match self.env.sessions_migration_binding(user_id, slug) {
                Ok(v) if v.is_null() => Err(RtErr::value("copied_data_selection_required")),
                other => other,
            };
            let selected = match selected {
                Ok(v) => v,
                Err(e) if e.caught() => {
                    return self.respond(lp, writer, 400, &json!({"detail":
                        tr("Seleziona una copia SQLite chiusa in Progetti locali → Copia database prima di chiedere la migrazione.")})).map(ControlFlow::Break);
                }
                Err(e) => return Err(e),
            };
            self.set(turn, "developer_selected_data", selected)?;
        }
        if rea {
            // An analysis can only bind an imported, owner-authenticated project. _project checks
            // the receipt. It never creates a target from a model slug.
            let bound = (|| -> R<Value> {
                let pair = self.env.sessions_project(user_id, slug)?;
                let (ws, imported) = unpack_pair(&pair)?;
                workspace = ws;
                self.set(turn, "rea_import_receipt", self.item(&imported, "import_receipt")?)?;
                Ok(Value::Null)
            })();
            match bound {
                Ok(_) => {}
                Err(e) if e.caught() => {
                    return self.respond(lp, writer, 403, &json!({"reason": "project_owner_mismatch", "detail":
                        tr("Progetto importato non disponibile per questa finestra. Selezionalo in Progetti locali.")})).map(ControlFlow::Break);
                }
                Err(e) => return Err(e),
            }
        } else {
            // Tool identity is checked before constructing the complete source context.
            let job_class = self.developer_job_class(contract)?;
            self.set(turn, "developer_job_class", job_class.clone())?;
            let built = (|| -> R<Value> {
                let mut kwargs = kw(vec![("prepared_support", self.item(turn, "developer_host_support")?)]);
                if !self.get(turn, "developer_selected_data")?.is_null() {
                    kwargs.insert("migration_binding".into(), self.item(turn, "developer_selected_data")?);
                }
                let model = self.cloud_job_model(turn, body, root)?;
                let job = self.sync_kw(&job_class, None, vec![workspace.clone(), contract.clone(), model], kwargs)?;
                if self.has_attr(&job, "preferences_path")? {
                    // The person's language and formats, per account next to their projects (M1.16).
                    self.set_attr(&job, "preferences_path", py::path_value(&py::join(owner, PREFERENCES_FILE)))?;
                }
                if self.env.same(&job_class, &self.module_value("DeveloperJob")) {
                    // The tool loop reads files on demand and elides its own context, so only
                    // the current engine needs the complete context up front.
                    self.sync(&job, Some("context"), vec![])?;
                }
                Ok(job)
            })();
            let job = match built {
                Ok(job) => job,
                Err(e) if e.is("ValueError") => {
                    let reason = e.message();
                    let detail = match reason.as_str() {
                        "source_verification_sources_required" => tr("Per verificare senza modifiche seleziona un progetto con sorgenti esistenti. Nessun sorgente viene creato o riscritto."),
                        "source_verification_sql_required" => tr("La richiesta conserva tutti i sorgenti, ma migration.sql manca o è vuoto. Seleziona un progetto con la migrazione esistente oppure chiedi esplicitamente di crearla in un nuovo messaggio."),
                        "project_context_too_large" => tr("Il contesto del progetto è troppo grande per questa richiesta. I sorgenti restano invariati; seleziona una copia con i file necessari e riprova."),
                        _ => return Err(e),
                    };
                    return self.respond(lp, writer, 400, &json!({"reason": reason, "detail": detail})).map(ControlFlow::Break);
                }
                Err(e) => return Err(e),
            };
            let identified = self.support_receipt(&self.attr_or_none(&job, "support")?)?;
            if !identified.is_null() {
                // Bind the admitted tool bytes into the initial receipt and worker. A later SDK
                // change must fail the existing receipt check, not be reclassified as ordinary
                // application source by a second constructor.
                self.set(turn, "developer_host_support", identified)?;
            }
        }
        Ok(ControlFlow::Continue(workspace))
    }

    fn save_admission_chat(&self, request: &Admission, chat: AdmissionChat) -> R<Value> {
        let &Admission { lp, turn, body, message_id, .. } = request;
        let AdmissionChat { chat_id, user, user_key, json_headers, path, mut saved } = chat;
        let actor = self.answering_model(turn, body)?;
        let selected = &body[crate::cloud_projects::JOB_KEY];
        let note = self.get(turn, "developer_routing_note")?;
        let placeholder = match note.as_str() {
            Some(note) => format!("{}\n\n{}", tr("Il progetto è in attesa di avvio."), note),
            None => tr("Preparo il progetto locale.").to_owned(),
        };
        let pending_model = if note.is_string() { selected } else { &actor };
        if selected.is_string() || self.get(turn, "developer_stand_in")?.is_string() {
            let mut binding = self.get(turn, "developer_receipt")?;
            binding["answer_model"] = actor.clone();
            if note.is_string() {
                binding["requested_model"] = selected.clone();
                binding["placeholder"] = json!(placeholder);
            }
            self.set(turn, "developer_receipt", binding)?;
        }
        let existing_user = &saved["history"]["messages"][&user_key];
        let children = reply_children(existing_user, message_id);
        let mut merged = jp::plain_dict(existing_user).cloned().unwrap_or_default();
        for (k, v) in jp::plain_dict(&user).cloned().unwrap_or_default() {
            merged.insert(k, v);
        }
        merged.insert("childrenIds".into(), Value::Array(children));
        let message_key = message_id.as_str().unwrap_or("").to_string();
        {
            let messages = saved["history"]["messages"].as_object_mut().unwrap();
            messages.insert(user_key.clone(), Value::Object(merged));
            messages.insert(
                message_key.clone(),
                json!({"id": message_id, "parentId": user_key, "childrenIds": [], "role": "assistant",
                       "model": pending_model, "content": placeholder, "done": false}),
            );
            saved["history"].as_object_mut().unwrap().insert("currentId".into(), message_id.clone());
        }
        // The page sets its header only on Open WebUI's title event, which a job's chat never got:
        // the tab had the title, the header read «New Chat» (prova guidata 2026-11-28).
        let request_text = py::dget(&user, "content")?;
        let title = job_chat_title(saved["title"].as_str().unwrap_or(""), request_text.as_str().unwrap_or(""));
        saved.as_object_mut().unwrap().insert("title".into(), json!(title));
        let request = py::dumps(&json!({"chat": saved}), &Dumps::default())?.into_bytes();
        let (status, _) = self.exchange(lp, "POST", &path, &json_headers, Some(request), None)?;
        if !py::eq(&status, &json!(200)) {
            return Err(RtErr::value("project_chat_unavailable"));
        }
        let title_event = Dumps::default().dumps(&json!({"type": "chat:title", "data": title})).into_bytes();
        let event_path = format!("{path}/messages/{}/event", py::quote(message_id)?);
        if let Err(e) = self.exchange(lp, "POST", &event_path, &json_headers, Some(title_event), Some(3.0)) {
            eprintln!("earendel: chat title event not sent: {e:?}");
        }
        // A new chat's page takes its chat id only from the response that follows, and drops an event
        // for another chat: post_live tells the title again once it has had time (live 2026-11-30).
        self.set(turn, "chat_title_pending", json!(title))?;
        self.set(turn, "chat_title_at", pycompat::json::float(monotonic()))?;
        self.set(turn, "chat_id", chat_id.clone())?;
        Ok(chat_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn start_admitted_job(&self, request: &Admission, contract: &Value, records: &str, record: &str, identity: Value, chat_id: Value, workspace: Value, rea: bool, reservation: Option<crate::cloud_projects::CloudHold>) -> R<bool> {
        let &Admission { lp, writer, trace, body, turn, message_id, .. } = request;
        let binding = self.activity_identity(turn)?;
        self.set(turn, "developer_activity_binding", binding)?;
        self.set_attr(trace, "skill", json!({"skill_id": py::ditem(contract, Field::SkillId.name())?, "skill_version": py::ditem(contract, Field::SkillVersion.name())?}))?;
        let task_id = format!("earendel-project-{}", uuid4_hex());
        let response = json!({"status": true, "chat_id": chat_id, "task_ids": [task_id]});
        self.set(turn, "developer_response", response.clone())?;
        self.set(turn, "developer_activity_required", json!(true))?;
        self.set(turn, "provider_tasks", json!({"\u{0}py": "set", "items": [task_id]}))?;
        let receipt = self.job_receipt(turn, &identity, "running", vec![])?;
        let record_value = py::path_value(record);
        if !rea {
            let pointer = py::join(records, &format!("chat-{}.ref", py::sha_text(&chat_id)?));
            self.private_write(&py::path_value(&pointer), message_id)?;
        }
        self.private_write(&record_value, &receipt)?;
        let (runner, runner_kwargs) = if rea {
            let mut runner_kwargs = kw(vec![("presence_penalty", json!(0))]);
            let models = self.chat_models(lp)?;
            let first = py::items(&models)
                .and_then(|items| items.into_iter().next())
                .ok_or_else(|| RtErr::raise("IndexError", "list index out of range"))?;
            if py::eq(&py::ditem(body, "model")?, &first) {
                runner_kwargs.insert("thinking".into(), json!(false));
                runner_kwargs.insert("explanation_mode".into(), self.env.rea_aggregate_mode()?);
            }
            (self.env.rea_runner()?, runner_kwargs)
        } else {
            (self.module_value("run_owned"), Map::new())
        };
        let args = vec![lp.clone(), body.clone(), turn.clone(), workspace.clone(), record_value.clone(), identity.clone()];
        if let Some(hold) = reservation {
            self.env.attach_cloud_hold(turn, hold)?;
        }
        let register = || -> R<()> {
            let task = self.env.create_task(&runner, args, runner_kwargs)?;
            self.set(turn, "task", task.clone())?;
            self.env.on_done_finish_owned(&task, vec![lp.clone(), turn.clone(), record_value, identity, chat_id, message_id.clone()])?;
            if py::truthy(&self.get(turn, "workspace_handoff")?) {
                self.set(turn, "workspace_adopted", json!(true))?;
            }
            Ok(())
        };
        if let Err(error) = register() {
            self.env.release_cloud_hold(turn);
            return Err(error);
        }
        self.respond(lp, writer, 200, &response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_ids_keep_order_across_list_and_tuple_history() {
        let ids = vec![json!("b"), json!(7), json!("a"), json!("b"), Value::Null];
        let plain = json!({"childrenIds": ids});
        let tagged = json!({"\u{0}py":"dict", "items":[["childrenIds", py::tuple(ids)]]});
        for user in [plain, tagged] {
            assert_eq!(reply_children(&user, &json!("a")), vec![json!("b"), json!("a")]);
            assert_eq!(reply_children(&user, &json!(7)), vec![json!("b"), json!("a"), json!(7)]);
        }
        assert_eq!(reply_children(&Value::Null, &json!("new")), vec![json!("new")]);
    }

    #[test]
    fn saved_branch_keeps_legacy_error_precedence_and_initializes_missing_history() {
        let user = json!({"role": "user", "content": "a", "id": "u", "parentId": null});
        let mut saved = json!({});
        validate_saved_branch(&mut saved, "u", &user, &json!("a")).unwrap();
        assert_eq!(saved.to_string(), r#"{"history":{"messages":{}}}"#);

        let error = |mut saved: Value, id: Value, parent: Value| {
            let mut input = user.clone();
            input["parentId"] = parent;
            validate_saved_branch(&mut saved, "u", &input, &id).unwrap_err()
        };
        let invalid = json!({"history": {"messages": {"\u{0}py": "dict", "items": []}}});
        let err = error(invalid, json!([]), json!("missing"));
        assert!(err.is("AttributeError"));
        assert_eq!(err.message(), "'dict' object has no attribute 'setdefault'");

        let mismatch = json!({"history": {"messages": {"u": {"role":"assistant"}}}});
        assert_eq!(error(mismatch, json!([]), json!("missing")).message(), "developer_turn_mismatch");
        assert_eq!(error(json!({}), json!([]), json!("missing")).message(), "unhashable type: 'list'");
        assert_eq!(error(json!({}), json!("a"), json!("missing")).message(), "developer_parent_unavailable");
    }
}
