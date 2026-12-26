//! One explicit, noninteractive review or edit. A CLI receives the task on stdin, never
//! as terminal input, shell text, a command-line argument or a chat transcript.
//! Keep the task, final reply and any proposed diff. Never replay a run.
mod activity;
pub(crate) mod connector_bridge;
pub(crate) mod scoped;
mod dispatch;
pub(crate) mod edits;
mod grok;
use activity::{AssignmentActivity, CodexEvents};
use dispatch::Route;
#[cfg(test)]
pub(crate) use dispatch::REVIEW;

use super::{lock, managed};
use crate::service::ChatService;
use crate::store::{new_id, now_ms, sha256_hex, StoreError, R};
use rusqlite::{params, OptionalExtension};
use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};
use rustix::process::{kill_process_group, Pid, Signal};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_ACTIVE: usize = 4;
const MAX_CAPTURE: usize = 1 << 20;
const MAX_REPLY: usize = 32_000;
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(8);
pub(crate) type TurnStop = tokio::sync::watch::Receiver<bool>;

#[derive(Clone, Debug, Serialize)]
pub(crate) struct ReviewDispatch {
    pub(crate) state: String,
    pub(crate) recovered: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) review_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Assignment {
    pub(crate) id: String,
    pub(crate) conversation_id: String,
    pub(crate) agent: String,
    pub(crate) mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) source_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) proposal: Option<edits::Proposal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) review_dispatch: Option<ReviewDispatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) repair_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) revision_of: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) verdict: Option<String>,
    #[serde(skip)]
    manifest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    pub(crate) task: String,
    pub(crate) status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) activity: Option<AssignmentActivity>,
    pub(crate) result: String,
    started_at: i64,
    finished_at: Option<i64>,
    exit_code: Option<i32>,
}

pub(crate) fn workspace(cwd: &Path) -> String {
    // The API supplies the canonical path. A replacement folder at the same
    // path must not inherit the previous project's reviews.
    let mut key = cwd.as_os_str().as_encoded_bytes().to_vec();
    if let Ok(meta) = cwd.metadata() {
        key.extend_from_slice(&meta.dev().to_le_bytes());
        key.extend_from_slice(&meta.ino().to_le_bytes());
    }
    sha256_hex(&key)
}

const SELECT: &str =
    "SELECT a.*, COALESCE(c.mode,'review') AS mode, c.source_id, c.proposal, c.manifest,
      d.state AS dispatch_state,d.recovered,d.review_id,cycle.state AS repair_state,parent.root_id AS revision_of,v.verdict
    FROM external_assignments a LEFT JOIN external_changes c ON a.id=c.assignment_id
    LEFT JOIN external_review_dispatch d ON a.id=d.assignment_id
    LEFT JOIN external_repair_cycles cycle ON a.id=cycle.root_id
    LEFT JOIN external_repair_cycles parent ON a.id=parent.revision_id
    LEFT JOIN external_review_verdicts v ON a.id=v.review_id";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Assignment> {
    Ok(Assignment {
        id: r.get("id")?,
        conversation_id: r.get("conversation_id")?,
        agent: r.get("agent")?,
        mode: r.get("mode")?,
        source_id: r.get("source_id")?,
        repair_state: r.get("repair_state")?,
        revision_of: r.get("revision_of")?,
        verdict: r.get("verdict")?,
        review_dispatch: match r.get::<_, Option<String>>("dispatch_state")? {
            Some(state) => Some(ReviewDispatch {
                state,
                recovered: r.get("recovered")?,
                review_id: r.get("review_id")?,
            }),
            None => None,
        },
        proposal: r
            .get::<_, Option<String>>("proposal")?
            .map(|s| serde_json::from_str(&s))
            .transpose()
            .map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    r.as_ref().column_index("proposal").unwrap_or(0),
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?,
        manifest: r.get("manifest")?,
        model: r.get("model")?,
        task: r.get("task")?,
        status: r.get("status")?,
        activity: None,
        result: r.get("result")?,
        started_at: r.get("started_at")?,
        finished_at: r.get("finished_at")?,
        exit_code: r.get("exit_code")?,
    })
}

fn assignment(db: &rusqlite::Connection, chat: &str, key: &str, id: &str) -> R<Assignment> {
    db.query_row(
        &format!("{SELECT} WHERE a.id=?1 AND a.conversation_id=?2 AND a.workspace=?3"),
        params![id, chat, key],
        row,
    )
    .optional()?
    .ok_or_else(|| StoreError::not_found("assignment"))
}

fn unavailable() -> StoreError {
    StoreError::new("unavailable", "The external agent is not available.")
}

fn control(c: char) -> bool {
    c.is_control() && !matches!(c, '\t' | '\r' | '\n')
}

// Reject obvious pasted credentials before sending or persisting. Never
// record raw tool events, stderr, headers or failed provider responses.
fn sensitive(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "private key-----",
        "authorization:",
        "set-cookie:",
        "bearer ",
        "github_pat_",
        "password=",
        "api_key=",
        "api-key:",
        "access_token=",
    ]
    .iter()
    .any(|key| lower.contains(key))
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'))
            .any(|word| {
                word.len() > 15
                    && [
                        "sk-", "xai-", "ghp_", "gho_", "xoxb-", "xoxp-", "akia", "sk_live_", "eyjh",
                    ]
                    .iter()
                    .any(|prefix| word.starts_with(prefix))
            })
}

fn validate(agent: &str, task: &str) -> R<()> {
    if !matches!(agent, "codex" | "codex-local" | "claude" | "grok")
        || task.is_empty()
        || task.chars().count() > 8000
        || task.chars().any(control)
        || sensitive(task)
    {
        return Err(StoreError::invalid(
            "Choose Codex, Claude or Grok and enter 1 to 8000 characters without credentials.",
        ));
    }
    Ok(())
}

fn guard_path() -> R<std::path::PathBuf> {
    let guard = std::env::current_exe()?.with_file_name("earendel-engine");
    if !managed::executable(&guard) {
        return Err(unavailable());
    }
    Ok(guard)
}

