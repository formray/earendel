//! The owned developer turn: `run_owned` (the job, its publication and every terminal path) and
//! the request side, `dispatch` → `_dispatch` → `_admit` (claim, saved branch, admission lock,
//! owner directories, job records and replays, the saved chat, the workspace and the job).

mod admission;

use earendel_core::developer_contract::Field;
use crate::language::{tr, trf};

/// The brief, folded among a delivered job's steps (in the person's language).
pub const BRIEF_STEP: &str = "Cosa avevo previsto";
use super::py;
use super::{finally, kw, s, window_ok, Rt, RtErr, R};
use crate::chat_agent::support::monotonic;
use earendel_core::developer_context::pyobj;
use earendel_core::developer_intent as di;
use earendel_sandbox::check_profile::CheckProfile;
use earendel_job::jobs_py as jp;
use pycompat::json::Dumps;
use serde_json::{json, Map, Value};

const BUSY: &str = "Una richiesta è già in corso. Arrestala o attendi il risultato.";
/// The 409 when the job running is another chat's (build 23: a new chat got [`BUSY`] in 0.4 s while
/// the earlier job, stopped, still ran elsewhere, and nothing said where).
pub const BUSY_OTHER_CHAT: &str = "C'è già un lavoro in corso in un'altra chat: aspetta che finisca o fermalo da quella chat.";

/// The 409's sentence, translated: [`BUSY_OTHER_CHAT`] when the running job belongs to another chat
/// than `chat`, else [`BUSY`].
pub fn busy_detail(chat: &Value, other_chat: &Value) -> &'static str {
    let named = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty());
    if named(chat) && named(other_chat) && chat != other_chat {
        tr(BUSY_OTHER_CHAT)
    } else {
        tr(BUSY)
    }
}
const NEEDS_WINDOW: &str = "Accesso e finestra Earendel richiesti per lavorare sul progetto.";

fn brief_error(fail: earendel_job::pyshared::PyFail) -> RtErr {
    use earendel_job::pyshared::PyFail;
    match fail {
        PyFail::Raise { kind, message } => RtErr::raise(&kind, message),
        PyFail::Callback { kinds, message, id } => RtErr::Exc(super::Exc { kinds, message, id }),
    }
}

pub(super) fn publication_outcomes(result: &Value) -> (&'static str, &'static str) {
    // No verdict (founder decision 2026-11-25): every delivery is delivered, the person decides.
    let _ = result;
    ("delivered", "completed")
}

/// Why an answer sent again (the chat's regenerate) cannot be given as it was, and what to do next:
/// it said «Invia un nuovo turno esplicito» and «L’artefatto precedente non è più verificabile».
pub(super) fn replay_refusal(kind: &str) -> &'static str {
    match kind {
        "changed" => tr("Questo messaggio non è più quello da cui era partito il lavoro. Scrivi la richiesta in un nuovo messaggio."),
        "file_gone" => tr("Non trovo più il file consegnato da questo lavoro. Il progetto è conservato: scrivimi in un nuovo messaggio cosa fare e continuo da lì."),
        _ => tr("Il lavoro di questo messaggio si era fermato prima della consegna. Scrivimi in un nuovo messaggio cosa fare e continuo dallo stesso progetto."),
    }
}

pub(super) fn replay_headline(receipt: &Value) -> String {
    if receipt["state"] == "verified_analysis" {
        tr("Analisi statica già verificata. Usa Scarica per salvare il rapporto.").to_string()
    } else if receipt["delivered"]["output"].as_str().is_some_and(|p| !p.is_empty())
        && receipt["file"]["content_type"] != "application/zip" {
        format!("{} {}", earendel_i18n::pick("Puoi scaricare di nuovo", "You can download this file again:"),
                receipt["file"]["name"].as_str().unwrap_or_default())
    } else if receipt["labelled_verified"] == true {
        tr("Progetto già verificato. Usa Scarica per salvarlo.").to_string()
    } else if receipt["acceptance"]["state"] == "facts" {
        tr("Progetto già consegnato. Usa Scarica per salvarlo.").to_string()
    } else {
        trf!("{}\n\nSe vuoi una copia, usa Scarica.", tr("Con riserve"))
    }
}

/// How `run_owned`'s try block ended without an exception.
enum Ended {
    Done,
}

impl<'e> Rt<'e> {
    /// The `notify` coroutine `run_owned` gives the job (`_notify` closure in the bridge).
    pub fn notify(&self, lp: &Value, turn: &Value, record: &Value, identity: &Value, cell: &Value, text: &Value) -> R<()> {
        let job = self.get(cell, "job")?;
        let support = self.support_receipt(&self.attr_or_none(&job, "support")?)?;
        if py::truthy(&support) {
            self.set(turn, "developer_host_support", support)?;
            let receipt = self.job_receipt(turn, identity, "running", vec![])?;
            self.private_write(record, &receipt)?;
        }
        self.event(lp, turn, text)
    }

    /// The `observe_progress` callback `run_owned` gives the job.
    pub fn observe_progress(&self, turn: &Value, value: &Value) -> R<()> {
        let trace = self.trace(turn)?;
        let safe = super::clean_progress(value);
        if let (Some(trace), Value::Object(mut fields)) = (trace, safe) {
            if let Some(phase) = fields.shift_remove("phase") {
                let mut kwargs = Map::new();
                kwargs.insert("job_phase".into(), phase);
                kwargs.extend(fields);
                self.sync_kw(&trace, Some("emit"), vec![s("step")], kwargs)?;
            }
        }
        Ok(())
    }

    fn cancelled_check(&self, turn: &Value) -> R<()> {
        if py::truthy(&self.get(turn, "cancelled")?) {
            return Err(RtErr::Cancelled);
        }
        Ok(())
    }

    fn contains_key(&self, obj: &Value, key: &str) -> R<bool> {
        if py::is_ref(obj) {
            return Ok(py::truthy(&self.sync(obj, Some("__contains__"), vec![s(key)])?));
        }
        py::contains(obj, &s(key))
    }

    fn dict_get_default(&self, obj: &Value, key: &str, default: Value) -> R<Value> {
        if py::is_ref(obj) {
            return self.sync(obj, Some("get"), vec![s(key), default]);
        }
        match py::DictRef::from_value(obj) {
            Some(py::DictRef::Plain(map)) => Ok(map.get(key).cloned().unwrap_or(default)),
            // This helper historically used plain-map membership before selecting the default.
            Some(py::DictRef::Tagged(_)) => Ok(default),
            None => Err(RtErr::raise("AttributeError", format!("'{}' object has no attribute 'get'", py::type_name(obj)))),
        }
    }

    /// [`super::stand_in_notice`] for this job: asks the embedded engine (no answer with
    /// Ollama; never during check.sh, `EARENDEL_AGENT_OFF=1`, so tests reach no live engine).
    pub(super) fn stand_in_line(&self, turn: &Value, body: &Value) -> R<String> {
        if let Some(line) = self.get(turn, "developer_stand_in")?.as_str() {
            return Ok(line.to_string());
        }
        // Admission freezes the job's actor and any stand-in note together. Only
        // legacy turns lack that decision and need the download history.
        if self.get(turn, "developer_job_model")?.as_str().is_some_and(|id| !id.is_empty()) {
            return Ok(String::new());
        }
        let model = py::str_of(&py::dget(body, "model")?);
        let Some(downloads) = self.engine_downloads(turn, None)? else { return Ok(String::new()) };
        let started = py::number(&self.dict_get_default(turn, "started_at", pycompat::json::float(monotonic()))?).unwrap_or_else(|_| monotonic());
        let epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        Ok(super::stand_in_notice(&model, &downloads, epoch - (monotonic() - started)))
    }

    /// The request as the runtime admits it when the chat's model is a cloud model the host marked
    /// (`cloud_projects::JOB_KEY`): the same body with Arc's model for a job (Heavy when installed,
    /// else Arc's first chat model). `None`: nothing to change.
    fn cloud_body(&self, lp: &Value, body: &Value) -> R<Option<Value>> {
        let model = py::dget(body, "model")?;
        let marked = py::dget(body, crate::cloud_projects::JOB_KEY)?;
        if !model.as_str().is_some_and(|m| m.starts_with("cloud/") && marked.as_str() == Some(m)) {
            return Ok(None);
        }
        let heavy = self.review_model()?;
        let local = if py::truthy(&heavy) {
            heavy
        } else {
            py::items(&self.chat_models(lp)?).and_then(|m| m.into_iter().next()).unwrap_or(Value::Null)
        };
        let mut copy = body.clone();
        copy["model"] = local;
        Ok(Some(copy))
    }

