//! The routines service behind `/earendel/routines*`: owner-scoped edits of the per-project files,
//! the tick that queues and admits runs, and the hand-off to the native app.
//!
//! The host never holds the person's login. When a run may start, it waits as `ready`; the app
//! (which is signed in) claims it, sends the request text in a new chat the way a person would,
//! and reports the chat id. The text names the project, so it takes the project path with the
//! usual checks and labels; the outcome comes from the host's own record of finished jobs.

use super::schedule::{self, Schedule, Zone};
use super::{store, Monitor, Outcome, Routine, Runner, Scheduler, NOTES_LIMIT};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// An unclaimed run is given up after this long (no signed-in app window).
pub const CLAIM_WAIT: i64 = 600;
/// A claimed run must report its chat within this long.
pub const START_WAIT: i64 = 120;
/// A chat that is no longer working and left no job record answered in the chat path.
pub const QUIET: i64 = 90;
/// A run longer than this is recorded as failed and the queue moves on.
pub const LONGEST: i64 = 6 * 3600;
pub const MAX_PER_PROJECT: usize = 50;

#[derive(Clone, Debug)]
struct Ready {
    token: String,
    owner: String,
    project: String,
    routine: String,
    text: String,
    name: String,
    late: bool,
    since: i64,
    claimed: Option<i64>,
    /// The host's end counter when the app claimed the run, before its chat existed: every end of
    /// that chat after it is this run's. Taken at `started` it missed a turn that ended before the
    /// page's address showed the chat (live final27: 11:28:27 turn, 11:30:09 quiet rule).
    seq_floor: u64,
}

#[derive(Clone, Debug)]
struct Flight {
    owner: String,
    project: String,
    routine: String,
    chat: String,
    since: i64,
    seq_floor: u64,
    quiet_since: Option<i64>,
}

#[derive(Default)]
struct Desk {
    ready: Option<Ready>,
    flight: Option<Flight>,
}

/// Runs a monitor's command in a project folder: its output, or why it did not run.
pub type Probe = std::sync::Arc<dyn Fn(&std::path::Path, &str) -> Result<String, String> + Send + Sync>;

/// How a conversation of Earendel's own chat ended: the result word of `state::job_result` once its
/// last answer ended, None while it is still at work (or when it is not one of the chat's).
pub type Ended = std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// What the tick learns from the host: is a model job running, which jobs ended, which chats work.
pub struct HostView {
    pub busy: bool,
    /// (seq, chat id, result word of `state::job_result`).
    pub finished: Vec<(u64, String, String)>,
    pub working_chats: Vec<String>,
    /// How monitors run their command (the project's sandbox); None: monitors cannot run.
    pub probe: Option<Probe>,
    /// Earendel's own chat: how a run's conversation ended (its turns are not the host's).
    pub ended: Option<Ended>,
}

pub struct Service<Z> {
    root: PathBuf,
    zone: Z,
    desk: Mutex<Desk>,
    /// The local person's owner folder name: only they reach the chat's projects (`chat/<name>`).
    chat_owner: Option<String>,
}

/// The text the app sends: the saved request, naming its project as context, on the request's last
/// line (the chat's title comes from it: live test final20, the "\n\n" before the routine's name
/// put the title on two lines). A monitor's output is not in it: Open WebUI titles the chat with the
/// whole message, and final22's title carried all of `ls` into the sidebar; the host adds what
/// changed to the model's context instead ([`monitor_note`]).
pub fn run_text(routine: &Routine) -> String {
    let mut before = String::new();
    if !routine.notes.trim().is_empty() {
        before.push_str(&format!("{}{}\n\n", crate::language::pick(NOTES_LEAD, NOTES_LEAD_EN), routine.notes.trim()));
    }
    let on = crate::language::pick(ON_PROJECT, ON_PROJECT_EN);
    format!("{before}{} {ROUTINE_MARK}{}{on}{})", routine.request.trim_end(), routine.name, routine.project)
}