/// Check the same launchers and profile boundaries as the actual commands.
/// No subprocess, credential access, new profile or network request here.
pub(crate) fn installed_reviewers() -> Option<crate::service::DelegationReviewers> {
    guard_path().ok()?;
    managed::agent("codex")?;
    Some(crate::service::DelegationReviewers {
        claude: managed::agent("claude").is_some() && managed::claude_environment().is_some(),
        grok: managed::agent("grok").is_some() && managed::grok_environment(None).is_some(),
    })
}

// The signed app already ships a parent-death guard. It runs the requested
// executable directly in its own group and stops that group on host loss.
// No engine server is started by this subcommand.
fn guarded(program: &str, cwd: &Path) -> R<Command> {
    let mut command = earendel_child::command(guard_path()?);
    command
        .arg("guard")
        .arg(std::process::id().to_string())
        .arg("--")
        .arg(program)
        .current_dir(cwd)
        .env_clear()
        .env("HOME", earendel_sandbox::workspace::home())
        .env("PATH", managed::PATH)
        .env("SHELL", "/bin/sh")
        .env("LANG", "en_US.UTF-8")
        .env("TERM", "dumb")
        .env("NO_COLOR", "1");
    Ok(command)
}

struct Plan {
    model: Option<String>,
    discovery: Option<Command>,
    review: Command,
    grok: Option<grok::Profile>,
    copy: Option<edits::Copy>,
}

const CODEX_FLAGS: &[&str] = &[
    "--no-daemon",
    "-a",
    "never",
    "--disable",
    "hooks",
    "--disable",
    "plugins",
    "--disable",
    "apps",
    "--disable",
    "multi_agent",
    "--disable",
    "multi_agent_v2",
];

fn codex_review(command: &mut Command, local: Option<&str>) -> R<()> {
    command
        .args(CODEX_FLAGS)
        .args(["exec", "--ephemeral", "--ignore-rules"]);
    if let Some(model) = local {
        // The API checks that the id names an installed local model. No
        // profile, fallback, model or endpoint is chosen from the prompt.
        if model.is_empty()
            || model.starts_with('-')
            || model.len() > 256
            || model.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(StoreError::invalid("Choose a local model."));
        }
        let provider = format!(
            r#"model_providers.earendel={{name="Earendel", base_url="{}/v1", wire_api="responses", requires_openai_auth=false}}"#,
            earendel_address::url()
        );
        command.args([
            "--ignore-user-config",
            "-c",
            r#"web_search="disabled""#,
            "-c",
            r#"model_provider="earendel""#,
            "-c",
            &provider,
            "-c",
            "analytics.enabled=false",
            "-c",
            "check_for_update_on_startup=false",
            "-m",
            model,
        ]);
    } else {
        command.args(["-c", r#"web_search="disabled""#]);
    }
    command.args([
        "--sandbox",
        "read-only",
        "--skip-git-repo-check",
        "--color",
        "never",
        "--json",
    ]);
    if local.is_some() {
        command.arg("-");
    }
    Ok(())
}

// --ignore-user-config skips config.toml but still looks for authentication
// in CODEX_HOME. Keep this mode separate even from the preview's cloud CLI.
fn local_home(command: &mut Command, support: &Path) -> R<()> {
    let path = support.join("codex-local");
    if !path.is_absolute() {
        return Err(unavailable());
    }
    if let Err(e) = std::fs::DirBuilder::new().mode(0o700).create(&path) {
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(unavailable());
        }
    }
    let meta = path.symlink_metadata().map_err(|_| unavailable())?;
    if !meta.is_dir()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o077 != 0
    {
        return Err(unavailable());
    }
    command.env("CODEX_HOME", path);
    Ok(())
}

fn commands(agent: &str, cwd: &Path, local_model: Option<(&str, &str)>) -> R<Plan> {
    let local = agent == "codex-local";
    if local != local_model.is_some() {
        return Err(StoreError::invalid(
            "Local model selection does not match the agent.",
        ));
    }
    let program = managed::agent(if local { "codex" } else { agent }).ok_or_else(unavailable)?;
    let mut review = guarded(&program, cwd)?;
    let mut grok = None;
    let discovery = match agent {
        "grok" => {
            let mut inspect = guarded(&program, cwd)?;
            grok = Some(grok::prepare(&mut inspect, &mut review)?);
            Some(inspect)
        }
        "codex-local" => {
            codex_review(&mut review, local_model.map(|(id, _)| id))?;
            local_home(&mut review, &earendel_address::support_dir())?;
            None
        }
        "codex" => {
            codex_review(&mut review, None)?;
            let mut list = guarded(&program, cwd)?;
            list.args(CODEX_FLAGS).args(["mcp", "list", "--json"]);
            Some(list)
        }
        "claude" => {
            review.envs(managed::claude_environment().ok_or_else(unavailable)?);
            review.args([
                "-p",
                "--restricted",
                "--safe-mode",
                "--strict-mcp-config",
                "--disable-slash-commands",
                "--tools",
                "Read,Glob,Grep",
                "--permission-prompts",
                "none",
                "--permission-mode",
                "dontAsk",
                "--no-session-persistence",
                "--output-format",
                "json",
            ]);
            None
        }
        _ => return Err(StoreError::invalid("Unknown agent.")),
    };
    Ok(Plan {
        model: local_model.map(|(_, name)| name.to_owned()),
        discovery,
        review,
        grok,
        copy: None,
    })
}

// Setting mcp_servers={} in Codex merges with configured servers. Disable
// each one explicitly instead. Only consume the names, never log the config.
fn disable_servers(review: &mut Command, bytes: &[u8]) -> Option<()> {
    #[derive(Deserialize)]
    struct Server {
        name: String,
    }
    let servers: Vec<Server> = serde_json::from_slice(bytes).ok()?;
    if servers.len() > 256 {
        return None;
    }
    for server in servers {
        let name = server.name;
        if name.is_empty()
            || name.len() > 128
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return None;
        }
        review
            .arg("-c")
            .arg(format!("mcp_servers.{name}.enabled=false"));
    }
    review.arg("-");
    Some(())
}

fn failure(text: &str) -> &'static str {
    let s = text.to_ascii_lowercase();
    if [
        "not logged in",
        "not signed in",
        "grok login",
        "please run /login",
        "not authenticated",
        "unauthorized",
        "authentication",
        "401",
        "sign in",
        "invalid api key",
        "missing api key",
    ]
    .iter()
    .any(|v| s.contains(v))
    {
        "sign_in"
    } else if ["quota", "rate limit", "usage limit", "429"]
        .iter()
        .any(|v| s.contains(v))
    {
        "quota"
    } else {
        "agent_failed"
    }
}

