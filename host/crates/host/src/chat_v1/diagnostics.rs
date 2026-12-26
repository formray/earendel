//! Per-answer evidence. RuntimeDiagnostics is a bounded export for the legacy
//! runtime, not the native chat's event stream. Project only typed observations
//! from one answer. A title is for the local picker and never part of a case.
use crate::cloud_gate;
use earendel_chat::model::{MessageStatus, Part, Role};
use earendel_chat::store::{self, Store, R};
use earendel_chat::TurnSink;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::time::Duration;

const PLAN: &str = "/earendel/cloud/chatgpt/diagnose";
const CASES: &str = "/earendel/diagnostics/cases";
const PREVIEW: &str = "/earendel/diagnostics/preview";
const DIAGNOSE: &str = "/earendel/diagnostics/diagnose";
const OBSERVE: &str = "/earendel/diagnostics/file";

fn problem(reason: &str) -> Value {
    json!({"ok":false,"problem":reason})
}

// Free-form text is never taken from the chat. The person's short optional
// description is checked again on submission. The engine has a second filter.
fn sensitive(text: &str) -> bool {
    let lower = text.to_lowercase();
    let compact: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
    text.chars().any(|c| c.is_control() && c != '\n')
        || text.contains(['@', '/', '\\', '=', '`', '<', '>', '{', '}'])
        || [
            "password",
            "passwd",
            "secret",
            "segreto",
            "authorization",
            "autorizzazione:",
            "bearer",
            "api_key",
            "chiave api",
            "access key",
            "private key",
            "token:",
            "token ",
            "cookie:",
            "sk-",
            "ghp_",
            "github_pat_",
            "xoxb-",
            "akia",
            "eyj",
            "-----begin",
            "www.",
            "https:",
        ]
        .iter()
        .any(|p| lower.contains(p))
        || [
            "apikey",
            "clientsecret",
            "privatekey",
            "accesstoken",
            "refreshtoken",
        ]
        .iter()
        .any(|p| compact.contains(p))
        || text
            .split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-'))
            .any(|w| {
                w.len() > 32
                    || (w.len() >= 16
                        && w.bytes().any(|b| b.is_ascii_digit())
                        && w.bytes().any(|b| b.is_ascii_alphabetic()))
            })
}

// Never send file names, caller aliases, workspace titles or arbitrary tool names.
fn title(name: &str) -> Option<&str> {
    let lower = name.to_ascii_lowercase();
    (name.len() <= 80
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " .-_()+".contains(c))
        && [
            "qwen", "inkling", "gemma", "nanbeige", "k2 ", "nemotron", "nvidia", "muse ", "gpt",
            "o1", "o3", "o4", "claude", "grok",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
        && !sensitive(&name.replace('-', " "))
        && !lower.contains("sk-")
        && !lower.contains("ghp_")
        && !lower.contains(".gguf"))
    .then_some(name)
}

fn tool(name: &str) -> Option<&str> {
    match name {
        "query_table"
        | "write_file"
        | "search_document"
        | "search_knowledge"
        | "view_file"
        | "search_web"
        | "fetch_url"
        | "start_project"
        | "delegate_edit"
        | "view_skill"
        | "run_command"
        | "analyze_audio"
        | "use_app"
        | "ask_user"
        | super::builtins::SEARCH_CHATS
        | super::builtins::VIEW_CHAT
        | super::person::NAME
        | super::time::NOW
        | super::time::CALCULATE
        | crate::session_search::TOOL
        | crate::session_search::MEMORY_TOOL => Some(name),
        _ if super::tool_menu::is_connector_tool(name) => Some(name),
        _ if super::builtins::ATTACHED_KNOWLEDGE.contains(&name) => Some(name),
        _ => None,
    }
}

fn format_of(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1;
    [
        "PDF", "DOCX", "XLSX", "CSV", "TXT", "MD", "ZIP", "JSON", "HTML", "PNG", "JPG", "WAV",
        "MID", "MP3", "MP4",
    ]
    .into_iter()
    .find(|f| f.eq_ignore_ascii_case(ext))
}

// Capture the host's actual menu for this call, before any subsequent round
// narrows it. Keep only registered names, never schemas, arguments or output.
fn chat_menu(tools: &Value, reply: Option<&Value>) -> Value {
    let mut partial = !tools.is_array() || reply.is_none();
    let mut names = |items: &Value| {
        let mut known = BTreeSet::new();
        for item in items.as_array().into_iter().flatten() {
            if let Some(name) = item["function"]["name"].as_str().and_then(tool) {
                known.insert(name.to_owned());
            } else {
                partial = true;
            }
        }
        known
    };
    let offered = names(tools);
    let requested = names(reply.map(|r| &r["tool_calls"]).unwrap_or(&Value::Null));
    json!({"offered":offered,"requested":requested,"partial":partial})
}

// Boolean presence in the prepared local chat input, never a copy of the
// project context or a claim that the model used it. Keep old calls unknown.
type ProjectContext = (bool, bool, bool);

fn presence((notes, history, next): ProjectContext) -> Value {
    json!({"project_notes":notes, "project_history":history, "next_check":next})
}

#[allow(clippy::too_many_arguments)]
pub(super) fn model_call(
    sink: &TurnSink,
    port: u16,
    turn: &str,
    at: i64,
    selected: Option<&str>,
    rows: Option<&Value>,
    ok: bool,
    invocation: (&Value, Option<&Value>, Option<ProjectContext>),
) {
    let elapsed = store::now_ms().checked_sub(at).filter(|n| *n >= 0);
    // A caller or a dropdown choice is not proof of dispatch. Don't ask test
    // doubles, Ollama or another server for Earendel-specific observations.
    let record = if port == earendel_address::port()
        && !crate::resident_model::io::refuse_live_ollama(port)
    {
        let path = format!("/earendel/reasoning/applied?turn={turn}");
        cloud_gate::engine_call_within(port, "GET", &path, None, None, Duration::from_secs(2))
            .filter(|(code, _)| *code == 200)
            .map(|(_, v)| v["turns"][turn].clone())
    } else {
        None
    }
    .unwrap_or_default();
    let applied = record["provider_model"]
        .as_str()
        .and_then(title)
        .or_else(|| {
            // A plan label is the model we requested. Only the provider's
            // completed response can confirm what served the request.
            if record["provider"] == "ChatGPT" {
                None
            } else {
                record["model"].as_str().and_then(title)
            }
        });
    let requested = match selected {
        Some(id) if cloud_gate::cloud_name_ok(id) => id.rsplit('/').next().and_then(title),
        Some(id) => rows
            .and_then(|r| r["models"].as_array())
            .and_then(|list| list.iter().find(|m| m["name"] == id))
            .and_then(|m| m["title"].as_str())
            .and_then(title),
        None => Some("Auto"),
    };
    let outcome = if !ok {
        "error"
    } else if applied.is_some() {
        "ok"
    } else {
        "unknown"
    };
    let mut menu = chat_menu(invocation.0, invocation.1);
    if let Some(flags) = invocation.2 {
        menu["project_context"] = presence(flags);
    }
    let _ = sink.service().store_of(&sink.conversation_id).write(|tx| {
        tx.tx.execute(
            "INSERT INTO turn_observations(message_id,at,kind,name,outcome,duration_ms,requested)
                       VALUES (?1,?2,'model',?3,?4,?5,?6)",
            params![sink.message_id, at, applied, outcome, elapsed, requested],
        )?;
        tx.tx.execute(
            "INSERT INTO turn_observations(message_id,at,kind,name,outcome)
             VALUES (?1,?2,'menu',?3,'recorded')",
            params![sink.message_id, at, menu.to_string()],
        )?;
        Ok(())
    });
}