/// How [`run_text`] opens the routine's notes, before its request.
const NOTES_LEAD: &str = "Note della routine, da tenere presenti: ";
/// [`NOTES_LEAD`] in the English app; both are read back.
const NOTES_LEAD_EN: &str = "Routine notes, to keep in mind: ";
/// Between the routine's name and its project in [`run_text`].
const ON_PROJECT: &str = "» sul progetto ";
/// [`ON_PROJECT`] in the English app; both are read back (a chat keeps the messages of either language).
const ON_PROJECT_EN: &str = "» on project ";

/// `tail` (from the routine's name on) split at its project marker, either language.
fn split_project(tail: &str) -> Option<(&str, &str)> {
    tail.rsplit_once(ON_PROJECT).or_else(|| tail.rsplit_once(ON_PROJECT_EN))
}

/// A routine's text ([`is_routine_text`]) as its request, without the notes and the mark, and the
/// project it runs on; None for any other text or a malformed project id.
pub fn routine_request(text: &str) -> Option<(&str, &str)> {
    if !is_routine_text(text) {
        return None;
    }
    let at = text.rfind(ROUTINE_MARK)?;
    let project = split_project(&text[at..])?.1.strip_suffix(')')?;
    let request = &text[..at];
    let request = match request.strip_prefix(NOTES_LEAD).or_else(|| request.strip_prefix(NOTES_LEAD_EN)) {
        Some(noted) => noted.split_once("\n\n").map_or("", |(_, rest)| rest),
        None => request,
    };
    project_ok(project).then_some((request.trim(), project))
}

/// Lines in `now` and not in `before`, each line counted as many times as it appears.
fn lines_beyond<'a>(now: &'a str, before: &str) -> Vec<&'a str> {
    let mut left: Vec<&str> = before.lines().collect();
    now.lines()
        .filter(|line| match left.iter().position(|l| l == line) {
            Some(at) => {
                left.remove(at);
                false
            }
            None => true,
        })
        .collect()
}

/// For a routine's message ([`is_routine_text`]) whose monitor just saw a different output: what
/// changed, for the model's context. The difference of the two outputs, and nothing about files the
/// output does not show (final22: an `ls` monitor's run said "Modificati: main.py", which nobody
/// could know from the new listing alone). `account` is the owner's folder of projects; `cloud`: the
/// turn's model is a cloud one, which gets the command and the lines only with the project's cloud
/// consent. The person's choice of model is never changed here.
pub fn monitor_note(account: &Path, text: &str, cloud: bool) -> Option<String> {
    if !is_routine_text(text) {
        return None;
    }
    let line = text.lines().last()?;
    let tail = &line[line.rfind(ROUTINE_MARK)? + ROUTINE_MARK.len()..];
    let (name, rest) = split_project(tail)?;
    let project = rest.strip_suffix(')')?;
    if !project_ok(project) {
        return None;
    }
    let dir = account_folder(account, project)?;
    let routine = store::load(&dir).ok()?.into_iter().find(|r| r.name == name)?;
    let monitor = routine.monitor.filter(|m| !m.output.trim().is_empty() && m.hash.is_some())?;
    // A cloud model reads the project's command and output only with its cloud consent
    // (cloud-models.md §5 rule 3, as a job's files): without it, only that the output changed.
    if cloud && crate::cloud_projects::consent(&dir).is_none() {
        return Some(WITHHELD_NOTE.to_string());
    }
    let cap = |lines: Vec<&str>| -> String {
        let shown: Vec<&str> = lines.iter().take(MONITOR_NOTE_LINES).copied().collect();
        let more = lines.len().saturating_sub(shown.len());
        let mut text = if shown.is_empty() { "(none)".to_string() } else { shown.join("\n") };
        if more > 0 {
            text.push_str(&format!("\n… and {more} more"));
        }
        text
    };
    let added = cap(lines_beyond(&monitor.output, &monitor.previous));
    let gone = cap(lines_beyond(&monitor.previous, &monitor.output));
    Some(format!(
        "<routine>This routine's check command `{}` printed something different from its previous run. Lines that are new:\n{added}\nLines that are gone:\n{gone}\nThat is all that is known about the change: say that the command's output changed and what these lines show; never name files as modified or changed unless these lines say so.</routine>",
        monitor.command
    ))
}