    /// The model the job on `root` runs on (design docs/design/cloud-tools.md §4): the chat's cloud
    /// model when the project has consent and the engine holds the estimate, else the request's own
    /// (local) model. Decided once per turn; the delivery's line says which and why.
    pub(super) fn cloud_job_model(&self, turn: &Value, body: &Value, root: &str) -> R<Value> {
        let decided = self.get(turn, "developer_job_model")?;
        if py::truthy(&decided) {
            return Ok(decided);
        }
        let local = py::str_of(&py::ditem(body, "model")?);
        let cloud = py::dget(body, crate::cloud_projects::JOB_KEY)?;
        let turns = crate::arc_settings::ArcSettings::current().max_turns.max(1) as u64;
        let project = std::path::Path::new(root);
        let d = crate::cloud_projects::decide(project, cloud.as_str(), &local, turns, &crate::cloud_projects::engine_hold);
        if let Some(hold) = crate::cloud_projects::CloudHold::new(d.hold) {
            self.env.attach_cloud_hold(turn, hold)?;
        }
        self.set(turn, "developer_cloud_note", json!(d.note))?;
        let mut model = d.model;
        // Resolve a download or memory stand-in before constructing the job and its stream reader.
        let mut downloads = None;
        if model == local {
            downloads = self.engine_downloads(turn, Some(&local))?;
            if let Some((name, sentence, delivered)) = downloads.as_ref().and_then(|d| super::job_stand_in(&local, d)) {
                model = name;
                self.set(turn, "developer_stand_in", json!(delivered))?;
                self.set(turn, "developer_stand_in_note", json!(sentence))?;
            }
        }
        if let Some(requested) = cloud.as_str().filter(|id| id.starts_with("cloud/")) {
            let name = requested.rsplit('/').next().unwrap_or(requested);
            let note = match d.fallback_reason {
                Some(why) => {
                    let local = crate::task_loop::workspace::model_text(&model, downloads.as_ref());
                    trf!("Modello richiesto: {}. Modello assegnato sul Mac: {}. {}", name, local, why)
                }
                None => trf!("Modello assegnato nel cloud: {}.", name),
            };
            self.set(turn, "developer_routing_note", json!(note))?;
        }
        self.set(turn, "developer_job_model", json!(model))?;
        Ok(json!(model))
    }

    /// The engine records each accepted main-model request under the assistant message id.
    /// Keep its last actor in the receipt even when the stream or publication fails afterwards.
    pub(super) fn keep_applied_project_model(&self, turn: &Value, port: Option<u16>) -> R<()> {
        let mut receipt = self.get(turn, "developer_receipt")?;
        if !receipt["requested_model"].is_string() { return Ok(()) }
        let Some(id) = receipt["assistant_message_id"].as_str() else { return Ok(()) };
        let Some(port) = port else { return Ok(()) };
        let path = format!("/earendel/reasoning/applied?turn={}", crate::chat_commands::quote(id));
        if let Some((200, body)) = crate::cloud_gate::engine_call_within(
            port, "GET", &path, None, None, std::time::Duration::from_secs(2),
        ) {
            let actor = &body["turns"][id];
            if let Some(model) = actor["id"].as_str().filter(|s| !s.is_empty()) {
                if receipt["answer_model"] != model {
                    // A cloud round may have reached its provider before the engine used a local fallback.
                    let name = actor["model"].as_str().unwrap_or(model);
                    self.set(turn, "developer_cloud_note", json!(trf!("\n\n_Ultimo modello usato per il progetto: {}._", name)))?;
                }
                receipt["applied_model"] = json!(model);
                self.set(turn, "developer_receipt", receipt)?;
            }
        }
        Ok(())
    }

    /// The resolved job actor also identifies the assistant message. The local admission
    /// alias remains the request identity for replay and for jobs without a resolved actor.
    pub(super) fn answering_model(&self, turn: &Value, body: &Value) -> R<Value> {
        let actor = self.get(turn, "developer_job_model")?;
        if actor.as_str().is_some_and(|id| !id.is_empty()) {
            return Ok(actor);
        }
        py::ditem(body, "model")
    }

    /// The embedded engine's `GET /earendel/downloads` for this turn: the turn's own reading when it
    /// has one (`engine_downloads`), else the engine's (none with Ollama, nor during check.sh,
    /// `EARENDEL_AGENT_OFF=1`, so tests reach no live engine).
    fn engine_downloads(&self, turn: &Value, model: Option<&str>) -> R<Option<Value>> {
        let own = self.get(turn, "engine_downloads")?;
        if !own.is_null() {
            return Ok(Some(own));
        }
        if std::env::var("EARENDEL_AGENT_OFF").as_deref() == Ok("1") {
            return Ok(None);
        }
        Ok(crate::task_loop::services::NativeHeavy::downloads_for_job(model))
    }

    pub(super) fn deadline_of(&self, turn: &Value) -> R<()> {
        if self.contains_key(turn, "deadline")? {
            return Ok(());
        }
        let started = self.dict_get_default(turn, "started_at", pycompat::json::float(monotonic()))?;
        let contract = self.item(turn, "developer_contract")?;
        let limit = json!(di::DEVELOPER_LIMIT_S);
        let requested = self.dict_get_default(&contract, Field::LimitS.name(), limit.clone())?;
        let limit = py::py_min(&requested, &limit)?;
        // Room for a slow model's stretched job deadline (developer_tools.DEADLINE_STRETCH); the job keeps its own.
        let limit = pycompat::json::float(py::number(&limit)? * earendel_job::developer_tools::DEADLINE_STRETCH);
        self.set(turn, "deadline", py::py_add(&started, &limit)?)
    }

    fn concat_cancelled(&self, lp: &Value, notice: &str) -> R<Value> {
        let cancelled = self.attr(lp, "CANCELLED")?;
        match cancelled.as_str() {
            Some(text) => Ok(Value::String(format!("{text}{notice}"))),
            None => Err(RtErr::raise("TypeError", format!("unsupported operand type(s) for +: '{}' and 'str'", py::type_name(&cancelled)))),
        }
    }

    /// `run_owned(loop, body, turn, workspace, record, identity)`.
    pub fn run_owned(&self, lp: &Value, body: &Value, turn: &Value, workspace: &Value, record: &Value, identity: &Value) -> R<()> {
        if let Some(f) = self.global("run_owned") {
            let args = vec![lp.clone(), body.clone(), turn.clone(), workspace.clone(), record.clone(), identity.clone()];
            return self.awaited(&f, None, args, Map::new()).map(|_| ());
        }
        self.set(turn, "developer_started", json!(true))?;
        self.deadline_of(turn)?;
        let job = std::cell::RefCell::new(Value::Null);
        let cell = self.env.new_dict()?;
        // Every text of this job (its steps, its answer, a stop or a failure) in the request's language.
        let contract = self.get(turn, "developer_contract")?;
        let request = if py::is_dict(&contract) { py::str_of(&py::dget(&contract, Field::Request.name())?) } else { String::new() };
        // The live line, the line above the composer and the panel's card say it in that language too.
        if let Some(english) = super::answer::request_english(&request) {
            self.set(turn, "english", json!(english))?;
        }
        // Keep the reservation through terminal publication and cleanup, including early exits.
        let mut _lease = None;
        let outcome = self.wait_in_line(lp, turn).and_then(|lease| {
            _lease = Some(lease);
            self.cancelled_check(turn)?;
            super::answer::in_request_language(&request, || self.run_owned_body(lp, body, turn, workspace, record, identity, &job, &cell))
        });
        // The live view refreshes from the job's start; whatever ended the body, it stops before the
        // terminal message so a late refresh never covers it.
        let live = self.get(turn, "developer_live")?;
        if !live.is_null() {
            let _ = self.sync(&live, Some("close"), vec![]);
        }
        let job = job.into_inner();
        let handled: R<()> = super::answer::in_request_language(&request, || match outcome {
            Ok(Ended::Done) => Ok(()),
            Err(RtErr::Cancelled) => (|| {
                if py::truthy(&job) {
                    self.event_set(&self.attr(&job, "cancel")?)?;
                }
                let receipt = self.job_receipt(turn, identity, "cancelled", vec![])?;
                self.record_failure(record, &receipt)?;
                let text = self.concat_cancelled(lp, &self.migration_notice(turn)?)?;
                let text = match self.facts_at_stop(&job) {
                    Some(facts) => Value::String(format!("{}\n\n{facts}", py::str_of(&text))),
                    None => text,
                };
                self.terminal_message(lp, turn, &text)?;
                self.update(turn, vec![("outcome", s("annullata")), ("phase", s("annullata")), ("notice", text), ("settled", json!(true))])?;
                Err(RtErr::Cancelled)
            })(),
            // a turn must never stay "in corso" forever
            Err(error @ RtErr::Exc(_)) => (|| {
                self.set(turn, "developer_published", json!(false))?;
                if !error.caught() {
                    self.set(turn, "developer_failure_reason", Value::String(format!("internal_error:{}", error.type_name())))?;
                }
                let reason = self.dict_get_default(turn, "developer_failure_reason", s("job_or_publication_failed"))?;
                let receipt = self.job_receipt(turn, identity, "failed", vec![("reason", reason)])?;
                self.record_failure(record, &receipt)?;
                let text = super::broken_job_text(&error.message(), &self.migration_notice(turn)?);
                self.terminal_message(lp, turn, &s(&text))?;
                self.update(turn, vec![("outcome", s("fallita")), ("phase", s("fallita")), ("notice", s(&text)), ("settled", json!(true))])
            })(),
            Err(other) => Err(other),
        });
        let cleanup = (|| -> R<()> {
            self.set(turn, "developer_cleanup", json!(true))?;
            if py::truthy(&job) {
                self.event_set(&self.attr(&job, "cancel")?)?;
            }
            let mut clean = true;
            if py::truthy(&job) && self.has_attr(&job, "close_migration")? {
                match self.sync(&job, Some("close_migration"), vec![]) {
                    Ok(_) => {}
                    Err(e) if e.caught() => clean = false,
                    Err(e) => return Err(e),
                }
            }
            let upload_id = self.get(turn, "developer_upload_id")?;
            if py::truthy(&upload_id) && !py::truthy(&self.get(turn, "developer_published")?) {
                let attempt = (|| -> R<Value> {
                    let path = format!("/api/v1/files/{}", py::quote(&upload_id)?);
                    let (status, _) = self.exchange(lp, "DELETE", &path, &self.item(turn, "auth")?, None, Some(3.0))?;
                    Ok(status)
                })();
                match attempt {
                    Ok(status) => clean = clean && py::contains(&json!([200, 204, 404]), &status)?,
                    Err(e) if e.caught() => clean = false,
                    Err(e) => return Err(e),
                }
            }
            self.finish_lifecycle(lp, turn, clean)
        })();
        finally(handled, cleanup)
    }