// A direct project and a model-initiated project both get Part::Job. The
// runner knows whether a tool was called. Do not infer this from the job.
pub(super) fn project_requested(sink: &TurnSink) {
    let _ = sink.service().store_of(&sink.conversation_id).write(|tx| {
        tx.tx.execute(
            "INSERT INTO turn_observations(message_id,at,kind,name,outcome)
             VALUES (?1,?2,'tool','start_project','requested')",
            params![sink.message_id, store::now_ms()],
        )?;
        Ok(())
    });
}

fn file_receipt(db: &Store, id: &str, body: &Value) -> R<Value> {
    let file = body["attachment_id"].as_str().unwrap_or("");
    let kind = body["kind"].as_str().unwrap_or("");
    let outcome = body["outcome"].as_str().unwrap_or("");
    if !store::valid_id(file)
        || !matches!(
            (kind, outcome),
            ("reopen", "requested" | "loaded" | "error")
                | ("download", "requested" | "ok" | "error")
        )
    {
        return Ok(problem("invalid"));
    }
    db.write(|tx| {
        let msg = store::get_message(&tx.tx, id)?;
        let a = store::get_attachment(&tx.tx, file)?;
        if msg.role != Role::Assistant || a.conversation_id.as_deref() != Some(msg.conversation_id.as_str())
            || !msg.parts.iter().any(|p| matches!(p, Part::File { attachment_id } if attachment_id == file)) {
            return Ok(problem("invalid"));
        }
        tx.tx.execute("INSERT INTO turn_observations(message_id,at,kind,name,outcome) VALUES (?1,?2,?3,?4,?5)",
            params![id, store::now_ms(), kind, format_of(&a.name), outcome])?;
        Ok(json!({"ok":true}))
    })
}