/// [`monitor_note`] for a cloud model on a project without cloud consent (coordinator, 2026-12-04).
const WITHHELD_NOTE: &str = "<routine>This routine's check command printed something different from its previous run. The command and its output stay on this Mac: this project has no cloud consent. Say only that the check's output changed and that its details stay on the Mac because the project has no cloud consent; never guess what changed.</routine>";

/// Lines of each side of a monitor's change in [`monitor_note`].
const MONITOR_NOTE_LINES: usize = 20;

/// How a routine's text names its routine and project ([`run_text`]).
pub const ROUTINE_MARK: &str = "(Routine «";

/// A message a routine sent: it goes through the usual routing, its project only as context.
/// Naming the project used to force project mode, so a question in a routine rewrote the project's
/// main.py (live test final17).
pub fn is_routine_text(text: &str) -> bool {
    let Some(line) = text.lines().last() else { return false };
    let Some(at) = line.rfind(ROUTINE_MARK) else { return false };
    let tail = &line[at..];
    let chat = split_project(tail).and_then(|(_, rest)| rest.strip_suffix(')')).is_some_and(|p| crate::developer_sessions::chat_projects::name_of(p).is_some());
    (chat || tail.contains(&format!("{ON_PROJECT}progetto-")) || tail.contains(&format!("{ON_PROJECT_EN}progetto-"))) && tail.ends_with(')') && (at == 0 || line[..at].ends_with(' '))
}

/// A project's folder from the account folder (`<root>/<owner>`): its own `progetto-…`, or a chat
/// project beside it (`<root>/chat/<name>`).
fn account_folder(account: &Path, project: &str) -> Option<PathBuf> {
    if is_chat_project(project) { Some(account.parent()?.join(project)) } else { Some(account.join(project)) }
}

fn outcome_of(result: &str) -> Outcome {
    match result {
        "verified" => Outcome::Verified,
        "reserved" => Outcome::Reserved,
        "delivered" => Outcome::Delivered,
        "answered" => Outcome::Answered,
        "cancelled" => Outcome::Stopped,
        _ => Outcome::Failed,
    }
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = std::io::Read::read_exact(&mut f, &mut buf);
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// A project id a routine may name: an account folder's `progetto-<12 hex>`, or a project the new
/// chat's jobs made, `chat/<name>` (`developer_sessions::chat_projects`; 0.6.0's projects, rc.9 live:
/// Save answered «Choose an existing project» for every project the form offered).
fn project_ok(id: &str) -> bool {
    (id.len() == 21 && id.starts_with("progetto-") && id[9..].chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')))
        || crate::developer_sessions::chat_projects::name_of(id).is_some()
}

fn is_chat_project(id: &str) -> bool {
    crate::developer_sessions::chat_projects::is_chat_id(id)
}

/// A project's folder: `<root>/<owner>/<id>`, or for a chat project `<root>/chat/<name>` (the chat's
/// projects are the local person's; callers check the owner).
fn folder(root: &Path, owner: &str, project: &str) -> PathBuf {
    if is_chat_project(project) { root.join(project) } else { root.join(owner).join(project) }
}

fn plain(text: &str, max: usize) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && text.chars().count() <= max && !text.chars().any(|c| c.is_control() && c != '\n' && c != '\t')).then(|| text.to_string())
}

struct Gate<'a, 'b> {
    host_busy: bool,
    desk: &'a RefCell<&'b mut Desk>,
    /// (routine id, owner folder).
    owners: &'a [(String, String)],
    root: &'a std::path::Path,
    probe: Option<&'a Probe>,
}