    /// The facts of the files written before a Stop, as the chat says them (`stop_facts_text`); `None`
    /// without a job. The Stop's cancel may still be pending on this task: the call is tried once more.
    fn facts_at_stop(&self, job: &Value) -> Option<String> {
        if !py::truthy(job) {
            return None;
        }
        let mut outcome = Err(RtErr::Cancelled);
        for _ in 0..2 {
            outcome = self.env.call(job, Some("facts_at_stop"), vec![], Map::new(), super::Mode::Await, Some(super::STOP_FACTS_S));
            if !matches!(outcome, Err(RtErr::Cancelled)) {
                break;
            }
        }
        match outcome {
            Ok(facts) => Some(stop_facts_text(Some(&facts))),
            Err(RtErr::Expired(_)) => Some(stop_facts_text(None)),
            Err(e) if e.is("TimeoutError") => Some(stop_facts_text(None)),
            // Stopped before the project was open (admission): there is nothing to say about files.
            Err(_) => None,
        }
    }

    /// Waits until this job is first in line (`queue`): its chat says its place whenever it changes,
    /// a Stop ends the wait, and the time waited is added to the turn's deadline, which counts the
    /// job's own work, not the line.
    fn wait_in_line(&self, lp: &Value, turn: &Value) -> R<super::queue::Lease<'static>> {
        use std::os::unix::fs::MetadataExt;
        // Only admission sets this actor, after checking project consent and the cloud budget.
        let actor = self.get(turn, "developer_job_model")?;
        let local = super::queue::uses_local_inference(&actor);
        // Follow aliases, including case variants on macOS. Unknown roots reserve exclusively.
        let root = self.get(turn, "developer_project_root")?;
        let directory = root.as_str().and_then(|path| std::fs::metadata(path).ok()).filter(|meta| meta.is_dir());
        let project = directory.map(|meta| format!("{}:{}", meta.dev(), meta.ino()));
        let since = monotonic();
        let stopped = || Ok(py::truthy(&self.get(turn, "cancelled")?));
        let show = |place: usize| self.event(lp, turn, &s(&super::queue::waiting_text(place)));
        match super::queue::wait_for(local, project.as_deref(), stopped, show, || self.sleep(&json!(0.5))) {
            Ok((lease, true)) => {
                let deadline = self.get(turn, "deadline")?;
                if let Ok(at) = py::number(&deadline) {
                    self.set(turn, "deadline", pycompat::json::float(at + (monotonic() - since)))?;
                }
                Ok(lease)
            }
            Ok((lease, false)) => Ok(lease),
            Err(None) => Err(RtErr::Cancelled),
            Err(Some(e)) => Err(e),
        }
    }

    pub(super) fn require_workspace_admission(&self, turn: &Value, admission: &Value) -> R<()> {
        if py::truthy(&self.get(admission, "ok")?) {
            return Ok(());
        }
        let reported = self.get(admission, "reason")?;
        // Workspace::admission reports fixed codes. Keep arbitrary payloads out of receipts.
        let reason = match reported.as_str() {
            Some(code @ ("workspace_busy" | "sandbox_probe_failed" | "sandbox_unavailable")) => code,
            _ => "project_confinement_unavailable",
        };
        self.set(turn, "developer_failure_reason", s(reason))?;
        Err(RtErr::value(reason))
    }

    /// The admission's tool check: every tool `runtime` needs must be in `tools` (the workspace's
    /// `prerequisites.tools`). The missing ones are named (as job_runner.rs does), so the chat says
    /// which and how to get it; an unknown runtime is a `KeyError`.
    pub(super) fn check_prerequisites(&self, runtime: &Value, tools: &Value) -> R<()> {
        let name = runtime.as_str().unwrap_or_default();
        let required = if name == "generic" || di::interpreted_cli(name).is_some() {
            &[][..] // Resolved by the syntax check and the project's own terminal.
        } else if let Some((_, tools)) = earendel_job::job_runner::REQUIRED_TOOLS.iter().find(|(r, _)| *r == name) {
            *tools
        } else {
            py::hashable(runtime)?;
            return Err(RtErr::raise("KeyError", pyobj::repr(runtime)));
        };
        let mut missing: Vec<&str> = Vec::new();
        for name in required.iter() {
            if !py::truthy(&self.get(tools, name)?) {
                missing.push(name);
            }
        }
        if !missing.is_empty() {
            return Err(RtErr::value(format!("project_prerequisite_missing: {}", missing.join(", "))));
        }
        Ok(())
    }

    /// A tool the job needs is missing (`missing` is [`Self::check_prerequisites`]'s error): with the
    /// question card installed (the app), the person is asked to download it and the job goes on
    /// after the install (missing_tools.rs); without the card (bench, bridge) the error stands. The
    /// time spent on the person and the install is given back to the turn, as the line's wait is.
    pub(super) fn offer_missing_tools(&self, lp: &Value, turn: &Value, workspace: &Value, runtime: &Value, missing: RtErr) -> R<()> {
        use super::missing_tools::{kits, offer, MacInstaller};
        let Some(gate) = earendel_job::person_questions::installed() else { return Err(missing) };
        let message = missing.message();
        let Some(names) = message.strip_prefix("project_prerequisite_missing: ") else { return Err(missing) };
        let names: Vec<&str> = names.split(", ").collect();
        let kits = kits(&names);
        if kits.is_empty() {
            return Err(missing);
        }
        let since = monotonic();
        let chat = self.get(turn, "chat_id").ok().and_then(|c| c.as_str().map(str::to_string)).unwrap_or_default();
        let stopped = std::cell::Cell::new(false);
        // A refresh of the workspace's tools that failed: its own error, not «installed, not found».
        let failed: std::cell::RefCell<Option<RtErr>> = std::cell::RefCell::new(None);
        // About a second; false once the job is stopped.
        let tick = || {
            if self.sleep(&json!(1.0)).is_err() || self.cancelled_check(turn).is_err() {
                stopped.set(true);
            }
            !stopped.get()
        };
        let ended = offer(
            &kits,
            &MacInstaller,
            &mut |kit| match self.sync(workspace, Some("refresh_tools"), vec![]) {
                Ok(found) => {
                    let tools = found.get("prerequisites").and_then(|p| p.get("tools")).cloned().unwrap_or(Value::Null);
                    names.iter().filter(|n| super::missing_tools::Kit::of(n) == Some(kit)).all(|n| py::truthy(tools.get(*n).unwrap_or(&Value::Null)))
                }
                Err(error) => {
                    failed.borrow_mut().get_or_insert(error);
                    false
                }
            },
            &mut |question, options| {
                let id = gate.ask(question, options, &chat);
                loop {
                    if let Some(answer) = gate.answer(&id) {
                        return answer;
                    }
                    if !tick() {
                        gate.withdraw(&id);
                        return earendel_job::person_questions::Answer::Arc;
                    }
                }
            },
            &mut || tick(),
            &mut |text| {
                let _ = self.event(lp, turn, &s(text));
            },
        );
        let deadline = self.get(turn, "deadline")?;
        if let Ok(at) = py::number(&deadline) {
            self.set(turn, "deadline", pycompat::json::float(at + (monotonic() - since)))?;
        }
        if stopped.get() {
            return Err(RtErr::Cancelled);
        }
        if let Some(error) = failed.into_inner() {
            return Err(error);
        }
        ended.map_err(|refusal| RtErr::value(refusal.reason()))?;
        // Installed: the tools as the workspace finds them now must hold every one the runtime needs.
        let found = self.sync(workspace, Some("refresh_tools"), vec![])?;
        let tools = self.item(&self.item(&found, "prerequisites")?, "tools")?;
        self.check_prerequisites(runtime, &tools)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_owned_body(
        &self,
        lp: &Value,
        body: &Value,
        turn: &Value,
        workspace: &Value,
        record: &Value,
        identity: &Value,
        job_slot: &std::cell::RefCell<Value>,
        cell: &Value,
    ) -> R<Ended> {
        let class = self.get(turn, "developer_job_class")?;
        let class = if py::truthy(&class) { class } else { self.module_value("DeveloperJob") };
        let notify = self.env.closure(
            "_notify",
            kw(vec![("loop", lp.clone()), ("turn", turn.clone()), ("record", record.clone()), ("identity", identity.clone()), ("cell", cell.clone())]),
            true,
        )?;
        let mut kwargs = kw(vec![("notify", notify), ("prepared_support", self.get(turn, "developer_host_support")?)]);
        let selected = self.get(turn, "developer_selected_data")?;
        if !selected.is_null() {
            kwargs.insert("migration_binding".into(), self.item(turn, "developer_selected_data")?);
        }
        let decided = self.get(turn, "developer_job_model")?;
        let model = if py::truthy(&decided) { decided } else { py::ditem(body, "model")? };
        let args = vec![workspace.clone(), self.item(turn, "developer_contract")?, model];
        let job = self.sync_kw(&class, None, args, kwargs)?;
        *job_slot.borrow_mut() = job.clone();
        self.set(cell, "job", job.clone())?;
        if body[crate::personal_memory::CHAT_SWITCH] == false {
            self.set_attr(&job, "personal_memory_off", json!(true))?;
        }
        if self.has_attr(&job, "deadline")? {
            let current = self.attr(&job, "deadline")?;
            self.set_attr(&job, "deadline", py::py_min(&current, &self.item(turn, "deadline")?)?)?;
            // A command of the job waiting for the person's yes shows its card on this chat.
            let chat = self.get(turn, "chat_id")?;
            if chat.is_string() {
                // Only the native developer job knows it; any other job runs without it.
                let _ = self.set_attr(&job, "chat_id", chat);
                let message = self.get(turn, "message_id")?;
                if message.is_string() {
                    let _ = self.set_attr(&job, "assistant_message_id", message);
                }
            }
        }
        if self.has_attr(&job, "live_sink")? {
            let class = self.module_value("LiveView");
            let view = self.sync(&class, None, vec![lp.clone(), turn.clone()])?;
            self.set(turn, "developer_live", view)?;
            let view = self.item(turn, "developer_live")?;
            self.set_attr(&job, "live_sink", self.attr(&view, "sink")?)?;
        }
        self.set(turn, "developer_job", job.clone())?;
        let live = self.get(turn, "developer_live")?;
        if !live.is_null() {
            // The phase and clocks refresh every second from now on, not only once the model's
            // first round sinks text: a preparation call can take minutes (live test 2026-10-30).
            self.sync(&live, Some("schedule"), vec![])?;
        }
        let observer = self.env.closure("_observe_progress", kw(vec![("turn", turn.clone())]), false)?;
        self.set_attr(&job, "progress_observer", observer)?;
        self.publication_remaining(turn)?;
        self.event(lp, turn, &s(tr("Verifico gli strumenti e lo spazio del progetto.")))?;
        let admission = self.awaited(workspace, Some("admission"), vec![], Map::new())?;
        self.require_workspace_admission(turn, &admission)?;
        let tools = self.item(&self.item(&admission, "prerequisites")?, "tools")?;
        let runtime = self.item(&self.item(turn, "developer_contract")?, Field::Runtime.name())?;
        if let Err(missing) = self.check_prerequisites(&runtime, &tools) {
            let since = monotonic();
            self.offer_missing_tools(lp, turn, workspace, &runtime, missing)?;
            // The job's own deadline (set from the turn's above) moves by the same time.
            if self.has_attr(&job, "deadline")? {
                if let Ok(at) = py::number(&self.attr(&job, "deadline")?) {
                    self.set_attr(&job, "deadline", pycompat::json::float(at + (monotonic() - since)))?;
                }
            }
        }
        self.cancelled_check(turn)?;
        self.add_attachments(lp, turn, body, &job)?;
        self.publication_remaining(turn)?;
        let ran = self.awaited_keep(&job, Some("run"));
        self.keep_applied_project_model(turn, crate::cloud_gate::engine_port_for_jobs())?;
        let closed = (|| -> R<()> {
            let live = self.get(turn, "developer_live")?;
            if !live.is_null() {
                self.sync(&live, Some("close"), vec![])?;
            }
            Ok(())
        })();
        let (mut result, handle) = finally(ran, closed)?;
        // The job got back the time it waited for the person or the engine (tool_loop.rs pause_clock):
        // the turn's own ceiling moves with it, so the publication keeps the room it had (audit
        // 2026-11-29: it was a fixed value).
        let job_deadline = self.attr(&job, "deadline").ok().and_then(|d| py::number(&d).ok());
        let turn_deadline = self.get(turn, "deadline").ok().and_then(|d| py::number(&d).ok());
        if let Some(moved) = moved_deadline(turn_deadline, job_deadline) {
            self.set(turn, "deadline", pycompat::json::float(moved))?;
        }
        self.cancelled_check(turn)?;
        let history = if py::is_dict(&result) {
            let had = py::dhas(&result, "history");
            let popped = self.sync(&handle, Some("pop"), vec![s("history"), json!([])])?;
            if had {
                if let Some(map) = result.as_object_mut() {
                    map.shift_remove("history");
                }
            }
            popped
        } else {
            self.sync(&handle, Some("pop"), vec![s("history"), json!([])])?
        };
        let result_ref = if py::is_dict(&result) { result.clone() } else { handle.clone() };
        let record_path = py::path_of(record, "with_name")?;
        let evidence = py::with_name(&record_path, &format!("{}-evidence.json", py::stem(&record_path)))?;
        self.private_write(&py::path_value(&evidence), &json!({"identity": identity, "history": history}))?;
        let job_id = json!(py::stem(&record_path));
        self.learn_after_job(&job, &result_ref, &history, turn, body, &job_id, lp)?;
        let rows = py::items(&history).unwrap_or_default();
        let reason = self.get(&result_ref, "reason")?;
        if reason == json!("needs_clarification") && py::truthy(&self.get(&result_ref, "brief")?) {
            // Spec first (M1.8): an open question changes the result, so ask before any code.
            // The receipt keeps the original request: the answer continues from it.
            let contract = self.item(turn, "developer_contract")?;
            let brief = self.item(&result_ref, "brief")?;
            let text = earendel_job::developer_brief::questions_text(&brief).map_err(brief_error)?;
            let receipt = self.job_receipt(
                turn,
                identity,
                "needs_clarification",
                vec![
                    ("request", self.item(&contract, Field::Request.name())?),
                    ("runtime", self.item(&contract, Field::Runtime.name())?),
                    ("graphical", json!(py::truthy(&self.get(&contract, Field::NeedsLaunch.name())?))),
                    ("desktop", json!(py::truthy(&self.get(&contract, Field::ExportDesktop.name())?))),
                    ("brief", brief),
                ],
            )?;
            self.private_write(record, &receipt)?;
            let remaining = self.publication_remaining(turn)?;
            let ok = self.with_timeout(remaining, || {
                let args = vec![self.item(turn, "chat_id")?, self.item(turn, "message_id")?, self.item(turn, "auth")?, s(&self.with_steps(turn, &text)?)];
                self.declare(lp, args, vec![("files", json!([])), ("guard", turn.clone()), ("file_event", json!(true))])
            })?;
            self.set(turn, "developer_terminal_ack", json!(py::truthy(&ok)))?;
            self.update(turn, vec![("outcome", s("risposta")), ("phase", s("risposta")), ("notice", s("")), ("settled", json!(true))])?;
            return Ok(Ended::Done);
        }
        if !py::truthy(&self.get(&result_ref, "ok")?) {
            let reason = self.dict_get_default(&result_ref, "reason", s("developer_failed"))?;
            self.set(turn, "developer_failure_reason", reason.clone())?;
            let receipt = self.job_receipt(turn, identity, "failed", vec![("reason", reason.clone())])?;
            self.private_write(record, &receipt)?;
            let Some(reason_text) = reason.as_str() else {
                return Err(RtErr::raise("AttributeError", format!("'{}' object has no attribute 'startswith'", py::type_name(&reason))));
            };
            let contract = self.item(turn, "developer_contract")?;
            if py::dget(&contract, Field::RunOnly.name())? == json!(true) {
                // A question or a run changed nothing: no archive of the sources (live final27t).
                let text = super::run_only_failure_text(reason_text);
                self.terminal_message(lp, turn, &s(&text))?;
                self.update(turn, vec![("outcome", s("fallita")), ("phase", s("fallita")), ("notice", s(&text)), ("settled", json!(true))])?;
                return Ok(Ended::Done);
            }
            let request = py::str_of(&py::dget(&contract, Field::Request.name())?);
            let mut text = super::failure_with_helpers(reason_text, &result_ref, &rows, &request)?;
            // A model error while the job's model is still downloading says so, not «try another model».
            let model = py::str_of(&self.answering_model(turn, body)?);
            if let Some(missing) = self.engine_downloads(turn, None)?.and_then(|d| super::model_missing_text(reason_text, &model, &d)) {
                text = missing;
            }
            let missing_target = reason_text == "missing_static_file" && py::truthy(&self.get(&result_ref, "declared_output")?);
            let published = !missing_target && self.publish_incomplete_sources(lp, turn, workspace, record, identity, reason_text, &text)?;
            if published {
                text = self.incomplete_text(&text)?;
            } else {
                text = super::nothing_kept_text(&text, reason_text, &result_ref);
                self.terminal_message(lp, turn, &s(&text))?;
            }
            self.update(turn, vec![("outcome", s("fallita")), ("phase", s("fallita")), ("notice", s(&text)), ("settled", json!(true))])?;
            return Ok(Ended::Done);
        }
        let remaining = self.publication_remaining(turn)?;
        let card = self.with_timeout(remaining, || {
            self.event(lp, turn, &s(tr("Salvo e verifico il progetto.")))?;
            self.publication_remaining(turn)?;
            self.upload(lp, turn, &result_ref)
        })?;
        self.cancelled_check(turn)?;
        if !self.get(turn, "developer_selected_data")?.is_null() {
            self.publication_remaining(turn)?;
            // Promotion happens only after actual checks, current static review and
            // authenticated upload/retrieval of the exact source archive.
            let migration = self.sync(&job, Some("commit_migration"), vec![])?;
            self.set(turn, "developer_migration_result", migration)?;
            let receipt = self.job_receipt(turn, identity, "running", vec![])?;
            self.private_write(record, &receipt)?;
        }
        let mut built = false;
        for row in &rows {
            if py::dget(row, "phase")? == json!("check")
                && py::dget(row, "ok")? == json!(true)
                && py::contains(&json!([CheckProfile::RustBuild, CheckProfile::CargoBuild]), &py::dget(row, "profile")?)?
            {
                built = true;
                break;
            }
        }
        let verification = if built { "build e test superati" } else { "controlli sui sorgenti e test superati" };
        let desktop = self.desktop_copy(turn, workspace)?;
        let desktop_name = if py::truthy(&desktop) {
            Some(if pyobj::kind(&desktop) == Some("path") { py::name(&py::str_of(&desktop)) } else { self.str(&self.attr(&desktop, "name")?)? })
        } else {
            None
        };
        let contract = self.item(turn, "developer_contract")?;
        let concerns = self.get(&result_ref, "review_concerns")?;
        let project_dir = self.project_folder(workspace)?;
        // The run the delivery quotes must be one the person can repeat: never on a file the job
        // removed afterwards (collaudo-unica 2026-11-25, sample.txt).
        let root = project_dir.as_deref().filter(|d| !d.is_empty()).map(|d| super::local_dir(d, &std::env::var("HOME").unwrap_or_default()));
        let still_there = |path: &str| root.as_ref().is_none_or(|r| r.join(path).exists());
        let cargo_run = super::cargo_run(&rows);
        let example = super::delivery_run(&rows, &still_there);
        let acceptance = self.get(&result_ref, "acceptance")?;
        let files = self.get(&result_ref, "delivered_files")?;
        // The job's own mode when it says it: a run-only contract on an empty project made files.
        let run_only = py::dget(&contract, Field::RunOnly.name())? == json!(true) && self.dict_get_default(&result_ref, "run_only", json!(true))? != json!(false);
        let request = py::str_of(&py::dget(&contract, Field::Request.name())?);
        let archive_requested = !run_only && earendel_core::developer_contract::requests_project_archive(&contract);
        let brief = self.attr_or_none(&job, "brief")?;
        let live = self.get(turn, "developer_live")?;
        if py::truthy(&brief) && !live.is_null() {
            // The brief was shown in the future tense while the job started; once done it is a
            // folded step, not a promise above the result (S4, 2026-10-28).
            let understood = earendel_job::developer_brief::understood(&brief, 10).map_err(brief_error)?;
            self.sync(&live, Some("note"), vec![s(tr(BRIEF_STEP)), s(&understood)])?;
        }
        // The pictures, videos and sounds the job's run made, and a document of the kind the request
        // names, go to the chat as files of their own (live test 2026-11-30, item 8 follow-up: only the
        // ZIP was handed over); a project of one source file hands over that file.
        let mut made: Vec<Value> = Vec::new();
        let mut facts: Vec<String> = Vec::new();
        let mut single: Vec<Value> = Vec::new();
        let direct = py::truthy(&self.get(&result_ref, "declared_output")?);
        let root = self.attr_or_none(workspace, "root")?;
        if direct {
            single.push(card.clone());
        } else if py::truthy(&root) {
            let root = std::path::PathBuf::from(self.str(&root)?);
            let started = py::number(&self.dict_get_default(turn, "started_at", pycompat::json::float(monotonic()))?).unwrap_or_else(|_| monotonic());
            let since = std::time::SystemTime::now() - std::time::Duration::from_secs_f64((monotonic() - started).max(0.0));
            (made, facts) = self.hand_over_media(lp, turn, &root, since, &request, self.get(&result_ref, "project_archive")?.as_str())?;
            if !run_only {
                let (documents, described) = self.hand_over_named(lp, turn, &root, &super::answer::named_documents(&files, &request))?;
                made.extend(documents);
                facts.extend(described);
            }
            if made.is_empty() && !run_only && !archive_requested {
                if let Some(path) = super::answer::single_source(&files) {
                    single = self.hand_over_named(lp, turn, &root, &[path])?.0;
                }
            }
        }
        if archive_requested {
            if let Some(name) = card["name"].as_str() {
                facts.push(name.to_owned());
            }
        }
        let mut more_facts = vec![self.migration_notice(turn)?];
        if py::truthy(&brief) && !run_only {
            // A target no code can guarantee is said again with the result (live test 2026-10-30).
            more_facts.extend(earendel_job::developer_brief::target_notes(&brief));
        }
        let more_details = vec![
            super::with_helpers("", &request, &rows),
            self.stand_in_line(turn, body)?,
            // Whether the project left the Mac for a cloud model, or stayed and why (cloud_projects.rs).
            py::str_of(&self.get(turn, "developer_cloud_note")?),
        ];
        let summary = self.get(&result_ref, "finish_summary")?;
        let file_asked = !archive_requested && !made.is_empty() && super::answer::file_asked(&request);
        let parts = if run_only {
            // A run-only answer is Arc's own: the host's headline and the answer, as they were.
            let mut result = vec![super::run_only_text(&acceptance, &summary)];
            result.extend((!facts.is_empty()).then(|| trf!("Ho creato {}.", facts.join(", "))));
            let mut more_facts = more_facts;
            if facts.is_empty() {
                more_facts.extend(super::media_notice(&[], &request));
            }
            super::answer::Parts { result, facts: more_facts, details: more_details }
        } else {
            let headline = super::delivery_headline(&s(verification), &concerns, &acceptance)?;
            let (what, how) = match super::checked_file_directions(&rows, &files, project_dir.is_some() || direct) {
                Some(directions) => (directions, Vec::new()),
                None => self.delivery_parts(&contract, desktop_name.as_deref(), &example, project_dir.as_deref(), cargo_run, self.attr_or_none(workspace, "terminal_level")? == "open")?,
            };
            // A page job's answer opens its page again in the side panel's Browser tab.
            let root = project_dir.as_deref().filter(|d| !d.is_empty()).map(|d| super::local_dir(d, &std::env::var("HOME").unwrap_or_default()));
            let level_open = self.attr_or_none(workspace, "terminal_level")? == "open";
            let open = super::answer::page_link(&self.get(turn, "developer_receipt")?, &rows, &files, file_asked, root.as_deref(), level_open);
            let what = super::answer::with_open(&what, open.as_deref());
            // The ZIP leaves the chips only when a file asked for, or the project's one file, stands for it.
            let chips = (!made.is_empty() && file_asked) || !single.is_empty();
            super::answer::parts(&super::answer::Delivered {
                headline,
                what,
                how,
                file_asked,
                made: facts.clone(),
                request: &request,
                summary: &summary,
                acceptance: &acceptance,
                more_facts,
                more_details,
                sources: (chips && !direct).then_some(&card),
            })
        };
        let remaining = self.publication_remaining(turn)?;
        let ok = self.with_timeout(remaining, || {
            let args = vec![self.item(turn, "chat_id")?, self.item(turn, "message_id")?, self.item(turn, "auth")?,
                            s(&self.with_details(turn, &parts.result, &parts.facts, &parts.details)?)];
            // A run-only answer carries no archive in the chat; the receipt keeps it (replays, Artefatti).
            // The files made are the result; the ZIP is a chip only when nothing else is (a project).
            let files = if archive_requested {
                super::project_files(&card, &made)
            } else {
                super::message_files(&made, file_asked, &single, &card, run_only)
            };
            self.declare(lp, args, vec![("files", files), ("guard", turn.clone()), ("file_event", json!(true))])
        })?;
        self.cancelled_check(turn)?;
        self.publication_remaining(turn)?;
        if !py::truthy(&ok) {
            return Err(RtErr::value("artifact_publication_failed"));
        }
        self.set(turn, "developer_terminal_ack", json!(true))?;
        self.set(turn, "developer_published", json!(true))?;
        let receipt = self.job_receipt(
            turn,
            identity,
            "verified_build",
            vec![
                ("file", card.clone()),
                ("sha256", self.item(&result_ref, "sha256")?),
                ("launch_observed", json!(false)),
                ("desktop_saved", json!(!desktop.is_null())),
                // What was delivered, for the Artefatti page: never the model's scratch in build/.
                ("delivered", json!({"files": files, "output": self.get(&result_ref, "declared_output")?})),
            ]
            .into_iter()
            .chain(super::acceptance_receipt(&json!({"ok": true, "review_concerns": concerns, "acceptance": acceptance})))
            .collect(),
        )?;
        self.private_write(record, &receipt)?;
        self.publication_remaining(turn)?;
        // The same test as the delivery's headline, for the native app's notification.
        let (delivery, tool_outcome) = publication_outcomes(&json!({"ok": true, "review_concerns": concerns, "acceptance": acceptance}));
        self.update(turn, vec![("outcome", s("risposta")), ("phase", s("risposta")), ("notice", s("")), ("settled", json!(true)),
                               ("delivery", s(delivery))])?;
        if let Some(trace) = self.trace(turn)? {
            self.sync_kw(&trace, Some("emit"), vec![s("artifact")], kw(vec![("tool", s("project_runner")), ("tool_outcome", s(tool_outcome))]))?;
        }
        Ok(Ended::Done)
    }

    fn message_id_of(&self, body: &Value) -> R<Value> {
        let assistant = py::dget(body, "assistant_message_id")?;
        Ok(if py::truthy(&assistant) { assistant } else { py::dget(body, "id")? })
    }

    fn window_of(&self, lp: &Value, headers: &Value) -> R<Value> {
        let header = self.attr(lp, "WINDOW_HEADER")?;
        let Some(name) = header.as_str() else { return py::dget_any(headers, &header).map(|v| if v.is_null() { s("") } else { v }) };
        if py::is_dict(headers) {
            return Ok(if py::dhas(headers, name) { py::ditem(headers, name)? } else { s("") });
        }
        Err(RtErr::raise("AttributeError", format!("'{}' object has no attribute 'get'", py::type_name(headers))))
    }

    fn window_matches(&self, window: &Value) -> R<bool> {
        if !window.is_string() {
            return Err(RtErr::raise("TypeError", "expected string or bytes-like object"));
        }
        Ok(window_ok(window))
    }

    /// The `finally` of `dispatch` and `_dispatch`.
    fn release_claim(&self, lp: &Value, turn: &Value, message_id: &Value) -> R<()> {
        if !self.env.same(&self.get(turn, "task")?, &self.env.current_task()) || py::truthy(&self.get(turn, "developer_lifecycle_finished")?) {
            return Ok(());
        }
        if py::truthy(&self.get(turn, "cancelled")?) {
            let cancelled = self.attr(lp, "CANCELLED")?;
            self.update(turn, vec![("outcome", s("annullata")), ("phase", s("annullata")), ("notice", cancelled), ("settled", json!(true))])?;
            self.sync(lp, Some("remember"), vec![turn.clone()])?;
            let cancelled = self.attr(lp, "CANCELLED")?;
            self.terminal_message(lp, turn, &cancelled)?;
        }
        self.finish_lifecycle(lp, turn, true)?;
        let active = self.attr_ref(lp, "ACTIVE")?;
        if self.env.same(&self.env.get(&active, message_id, true)?, turn) {
            self.sync(&active, Some("pop"), vec![message_id.clone(), Value::Null])?;
        }
        Ok(())
    }

    /// `dispatch(loop, writer, body, headers, trace)`: `None` is "not a project request"
    /// (False), `Some(true)` the request was answered.
    pub fn dispatch(&self, lp: &Value, writer: &Value, body: &Value, headers: &Value, trace: &Value) -> R<bool> {
        if let Some(g) = self.global("dispatch") {
            let args = vec![lp.clone(), writer.clone(), body.clone(), headers.clone(), trace.clone()];
            return Ok(py::truthy(&self.awaited(&g, None, args, Map::new())?));
        }
        let initial = self.project_request(body)?;
        let direct = py::dget(body, "user_message")?;
        let followup = py::is_dict(&direct)
            && py::truthy(&py::dget(body, "chat_id")?)
            && py::truthy(&py::dget(&direct, "parentId")?)
            && {
                let content = py::dget(&direct, "content")?;
                let text = if py::truthy(&content) { self.str(&content)? } else { String::new() };
                self.project_continuation(&s(&text))?
            };
        if initial.is_null() && !followup {
            return Ok(false);
        }
        let auth = self.sync(lp, Some("auth_from"), vec![headers.clone()])?;
        let window = self.window_of(lp, headers)?;
        let message_id = self.message_id_of(body)?;
        if !py::truthy(&auth) || !self.window_matches(&window)? || !py::is_str(&message_id) || !py::truthy(&message_id) {
            return self.respond(lp, writer, 403, &json!({"detail": tr(NEEDS_WINDOW)}));
        }
        let active = self.attr_ref(lp, "ACTIVE")?;
        let current = self.env.get(&active, &message_id, true)?;
        let borrowed = py::truthy(&self.sync(lp, Some("turn_busy"), vec![current.clone()])?)
            && py::eq(&self.get(&current, "auth")?, &auth)
            && py::eq(&self.get(&current, "window_id")?, &window);
        let turn = if borrowed {
            // A retry already has a cancellable owner. Never replace its job/task.
            current
        } else {
            let chat_id = py::dget(body, "chat_id")?;
            let chat_id = if py::truthy(&chat_id) { chat_id } else { s("") };
            let begun = self.env.call_refs(lp, "begin_turn", vec![message_id.clone(), chat_id, headers.clone()])?;
            let (owned, turn) = unpack_turn(&begun)?;
            if !py::truthy(&owned) {
                return self.respond(lp, writer, 409, &json!({"detail": tr(BUSY)}));
            }
            // The branch lookup and lock wait must be visible to Stop too. The nonempty marker
            // is ownership, never a validated project contract.
            let contract = if py::truthy(&initial) { initial.clone() } else { json!({"pending_context": true}) };
            self.update(
                &turn,
                vec![("developer_contract", contract), ("diagnostics", trace.clone()), ("pending_forward", json!(false)), ("task", self.env.current_task())],
            )?;
            let binding = self.activity_identity(&turn)?;
            self.set(&turn, "developer_activity_binding", binding)?;
            turn
        };
        let body_outcome = (|| -> R<bool> {
            let body = match self.active_context(lp, body, headers)? {
                Some(resolved) => resolved,
                None => body.clone(),
            };
            self.cancelled_check(&turn)?;
            if self.project_request(&body)?.is_null() {
                return Ok(false);
            }
            let lock = self.module_value("ADMISSION");
            self.env.acquire(&lock)?;
            let inside = (|| -> R<bool> {
                self.cancelled_check(&turn)?;
                let claimed = if borrowed { Value::Null } else { turn.clone() };
                self.dispatch_inner(lp, writer, &body, headers, trace, &claimed)
            })();
            finally(inside, self.env.release(&lock))
        })();
        // Given back to the chat: the request's trace goes on with the chat turn, so releasing the
        // claim must not end it (live final27d: `terminal partial` before `forward`, and the turn's
        // real end never written).
        if !borrowed && matches!(body_outcome, Ok(false)) {
            self.set(&turn, "diagnostics", Value::Null)?;
        }
        let cleanup = if borrowed { Ok(()) } else { self.release_claim(lp, &turn, &message_id) };
        finally(body_outcome, cleanup)
    }

    /// `_dispatch(loop, writer, body, headers, trace, claimed)`: False for ordinary chat; fail
    /// closed before developer host effects.
    pub fn adopt_file_turn(&self, lp: &Value, writer: &Value, body: &Value, headers: &Value, trace: &Value, turn: &Value) -> R<bool> {
        let lock = self.module_value("ADMISSION");
        self.env.acquire(&lock)?;
        let result = (|| {
            self.cancelled_check(turn)?;
            let id = self.message_id_of(body)?;
            let current = self.env.get(&self.attr_ref(lp, "ACTIVE")?, &id, true)?;
            if !self.env.same(&current, turn) || !py::truthy(&self.get(turn, "workspace_handoff")?)
                || py::truthy(&self.get(turn, "developer_contract")?) || py::truthy(&self.get(turn, "developer_response")?)
                || !py::eq(&self.get(turn, "chat_id")?, &body["chat_id"])
                || !py::eq(&self.get(turn, "auth")?, &self.sync(lp, Some("auth_from"), vec![headers.clone()])?)
                || !py::eq(&self.get(turn, "window_id")?, &self.window_of(lp, headers)?) {
                return Ok(false);
            }
            // The chat's explicitly selected local model owns the new job too.
            self.set(turn, "developer_job_model", body["model"].clone())?;
            self.dispatch_inner(lp, writer, body, headers, trace, turn)
        })();
        finally(result, self.env.release(&lock))
    }

    pub fn dispatch_inner(&self, lp: &Value, writer: &Value, body: &Value, headers: &Value, trace: &Value, claimed: &Value) -> R<bool> {
        if let Some(g) = self.global("_dispatch") {
            let args = vec![lp.clone(), writer.clone(), body.clone(), headers.clone(), trace.clone()];
            return Ok(py::truthy(&self.awaited(&g, None, args, kw(vec![("claimed", claimed.clone())]))?));
        }
        let contract = self.project_request(body)?;
        if contract.is_null() {
            return Ok(false);
        }
        let skill_error = self.get(&contract, Field::SkillError.name())?;
        if py::truthy(&skill_error) {
            // The contract's own sentence first: a project placed in one of the person's folders says
            // what to change (rc.18 walk 2026-12-09), not the generic help.
            let help = self.get(&contract, Field::Help.name())?;
            let detail = if py::truthy(&help) {
                help
            } else if self.is_rea(&contract)? {
                s(tr("Seleziona il progetto in Progetti locali e indica la caratteristica dopo i due punti."))
            } else {
                s(tr(di::DEVELOPER_INPUT_HELP))
            };
            return self.respond(lp, writer, 400, &json!({"reason": self.item(&contract, Field::SkillError.name())?, "detail": detail}));
        }
        let auth = self.sync(lp, Some("auth_from"), vec![headers.clone()])?;
        let window = self.window_of(lp, headers)?;
        let message_id = self.message_id_of(body)?;
        let direct = py::dget(body, "user_message")?;
        if !py::truthy(&auth) || !self.window_matches(&window)? || !py::is_str(&message_id) || !py::truthy(&message_id) {
            return self.respond(lp, writer, 403, &json!({"detail": tr(NEEDS_WINDOW)}));
        }
        let active = self.attr_ref(lp, "ACTIVE")?;
        for other in self.env.values(&active)? {
            if self.env.same(&other, claimed) {
                continue;
            }
            if py::truthy(&self.sync(lp, Some("turn_busy"), vec![other.clone()])?) {
                let chat = py::dget(body, "chat_id")?;
                let same = py::eq(&self.get(&other, "message_id")?, &message_id)
                    && py::eq(&self.get(&other, "auth")?, &auth)
                    && py::eq(&self.get(&other, "window_id")?, &window)
                    && (!py::truthy(&chat) || py::eq(&py::ditem(body, "chat_id")?, &self.get(&other, "chat_id")?));
                let beside = !same && super::queue::waits_beside(&chat, &self.get(&other, "chat_id")?)
                    && py::truthy(&self.get(&other, "developer_contract")?)
                    && !self.is_rea(&self.get(&other, "developer_contract")?)?;
                if beside {
                    // Another chat's project job: this one is admitted and waits in line (`run_owned`).
                    // An analysis (REA) never joins the line, so beside it the request is refused as before.
                    continue;
                }
                let original = self.get(&other, "developer_request_contract")?;
                let original = if original.is_null() { self.get(&other, "developer_contract")? } else { original };
                if same && py::eq(&original, &contract) {
                    let response = self.item(&other, "developer_response")?;
                    let text = py::dumps(&response, &Dumps::default())?;
                    let reply = self.sync(lp, Some("reply"), vec![json!(200), json!(text)])?;
                    self.sync(writer, Some("write"), vec![reply])?;
                } else {
                    let detail = busy_detail(&chat, &self.get(&other, "chat_id")?);
                    let text = Dumps::default().dumps(&json!({"detail": detail}));
                    let reply = self.sync(lp, Some("reply"), vec![json!(409), json!(text)])?;
                    self.sync(writer, Some("write"), vec![reply])?;
                }
                self.awaited(writer, Some("drain"), vec![], Map::new())?;
                return Ok(true);
            }
        }
        let turn = if claimed.is_null() {
            let chat_id = py::dget(body, "chat_id")?;
            let chat_id = if py::truthy(&chat_id) { chat_id } else { s("") };
            let begun = self.env.call_refs(lp, "begin_turn", vec![message_id.clone(), chat_id, headers.clone()])?;
            let (owned, turn) = unpack_turn(&begun)?;
            if !py::truthy(&owned) {
                return Err(RtErr::value("project_claim_failed"));
            }
            turn
        } else {
            claimed.clone()
        };
        self.cancelled_check(&turn)?;
        self.sync(lp, Some("attach_decision"), vec![turn.clone(), body.clone(), pycompat::json::float(monotonic())])?;
        self.update(
            &turn,
            vec![("developer_contract", contract.clone()), ("diagnostics", trace.clone()), ("pending_forward", json!(false)), ("task", self.env.current_task())],
        )?;
        let binding = self.activity_identity(&turn)?;
        self.set(&turn, "developer_activity_binding", binding)?;
        let outcome = self.admit(lp, writer, body, headers, trace, &contract, &auth, &window, &message_id, &direct, &turn);
        let cleanup = self.release_claim(lp, &turn, &message_id);
        finally(outcome, cleanup)
    }

    fn chat_models(&self, lp: &Value) -> R<Value> {
        let verification = self.attr(lp, "verification")?;
        self.attr(&verification, "CHAT_MODELS")
    }

    fn deadline_check(&self, deadline: f64) -> R<()> {
        if monotonic() >= deadline {
            return Err(RtErr::timeout("source_finalization_timeout"));
        }
        Ok(())
    }

    /// An existing job record replays its verified artifact or incomplete-source archive when the request matches.
    #[allow(clippy::too_many_arguments)]
    fn replay(
        &self,
        lp: &Value,
        writer: &Value,
        body: &Value,
        record: &str,
        identity: &Value,
        auth: &Value,
        message_id: &Value,
        direct: &Value,
        turn: &Value,
    ) -> R<bool> {
        let previous = py::loads_file(&py::read_bytes(record)?)?;
        let p = |k: &str| py::dget(&previous, k);
        let changed_user = py::truthy(&p("user_message_id")?) && py::is_dict(direct) && {
            let content = py::dget(direct, "content")?;
            py::dget(direct, "role")? != json!("user")
                || !py::eq(&py::dget(direct, "id")?, &py::ditem(&previous, "user_message_id")?)
                || !py::is_str(&content)
                || !py::eq(&json!(py::sha_text(&py::ditem(direct, "content")?)?), &p("user_message_sha256")?)
                || !py::eq(&py::dget(direct, "parentId")?, &p("user_parent_id")?)
                || !py::eq(&p("assistant_message_id")?, message_id)
        };
        let chat = py::dget(body, "chat_id")?;
        let (code, text) = if changed_user
            || !py::eq(&p("identity")?, identity)
            || (py::truthy(&chat) && !py::eq(&py::ditem(body, "chat_id")?, &p("chat_id")?))
        {
            (409, replay_refusal("changed"))
        } else if py::contains(&json!(["verified_build", "verified_analysis"]), &p("state")?)? {
            let card = py::ditem(&previous, "file")?;
            let seconds = self.source_finalization_seconds()?;
            let replay_deadline = monotonic() + py::number(&seconds)?;
            let attempt = self.with_timeout(py::number(&seconds)?, || -> R<bool> {
                let path = format!("/api/v1/files/{}/content", py::quote(&py::ditem(&card, "id")?)?);
                let (status, actual) = self.exchange(lp, "GET", &path, auth, None, None)?;
                self.deadline_check(replay_deadline)?;
                self.cancelled_check(turn)?;
                let Some(bytes) = py::bytes_like(&actual) else {
                    if py::eq(&status, &json!(200)) {
                        return Err(RtErr::raise("TypeError", "object supporting the buffer API required"));
                    }
                    return Ok(false);
                };
                if py::eq(&status, &json!(200)) && py::eq(&json!(pycompat::text::sha256_hex(&bytes)), &py::ditem(&previous, "sha256")?) {
                    let mut text = replay_headline(&previous);
                    if py::truthy(&p("sqlite_migration")?) {
                        text.push_str(tr(
                            " Questa richiesta ha già eseguito la migrazione della copia SQLite; \
                             non la rieseguo. Verifica la versione attuale con Stato dati in Progetti locali.",
                        ));
                    }
                    let args = vec![py::ditem(&previous, "chat_id")?, message_id.clone(), auth.clone(), s(&text)];
                    let published = self.declare(lp, args, vec![("files", json!([card])), ("guard", turn.clone()), ("file_event", json!(true))])?;
                    self.deadline_check(replay_deadline)?;
                    self.cancelled_check(turn)?;
                    let published = py::truthy(&published);
                    self.set(turn, "developer_activity_required", json!(true))?;
                    self.set(turn, "developer_terminal_ack", json!(published))?;
                    let response = json!({"status": published, "chat_id": py::ditem(&previous, "chat_id")?, "task_ids": []});
                    self.respond(lp, writer, if published { 200 } else { 409 }, &response)?;
                    return Ok(true);
                }
                Ok(false)
            });
            match attempt {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(e) if e.caught() => {}
                Err(e) => return Err(e),
            }
            (409, replay_refusal("file_gone"))
        } else if p("state")? == json!("failed") && py::is_dict(&p("partial_export")?) {
            let partial = py::ditem(&previous, "partial_export")?;
            let card = py::dget(&partial, "file")?;
            let c = |k: &str| if py::is_dict(&card) { py::dget(&card, k) } else { Ok(Value::Null) };
            let malformed = py::dget(&partial, "kind")? != json!("source_snapshot")
                || py::dget(&partial, "incomplete")? != json!(true)
                || !py::is_dict(&card)
                || c("type")? != json!("file")
                || !py::is_str(&c("id")?)
                || !py::truthy(&py::ditem(&card, "id")?)
                || !(c("name")?.as_str().is_some_and(earendel_i18n::is_project_archive) || c("name")? == json!("sorgenti-incompleti.zip"))
                || c("content_type")? != json!("application/zip")
                || !py::is_int(&c("size")?)
                || pyobj::int_i128(&py::ditem(&card, "size")?).is_none_or(|n| n <= 0)
                || !py::is_str(&py::dget(&partial, "sha256")?)
                || !py::hex64(&py::ditem(&partial, "sha256")?);
            if malformed {
                (409, replay_refusal("file_gone"))
            } else {
                let seconds = self.source_finalization_seconds()?;
                let finalization_deadline = monotonic() + py::number(&seconds)?;
                let attempt = self.with_timeout(py::number(&seconds)?, || -> R<bool> {
                    let path = format!("/api/v1/files/{}/content", py::quote(&py::ditem(&card, "id")?)?);
                    let (status, actual) = self.exchange(lp, "GET", &path, auth, None, None)?;
                    self.deadline_check(finalization_deadline)?;
                    let size = pyobj::int_i128(&py::ditem(&card, "size")?).unwrap_or(-1);
                    let matches = py::eq(&status, &json!(200)) && {
                        let Some(bytes) = py::bytes_like(&actual) else {
                            return Err(RtErr::raise("TypeError", format!("object of type '{}' has no len()", py::type_name(&actual))));
                        };
                        bytes.len() as i128 == size && py::eq(&json!(pycompat::text::sha256_hex(&bytes)), &py::ditem(&partial, "sha256")?)
                    };
                    if matches {
                        self.cancelled_check(turn)?;
                        let text = self.incomplete_text(tr("Il lavoro precedente si era fermato prima della consegna."))?;
                        let args = vec![py::ditem(&previous, "chat_id")?, message_id.clone(), auth.clone(), s(&text)];
                        let published = self.declare(lp, args, vec![("files", json!([card])), ("guard", turn.clone()), ("file_event", json!(true))])?;
                        self.deadline_check(finalization_deadline)?;
                        self.cancelled_check(turn)?;
                        let published = py::truthy(&published);
                        self.update(
                            turn,
                            vec![
                                ("outcome", s("fallita")),
                                ("phase", s("fallita")),
                                ("notice", s(&text)),
                                ("settled", json!(true)),
                                ("developer_activity_required", json!(true)),
                                ("developer_terminal_ack", json!(published)),
                            ],
                        )?;
                        let response = json!({"status": published, "chat_id": py::ditem(&previous, "chat_id")?, "task_ids": [],
                                              "outcome": "fallita", "incomplete": true});
                        self.respond(lp, writer, if published { 200 } else { 409 }, &response)?;
                        return Ok(true);
                    }
                    Ok(false)
                });
                match attempt {
                    Ok(true) => return Ok(true),
                    Ok(false) => {}
                    Err(e) if e.caught() => {}
                    Err(e) => return Err(e),
                }
                (409, replay_refusal("file_gone"))
            }
        } else {
            (409, replay_refusal("stopped"))
        };
        self.respond(lp, writer, code, &json!({"detail": text}))
    }

}