fn list(db: &Store) -> R<Vec<Value>> {
    db.read(|c| {
        let mut stmt = c.prepare("SELECT m.id, substr(c.title,1,100), m.created_at FROM messages m
             JOIN conversations c ON c.id=m.conversation_id WHERE m.role='assistant' AND c.imported_source IS NULL
             UNION ALL
             SELECT 'agent:'||a.id, CASE a.agent WHEN 'codex' THEN 'Codex' WHEN 'claude' THEN 'Claude Code'
             WHEN 'codex-local' THEN 'Codex Local' WHEN 'grok' THEN 'Grok' ELSE 'Agent' END
             || ' · ' || substr(c.title,1,80), a.started_at FROM external_assignments a
             JOIN conversations c ON c.id=a.conversation_id WHERE c.imported_source IS NULL ORDER BY 3 DESC")?;
        let rows = stmt.query_map([], |r| Ok(json!({"id":r.get::<_,String>(0)?,
            "title":r.get::<_,String>(1)?, "at_ms":r.get::<_,i64>(2)?})))?;
        Ok(rows.collect::<Result<_,_>>()?)
    })
}

// Match the exact conversation, assistant message and job, even when a
// project contains several runs. Never follow a project link, FIFO or alias.
fn project_records(job: &earendel_chat::model::Job) -> Option<Vec<Value>> {
    use earendel_job::journal;
    use rustix::fs::{Dir, FileType, Mode, OFlags};
    use std::os::unix::fs::MetadataExt;
    let key = super::gate::key(&job.conversation_id, &job.message_id, &job.id);
    let path = std::path::Path::new(&job.project_dir).join(journal::DIR);
    let dir = crate::at_references::open_dir(&path).ok()?;
    let mut names: Vec<_> = Dir::read_from(&dir)
        .ok()?
        .flatten()
        .filter(|e| {
            e.file_type() == FileType::RegularFile && e.file_name().to_bytes().ends_with(b".jsonl")
        })
        .map(|e| e.file_name().to_owned())
        .collect();
    names.sort_unstable();
    names.iter().rev().take(256).find_map(|name| {
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = std::fs::File::from(
            rustix::fs::openat(&dir, name.as_c_str(), flags, Mode::empty()).ok()?,
        );
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.nlink() != 1 {
            return None;
        }
        journal::chat_records(file, &key)
    })
}

fn project_tool(name: &str) -> Option<&str> {
    // The local registry accepts exact built-in identifiers only. Connector
    // operations, user-defined names and every argument stay on the Mac.
    earendel_job::developer_tools::tool_contract(name).map(|_| name)
}

// Keep the comparison local to each call. A tool available on the first
// round can be absent on the second. Names are checked again on read.
#[derive(Default)]
struct Toolset {
    menus: usize,
    partial: bool,
    offered: BTreeSet<String>,
    requested: BTreeSet<String>,
    outside: BTreeSet<String>,
}

impl Toolset {
    fn chat(&mut self, stored: Option<&str>) -> Option<Value> {
        let Some(row) = stored
            .filter(|s| s.len() <= 8192)
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
        else {
            self.partial = true;
            return None;
        };
        let (Some(menu), Some(calls)) = (row["offered"].as_array(), row["requested"].as_array())
        else {
            self.partial = true;
            return None;
        };
        self.menus += 1;
        let names = |values: &[Value]| {
            values
                .iter()
                .filter_map(|v| v.as_str().and_then(tool).map(str::to_owned))
                .collect::<BTreeSet<_>>()
        };
        let offered = names(menu);
        let requested = names(calls);
        if row["partial"] != false || menu.len() != offered.len() || calls.len() != requested.len()
        {
            self.partial = true;
        } else {
            self.outside.extend(requested.difference(&offered).cloned());
        }
        self.offered.extend(offered);
        self.requested.extend(requested);
        // Recreate only the typed flags. Never export arbitrary stored JSON.
        let context = &row["project_context"];
        Some(presence((
            context["project_notes"].as_bool()?,
            context["project_history"].as_bool()?,
            context["next_check"].as_bool()?,
        )))
    }

    fn project(&mut self, rows: &[Value]) {
        let before = self.menus;
        for row in rows {
            if row["kind"] == "model_request" && row["role"] == "actor" {
                let Some(names) = row["tools"].as_array() else {
                    self.partial = true;
                    continue;
                };
                self.menus += 1;
                for v in names {
                    if let Some(name) = v.as_str().and_then(project_tool) {
                        self.offered.insert(name.into());
                    } else {
                        self.partial = true;
                    }
                }
            } else if row["kind"] == "intent" {
                if let Some(name) = row["tool"].as_str().and_then(project_tool) {
                    self.requested.insert(name.into());
                } else {
                    self.partial = true;
                }
            }
        }
        self.partial |= self.menus == before;
    }

    fn summary(&self, scope: &str) -> Value {
        json!({"scope":scope, "menus":self.menus, "partial":self.partial || self.menus == 0,
               "offered":self.offered,"requested":self.requested,"outside":self.outside})
    }
}

// These are observations, not a verdict. A model's arguments, paths, command
// lines, raw error strings, summaries and tool outputs never enter this list.
fn project_events(rows: &[Value], from: i64) -> Vec<Value> {
    use std::collections::HashMap;
    let mut pending = HashMap::<&str, usize>::new();
    let mut actions = Vec::<Value>::new();
    for row in rows {
        let at = row["t"]
            .as_str()
            .and_then(earendel_job::journal::parse_timestamp)
            .and_then(|t| t.checked_sub(from))
            .filter(|n| *n >= 0);
        let id = row["call_id"].as_str();
        match row["kind"].as_str() {
            Some("intent") => {
                let Some(id) = id else { continue };
                let name = row["tool"].as_str().and_then(project_tool);
                let kind = match name {
                    Some("write_file" | "apply_edit" | "delete_file" | "notebook_edit") => "write",
                    _ => "tool",
                };
                pending.insert(id, actions.len());
                actions.push(json!({"kind":kind,"name":name,"at_ms":at,"duration_ms":null,"outcome":"unknown"}));
            }
            Some("result") => {
                let Some(index) = id.and_then(|id| pending.remove(id)) else {
                    continue;
                };
                let e = &mut actions[index];
                e["duration_ms"] = json!(at
                    .zip(e["at_ms"].as_i64())
                    .and_then(|(end, start)| end.checked_sub(start))
                    .filter(|n| *n >= 0));
                e["outcome"] = json!(match row["ok"].as_bool() {
                    Some(true) if e["kind"] == "write" && row["effect_state"] != "applied" =>
                        "unknown",
                    Some(true) => "ok",
                    Some(false) => match row["reason"].as_str() {
                        Some("edit_required") => "edit_required",
                        Some("edit_source_missing") => "edit_source_missing",
                        Some("repeated_call") => "repeated_call",
                        Some(
                            "unsafe_path" | "permission_denied" | "opens_on_screen" | "denied",
                        ) => "denied",
                        _ => "error",
                    },
                    None => "unknown",
                });
            }
            // The journal also stores control decisions as check records.
            // A refused edit is already reported by its tool, not a second check.
            Some("check")
                if matches!(
                    row["stage"].as_str(),
                    Some(
                        "contract"
                            | "edit_required"
                            | "rework_requested"
                            | "rework_declined"
                            | "review_skipped"
                            | "review_progress"
                            | "working_directory"
                    )
                ) => {}
            Some(kind @ ("check" | "command")) => {
                let name =
                    (kind == "check" && row["stage"] == "helper_check").then_some("helper_check");
                let outcome = match row["ok"].as_bool() {
                    _ if row["cancelled"] == true => "stopped",
                    _ if row["timed_out"] == true => "timed_out",
                    Some(true) => "ok",
                    Some(false) => "error",
                    None => "unknown",
                };
                let time = |key: &str| {
                    row[key]
                        .as_str()
                        .and_then(earendel_job::journal::parse_timestamp)
                };
                let duration = time("ended")
                    .zip(time("started"))
                    .and_then(|(end, start)| end.checked_sub(start))
                    .filter(|n| *n >= 0);
                let started = time("started")
                    .and_then(|t| t.checked_sub(from))
                    .filter(|n| *n >= 0)
                    .or(at);
                actions.push(json!({"kind":kind,"name":name,"at_ms":started,"duration_ms":duration,"outcome":outcome}));
            }
            _ => {}
        }
    }
    actions
}

// A job journal is local project data. Match a single recorded actor model
// against the engine's own titles. Never infer a provider receipt or replay
// an arbitrary string from a project as a model name.
fn project_model<'a>(rows: &[Value], catalog: &'a Value) -> Option<&'a str> {
    let mut models = rows
        .iter()
        .filter(|r| r["kind"] == "model" && r["role"] == "actor");
    let recorded = models.next()?["model"].as_str().and_then(title)?;
    if models.any(|r| r["model"] != recorded) {
        return None;
    }
    catalog["models"]
        .as_array()?
        .iter()
        .find(|r| r["title"] == recorded)?["title"]
        .as_str()
}

// Project I/O and the optional local model lookup happen outside SQLite's lock.
struct LocalCase {
    snapshot: Value,
    projects: Vec<(usize, earendel_chat::model::Job)>,
    from: i64,
}

impl LocalCase {
    fn with_project_evidence(mut self) -> Value {
        if self.projects.is_empty() {
            return self.snapshot;
        }
        let mut catalog = None;
        let mut project = Toolset::default();
        let mut extra = Vec::new();
        let mut budget = 60_000usize.saturating_sub(self.snapshot.to_string().len());
        let Some(events) = self.snapshot["events"].as_array_mut() else {
            return self.snapshot;
        };
        for (index, job) in self.projects {
            let Some(rows) = project_records(&job) else {
                project.partial = true;
                continue;
            };
            project.project(&rows);
            if rows
                .iter()
                .any(|r| r["kind"] == "model" && r["role"] == "actor")
            {
                let models = catalog.get_or_insert_with(|| {
                    let port = earendel_address::port();
                    if crate::resident_model::io::refuse_live_ollama(port) {
                        return Value::Null;
                    }
                    cloud_gate::engine_call_within(
                        port,
                        "GET",
                        "/earendel/downloads",
                        None,
                        None,
                        Duration::from_millis(500),
                    )
                    .filter(|(status, _)| *status == 200)
                    .map(|(_, data)| data)
                    .unwrap_or_default()
                });
                events[index]["name"] = json!(project_model(&rows, models));
            }
            for e in project_events(&rows, self.from) {
                let size = e.to_string().len() + 1;
                if size > budget {
                    extra.push(json!({"kind":"job","name":null,"outcome":"truncated","at_ms":e["at_ms"],"duration_ms":null}));
                    break;
                }
                budget -= size;
                extra.push(e);
            }
        }
        events.extend(extra);
        events.sort_by_key(|e| e["at_ms"].as_i64().unwrap_or(i64::MAX));
        if let Some(sets) = self.snapshot["toolsets"].as_array_mut() {
            sets.push(project.summary("project"));
        }
        self.snapshot
    }
}