impl Runner for Gate<'_, '_> {
    fn busy(&self) -> bool {
        let desk = self.desk.borrow();
        self.host_busy || desk.ready.is_some() || desk.flight.is_some()
    }
    fn start(&self, routine: &Routine, late: bool) -> Result<String, String> {
        let owner = self
            .owners
            .iter()
            .find(|(id, _)| *id == routine.id)
            .map(|(_, owner)| owner.clone())
            .ok_or("routine_missing")?;
        let token = random_hex(16);
        self.desk.borrow_mut().ready = Some(Ready {
            token: token.clone(),
            owner,
            project: routine.project.clone(),
            routine: routine.id.clone(),
            text: run_text(routine),
            name: routine.name.clone(),
            late,
            since: 0,
            claimed: None,
            seq_floor: 0,
        });
        Ok(token)
    }
    fn probe(&self, routine: &Routine, command: &str) -> Result<String, String> {
        let probe = self.probe.ok_or("monitor_unavailable")?;
        let owner = self.owners.iter().find(|(id, _)| *id == routine.id).map(|(_, owner)| owner.clone()).ok_or("routine_missing")?;
        probe(&folder(self.root, &owner, &routine.project), command)
    }
}

/// The monitor's command from a request body: `monitor_command` text, or null/"" for none.
fn monitor_from(body: &Value) -> Result<Option<Option<String>>, (u16, &'static str)> {
    match body.get("monitor_command") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(Some(None)),
        Some(Value::String(text)) => plain(text, 500).filter(|t| !t.contains('\n')).map(|t| Some(Some(t))).ok_or((400, "invalid_monitor_command")),
        Some(_) => Err((400, "invalid_monitor_command")),
    }
}

fn notes_from(body: &Value) -> Result<Option<String>, (u16, &'static str)> {
    match body.get("notes") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(String::new())),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(Some(String::new())),
        Some(Value::String(text)) => plain(text, NOTES_LIMIT).map(Some).ok_or((400, "invalid_routine_notes")),
        Some(_) => Err((400, "invalid_routine_notes")),
    }
}

fn set_monitor(routine: &mut Routine, command: Option<String>) {
    let same = routine.monitor.as_ref().map(|m| &m.command) == command.as_ref();
    if !same {
        // A new command starts from a new first reading.
        routine.monitor = command.map(|command| Monitor { command, hash: None, output: String::new(), previous: String::new() });
    }
}