/// `owned, turn = loop.begin_turn(...)`.
/// What a Stop says about the files written so far: what the host ran on them and what came out,
/// that nothing was written, or that the checks did not end in time. Facts only, no verdict.
pub fn stop_facts_text(facts: Option<&Value>) -> String {
    let Some(facts) = facts else {
        return tr("Sui file scritti finora i controlli non sono finiti in tempo: provali tu, o scrivimi cosa fare e continuo dallo stesso progetto.").to_string();
    };
    let rows = jp::items(&facts["facts"]).map(Vec::as_slice).unwrap_or_default();
    let lines = earendel_job::developer_tools::redact_diagnostic_paths(&earendel_job::developer_checker::facts_lines(rows).join("\n"));
    let mut text = if !lines.is_empty() && (facts["run_only"] == true || facts["written"] == false) {
        trf!("Prima dello Stop ho eseguito:\n\n{}\n\nScrivimi cosa fare e continuo dallo stesso progetto.", lines)
    } else if facts["written"] == false {
        tr("Prima dello Stop non avevo ancora scritto nessun file.\n\nScrivimi cosa fare e continuo dallo stesso progetto.").to_string()
    } else if facts["run_only"] == true {
        tr("Prima dello Stop non avevo ancora registrato esecuzioni.\n\nScrivimi cosa fare e continuo dallo stesso progetto.").to_string()
    } else if lines.is_empty() {
        tr("Sui file scritti finora non c\u{2019}era niente da compilare o provare. Scrivimi cosa fare e continuo dallo stesso progetto.").to_string()
    } else {
        trf!("Sui file scritti finora ho eseguito:\n\n{}\n\nScrivimi cosa fare e continuo dallo stesso progetto.", lines)
    };
    let notes: Vec<String> = jp::items(&facts["notes"]).into_iter().flatten().map(|n| format!("- {}", py::str_of(n))).collect();
    if !notes.is_empty() {
        text.push_str(&trf!("\n\nDa guardare quando lo provi:\n{}", notes.join("\n")));
    }
    if let Some(line) = earendel_job::developer_checker::reasoning_line(rows) {
        text.push_str(&format!("\n\n{line}"));
    }
    text
}