// An assignment belongs to a conversation, not necessarily to any answer.
// Never attach one by proximity. Exclude task text, files, CLI output, model
// overrides, proposal contents and workspace from this independent case.
fn assignment_case(c: &Connection, id: &str) -> R<LocalCase> {
    let (name, status, from, end, reason) = c.query_row(
        "SELECT CASE a.agent WHEN 'codex' THEN 'Codex' WHEN 'claude' THEN 'Claude Code'
          WHEN 'codex-local' THEN 'Codex Local' WHEN 'grok' THEN 'Grok' END,
          a.status, a.started_at, a.finished_at,
          CASE WHEN a.status='failed' AND a.result IN ('quota','sign_in','agent_failed',
          'invalid_reply','unsafe_config','launch_failed') THEN a.result END
          FROM external_assignments a JOIN conversations c ON c.id=a.conversation_id
          WHERE a.id=?1 AND c.imported_source IS NULL",
        [id],
        |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        },
    )?;
    let status = match status.as_str() {
        "completed" => "complete",
        "cancelled" => "stopped",
        "running" | "interrupted" | "failed" => &status,
        _ => "unknown",
    };
    let duration = end.and_then(|t| t.checked_sub(from)).filter(|n| *n >= 0);
    let mut kind = "delegation";
    let mut state = None;
    if c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='external_changes')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        if let Some((edit, review, proposal)) = c
            .query_row(
                "SELECT mode='edit', source_id IS NOT NULL,
               CASE WHEN json_valid(proposal) THEN json_extract(proposal,'$.state') END
             FROM external_changes WHERE assignment_id=?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, bool>(0)?,
                        r.get::<_, bool>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()?
        {
            if edit {
                kind = "proposal_request";
                state = proposal.filter(|s| matches!(s.as_str(), "pending" | "applied" | "undone"));
            } else if review {
                kind = "proposal_review";
            }
        }
    }
    let mut events = vec![
        json!({"kind":kind,"name":name,"at_ms":0,"duration_ms":duration,
        "outcome":reason.as_deref().unwrap_or(status)}),
    ];
    if let Some(state) = state {
        events.push(
            json!({"kind":"proposal","name":null,"outcome":state,"at_ms":null,"duration_ms":null}),
        );
    }
    let snapshot = json!({"model":null,"requested":null,"status":status,"duration_ms":duration,
        "first_token_ms":null,"events":events});
    Ok(LocalCase {
        snapshot,
        projects: Vec::new(),
        from,
    })
}

fn case(c: &Connection, id: &str) -> R<LocalCase> {
    if let Some(assignment) = id.strip_prefix("agent:") {
        return assignment_case(c, assignment);
    }
    let mut projects = Vec::new();
    let m = store::get_message(c, id)?;
    if m.role != Role::Assistant {
        return Err(store::StoreError::invalid("answer required"));
    }
    let from = m.created_at;
    let offset = |at: i64| at.checked_sub(from).filter(|n| *n >= 0);
    let mut events = Vec::<Value>::new();
    let mut model = Value::Null;
    let mut requested = Value::Null;
    let mut chat = Toolset::default();
    let mut model_calls = 0;
    let mut pending_model = None;
    let mut calls = c.prepare(
        "SELECT at,kind,name,outcome,duration_ms,requested,rowid FROM turn_observations
                              WHERE message_id=?1 ORDER BY at,rowid",
    )?;
    let mut rows = calls.query([id])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(1)?;
        let name: Option<String> = row.get(2)?;
        let outcome: String = row.get(3)?;
        let at: i64 = row.get(0)?;
        let rowid: i64 = row.get(6)?;
        let prior = pending_model.take();
        let name = match (kind.as_str(), outcome.as_str()) {
            ("menu", "recorded") => {
                // model_call writes this pair consecutively in one transaction.
                // A timestamp alone cannot disambiguate two calls in the same ms.
                if let Some(context) = chat.chat(name.as_deref()) {
                    if prior == Some((at, rowid)) {
                        if let Some(event) = events.last_mut() {
                            event["project_context"] = context;
                        }
                    }
                }
                continue;
            }
            ("model", "ok" | "error" | "unknown") => {
                model_calls += 1;
                pending_model = rowid.checked_add(1).map(|next| (at, next));
                let name = name.as_deref().and_then(title);
                let choice: Option<String> = row.get(5)?;
                requested = json!(choice
                    .as_deref()
                    .filter(|n| *n == "Auto" || title(n).is_some()));
                model = json!(name);
                name
            }
            ("tool", "requested") if name.as_deref() == Some("start_project") => {
                Some("start_project")
            }
            ("download", "ok" | "error" | "requested")
            | ("reopen", "loaded" | "error" | "requested") => {
                name.as_deref().and_then(|n| format_of(&format!("x.{n}")))
            }
            _ => continue,
        };
        events.push(json!({"kind":kind,"name":name,"at_ms":offset(at),
            "duration_ms":row.get::<_,Option<i64>>(4)?, "outcome":outcome}));
    }
    // A file may be revised, reused or offered twice. Association and time
    // come from the answer's part, not from the original upload or a write.
    let mut times = c.prepare("SELECT at, type, json_extract(frame,'$.data.index') FROM events
        WHERE stream=?1 AND type IN ('part.added','turn.finished') AND json_extract(frame,'$.data.message_id')=?2 ORDER BY seq")?;
    let mut rows = times.query(params![m.conversation_id, id])?;
    let mut end = None;
    let mut added = std::collections::HashMap::new();
    while let Some(row) = rows.next()? {
        let at: i64 = row.get(0)?;
        if row.get::<_, String>(1)? == "turn.finished" {
            end = offset(at);
        } else if let Some(i) = row
            .get::<_, Option<i64>>(2)?
            .and_then(|n| usize::try_from(n).ok())
        {
            added.insert(i, at);
        }
    }
    for (i, p) in m.parts.iter().enumerate() {
        match p {
            Part::ToolCall {
                name,
                status,
                started_at,
                finished_at,
                ..
            } => {
                events.push(json!({"kind":if name == "write_file" {"write"} else {"tool"},
                    "name":tool(name), "at_ms":offset(*started_at), "outcome":status,
                    "duration_ms":finished_at.and_then(|t| t.checked_sub(*started_at)).filter(|n| *n >= 0)}));
            }
            Part::Job { job_id } => {
                use earendel_chat::model::JobStepKind;
                let Ok(job) = store::get_job(c, job_id) else {
                    events.push(json!({"kind":"job","name":null,"outcome":"unknown",
                        "at_ms":added.get(&i).copied().and_then(offset),"duration_ms":null}));
                    continue;
                };
                if job.message_id != id || job.conversation_id != m.conversation_id {
                    continue;
                }
                projects.push((events.len(), job.clone()));
                events.push(json!({"kind":"job","name":null,"at_ms":offset(job.started_at),
                    "duration_ms":job.finished_at.and_then(|t|t.checked_sub(job.started_at)).filter(|n|*n>=0),
                    "outcome":job.status}));
                for step in job.steps {
                    // The title and detail may contain file names, commands or
                    // reasoning. The stored step has no separate tool identifier.
                    let kind = match step.kind {
                        JobStepKind::Command => "command",
                        JobStepKind::Check => "check",
                        JobStepKind::Tool => "tool",
                        _ => continue,
                    };
                    events.push(json!({"kind":kind,"name":null,"at_ms":offset(step.at),
                        "duration_ms":null,"outcome":step.status}));
                }
            }
            Part::File { attachment_id } => {
                let format = store::get_attachment(c, attachment_id)
                    .ok()
                    .and_then(|a| format_of(&a.name));
                events.push(json!({"kind":"attachment","name":format,"at_ms":added.get(&i).copied().and_then(offset),
                    "duration_ms":null,"outcome":"ok"}));
            }
            _ => {}
        }
    }
    let done = !matches!(m.status, MessageStatus::Queued | MessageStatus::Running);
    if done {
        events.push(
            json!({"kind":"finish","name":null,"at_ms":end,"duration_ms":null,"outcome":m.status}),
        );
    } else {
        end = None;
    }
    if projects.is_empty() {
        events.sort_by_key(|e| e["at_ms"].as_i64().unwrap_or(i64::MAX));
    }
    chat.partial |= chat.menus != model_calls;
    let mut toolsets = Vec::new();
    if projects.is_empty() || model_calls > 0 || chat.menus > 0 {
        toolsets.push(chat.summary("chat"));
    }
    let snapshot = json!({"model":model,"requested":requested,"status":m.status,"duration_ms":end,
        "first_token_ms":m.usage.and_then(|u| u.first_token_ms),"events":events,"toolsets":toolsets});
    Ok(LocalCase {
        snapshot,
        projects,
        from,
    })
}