type Res = Result<Value, (u16, &'static str)>;

impl<Z: Zone> Service<Z> {
    pub fn new(root: PathBuf, zone: Z) -> Self {
        Service { root, zone, desk: Mutex::new(Desk::default()), chat_owner: None }
    }

    /// The same service, with the chat's projects reachable by `owner` (the local person's folder).
    pub fn with_chat_owner(mut self, owner: String) -> Self {
        self.chat_owner = Some(owner);
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn project_dir(&self, owner: &str, project: &str) -> PathBuf {
        folder(&self.root, owner, project)
    }

    /// Whether `owner` may name `project`: an account's own folder, or a chat project for the local
    /// person only.
    fn reaches(&self, owner: &str, project: &str) -> bool {
        !is_chat_project(project) || self.chat_owner.as_deref() == Some(owner)
    }

    /// The owner's project folders (`progetto-…`), sorted.
    fn projects(&self, owner: &str) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(self.root.join(owner))
            .map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| project_ok(n)).collect())
            .unwrap_or_default();
        if self.chat_owner.as_deref() == Some(owner) {
            let chat = self.root.join(crate::developer_sessions::chat_projects::FOLDER);
            if let Ok(rd) = std::fs::read_dir(&chat) {
                let mut named: Vec<String> = rd
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .filter_map(|e| e.file_name().into_string().ok())
                    .map(|n| format!("{}{n}", crate::developer_sessions::chat_projects::PREFIX))
                    .filter(|id| project_ok(id))
                    .collect();
                named.sort();
                out.extend(named);
            }
        }
        out.sort();
        out
    }

    fn owners(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(&self.root)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|n| n.len() == 24 && n.chars().all(|c| c.is_ascii_hexdigit()))
                    .collect()
            })
            .unwrap_or_default();
        // The local person's routines may all sit in the chat's projects, with no account folder.
        if let Some(owner) = self.chat_owner.as_ref().filter(|o| !out.contains(o)) {
            out.push(owner.clone());
        }
        out.sort();
        out
    }

    /// Finds a routine of this owner: (project, its routines, index).
    fn find(&self, owner: &str, id: &str) -> Result<(String, Vec<Routine>, usize), (u16, &'static str)> {
        for project in self.projects(owner) {
            let routines = store::load(&self.project_dir(owner, &project)).map_err(|_| (500, "routines_damaged"))?;
            if let Some(i) = routines.iter().position(|r| r.id == id) {
                return Ok((project, routines, i));
            }
        }
        Err((404, "routine_missing"))
    }

    fn save(&self, owner: &str, project: &str, routines: &[Routine]) -> Result<(), (u16, &'static str)> {
        store::save(&self.project_dir(owner, project), routines).map_err(|_| (500, "routines_unwritable"))
    }

    pub fn list(&self, owner: &str) -> Res {
        let mut all = Vec::new();
        let mut damaged = Vec::new();
        for project in self.projects(owner) {
            match store::load(&self.project_dir(owner, &project)) {
                Ok(routines) => all.extend(routines.iter().map(Routine::to_json)),
                Err(_) => damaged.push(project),
            }
        }
        let desk = self.lock();
        let running = desk.flight.as_ref().filter(|f| f.owner == owner).map(|f| f.routine.clone());
        let waiting = desk.ready.as_ref().filter(|r| r.owner == owner).map(|r| r.routine.clone());
        Ok(json!({"routines": all, "damaged": damaged, "running": running, "starting": waiting}))
    }

    fn schedule_from(body: &Value) -> Result<Schedule, (u16, &'static str)> {
        if let Some(text) = body["schedule_text"].as_str() {
            return schedule::parse(text).map_err(|r| (400, r));
        }
        Schedule::from_json(&body["schedule"]).map_err(|r| (400, r))
    }

    pub fn parse(&self, body: &Value, now: i64) -> Res {
        let schedule = Self::schedule_from(body)?;
        let next = schedule.next_after(now, now, &self.zone);
        Ok(json!({"schedule": schedule.to_json(), "schedule_text": schedule.describe(), "next_run": next}))
    }

    pub fn create(&self, owner: &str, body: &Value, now: i64) -> Res {
        let _guard = self.lock();
        let name = body["name"].as_str().and_then(|t| plain(t, 80)).ok_or((400, "invalid_routine_name"))?;
        let request = body["request"].as_str().and_then(|t| plain(t, 4000)).ok_or((400, "invalid_routine_request"))?;
        let project = body["project_id"].as_str().filter(|p| project_ok(p)).ok_or((400, "invalid_project"))?;
        if !self.reaches(owner, project) || !self.project_dir(owner, project).is_dir() {
            return Err((404, "project_missing"));
        }
        let schedule = Self::schedule_from(body)?;
        let notes = notes_from(body)?.unwrap_or_default();
        let monitor = monitor_from(body)?.flatten();
        let dir = self.project_dir(owner, project);
        let mut routines = store::load(&dir).map_err(|_| (500, "routines_damaged"))?;
        if routines.len() >= MAX_PER_PROJECT {
            return Err((400, "too_many_routines"));
        }
        let mut routine = Routine::new(format!("routine-{}", random_hex(6)), name, request, project.into(), schedule, now, &self.zone);
        routine.notes = notes;
        set_monitor(&mut routine, monitor);
        let value = routine.to_json();
        routines.push(routine);
        self.save(owner, project, &routines)?;
        Ok(json!({"routine": value}))
    }

    pub fn edit(&self, owner: &str, body: &Value, now: i64) -> Res {
        let _guard = self.lock();
        let id = body["id"].as_str().ok_or((400, "invalid_routine"))?;
        let (project, mut routines, i) = self.find(owner, id)?;
        let routine = &mut routines[i];
        if let Some(name) = body.get("name") {
            routine.name = name.as_str().and_then(|t| plain(t, 80)).ok_or((400, "invalid_routine_name"))?;
        }
        if let Some(request) = body.get("request") {
            routine.request = request.as_str().and_then(|t| plain(t, 4000)).ok_or((400, "invalid_routine_request"))?;
        }
        if body.get("schedule").is_some() || body.get("schedule_text").is_some() {
            let schedule = Self::schedule_from(body)?;
            routine.reschedule(schedule, now, &self.zone);
        }
        if let Some(notes) = notes_from(body)? {
            routine.notes = notes;
        }
        if let Some(monitor) = monitor_from(body)? {
            set_monitor(routine, monitor);
        }
        if body.get("project_id").is_some_and(|p| p.as_str() != Some(project.as_str())) {
            return Err((400, "routine_project_fixed"));
        }
        let value = routine.to_json();
        self.save(owner, &project, &routines)?;
        Ok(json!({"routine": value}))
    }

    pub fn pause(&self, owner: &str, body: &Value, now: i64) -> Res {
        let _guard = self.lock();
        let id = body["id"].as_str().ok_or((400, "invalid_routine"))?;
        let paused = body["paused"].as_bool().ok_or((400, "invalid_routine"))?;
        let (project, mut routines, i) = self.find(owner, id)?;
        if paused {
            routines[i].pause();
        } else if !routines[i].enabled {
            routines[i].resume(now, &self.zone);
        }
        let value = routines[i].to_json();
        self.save(owner, &project, &routines)?;
        Ok(json!({"routine": value}))
    }

    pub fn delete(&self, owner: &str, body: &Value) -> Res {
        let mut desk = self.lock();
        let id = body["id"].as_str().ok_or((400, "invalid_routine"))?;
        let (project, mut routines, i) = self.find(owner, id)?;
        routines.remove(i);
        self.save(owner, &project, &routines)?;
        if desk.ready.as_ref().is_some_and(|r| r.routine == id && r.claimed.is_none()) {
            desk.ready = None;
        }
        Ok(json!({"deleted": id}))
    }

    pub fn run_now(&self, owner: &str, body: &Value, now: i64) -> Res {
        let _guard = self.lock();
        let id = body["id"].as_str().ok_or((400, "invalid_routine"))?;
        let (project, mut routines, i) = self.find(owner, id)?;
        if let Some(value) = body.get("event_id") {
            let event = value.as_str().filter(|s| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b,b'_'|b'-')))
                .ok_or((400,"invalid_event_id"))?;
            let digest = pycompat::text::sha256_hex(event.as_bytes());
            let routine = &mut routines[i];
            if routine.recent_events.contains(&digest) {
                return Ok(json!({"routine":routine.to_json(),"duplicate":true}));
            }
            if !routine.enabled { return Err((409,"routine_paused")); }
            if routine.pending.is_some() || routine.running_session().is_some() { return Err((409,"routine_busy")); }
            if routine.recent_events.len() == 64 { routine.recent_events.remove(0); }
            routine.recent_events.push(digest);
            routine.queue_now(now);
            self.save(owner, &project, &routines)?;
            return Ok(json!({"routine":routines[i].to_json(),"duplicate":false}));
        }
        routines[i].queue_now(now);
        let value = routines[i].to_json();
        self.save(owner, &project, &routines)?;
        Ok(json!({"routine": value}))
    }

    /// The app asks for a run to start; only the routine's owner gets it, once.
    pub fn claim(&self, owner: &str, now: i64, seq_floor: u64) -> Res {
        let mut desk = self.lock();
        let Some(ready) = desk.ready.as_mut().filter(|r| r.owner == owner && r.claimed.is_none()) else {
            return Ok(json!({"run": null}));
        };
        ready.claimed = Some(now);
        ready.seq_floor = seq_floor;
        Ok(json!({"run": {
            "token": ready.token, "routine_id": ready.routine, "name": ready.name, "project_id": ready.project,
            "text": ready.text, "late": ready.late,
        }}))
    }

    /// The app opened the chat for a claimed run.
    pub fn started(&self, owner: &str, body: &Value, now: i64) -> Res {
        let token = body["token"].as_str().ok_or((400, "invalid_run"))?;
        let chat = body["chat_id"].as_str().and_then(|c| plain(c, 64)).filter(|c| c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-')).ok_or((400, "invalid_run"))?;
        let mut desk = self.lock();
        let ready = desk.ready.clone().filter(|r| r.owner == owner && r.token == token && r.claimed.is_some()).ok_or((404, "run_missing"))?;
        let dir = self.project_dir(owner, &ready.project);
        let mut routines = store::load(&dir).map_err(|_| (500, "routines_damaged"))?;
        if let Some(routine) = routines.iter_mut().find(|r| r.id == ready.routine) {
            routine.rename_session(token, &chat);
        }
        self.save(owner, &ready.project, &routines)?;
        desk.ready = None;
        desk.flight = Some(Flight { owner: owner.into(), project: ready.project, routine: ready.routine, chat: chat.clone(), since: now, seq_floor: ready.seq_floor, quiet_since: None });
        Ok(json!({"chat_id": chat}))
    }

    /// The app could not open the chat (no window, the page refused): recorded, the queue moves on.
    pub fn failed(&self, owner: &str, body: &Value, now: i64) -> Res {
        let token = body["token"].as_str().ok_or((400, "invalid_run"))?;
        let mut desk = self.lock();
        let ready = desk.ready.clone().filter(|r| r.owner == owner && r.token == token).ok_or((404, "run_missing"))?;
        desk.ready = None;
        drop(desk);
        self.end(owner, &ready.project, &ready.routine, token, Outcome::NotStarted, Some("app_could_not_start"), now);
        Ok(json!({"run": null}))
    }

    fn end(&self, owner: &str, project: &str, routine: &str, session: &str, outcome: Outcome, detail: Option<&str>, now: i64) {
        let dir = self.project_dir(owner, project);
        if let Ok(mut routines) = store::load(&dir) {
            if let Some(r) = routines.iter_mut().find(|r| r.id == routine) {
                r.finish_with(session, outcome, detail, now);
                // Only "Earendel was not open" is tried again, once (Hermes study, point 7).
                if outcome == Outcome::NotStarted && detail == Some("app_not_open") {
                    r.retry_if_app_not_open(now);
                }
                let _ = self.save(owner, project, &routines);
            }
        }
    }

    /// Ends what has ended, gives up what waited too long, then queues and admits due runs.
    pub fn tick(&self, view: &HostView, now: i64) {
        let mut desk = self.lock();
        if let Some(flight) = desk.flight.clone() {
            let record = view.finished.iter().find(|(seq, chat, _)| *chat == flight.chat && *seq > flight.seq_floor);
            let working = view.working_chats.contains(&flight.chat);
            let v1 = if working { None } else { view.ended.as_ref().and_then(|ended| ended(&flight.chat)) };
            let end = if let Some((_, _, result)) = record {
                // A chat turn that expired has no answer (final26: it read «Risposto in chat»).
                Some((outcome_of(result), (result == "timed_out").then_some("expired")))
            } else if let Some(result) = v1 {
                Some((outcome_of(&result), None))
            } else if now - flight.since > LONGEST {
                Some((Outcome::Failed, Some("timeout")))
            } else if !working && flight.quiet_since.is_some_and(|q| now - q >= QUIET) {
                Some((Outcome::Answered, None))
            } else {
                if let Some(f) = desk.flight.as_mut() {
                    f.quiet_since = if working { None } else { f.quiet_since.or(Some(now)) };
                }
                None
            };
            if let Some((outcome, detail)) = end {
                desk.flight = None;
                self.end(&flight.owner, &flight.project, &flight.routine, &flight.chat, outcome, detail, now);
            }
        }
        if let Some(ready) = desk.ready.clone() {
            let stale = match ready.claimed {
                None => now - ready.since > CLAIM_WAIT,
                Some(at) => now - at > START_WAIT,
            };
            if stale {
                desk.ready = None;
                let detail = if ready.claimed.is_none() { "app_not_open" } else { "app_could_not_start" };
                self.end(&ready.owner, &ready.project, &ready.routine, &ready.token, Outcome::NotStarted, Some(detail), now);
            }
        }
        // Every owner's routines, ticked together: one run at a time across all projects.
        let mut all: Vec<Routine> = Vec::new();
        let mut places: Vec<(String, String)> = Vec::new();
        let mut owners_of: Vec<(String, String)> = Vec::new();
        for owner in self.owners() {
            for project in self.projects(&owner) {
                if let Ok(routines) = store::load(&self.project_dir(&owner, &project)) {
                    for r in routines {
                        owners_of.push((r.id.clone(), owner.clone()));
                        places.push((owner.clone(), project.clone()));
                        all.push(r);
                    }
                }
            }
        }
        if all.is_empty() {
            return;
        }
        let before = all.clone();
        let cell = RefCell::new(&mut *desk);
        let gate = Gate { host_busy: view.busy, desk: &cell, owners: &owners_of, root: &self.root, probe: view.probe.as_ref() };
        let mut scheduler = Scheduler::new(gate, &self.zone);
        scheduler.tick(&mut all, now);
        drop(scheduler);
        if let Some(ready) = desk.ready.as_mut().filter(|r| r.since == 0) {
            ready.since = now;
        }
        let mut changed: Vec<(String, String)> = Vec::new();
        for (i, routine) in all.iter().enumerate() {
            if *routine != before[i] && !changed.contains(&places[i]) {
                changed.push(places[i].clone());
            }
        }
        for (owner, project) in changed {
            let routines: Vec<Routine> = all.iter().zip(&places).filter(|(_, p)| p.0 == owner && p.1 == project).map(|(r, _)| r.clone()).collect();
            let _ = self.save(&owner, &project, &routines);
        }
    }
}

impl<Z: Zone> Zone for &Z {
    fn offset(&self, utc: i64) -> i64 {
        (**self).offset(utc)
    }
}

/// The owner folder of an Open WebUI user id (as the projects use it).
pub fn owner_of(user: &str) -> String {
    pycompat::text::sha256_hex(user.as_bytes())[..24].to_string()
}

pub fn root_dir() -> PathBuf {
    crate::task_loop::services::projects_dir()
}

/// The chats routines ran in, with their project, for one account folder (`<root>/<owner>`): a
/// routine's chat may never reach a job, so no receipt names its project (live test final20: the
/// routine's chat showed no project, and "Annulla questo lavoro" could not be reached from it).
pub fn chat_projects(account: &std::path::Path) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    let Ok(dirs) = std::fs::read_dir(account) else { return out };
    for entry in dirs.flatten() {
        let project = entry.file_name().to_string_lossy().into_owned();
        if !project_ok(&project) {
            continue;
        }
        for routine in store::load(&entry.path()).unwrap_or_default() {
            for run in routine.history.iter().chain(routine.last_run.iter()) {
                if let Some(chat) = &run.session {
                    out.insert(chat.clone(), json!(project));
                }
            }
        }
    }
    out
}