fn unpack_turn(value: &Value) -> R<(Value, Value)> {
    unpack_pair(value)
}

fn unpack_pair(value: &Value) -> R<(Value, Value)> {
    let Some(items) = jp::items(value) else {
        return Err(RtErr::raise("TypeError", format!("cannot unpack non-iterable {} object", py::type_name(value))));
    };
    match items.len() {
        2 => Ok((items[0].clone(), items[1].clone())),
        n if n > 2 => Err(RtErr::value("too many values to unpack (expected 2)")),
        n => Err(RtErr::value(format!("not enough values to unpack (expected 2, got {n})"))),
    }
}

/// Registered runtimes from the project's top-level files. Standalone pages and Swift
/// projects use the open profile when there is no package for a registered runtime.
pub fn project_runtimes(root: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    let mut unprofiled = false;
    let mut page = false;
    let mut package = false;
    let Ok(entries) = std::fs::read_dir(root) else { return found };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else { continue };
        let rust_src = kind.is_dir() && name == "src" && entry.path().join("main.rs").is_file();
        if name.starts_with('.') || (!kind.is_file() && !rust_src) {
            continue;
        }
        let runtime = match std::path::Path::new(&name).extension().and_then(|e| e.to_str()) {
            _ if name == "Cargo.toml" || rust_src => Some("rust"),
            _ if name == "package.json" => { package = true; Some("node") }
            Some("html" | "htm") => { page = true; None }
            Some("swift") => { unprofiled = true; None }
            ext => ext.and_then(di::source_runtime),
        };
        if let Some(runtime) = runtime.filter(|r| !found.contains(r)) {
            found.push(runtime);
        }
    }
    // A standalone page may include JavaScript beside the HTML. Its presence does not
    // imply that the existing project is a Node application.
    if page && !package && found == ["node"] { return vec!["generic"]; }
    if found.is_empty() && (unprofiled || page) { found.push("generic"); }
    found
}