fn prepare(db: &Store, id: &str, body: &Value, send: bool) -> Result<Value, &'static str> {
    let symptom = body["symptom"].as_str().ok_or("invalid")?.trim();
    if symptom.chars().count() > 400 {
        return Err("invalid");
    }
    if sensitive(symptom) {
        return Err("sensitive");
    }
    let snapshot = db
        .read(|c| case(c, id))
        .map_err(|_| "unavailable")?
        .with_project_evidence();
    if !send {
        return Ok(json!({"ok":true,"case":snapshot,"symptom":symptom}));
    }
    if body["confirmed"] != true || !matches!(body["language"].as_str(), Some("it" | "en")) {
        return Err("invalid");
    }
    let model = body["model"].as_str().ok_or("invalid")?;
    if !model.starts_with("cloud/chatgpt/") || !cloud_gate::cloud_name_ok(model) {
        return Err("permission");
    }
    if snapshot != body["case"] {
        return Err("changed");
    }
    if snapshot.to_string().len() > 65536 {
        return Err("invalid");
    }
    // No pass-through. In particular never forward the id, title, raw messages,
    // paths, arguments, error strings, credentials or other cases.
    Ok(json!({"model":model,"language":body["language"],"case":snapshot,"symptom":symptom}))
}

fn diagnose(payload: Value) -> Value {
    let Some(port) = cloud_gate::engine_port_for_jobs().filter(|p| super::cloud::transport_ok(*p))
    else {
        return problem("unavailable");
    };
    let Some(token) = cloud_gate::host_admin_token() else {
        return problem("permission");
    };
    match cloud_gate::engine_call_within(
        port,
        "POST",
        PLAN,
        Some(&payload),
        Some(&token),
        Duration::from_secs(150),
    ) {
        Some((200, v)) if v["ok"].is_boolean() => v,
        _ => problem("network"),
    }
}