fn reply(agent: &str, bytes: &[u8], code: Option<i32>) -> Result<String, &'static str> {
    let text = final_message(agent, bytes, code)?;
    clean_reply(&text)
}

fn final_message(agent: &str, bytes: &[u8], code: Option<i32>) -> Result<String, &'static str> {
    let mut answer = None;
    let mut completed = false;
    let mut error = None;
    if agent == "grok" {
        let value = serde_json::from_slice::<Value>(bytes).map_err(|_| "invalid_reply")?;
        // A refusal or token limit can still exit 0 with subtype=success.
        // Never forward partial text, tool output, thoughts or diagnostics.
        if value["type"] == "error" {
            return Err(failure(value["message"].as_str().unwrap_or_default()));
        }
        completed = value["type"] == "result"
            && value["subtype"] == "success"
            && value["is_error"] == false
            && value["stopReason"] == "end_turn"
            && value["error"].is_null();
        answer = value["result"].as_str().map(str::to_owned);
    } else if agent == "claude" {
        if let Ok(v) = serde_json::from_slice::<Value>(bytes) {
            if v["type"] == "result" && v["subtype"] == "success" && v["is_error"] == false {
                completed = true;
                answer = v["result"].as_str().map(str::to_owned);
            } else {
                error = Some(failure(v["result"].as_str().unwrap_or_default()));
            }
        }
    } else {
        for line in bytes.split(|c| *c == b'\n') {
            let Ok(v) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            match v["type"].as_str() {
                Some("item.completed")
                    if v["item"]["type"] == "agent_message"
                        && v["item"]["phase"] != "commentary" =>
                {
                    answer = v["item"]["text"].as_str().map(str::to_owned);
                }
                Some("turn.completed") => completed = true,
                Some("turn.failed") => {
                    error = Some(failure(v["error"]["message"].as_str().unwrap_or_default()))
                }
                Some("error") => error = Some(failure(v["message"].as_str().unwrap_or_default())),
                _ => {}
            }
        }
    }
    if code != Some(0) || !completed {
        return Err(error.unwrap_or(if code == Some(0) {
            "invalid_reply"
        } else {
            "agent_failed"
        }));
    }
    answer.ok_or("invalid_reply")
}