/// Only this account's bound branch can supply the journal, including after a quit before
/// the closing receipt. Newest first so unrelated journals cost only one header read.
fn interrupted_notes(root: &std::path::Path, chat: &Value, previous: &Value) -> Option<(String, Value)> {
    use rustix::fs::{Dir, FileType, Mode, OFlags};
    use std::os::unix::fs::MetadataExt;
    let dir = crate::at_references::open_dir(&root.join(earendel_job::journal::DIR)).ok()?;
    let mut names: Vec<_> = Dir::read_from(&dir).ok()?.flatten()
        .filter(|e| e.file_type() == FileType::RegularFile && e.file_name().to_bytes().ends_with(b".jsonl"))
        .map(|e| e.file_name().to_owned()).collect();
    names.sort_unstable();
    names.iter().rev().find_map(|name| {
        let fd = rustix::fs::openat(&dir, name.as_c_str(), OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty()).ok()?;
        let file = std::fs::File::from(fd);
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.nlink() != 1 { return None; }
        earendel_job::journal::resume_notes(file, chat, &previous["assistant_message_id"], &previous["unfinished"]["request_sha256"])
    })
}

/// The contract of a turn that reopens an existing project: it continues that project (its
/// memory, its previous output, "keep what works") in the language its sources are written in.
/// S4 rows 23-25 (2026-10-29): corrections made a new project with a `main.py` written from
/// scratch, one of them in Python for a Rust project.
pub fn continued_contract(mut contract: Value, root: &str) -> Value {
    let Some(map) = contract.as_object_mut() else { return contract };
    map.insert(Field::Continues.name().into(), json!(true));
    let explicit = map.get(Field::Request.name()).and_then(Value::as_str).and_then(di::declared_cli_runtime);
    let runtime = explicit.or_else(|| match project_runtimes(root).as_slice() {
        &[runtime] => Some(runtime),
        _ => None,
    });
    if let Some(runtime) = runtime {
        if map.get(Field::Runtime.name()).and_then(Value::as_str) != Some(runtime) {
            let prerequisites = di::prerequisites(Some(runtime));
            map.insert(Field::Runtime.name().into(), json!(runtime));
            map.insert(Field::Prerequisites.name().into(), prerequisites);
        }
    }
    contract
}

/// The turn's ceiling after the job: moved to the job's deadline when the job's is later (the job
/// got back time it waited), else kept.
pub(super) fn moved_deadline(turn: Option<f64>, job: Option<f64>) -> Option<f64> {
    match (turn, job) {
        (Some(turn), Some(job)) if job.is_finite() && job > turn => Some(job),
        _ => None,
    }
}