pub fn answer(method: &str, route: &str, bytes: &[u8]) -> (i64, Value) {
    let Some(chat) = super::service() else {
        return (503, problem("unavailable"));
    };
    if (method, route) == ("GET", CASES) {
        let Ok(mut cases) = list(chat.store()) else {
            return (503, problem("unavailable"));
        };
        if let Ok(temporary) = list(chat.stores()[1]) {
            cases.extend(temporary);
        }
        cases.sort_by_key(|r| std::cmp::Reverse(r["at_ms"].as_i64()));
        return (200, json!({"cases":cases}));
    }
    if method != "POST" || !matches!(route, PREVIEW | DIAGNOSE | OBSERVE) {
        return (404, json!({}));
    }
    if bytes.len() > 96 * 1024 {
        return (413, problem("invalid"));
    }
    let body: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let Some(id) = body["id"].as_str() else {
        return (400, problem("invalid"));
    };
    let db = match id.strip_prefix("agent:") {
        Some(agent) if route != OBSERVE && store::valid_id(agent) => {
            chat.store_of_row("external_assignments", agent)
        }
        None if store::valid_id(id) => chat.store_of_message(id),
        _ => return (400, problem("invalid")),
    };
    let value = if route == OBSERVE {
        file_receipt(db, id, &body).unwrap_or_else(|_| problem("unavailable"))
    } else {
        match prepare(db, id, &body, route == DIAGNOSE) {
            Ok(p) if route == DIAGNOSE => diagnose(p),
            Ok(preview) => preview,
            Err(e) => problem(e),
        }
    };
    (200, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Store {
        let db = Store::open_memory(std::path::PathBuf::new()).unwrap();
        db.write(|tx| {
            let parts = json!([
                {"type":"thinking","text":"private reasoning"},
                {"type":"tool_call","call_id":"private-id","name":"query_table","arguments":{"q":"private SQL"},"status":"error","output":"password=private","started_at":1150,"finished_at":1161},
                {"type":"tool_call","call_id":"private-id2","name":"write_file","arguments":{},"status":"ok","started_at":1250,"finished_at":1270},
                {"type":"file","attachment_id":"doc"},
                {"type":"text","text":"private contents"},
                {"type":"tool_call","call_id":"t","name":"private_tool","status":"running","arguments":{},"started_at":1300}
            ]);
            tx.tx.execute_batch(r#"
                INSERT INTO conversations (id,title,created_at,updated_at) VALUES ('c','private title',900,1600);
                INSERT INTO attachments(id,name,media_type,size,sha256,created_at,source,conversation_id,message_id,text_status)
                VALUES ('doc','private.pdf','application/pdf',8,'private',1260,'arc','c','answer','none');
                INSERT INTO events VALUES ('c',1,'part.added','c',1262,'{"data":{"message_id":"answer","index":3}}'),
                  ('c',2,'turn.finished','c',1500,'{"data":{"message_id":"answer"}}'),
                  ('c',3,'turn.finished','c',1600,'{"data":{"message_id":"other"}}');
            "#)?;
            tx.tx.execute(r#"INSERT INTO messages(id,conversation_id,role,status,created_at,updated_at,parts,attachments,usage,error,model)
                VALUES ('answer','c','assistant','failed',1000,1900,?1,'[]','{"first_token_ms":122}','private error','cloud/chatgpt/gpt-5')"#,[parts.to_string()])?;
            Ok(())
        }).unwrap();
        db
    }
    fn preview(db: &Store) -> Value {
        prepare(
            db,
            "answer",
            &json!({"symptom":"Manca il riepilogo"}),
            false,
        )
        .unwrap()
    }
    #[test]
    fn project_context_belongs_to_one_prepared_call_and_contains_only_presence() {
        let db = fixture();
        let first = presence((true, true, true));
        let second = presence((false, true, false));
        db.write(|tx| {
            for mut flags in [Some(first.clone()), Some(second.clone()), None, Some(json!({"next_check":"private"}))] {
                let mut menu = chat_menu(&json!([]),Some(&json!({})));
                if let Some(value) = flags.as_mut() {
                    value["text"] = json!("private project details");
                    menu["project_context"] = value.clone();
                }
                tx.tx.execute("INSERT INTO turn_observations VALUES ('answer',1040,'model',NULL,'unknown',10,'Auto')",[])?;
                tx.tx.execute("INSERT INTO turn_observations VALUES ('answer',1040,'menu',?1,'recorded',NULL,NULL)",[menu.to_string()])?;
            }
            Ok(())
        }).unwrap();
        let mut data = preview(&db);
        assert!(!data.to_string().contains("private"));
        let events = &data["case"]["events"];
        assert_eq!(events[0]["project_context"], first);
        assert_eq!(events[1]["project_context"], second);
        assert!(events[2].get("project_context").is_none());
        assert!(events[3].get("project_context").is_none());
        data["confirmed"] = json!(true);
        data["language"] = json!("it");
        data["model"] = json!("cloud/chatgpt/gpt-5");
        assert_eq!(
            prepare(&db, "answer", &data, true).unwrap()["case"],
            data["case"]
        );
        data["case"]["events"][0]["project_context"]["next_check"] = json!(false);
        assert_eq!(prepare(&db, "answer", &data, true), Err("changed"));
    }

    #[test]
    fn chat_menu_compares_each_offer_before_combining_rounds_and_rechecks_names() {
        let db = fixture();
        let old = preview(&db);
        assert_eq!(old["case"]["toolsets"][0]["menus"], 0);
        assert_eq!(old["case"]["toolsets"][0]["partial"], true);
        let first = chat_menu(
            &json!([{"function":{"name":"query_table","description":"private SQL"}}]),
            Some(&json!({"content":"private thought"})),
        );
        let second = chat_menu(
            &json!([{"function":{"name":"write_file"}}]),
            Some(
                &json!({"tool_calls":[{"function":{"name":"query_table","arguments":{"q":"private SQL"}}}]}),
            ),
        );
        assert_eq!(chat_menu(&json!([]), Some(&json!({})))["partial"], false);
        let unknown = chat_menu(&json!([{"function":{"name":"private_tool"}}]), None);
        assert_eq!(unknown["partial"], true);
        assert!(!unknown.to_string().contains("private"));
        db.write(|tx| {
            for (at, menu) in [(1040,first), (1050,second)] {
                assert!(!menu.to_string().contains("private"));
                tx.tx.execute("INSERT INTO turn_observations VALUES ('answer',?1,'model',NULL,'unknown',10,'Auto')",[at])?;
                tx.tx.execute("INSERT INTO turn_observations VALUES ('answer',?1,'menu',?2,'recorded',NULL,NULL)",params![at,menu.to_string()])?;
            }
            Ok(())
        }).unwrap();
        let data = preview(&db);
        assert_eq!(
            data["case"]["toolsets"],
            json!([{"scope":"chat","menus":2,"partial":false,
            "offered":["query_table","write_file"],"requested":["query_table"],"outside":["query_table"]}])
        );
        assert!(!data.to_string().contains("private"));
        db.write(|tx| {
            tx.tx.execute("INSERT INTO turn_observations VALUES ('answer',1060,'menu',?1,'recorded',NULL,NULL)",
                [json!({"offered":["private_tool"],"requested":["private_name"],"partial":false}).to_string()])?;
            Ok(())
        }).unwrap();
        let data = preview(&db);
        assert_eq!(data["case"]["toolsets"][0]["partial"], true);
        assert!(!data.to_string().contains("private"));
    }

    #[test]
    fn project_offers_only_include_actor_tools_and_registered_attempts() {
        let mut project = Toolset::default();
        project.project(&[
            json!({"kind":"model_request","role":"actor","tools":["read_file","write_file","private"]}),
            json!({"kind":"model_request","role":"review","tools":["run_command"]}),
            json!({"kind":"intent","tool":"read_file","arguments":"private path"}),
        ]);
        assert_eq!(
            project.summary("project"),
            json!({"scope":"project","menus":1,"partial":true,
            "offered":["read_file","write_file"],"requested":["read_file"],"outside":[]})
        );
    }

    #[test]
    fn assignment_is_its_own_case_with_only_typed_result_and_change_state() {
        let db = fixture();
        db.write(|tx|{
            tx.tx.execute_batch(r#"
                INSERT INTO external_assignments(id,conversation_id,workspace,agent,model,task,status,result,started_at,finished_at)
                  VALUES ('private-id','c','private dir','grok','private model','private task','completed','private output',2000,3005),
                         ('failed','c','private dir','claude',NULL,'private task','failed','quota',1200,1210);
                CREATE TABLE IF NOT EXISTS external_changes(assignment_id TEXT PRIMARY KEY,mode TEXT,source_id TEXT,proposal TEXT,manifest TEXT);
                INSERT INTO external_changes (assignment_id,mode,proposal) VALUES ('private-id','edit','{"state":"pending","data":"private"}');
            "#)?;
            Ok(())
        }).unwrap();
        let id = "agent:private-id";
        assert_eq!(list(&db).unwrap()[0]["id"], id);
        let mut data = prepare(&db, id, &json!({"symptom":""}), false).unwrap();
        assert!(!data.to_string().contains("private"));
        assert_eq!(
            data["case"]["events"],
            json!([
                {"kind":"proposal_request","name":"Grok","at_ms":0,"duration_ms":1005,"outcome":"complete"},
                {"kind":"proposal","name":null,"at_ms":null,"duration_ms":null,"outcome":"pending"}
            ])
        );
        assert_eq!(
            prepare(&db, "agent:failed", &data, false).unwrap()["case"]["events"][0]["outcome"],
            "quota"
        );
        assert!(!preview(&db).to_string().contains("Grok"));
        data["model"] = json!("cloud/chatgpt/gpt-5");
        data["language"] = json!("it");
        data["confirmed"] = json!(true);
        assert_eq!(prepare(&db, id, &data, true).unwrap()["case"], data["case"]);
        db.write(|tx| {
            tx.tx.execute(
                "UPDATE external_changes SET proposal=json_set(proposal,'$.state','applied')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(prepare(&db, id, &data, true), Err("changed"));
    }

    #[test]
    fn project_actions_are_bound_to_this_turn_with_no_raw_journal_data() {
        use earendel_job::journal::{self, Journal};
        let db = fixture();
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(store::new_id());
        std::fs::create_dir(&root).unwrap();
        let at = store::now_ms();
        let data = json!({"id":"j","conversation_id":"c","message_id":"answer",
            "project":"private title","project_dir":root,"request":"private text",
            "status":"stopped","started_at":at,"finished_at":at + 5000,"changes":[],"steps":[]});
        db.write(|tx| {
            tx.tx.execute(
                "INSERT INTO jobs VALUES ('j','c','stopped',?1,?2)",
                params![at, data.to_string()],
            )?;
            tx.tx.execute(
                "UPDATE messages SET parts=?1,created_at=?2 WHERE id='answer'",
                params![json!([{"type":"job","job_id":"j"}]).to_string(), at],
            )?;
            Ok(())
        })
        .unwrap();
        for (msg, name) in [("answer", "apply_edit"), ("another", "run_command")] {
            let j = Journal::start_at(
                &root,
                msg,
                json!({
                    "chat_id":super::super::gate::key("c",msg,"j"),"request":"private request"
                }),
                &Default::default(),
                false,
            )
            .unwrap();
            j.model_call(
                1,
                "actor",
                &json!({"earendel_reasoning":{"model":"Gemma private"}}),
            );
            let call = j.intent(
                1,
                name,
                &json!({"path":"private folder","command":"private command"}),
            );
            j.result(
                &call,
                &json!({"ok":false,"reason":"edit_source_missing","detail":"private text"}),
                None,
                None,
            );
            let other = j.intent(2, "private_tool", &json!({}));
            j.result(
                &other,
                &json!({"ok":false,"reason":"private error"}),
                None,
                None,
            );
            j.intent(3, "read_file", &json!({"path":"private.txt"}));
            j.end("stopped", &Value::Null, None);
        }
        let trace = preview(&db);
        let path = root.join(journal::DIR).join("answer.jsonl");
        let target = root.join("copy");
        std::fs::rename(&path, &target).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let linked = preview(&db);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(!linked.to_string().contains("apply_edit"));
        let events = trace["case"]["events"].as_array().unwrap();
        assert!(
            events
                .iter()
                .any(|e| e["name"] == "apply_edit" && e["outcome"] == "edit_source_missing"),
            "{trace}"
        );
        assert!(events
            .iter()
            .any(|e| e["name"] == "read_file" && e["outcome"] == "unknown"));
        assert!(!trace.to_string().contains("private"));
        assert!(!trace.to_string().contains("run_command"));
        assert!(trace["case"]["model"].is_null());
    }

    #[test]
    fn action_labels_cover_the_job_registry_and_keep_helper_checks_distinct() {
        use earendel_job::developer_tools::{TOOL_ARGUMENTS, WEB_TOOL_ARGUMENTS};
        for (name, _, _) in TOOL_ARGUMENTS.iter().chain(WEB_TOOL_ARGUMENTS.iter()) {
            assert_eq!(project_tool(name), Some(*name), "{name}");
        }
        assert_eq!(project_tool("external_private_tool"), None);
        let rows = vec![
            json!({"kind":"check","stage":"helper_check","ok":true,"profile":"private"}),
            json!({"kind":"check","stage":"check","ok":false}),
            json!({"kind":"command","ok":false,"cancelled":true}),
            json!({"kind":"command","ok":false,"timed_out":true}),
            json!({"kind":"check","stage":"edit_required"}),
        ];
        let events = project_events(&rows, 0);
        assert_eq!(events.len(), 4);
        assert_eq!(events[0]["name"], "helper_check");
        assert!(events[1]["name"].is_null());
        assert_eq!(events[2]["outcome"], "stopped");
        assert_eq!(events[3]["outcome"], "timed_out");
        assert!(!json!(events).to_string().contains("private"));
    }

    #[test]
    fn only_a_single_known_actor_can_label_a_job() {
        let catalog = json!({"models":[{"title":"Gemma 4 E4B"}]});
        let local = json!({"kind":"model","role":"actor","model":"Gemma 4 E4B"});
        let other = json!({"kind":"model","role":"actor","model":"Gemma private"});
        assert_eq!(
            project_model(std::slice::from_ref(&local), &catalog),
            Some("Gemma 4 E4B")
        );
        assert_eq!(project_model(std::slice::from_ref(&other), &catalog), None);
        assert_eq!(project_model(&[local, other], &catalog), None);
        let rows = [
            json!({"kind":"intent","tool":"write_file","call_id":"1.0","t":"2026-01-01T10:00:00.005Z"}),
            json!({"kind":"intent","tool":"read_file","call_id":"2.0","t":"2026-01-01T10:00:00.011Z"}),
            json!({"kind":"result","call_id":"2.0","ok":true,"t":"2026-01-01T10:00:00.013Z"}),
            json!({"kind":"result","call_id":"1.0","ok":true,"effect_state":"not_applied","t":"2026-01-01T10:00:00.020Z"}),
        ];
        let events = project_events(
            &rows,
            earendel_job::journal::parse_timestamp("2026-01-01T10:00:00.000Z").unwrap(),
        );
        assert_eq!(events[0]["outcome"], "unknown");
        assert_eq!(events[0]["duration_ms"], 15);
        assert_eq!(events[1]["outcome"], "ok");
        assert_eq!(events[1]["duration_ms"], 2);
    }

    #[test]
    fn stopped_project_and_typed_steps_are_visible_without_project_data() {
        let db = fixture();
        let data = json!({"id":"j","conversation_id":"c","message_id":"answer",
          "project":"private title","project_dir":"/private/path","request":"private text",
          "status":"stopped","started_at":1130,"finished_at":1340,"changes":[],
          "steps":[{"kind":"note","at":1131,"title":"private note","seq":1,"status":"ok"},
                   {"kind":"command","at":1150,"title":"private command","seq":2,"status":"error","exit_code":1},
                   {"kind":"tool","at":1160,"title":"private tool","seq":3,"status":"ok"}]});
        db.write(|tx| {
            tx.tx.execute(
                "INSERT INTO jobs VALUES ('j','c','stopped',1130,?1)",
                [data.to_string()],
            )?;
            tx.tx.execute(
                "UPDATE messages SET parts=?1 WHERE id='answer'",
                [json!([{"type":"job","job_id":"j"}]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
        let old = preview(&db);
        assert_eq!(old["case"]["events"][0]["kind"], "job");
        assert_eq!(old["case"]["events"][0]["outcome"], "stopped");
        assert_eq!(old["case"]["events"][0]["duration_ms"], 210);
        assert_eq!(old["case"]["events"][1]["kind"], "command");
        assert_eq!(old["case"]["events"][1]["at_ms"], 150);
        assert_eq!(old["case"]["events"][1]["outcome"], "error");
        assert_eq!(old["case"]["events"][2]["kind"], "tool");
        assert!(old["case"]["events"][2]["name"].is_null());
        assert!(!old.to_string().contains("private"));
        db.write(|tx| {
            tx.tx.execute(
                "UPDATE jobs SET data=json_set(data,'$.message_id','other') WHERE id='j'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(preview(&db)["case"]["events"][0]["kind"], "finish");
    }
    #[test]
    fn projections_exclude_chat_text_secrets_and_guesses() {
        let db = fixture();
        assert_eq!(list(&db).unwrap()[0]["title"], "private title");
        let p = preview(&db);
        assert!(!p.to_string().contains("private"));
        let c = &p["case"];
        assert!(c["model"].is_null());
        assert_eq!(c["duration_ms"], 500);
        assert_eq!(c["first_token_ms"], 122);
        let e = &c["events"];
        assert_eq!(e[0]["outcome"], "error");
        assert_eq!(e[0]["duration_ms"], 11);
        assert_eq!(e[1]["kind"], "write");
        assert_eq!(e[2]["name"], "PDF");
        assert_eq!(e[2]["at_ms"], 262);
        assert!(e[3]["name"].is_null() && e[3]["duration_ms"].is_null());
        assert_eq!(e[4]["outcome"], "failed");
        assert_eq!(e.as_array().unwrap().len(), 5);
    }
    #[test]
    fn confirmation_and_unchanged_snapshot_required_with_no_key_fallback() {
        let db = fixture();
        let mut p = preview(&db);
        p["model"] = json!("cloud/chatgpt/gpt-5");
        p["language"] = json!("it");
        p["other"] = json!("private secret");
        assert_eq!(prepare(&db, "answer", &p, true), Err("invalid"));
        p["confirmed"] = json!(true);
        let payload = prepare(&db, "answer", &p, true).unwrap();
        assert_eq!(payload["case"], p["case"]);
        assert_eq!(payload.as_object().unwrap().len(), 4);
        assert!(!payload.to_string().contains("private"));
        p["model"] = json!("cloud/openai/gpt-5");
        assert_eq!(prepare(&db, "answer", &p, true), Err("permission"));
        p["model"] = json!("cloud/chatgpt/gpt-5");
        p["case"]["extra"] = json!("private");
        assert_eq!(prepare(&db, "answer", &p, true), Err("changed"));
        for secret in [
            "password: ciao",
            "sk-proj-xxxx",
            "Bearer abc",
            "api_key: z",
            "me@example.org",
            "/Users/a",
            "token=abc",
        ] {
            assert_eq!(
                prepare(&db, "answer", &json!({"symptom":secret}), false),
                Err("sensitive")
            );
        }
    }
    #[test]
    fn model_and_file_receipts_stay_in_their_turn_and_disappear_on_delete() {
        let db = fixture();
        let old = preview(&db);
        db.write(|tx|{
            tx.tx.execute("INSERT INTO turn_observations VALUES ('answer',1040,'model','Qwen4 35B-A3B','ok',90,'gpt-5')",[])?;
            Ok(())
        }).unwrap();
        for (kind, outcome) in [
            ("download", "requested"),
            ("download", "ok"),
            ("reopen", "loaded"),
        ] {
            let res = file_receipt(
                &db,
                "answer",
                &json!({"attachment_id":"doc","kind":kind,"outcome":outcome,"path":"private"}),
            )
            .unwrap();
            assert_eq!(res["ok"], true);
        }
        let p = preview(&db);
        assert_ne!(p, old);
        assert_eq!(p["case"]["requested"], "gpt-5");
        assert_eq!(p["case"]["model"], "Qwen4 35B-A3B");
        assert_eq!(p["case"]["events"][0]["kind"], "model");
        assert_eq!(p["case"]["events"][6]["outcome"], "requested");
        assert_eq!(p["case"]["events"][7]["outcome"], "ok");
        assert_eq!(p["case"]["events"][8]["kind"], "reopen");
        assert!(!p.to_string().contains("private"));
        assert_ne!(
            file_receipt(
                &db,
                "answer",
                &json!({"attachment_id":"doc","kind":"model","outcome":"ok"})
            )
            .unwrap()["ok"],
            true
        );
        db.write(|tx| {
            tx.tx.execute("DELETE FROM conversations", [])?;
            assert_eq!(
                tx.tx
                    .query_row("SELECT COUNT(*) FROM turn_observations", [], |r| r
                        .get::<_, i64>(0))?,
                0
            );
            Ok(())
        })
        .unwrap();
    }
}

#[test]
fn keep_dated_plan_model_ids_but_withhold_credentials_and_personal_paths() {
    assert_eq!(title("gpt-6-sol-2026-12-01"), Some("gpt-6-sol-2026-12-01"));
    assert_eq!(title("gpt-5-sk-xxxxxxxxxx"), None);
    assert_eq!(title("Qwen /Users/person/a.gguf"), None);
    assert_eq!(title("qwen3.6:35b-coding"), None);
}