fn clean_reply(text: &str) -> Result<String, &'static str> {
    let text = text.trim();
    if text.is_empty() || sensitive(text) {
        return Err("invalid_reply");
    }
    let mut clean: String = text
        .chars()
        .filter(|c| !control(*c))
        .take(MAX_REPLY)
        .collect();
    if text.chars().count() > MAX_REPLY {
        clean.push_str("\n[…]");
    }
    Ok(clean)
}

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        // Never signal a pid read from disk, or one after reaping the leader.
        if matches!(self.0.try_wait(), Ok(None)) {
            if let Some(pid) = Pid::from_raw(self.0.id() as i32) {
                let _ = kill_process_group(pid, Signal::KILL);
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

impl Process {
    fn spawn(cmd: &mut Command, with_input: bool) -> io::Result<Self> {
        let proc = Self(
            cmd.process_group(0)
                .stdin(if with_input {
                    Stdio::piped()
                } else {
                    Stdio::null()
                })
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?,
        );
        if let Some(fd) = &proc.0.stdin {
            fcntl_setfl(fd, fcntl_getfl(fd)? | OFlags::NONBLOCK)?;
        }
        if let Some(fd) = &proc.0.stdout {
            fcntl_setfl(fd, fcntl_getfl(fd)? | OFlags::NONBLOCK)?;
        }
        Ok(proc)
    }
}

struct Running {
    assignment: Assignment,
    // Keep only the live stop signal. Holding the TurnSink itself would
    // retain the host and prevent ordinary process teardown on restart.
    stop: Option<TurnStop>,
    last_permission: Instant,
    // Transport-only review guidance must not change the stored user task.
    input: String,
    workspace: String,
    process: Process,
    _bridge: Option<connector_bridge::Bridge>,
    grok: Option<grok::Profile>,
    copy: Option<edits::Copy>,
    next: Option<Command>,
    start: Instant,
    sent: usize,
    out: VecDeque<u8>,
    events: CodexEvents,
}

impl Running {
    fn new(
        assignment: Assignment,
        workspace: String,
        mut plan: Plan,
        stop: Option<TurnStop>,
        route: Route<'_>,
        scope: Option<Arc<scoped::DelegateScope>>,
    ) -> io::Result<Self> {
        let mut prompt = dispatch::provider_input(route, &assignment.task);
        let bridge = match scope {
            Some(scope) => scope.prepare(&assignment, &mut plan, &mut prompt)?,
            None => None,
        };
        let input = plan
            .copy
            .as_ref()
            .and_then(|copy| copy.review_input(&prompt))
            .unwrap_or(prompt);
        let (process, next) = if let Some(mut discovery) = plan.discovery {
            (Process::spawn(&mut discovery, false)?, Some(plan.review))
        } else {
            (Process::spawn(&mut plan.review, true)?, None)
        };
        if let Some(b) = &bridge {
            b.bind_guard(process.0.id());
        }
        Ok(Self {
            _bridge: bridge,
            assignment,
            stop,
            last_permission: Instant::now(),
            input,
            workspace,
            process,
            grok: plan.grok,
            copy: plan.copy,
            next,
            start: Instant::now(),
            sent: 0,
            out: VecDeque::new(),
            events: CodexEvents::new(),
        })
    }

    // Nonblocking on both pipes. Cap each drain so Stop also works with a
    // CLI that never reads stdin, emits endless logs or stalls in discovery.
    fn tick(&mut self) -> io::Result<bool> {
        let child = &mut self.process.0;
        if self.next.is_some() && self.start.elapsed() > DISCOVERY_TIMEOUT {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if let Some(stdin) = &mut child.stdin {
            let input = self.input.as_bytes();
            match stdin.write(&input[self.sent..]) {
                Ok(n) => self.sent += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {
                    child.stdin.take();
                }
                Err(e) => return Err(e),
            }
            if self.sent == input.len() {
                child.stdin.take();
            }
        }
        let exited = child.try_wait()?;
        // Discovery, Claude and Grok each return one JSON document. Codex
        // exec --json streams JSONL, including edits with an output schema.
        let jsonl = self.next.is_none()
            && matches!(self.assignment.agent.as_str(), "codex" | "codex-local");
        let mut buf = [0; 16 * 1024];
        for _ in 0..16 {
            match child.stdout.as_mut().expect("piped stdout").read(&mut buf) {
                Ok(0) => break,
                Ok(n) if jsonl => self.events.append(&mut self.out, &buf[..n]),
                Ok(n) => {
                    self.out.extend(&buf[..n]);
                    if self.out.len() > MAX_CAPTURE {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        let Some(status) = exited else {
            return Ok(false);
        };
        if let Some(mut review) = self.next.take() {
            let discovery = self.out.make_contiguous();
            if let Some(profile) = &self.grok {
                if !status.success() || !profile.safe(discovery, review.get_current_dir()) {
                    self.assignment.status = "failed".into();
                    self.assignment.exit_code = status.code();
                    self.assignment.result = "unsafe_config".into();
                    return Ok(true);
                }
            } else if !status.success() || disable_servers(&mut review, discovery).is_none() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.out = VecDeque::new();
            self.process = Process::spawn(&mut review, true)?;
            return Ok(false);
        }
        let a = &mut self.assignment;
        a.exit_code = status.code();
        let out = self.out.make_contiguous();
        let result = if let Some(copy) = self.copy.as_ref().filter(|_| a.mode == "edit") {
            final_message(&a.agent, out, a.exit_code).and_then(|text| {
                if self.sent != self.input.len() {
                    return Err("agent_failed");
                }
                let (summary, proposal) = copy.proposal(&text)?;
                a.proposal = Some(proposal);
                Ok(summary)
            })
        } else {
            reply(&a.agent, out, a.exit_code)
        };
        match result {
            Ok(text) if self.sent == self.input.len() => {
                a.status = "completed".into();
                a.result = text;
            }
            other => {
                a.status = "failed".into();
                a.result = other.err().unwrap_or("agent_failed").into();
            }
        }
        Ok(true)
    }
}

#[derive(Default)]
pub(crate) struct Assignments(
    Mutex<HashMap<String, Running>>,
    Mutex<Vec<std::sync::Weak<scoped::DelegateScope>>>,
);

impl ChatService {
    pub(crate) fn check_turn(&self, stop: Option<&TurnStop>) -> R<()> {
        if let Some(rx) = stop {
            self.require_open()?;
            if *rx.borrow() {
                return Err(StoreError::new(
                    "cancelled",
                    "The person stopped this task.",
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn cancel_assignments(&self, conversation: &str) {
        let mut active = lock(&self.0.assignments.0);
        active.retain(|_, child| child.assignment.conversation_id != conversation);
        if self.store_of(conversation).write(|tx|{
            tx.tx.execute(
                "UPDATE external_review_dispatch SET state='blocked' WHERE state='queued'
                 AND assignment_id IN (SELECT id FROM external_assignments WHERE conversation_id=?1)",
                [conversation],
            )?;
            tx.tx.execute(
                "UPDATE external_assignments SET status='cancelled',finished_at=?2
             WHERE conversation_id=?1 AND status='running'",
                params![conversation, now_ms()],
            )?;
            Ok(())
        }).is_err()
        {
            eprintln!("Could not persist cancellation of external reviews.");
        }
    }

    pub(crate) fn recover_assignments(&self) -> R<()> {
        self.recover_dispatches()?;
        self.resume_project_checks();
        Ok(())
    }

    pub(crate) fn list_assignments(&self, conversation: &str, cwd: &Path) -> R<Vec<Assignment>> {
        let key = workspace(cwd);
        // Release SQLite before taking the live assignments lock. The exit
        // worker holds that lock while it commits a terminal status.
        let mut items = self.store_of(conversation).read(|db| {
            let mut stmt = db.prepare(&format!("{SELECT} WHERE a.conversation_id=?1
                 AND a.workspace=?2 ORDER BY (a.status='running') DESC, a.started_at DESC, a.rowid DESC LIMIT 50"))?;
            let rows = stmt.query_map(params![conversation, key], row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })?;
        if items.iter().any(|a| a.status == "running") {
            let active = lock(&self.0.assignments.0);
            for item in items.iter_mut().filter(|a| a.status == "running") {
                if let Some(run) = active
                    .get(&item.id)
                    .filter(|r| r.assignment.conversation_id == conversation && r.workspace == key)
                {
                    item.activity = run.events.latest;
                }
            }
        }
        Ok(items)
    }

    pub(crate) fn start_assignment(
        &self,
        conversation: &str,
        cwd: &Path,
        agent: &str,
        task: &str,
        mode: &str,
        source_id: Option<&str>,
        local_model: Option<(&str, &str)>,
        reviewer: Option<(&str, &str, bool)>,
        confirmation: Option<(&str, TurnStop)>,
    ) -> R<Assignment> {
        let expected_workspace = confirmation.as_ref().map(|(key, _)| *key);
        let task = task.trim();
        validate(agent, task)?;
        if expected_workspace.is_some_and(|key| workspace(cwd) != key) {
            return Err(StoreError::new(
                "project_changed",
                "The project changed after confirmation.",
            ));
        }
        let route = match reviewer {
            Some((project, "claude", true))
                if mode == "edit" && agent == "codex" && !project.trim().is_empty() =>
            {
                Route::Cycle { project }
            }
            Some((project, reviewer @ ("claude" | "grok"), false))
                if mode == "edit" && agent == "codex" && !project.trim().is_empty() =>
            {
                Route::Authorize { project, reviewer }
            }
            Some(_) => {
                return Err(StoreError::invalid(
                    "Choose a supported reviewer for this edit.",
                ))
            }
            None => Route::Manual,
        };
        let plan = match (mode, source_id, agent) {
            ("review", None, _) => commands(agent, cwd, local_model)?,
            ("edit", None, "codex") if local_model.is_none() => edits::edit_plan(cwd)?,
            ("review", Some(id), "claude" | "grok") if local_model.is_none() => {
                let source = assignment(
                    &self.store_of(conversation).conn(),
                    conversation,
                    &workspace(cwd),
                    id,
                )?;
                edits::review_plan(cwd, agent, &source)?
            }
            _ => {
                return Err(StoreError::invalid(
                    "Choose a Codex edit or a supported review.",
                ))
            }
        };
        if expected_workspace
            .is_some_and(|key| !plan.copy.as_ref().is_some_and(|c| c.workspace == key))
        {
            return Err(StoreError::new(
                "project_changed",
                "The project changed after confirmation.",
            ));
        }
        self.launch_external_assignment(
            conversation,
            cwd,
            agent,
            task,
            plan,
            route,
            confirmation.map(|(_, stop)| stop),
        )
    }

    #[cfg(test)]
    fn launch_assignment(
        &self,
        conversation: &str,
        cwd: &Path,
        agent: &str,
        task: &str,
        plan: Plan,
    ) -> R<Assignment> {
        self.launch_external_assignment(conversation, cwd, agent, task, plan, Route::Manual, None)
    }

    fn launch_external_assignment(
        &self,
        conversation: &str,
        cwd: &Path,
        agent: &str,
        task: &str,
        plan: Plan,
        route: Route<'_>,
        stop: Option<TurnStop>,
    ) -> R<Assignment> {
        let mut active = lock(&self.0.assignments.0);
        self.check_turn(stop.as_ref())?;
        if agent == "codex-local"
            && active
                .values()
                .any(|run| run.assignment.agent == "codex-local")
        {
            return Err(StoreError::new(
                "busy",
                "A local Codex review is already running.",
            ));
        }
        if active.len() >= MAX_ACTIVE {
            return Err(StoreError::new(
                "busy",
                "Four external reviews are already running.",
            ));
        }
        let copy = plan.copy.as_ref();
        let source_id = copy.and_then(|c| c.source_id.clone());
        let edit = copy.is_some() && source_id.is_none();
        let scope = stop.as_ref().and_then(|s| self.scope_for(conversation, s));
        let mut a = Assignment {
            id: new_id(),
            conversation_id: conversation.into(),
            agent: agent.into(),
            mode: if edit { "edit" } else { "review" }.into(),
            source_id,
            proposal: None,
            revision_of: match route {
                Route::Repair { source, .. } => Some(source.into()),
                _ => None,
            },
            repair_state: matches!(route, Route::Cycle { .. }).then(|| "waiting".into()),
            verdict: None,
            review_dispatch: matches!(
                route,
                Route::Authorize { .. } | Route::Cycle { .. } | Route::Repair { .. }
            )
            .then(|| ReviewDispatch {
                state: "queued".into(),
                recovered: false,
                review_id: None,
            }),
            manifest: copy.filter(|_| edit).map(|c| c.manifest.clone()),
            model: scope.as_ref().filter(|_| edit).and_then(|s|s.model()).map(str::to_owned).or_else(||plan.model.clone()),
            task: task.into(),
            status: "running".into(),
            activity: None,
            result: String::new(),
            started_at: now_ms(),
            finished_at: None,
            exit_code: None,
        };
        let key = workspace(cwd);
        if copy.is_some_and(|c| c.workspace != key) {
            return Err(StoreError::new("conflict", "The project folder changed."));
        }
        // Persist first. Failed storage or a deleted conversation cannot launch
        // a CLI. The assignment lock serializes launch, cancellation and exit.
        self.store_of(conversation).write(|tx| {
            if let Some(id) = &a.source_id {
                // Recheck within the insert transaction: two requests may
                // both have prepared copies while this proposal was pending.
                let source = assignment(&tx.tx, conversation, &key, id)?;
                if !source.proposal.is_some_and(|p| p.state == "pending") {
                    return Err(StoreError::new(
                        "conflict",
                        "This proposal is no longer pending.",
                    ));
                }
                edits::ensure_idle(&tx.tx, id)?;
            }
            tx.tx.execute(
                "INSERT INTO external_assignments
                 (id,conversation_id,workspace,agent,task,status,started_at,model)
                 VALUES(?1,?2,?3,?4,?5,'running',?6,?7)",
                params![a.id, conversation, key, agent, task, a.started_at, a.model],
            )?;
            if copy.is_some() {
                tx.tx.execute(
                    "INSERT INTO external_changes(assignment_id,mode,source_id,manifest)
                     VALUES(?1,?2,?3,?4)",
                    params![a.id, a.mode, a.source_id, a.manifest],
                )?;
            }
            dispatch::register(&tx.tx, &a, route)?;
            Ok(())
        })?;
        if self.check_turn(stop.as_ref()).is_err() {
            a.status = "cancelled".into();
            self.finish_assignment(&mut a)?;
            return Ok(a);
        }
        if let Ok(run) = Running::new(a.clone(), key, plan, stop, route, scope) {
            active.insert(a.id.clone(), run);
            let host = Arc::downgrade(&self.0);
            let id = a.id.clone();
            let worker = std::thread::Builder::new()
                .name("external-review".into())
                .spawn(move || loop {
                    let Some(inner) = host.upgrade() else { return };
                    if ChatService(inner).poll_assignment(&id) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(40));
                });
            if worker.is_ok() {
                return Ok(a);
            }
            active.remove(&a.id);
        }
        a.status = "failed".into();
        a.result = "launch_failed".into();
        self.finish_assignment(&mut a)?;
        Ok(a)
    }

    fn finish_assignment(&self, a: &mut Assignment) -> R<()> {
        a.finished_at = Some(now_ms());
        self.store_of(&a.conversation_id).write(|tx| {
            let verdict = dispatch::review_outcome(&tx.tx, a)?;
            let changed = tx.tx.execute(
                "UPDATE external_assignments SET status=?2,result=?3,finished_at=?4,exit_code=?5
                WHERE id=?1 AND status='running'",
                params![a.id, a.status, a.result, a.finished_at, a.exit_code],
            )?;
            if changed == 1 {
                if let Some(outcome) = verdict {
                    dispatch::settle_review(&tx.tx, a, outcome)?;
                }
            }
            if let Some(proposal) = a.proposal.as_ref().filter(|_| changed == 1) {
                tx.tx.execute(
                    "UPDATE external_changes SET proposal=?2 WHERE assignment_id=?1",
                    params![a.id, serde_json::to_string(proposal)?],
                )?;
            }
            if let Some(dispatch) = a
                .review_dispatch
                .as_mut()
                .filter(|_| a.status != "completed")
            {
                dispatch::block(&tx.tx, &a.id)?;
                dispatch.state = "blocked".into();
            }
            Ok(())
        })
    }

    fn poll_assignment(&self, id: &str) -> bool {
        let mut active = lock(&self.0.assignments.0);
        let Some(run) = active.get_mut(id) else {
            return true;
        };
        // Check before every stdin write (including partial writes), during
        // discovery, and periodically after send without polling settings
        // on every output chunk. Stop itself is checked every tick.
        let revoked = run.stop.as_ref().is_some_and(|stop| {
            if *stop.borrow() {
                return true;
            }
            if run.sent < run.input.len()
                || run.last_permission.elapsed() >= Duration::from_millis(250)
            {
                run.last_permission = Instant::now();
                return self.check_turn(Some(stop)).is_err();
            }
            false
        });
        if revoked {
            run.assignment.status = "cancelled".into();
        } else {
            match run.tick() {
                Ok(false) => return false,
                Err(_) => {
                    run.assignment.status = "failed".into();
                    run.assignment.result = "launch_failed".into();
                }
                Ok(true) => {}
            }
        }
        let settled = self.finish_assignment(&mut run.assignment).is_ok();
        let handoff = if !settled || run.assignment.status != "completed" {
            None
        } else if run.assignment.review_dispatch.is_some() {
            Some(id.to_owned())
        } else if run.assignment.verdict.as_deref() == Some("changes_requested") {
            run.assignment.source_id.clone()
        } else {
            None
        };
        if !settled {
            eprintln!("Could not persist the external review outcome.");
        }
        let stop = run.stop.clone();
        active.remove(id);
        drop(active);
        if let Some(next) = handoff {
            self.dispatch_after_edit(vec![next], stop);
        }
        true
    }

    pub(crate) fn stop_assignment(
        &self,
        conversation: &str,
        cwd: &Path,
        id: &str,
    ) -> R<Assignment> {
        let mut active = lock(&self.0.assignments.0);
        let key = workspace(cwd);
        let mut a = assignment(&self.store_of(conversation).conn(), conversation, &key, id)?;
        if a.mode == "edit" {
            self.store_of(conversation).write(|tx|{
                dispatch::block(&tx.tx,id)?;
                let revision=dispatch::revision(&tx.tx,id)?;
                if let Some(next)=revision.as_deref(){dispatch::block(&tx.tx,next)?;}
                tx.tx.execute(
                    "UPDATE external_assignments SET status='cancelled',finished_at=?4
                     WHERE conversation_id=?1 AND workspace=?2 AND status='running'
                     AND (id IN (?3,?5) OR id IN (SELECT assignment_id FROM external_changes WHERE source_id IN (?3,?5)))",
                    params![conversation,key,id,now_ms(),revision])?;
                Ok(())
            })?;
            let revision = dispatch::revision(&self.store_of(conversation).conn(), id)?;
            active.retain(|_, run| {
                !(run.workspace == key
                    && run.assignment.conversation_id == conversation
                    && (run.assignment.id == id
                        || run.assignment.source_id.as_deref() == Some(id)
                        || revision.as_ref().is_some_and(|next| {
                            &run.assignment.id == next
                                || run.assignment.source_id.as_ref() == Some(next)
                        })))
            });
            return assignment(&self.store_of(conversation).conn(), conversation, &key, id);
        }
        if a.status == "running" {
            if !active.get(id).is_some_and(|run| {
                run.assignment.conversation_id == conversation && run.workspace == key
            }) {
                return Err(StoreError::not_found("assignment"));
            }
            active.remove(id);
            a.status = "cancelled".into();
            self.finish_assignment(&mut a)?;
        }
        Ok(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::CreateConversation, service::TurnFuture, Config, Runner, TurnInput, TurnSink,
    };
    use std::path::PathBuf;

    pub(super) struct Unused;
    impl Runner for Unused {
        fn run(&self, _: TurnInput, _: TurnSink) -> TurnFuture {
            panic!("an external assignment must never start a chat turn")
        }
    }

    pub(super) struct Fixture(pub(super) PathBuf);
    impl Fixture {
        pub(super) fn new() -> Self {
            Self(std::env::temp_dir().join(format!("chat-assignments-{}", new_id())))
        }

        pub(super) fn open(&self) -> ChatService {
            ChatService::open(&self.0.join("chat"), Config::default(), Arc::new(Unused)).unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn chat(service: &ChatService, temporary: bool) -> String {
        service
            .create_conversation(CreateConversation {
                temporary: Some(temporary),
                ..Default::default()
            })
            .unwrap()
            .1
            .id
    }

    // Only the tests use a shell, with fixed scripts. Neither installed CLI
    // nor a network connection, login or real provider is used.
    pub(super) fn script(cwd: &Path, code: &'static str) -> Command {
        let mut cmd = earendel_child::command("/bin/sh");
        cmd.env_clear()
            .current_dir(cwd)
            .args(["-c", code, "fixture"]);
        cmd
    }

    fn waiting(cwd: &Path) -> Plan {
        Plan {
            copy: None,
            grok: None,
            model: None,
            discovery: None,
            review: script(cwd, "/bin/sleep 120 & wait"),
        }
    }

    pub(super) fn finished(s: &ChatService, chat: &str, cwd: &Path) -> Assignment {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let a = s.list_assignments(chat, cwd).unwrap().remove(0);
            if a.status != "running" {
                return a;
            }
            assert!(Instant::now() < deadline, "review did not settle");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    #[test]
    fn local_codex_uses_an_isolated_private_home_and_refuses_a_redirect() {
        let f = Fixture::new();
        std::fs::create_dir(&f.0).unwrap();
        let mut cmd = earendel_child::command("/usr/bin/true");
        local_home(&mut cmd, &f.0).unwrap();
        let dir = f.0.join("codex-local");
        assert_eq!(dir.metadata().unwrap().mode() & 0o777, 0o700);
        assert!(cmd
            .get_envs()
            .any(|(key, val)| key == "CODEX_HOME" && val == Some(dir.as_os_str())));
        std::fs::remove_dir(&dir).unwrap();
        std::os::unix::fs::symlink(&f.0, &dir).unwrap();
        assert!(local_home(&mut cmd, &f.0).is_err());
    }

    #[test]
    fn local_codex_is_pinned_to_loopback_no_profile_or_fallback() {
        let mut cmd = earendel_child::command("/usr/bin/true");
        codex_review(&mut cmd, Some("review:small")).unwrap();
        let args: Vec<_> = cmd.get_args().map(|arg| arg.to_str().unwrap()).collect();
        assert_eq!(args.last(), Some(&"-"));
        for flag in [
            "--ignore-user-config",
            "--ephemeral",
            "analytics.enabled=false",
            "check_for_update_on_startup=false",
            r#"web_search="disabled""#,
            r#"model_provider="earendel""#,
        ] {
            assert!(args.contains(&flag), "missing {flag}");
        }
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--sandbox", "read-only"]));
        assert!(args.windows(2).any(|pair| pair == ["-m", "review:small"]));
        let url = format!(r#"base_url="{}/v1""#, earendel_address::url());
        let provider = args
            .iter()
            .find(|arg| arg.starts_with("model_providers.earendel="))
            .unwrap();
        assert!(
            provider.contains("http://127.0.0.1:")
                && provider.contains(&url)
                && provider.contains("requires_openai_auth=false")
        );
        assert!(commands("codex-local", Path::new("/"), None).is_err());
        assert!(commands("claude", Path::new("/"), Some(("review:small", "Small"))).is_err());
        assert!(codex_review(&mut cmd, Some("--cloud")).is_err());
        let events =
            br#"{"type":"item.completed","item":{"type":"error","message":"informational"}}
{"type":"item.completed","item":{"type":"agent_message","phase":"commentary","text":"working"}}
{"type":"item.completed","item":{"type":"agent_message","text":"one"}}
{"type":"item.completed","item":{"type":"agent_message","text":"two"}}
{"type":"turn.completed"}"#;
        assert_eq!(reply("codex-local", events, Some(0)).unwrap(), "two");
    }

    #[test]
    fn only_one_local_review_can_occupy_the_engine_across_chats() {
        let f = Fixture::new();
        let s = f.open();
        let a = chat(&s, false);
        let b = chat(&s, false);
        let first = s
            .launch_assignment(
                &a,
                &f.0,
                "codex-local",
                "review",
                Plan {
                    model: Some("Small".into()),
                    ..waiting(&f.0)
                },
            )
            .unwrap();
        assert_eq!(
            s.list_assignments(&a, &f.0).unwrap()[0].model.as_deref(),
            Some("Small")
        );
        assert_eq!(
            s.launch_assignment(&b, &f.0, "codex-local", "review", waiting(&f.0))
                .unwrap_err()
                .code,
            "busy"
        );
        s.stop_assignment(&a, &f.0, &first.id).unwrap();
        s.launch_assignment(&b, &f.0, "codex-local", "review", waiting(&f.0))
            .unwrap();
        s.cancel_assignments(&b);
    }

    #[test]
    fn only_a_final_successful_reply_can_be_forwarded() {
        let trace = br#"{"type":"item.completed","item":{"type":"command_execution","aggregated_output":"internal"}}
{"type":"item.completed","item":{"type":"agent_message","text":"done"}}
{"type":"turn.completed"}"#;
        assert_eq!(reply("codex", trace, Some(0)).unwrap(), "done");
        assert!(reply("codex", trace, Some(1)).is_err());
        assert!(reply(
            "codex",
            br#"{"type":"item.completed","item":{"type":"agent_message","text":"early"}}"#,
            Some(0)
        )
        .is_err());
        assert_eq!(
            reply(
                "claude",
                br#"{"type":"result","subtype":"success","result":"OK","is_error":false}"#,
                Some(0)
            )
            .unwrap(),
            "OK"
        );
        assert_eq!(reply("claude", br#"{"type":"result","subtype":"success","result":"Not logged in - Please run /login","is_error":true}"#, Some(1)), Err("sign_in"));
        assert_eq!(
            reply(
                "codex",
                br#"{"type":"turn.failed","error":{"message":"quota: private diagnostic"}}"#,
                Some(1)
            ),
            Err("quota")
        );
        assert_eq!(reply("claude", br#"{"type":"result","subtype":"success","result":"Authorization: Bearer private","is_error":false}"#, Some(0)), Err("invalid_reply"));
    }

    #[test]
    fn grok_does_not_forward_errors_refusals_or_partial_answers() {
        assert!(validate("grok", "/review\n$(touch never)").is_ok());
        assert!(validate("grok", "xai-fake-token-for-this-test").is_err());
        assert!(commands("grok", Path::new("/"), Some(("local", "Local"))).is_err());
        let mut v = serde_json::json!({"type":"result","subtype":"success",
            "is_error":false,"stopReason":"end_turn","result":"visible","thought":"private"});
        let decode = |v: &Value| reply("grok", v.to_string().as_bytes(), Some(0));
        assert_eq!(decode(&v).unwrap(), "visible");
        assert!(reply("grok", v.to_string().as_bytes(), Some(1)).is_err());
        for reason in ["max_tokens", "refusal", "unknown", "hook_blocked"] {
            v["stopReason"] = serde_json::json!(reason);
            assert!(decode(&v).is_err());
        }
        v["stopReason"] = serde_json::json!("end_turn");
        v["result"] = serde_json::json!("xai-must-not-leak-1234567");
        assert_eq!(decode(&v), Err("invalid_reply"));
        let err = br#"{"type":"error","message":"run grok login","text":"partial"}"#;
        assert_eq!(reply("grok", err, Some(1)), Err("sign_in"));
        let err = br#"{"type":"error","message":"quota","text":"partial"}"#;
        assert_eq!(reply("grok", err, Some(1)), Err("quota"));
    }

    #[test]
    fn grok_only_sends_literal_stdin_after_a_clean_inspection() {
        let f = Fixture::new();
        let s = f.open();
        for clean in [false, true] {
            let c = chat(&s, false);
            let profile = grok::Profile::new(Path::new("/Users/person")).unwrap();
            let mut list = script(&f.0, r#"test -z "$(/bin/cat)" && printf '%s' "$REPORT""#);
            let report = serde_json::json!({
                "grokVersion":"2.0.15", "channel":"unified", "cwd":f.0, "projectTrusted":true,
                "loginPolicy":{"apiKeyAuthDisabled":true,"authProviderCommand":null},
                "permissions":{"loaded":0,"managedSettingsActive":false},
                "agents":[], "configSources":{"layers":[]},
                "hooks":[], "mcpServers": if clean { vec![] } else { vec!["private"] },
                "plugins":[], "skills":[], "lspServers":[]
            });
            list.env("REPORT", report.to_string());
            let plan = Plan {
                copy: None,
                grok: Some(profile),
                model: None,
                discovery: Some(list),
                review: script(
                    &f.0,
                    r#"
                    /usr/bin/touch review-started
                    test "$(/bin/cat)" = '/help $(touch unwanted)' || exit 13
                    printf '%s' '{"type":"result","subtype":"success","is_error":false,"stopReason":"end_turn","result":"ok","thought":"private"}'
                "#,
                ),
            };
            s.launch_assignment(&c, &f.0, "grok", "/help $(touch unwanted)", plan)
                .unwrap();
            let done = finished(&s, &c, &f.0);
            assert_eq!(done.status, if clean { "completed" } else { "failed" });
            assert_eq!(done.result, if clean { "ok" } else { "unsafe_config" });
            assert_eq!(f.0.join("review-started").exists(), clean);
            assert!(!f.0.join("unwanted").exists());
        }
    }

    #[test]
    fn no_unknown_cli_control_sequences_secrets_or_config_injection() {
        assert!(validate("hermes", "review").is_err());
        for task in [
            "",
            "a\x1bb",
            "a\0b",
            "sk-fake-token-for-this-test",
            &"€".repeat(8001),
        ] {
            assert!(validate("codex", task).is_err());
        }
        assert!(validate("claude", &"€".repeat(8000)).is_ok());
        let mut cmd = earendel_child::command("/usr/bin/true");
        for bad in [
            r#"[{"name":"foo.enabled=false"}]"#,
            r#"[{"name":"foo.bar"}]"#,
            r#"{"name":"a"}"#,
        ] {
            assert!(disable_servers(&mut cmd, bad.as_bytes()).is_none());
        }
    }

    #[test]
    fn stdin_is_literal_and_only_the_final_result_survives_restart() {
        let f = Fixture::new();
        let s = f.open();
        let c = chat(&s, false);
        let plan = Plan {
            copy: None,
            grok: None,
            model: None,
            discovery: Some(script(
                &f.0,
                r#"printf '%s\n' '[{"name":"helper-1","env":"private"}]'"#,
            )),
            review: script(
                &f.0,
                r#"
                test "$#" = 3 && test "$1" = -c && test "$2" = mcp_servers.helper-1.enabled=false && test "$3" = - || exit 12
                test "$(/bin/cat)" = '$(touch unwanted)' || exit 13
                /usr/bin/printf '%s\n' '{"type":"item.completed","item":{"type":"agent_message","text":"risposta"}}' '{"type":"turn.completed"}'
            "#,
            ),
        };
        s.launch_assignment(&c, &f.0, "codex", "$(touch unwanted)", plan)
            .unwrap();
        let done = finished(&s, &c, &f.0);
        assert_eq!(done.status, "completed");
        assert_eq!(done.exit_code, Some(0));
        assert_eq!(done.result, "risposta");
        assert!(done.finished_at.is_some());
        assert!(!f.0.join("unwanted").exists());
        drop(s);
        let restored = f.open();
        let list = restored.list_assignments(&c, &f.0).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].result, "risposta");
        restored.delete_conversation(&c).unwrap();
        assert!(restored.list_assignments(&c, &f.0).unwrap().is_empty());
    }

    #[test]
    fn stop_scopes_both_chat_and_workspace_and_can_cancel_discovery() {
        let f = Fixture::new();
        let s = f.open();
        let c = chat(&s, false);
        let alt = chat(&s, false);
        let plan = Plan {
            copy: None,
            grok: None,
            model: None,
            discovery: Some(script(&f.0, "/bin/sleep 120 & wait")),
            review: script(&f.0, "exit 77"),
        };
        let a = s
            .launch_assignment(&c, &f.0, "codex", "review", plan)
            .unwrap();
        let b = s
            .launch_assignment(&alt, &f.0, "claude", "review", waiting(&f.0))
            .unwrap();
        assert!(s
            .list_assignments(&c, &f.0.join("other"))
            .unwrap()
            .is_empty());
        assert_eq!(
            s.stop_assignment(&alt, &f.0, &a.id).unwrap_err().code,
            "not_found"
        );
        assert_eq!(
            s.stop_assignment(&c, &f.0.join("other"), &a.id)
                .unwrap_err()
                .code,
            "not_found"
        );
        assert_eq!(
            s.stop_assignment(&c, &f.0, &a.id).unwrap().status,
            "cancelled"
        );
        assert_eq!(
            s.stop_assignment(&c, &f.0, &a.id).unwrap().status,
            "cancelled"
        );
        assert_eq!(s.list_assignments(&alt, &f.0).unwrap()[0].status, "running");
        s.cancel_assignments(&alt);
        assert_eq!(
            s.stop_assignment(&alt, &f.0, &b.id).unwrap().status,
            "cancelled"
        );
        assert!(lock(&s.0.assignments.0).is_empty());
    }

    #[test]
    fn recovery_never_relaunches_a_review_or_persists_temporary_chats() {
        let f = Fixture::new();
        let s = f.open();
        let c = chat(&s, false);
        let temp = chat(&s, true);
        for id in [&temp, &c] {
            s.launch_assignment(id, &f.0, "claude", "review", waiting(&f.0))
                .unwrap();
        }
        assert_eq!(
            s.store()
                .conn()
                .query_row("SELECT count(*) FROM external_assignments", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        drop(s);
        let restored = f.open();
        assert!(restored.list_assignments(&temp, &f.0).unwrap().is_empty());
        assert_eq!(
            restored.list_assignments(&c, &f.0).unwrap()[0].status,
            "interrupted"
        );
        assert!(lock(&restored.0.assignments.0).is_empty());
    }
}
