//! Impostazioni › Sicurezza › Approvazione dei comandi: the requests Arc's commands wait on.
//!
//! The mode is `approval_mode` in arc-settings.json: "never" (the default, as before: the sandbox
//! alone), "risky" (only what earendel_sandbox::command_risk calls risky) or "always" (every command
//! that can run). A command in `allow_commands` (the person's «Consenti sempre») runs without
//! asking. A request waits at most the chosen approval wait (2 to 30 minutes, the connectors'
//! own); unanswered, it is a no. The app lists the requests (`GET /earendel/commands`) and answers
//! them (`POST /earendel/commands/<id>` with `{"allow", "always"}` and the card's `answer_id`,
//! person_questions::answer_id), the signed-in person only.

use crate::arc_settings::ArcSettings;
use earendel_job::command_approval::{Ask, CommandApprovals};
use earendel_sandbox::command_risk::{classify_argv, Risk};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const ROUTE: &str = "/earendel/commands";
/// Requests kept at once: more are refused (a loop of commands must not flood the person).
const MAX_PENDING: usize = 20;
/// The longest command kept in «Consenti sempre», and how many.
const MAX_ALLOWED_CHARS: usize = 300;
const MAX_ALLOWED: usize = 100;

struct Pending {
    id: String,
    command: String,
    reason: String,
    origin: String,
    chat: String,
    at: Instant,
    answer: Option<bool>,
    /// «Chiedi»: the command would run without the sandbox. Asked one at a time: never «Consenti sempre».
    outside: bool,
    /// The person's answer as it was taken: the card's answer id and the reply sent then.
    taken: Option<(String, Value)>,
}

pub struct Approvals {
    /// arc-settings.json; None reads nothing (every command runs, as before).
    file: Option<PathBuf>,
    pending: Mutex<Vec<Pending>>,
    /// The shell started this host with its key (N12.31): «Consenti sempre» from a card is held for
    /// the shell's confirmation instead of written.
    shell_confirms: bool,
}

/// What «Consenti sempre» did with a command.
#[derive(Debug, Clone, PartialEq)]
pub enum Kept {
    Written,
    /// Waiting for the shell (`chat_v1::arc`): the command ran this once.
    Held { change_id: String, expires_at: i64 },
    Not,
}

/// The command exactly as it runs, as the card shows it and «Consenti sempre» keeps it: the
/// shell's script as written, or the argv as a JSON list (argument boundaries kept). Nothing is
/// collapsed, so an allowed command never stands for a different one.
pub fn shown(argv: &[String]) -> String {
    // The sandbox's shell (zsh … -c line) and a job's own shell line (/bin/sh -c line): the line.
    let shell = argv.first().is_some_and(|program| program.ends_with("zsh") || program == "/bin/sh" || program == "sh");
    if argv.len() >= 3 && shell && argv.iter().any(|a| a == "-c") {
        return argv.last().cloned().unwrap_or_default();
    }
    serde_json::to_string(argv).unwrap_or_default()
}

/// Whether `command` (with `risk`) must wait for the person in `mode`.
pub fn must_ask(mode: &str, risk: &Risk, command: &str, allowed: &[String]) -> Option<String> {
    if allowed.iter().any(|a| a == command) {
        return None;
    }
    match (mode, risk) {
        ("always", Risk::Risky(why)) | ("risky", Risk::Risky(why)) => Some(why.clone()),
        // «Sempre» asks for everything, also what the sandbox would refuse.
        ("always", _) => Some(earendel_i18n::tr("approvi ogni comando").into()),
        _ => None,
    }
}

impl Approvals {
    pub fn new(file: Option<PathBuf>) -> Approvals {
        Approvals { file, pending: Mutex::new(Vec::new()), shell_confirms: crate::shell_key::key().is_some() }
    }

    /// The same as on a host the shell started with its key (tests).
    pub fn confirmed_by_shell(mut self) -> Approvals {
        self.shell_confirms = true;
        self
    }

    fn settings(&self) -> ArcSettings {
        self.file.as_deref().map(ArcSettings::read_at).unwrap_or_default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Pending>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Unanswered requests older than the wait become a no.
    fn expire(&self, list: &mut [Pending]) {
        let wait = Duration::from_secs(self.settings().approval_minutes * 60);
        for p in list.iter_mut().filter(|p| p.answer.is_none() && p.at.elapsed() >= wait) {
            p.answer = Some(false);
        }
    }

    /// The requests waiting, for the app.
    pub fn listing(&self) -> Value {
        let mut list = self.lock();
        self.expire(&mut list);
        let wait = self.settings().approval_minutes * 60;
        let rows: Vec<Value> = list
            .iter()
            .filter(|p| p.answer.is_none())
            .map(|p| {
                json!({"id": p.id, "command": p.command, "reason": p.reason, "origin": p.origin, "chat": p.chat, "chat_id": p.chat,
                       "seconds_left": wait.saturating_sub(p.at.elapsed().as_secs()), "can_always": !p.outside && can_always(&p.command)})
            })
            .collect();
        json!({"pending": rows})
    }

    /// The person's answer; «Consenti sempre» also keeps the command in arc-settings.json.
    pub fn answer_request(&self, id: &str, allow: bool, always: bool) -> Result<Value, (i64, &'static str)> {
        self.answer_keyed(id, allow, always, None)
    }

    /// The same, with the card's answer id: a repeat of an answer already taken with that id gets
    /// its reply again (`"repeat": true`), not a 404.
    pub fn answer_keyed(&self, id: &str, allow: bool, always: bool, key: Option<&str>) -> Result<Value, (i64, &'static str)> {
        let mut list = self.lock();
        self.expire(&mut list);
        if let Some(row) = list.iter().find(|p| p.id == id && p.answer.is_some()).and_then(|p| crate::person_questions::repeat(&p.taken, key)) {
            return Ok(row);
        }
        let Some(p) = list.iter_mut().find(|p| p.id == id && p.answer.is_none()) else { return Err((404, "not_found")) };
        p.answer = Some(allow);
        let command = p.command.clone();
        let always = allow && always && !p.outside && can_always(&command);
        // Taken now, «sempre» not yet kept: a failed write below still allowed it once.
        p.taken = key.map(|key| (key.to_string(), json!({"id": id, "allowed": allow, "always": false})));
        drop(list);
        let mut row = json!({"id": id, "allowed": allow, "always": false});
        if always {
            match self.keep(&command) {
                Kept::Written => row["always"] = json!(true),
                Kept::Held { change_id, expires_at } => {
                    row["change_id"] = json!(change_id);
                    row["expires_at"] = json!(expires_at);
                }
                Kept::Not if self.file.is_some() => return Err((500, "write_failed")),
                Kept::Not => {}
            }
            if let Some(p) = self.lock().iter_mut().find(|p| p.id == id) {
                if let Some((_, taken)) = p.taken.as_mut() {
                    *taken = row.clone();
                }
            }
        }
        Ok(row)
    }

    /// `GET /earendel/commands` and `POST /earendel/commands/<id>`.
    pub fn answer(&self, method: &str, route: &str, body: &[u8]) -> (i64, Value) {
        match (method, route.strip_prefix(ROUTE).unwrap_or(route)) {
            ("GET", "") => (200, self.listing()),
            ("POST", rest) if rest.len() > 1 && rest.starts_with('/') => {
                let v = serde_json::from_slice::<Value>(body).unwrap_or(Value::Null);
                let Some(allow) = v.get("allow").and_then(Value::as_bool) else { return (400, json!({"reason": "allow_required"})) };
                let always = v.get("always").and_then(Value::as_bool).unwrap_or(false);
                let key = crate::person_questions::answer_id(&v);
                match self.answer_keyed(&rest[1..], allow, always, key.as_deref()) {
                    Ok(row) => (200, row),
                    Err((code, reason)) => (code, json!({"reason": reason})),
                }
            }
            _ => (404, json!({})),
        }
    }
}

impl Approvals {
    /// Whether `argv` must wait for the person under the current settings: the command as the card
    /// shows it and the reason, or None when it runs.
    pub fn must_ask_for(&self, argv: &[String]) -> Option<(String, String)> {
        let settings = self.settings();
        let command = shown(argv);
        must_ask(&settings.approval_mode, &classify_argv(argv), &command, &settings.allow_commands).map(|reason| (command, reason))
    }

    /// How long a request waits for the person (the chosen approval wait).
    pub fn wait(&self) -> Duration {
        Duration::from_secs(self.settings().approval_minutes * 60)
    }

    /// «Consenti sempre» answered on another card (the chat's): kept when the command can be.
    pub fn keep_always(&self, command: &str) -> bool {
        self.keep(command) == Kept::Written
    }

    /// Keeps `command` for good, or, on a host the shell started with its key, holds it for the
    /// shell's confirmation (N12.31: a page never widens the list alone).
    pub fn keep(&self, command: &str) -> Kept {
        let Some(file) = self.file.as_deref().filter(|_| can_always(command)) else { return Kept::Not };
        if self.shell_confirms {
            let (change_id, expires_at) = crate::chat_v1::arc::hold_command(crate::chat_v1::arc::store(), file, command, std::time::Instant::now());
            return Kept::Held { change_id, expires_at };
        }
        if remember(file, command).is_ok() { Kept::Written } else { Kept::Not }
    }
}

/// «Consenti sempre» is for a short command on one line that does not write through redirections.
fn can_always(command: &str) -> bool {
    !command.contains('>') && !command.contains('\n') && !command.chars().any(char::is_control) && command.chars().count() <= MAX_ALLOWED_CHARS
}

/// Adds `command` to `allow_commands`, keeping the file's other keys (owner only).
fn remember(file: &std::path::Path, command: &str) -> std::io::Result<()> {
    let mut value = std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    let list = value["allow_commands"].as_array().cloned().unwrap_or_default();
    if !list.iter().any(|c| c.as_str() == Some(command)) && list.len() < MAX_ALLOWED {
        let mut list = list;
        list.push(json!(command));
        value["allow_commands"] = Value::Array(list);
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = file.with_extension("json.tmp");
    std::fs::write(&temporary, serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into()))?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&temporary, file)
}

impl CommandApprovals for Approvals {
    fn ask(&self, argv: &[String], origin: &str, chat: &str) -> Ask {
        let settings = self.settings();
        let command = shown(argv);
        let Some(reason) = must_ask(&settings.approval_mode, &classify_argv(argv), &command, &settings.allow_commands) else { return Ask::Run };
        let mut list = self.lock();
        self.expire(&mut list);
        // Answered requests stay a minute for the asker to read, then go.
        list.retain(|p| p.answer.is_none() || p.at.elapsed() < Duration::from_secs(settings.approval_minutes * 60 + 60));
        let id = format!("cmd-{}", &crate::resident_model::io::uuid4_hex()[..12]);
        if list.iter().filter(|p| p.answer.is_none()).count() >= MAX_PENDING {
            list.push(Pending { id: id.clone(), command, reason, origin: origin.into(), chat: chat.into(), at: Instant::now(), answer: Some(false), outside: false, taken: None });
        } else {
            list.push(Pending { id: id.clone(), command, reason, origin: origin.into(), chat: chat.into(), at: Instant::now(), answer: None, outside: false, taken: None });
        }
        Ask::Pending(id)
    }

    /// «Chiedi» (Terminale di Arc): always a request, whatever `approval_mode` says and whatever
    /// the person allowed for good: «Consenti sempre» was said for a command inside the sandbox,
    /// and this one would run without it. One command at a time.
    fn ask_outside(&self, argv: &[String], why: &str, origin: &str, chat: &str) -> Ask {
        let settings = self.settings();
        let command = shown(argv);
        let mut list = self.lock();
        self.expire(&mut list);
        list.retain(|p| p.answer.is_none() || p.at.elapsed() < Duration::from_secs(settings.approval_minutes * 60 + 60));
        let id = format!("cmd-{}", &crate::resident_model::io::uuid4_hex()[..12]);
        let full = list.iter().filter(|p| p.answer.is_none()).count() >= MAX_PENDING;
        list.push(Pending { id: id.clone(), command, reason: why.to_string(), origin: origin.into(), chat: chat.into(), at: Instant::now(), answer: full.then_some(false), outside: true, taken: None });
        Ask::Pending(id)
    }

    fn answer(&self, id: &str) -> Option<bool> {
        let mut list = self.lock();
        self.expire(&mut list);
        list.iter().find(|p| p.id == id).map(|p| p.answer).unwrap_or(Some(false))
    }

    fn withdraw(&self, id: &str) {
        let mut list = self.lock();
        if let Some(p) = list.iter_mut().find(|p| p.id == id && p.answer.is_none()) {
            p.answer = Some(false);
        }
    }
}

/// The host's one store, read by the jobs and the chat (installed at start) and the app's routes.
pub fn shared() -> &'static Approvals {
    static SHARED: OnceLock<Approvals> = OnceLock::new();
    SHARED.get_or_init(|| Approvals::new(crate::arc_settings::path()))
}

/// At the host's start: jobs and the chat ask through [`shared`].
pub fn install() {
    // The chat's own conversations (earendel-chat) get their cards there; every other chat as before.
    earendel_job::command_approval::install(&crate::chat_v1::gate::GATE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn store(settings: &str) -> (Approvals, PathBuf) {
        let dir = std::env::temp_dir().join(format!("command-approval-{}-{}", std::process::id(), &crate::resident_model::io::uuid4_hex()[..6]));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("arc-settings.json");
        std::fs::write(&file, settings).unwrap();
        (Approvals::new(Some(file.clone())), file)
    }

    #[test]
    fn the_default_asks_nothing_as_before() {
        let (gate, _) = store("{}");
        assert_eq!(gate.ask(&argv(&["/bin/zsh", "--emulate", "sh", "--no-rcs", "-c", "rm -rf src"]), "lavoro", ""), Ask::Run);
        assert_eq!(Approvals::new(None).ask(&argv(&["rm", "x"]), "chat", ""), Ask::Run, "no file");
    }

    #[test]
    fn only_risky_asks_for_risky_commands_and_always_for_every_one_that_can_run() {
        let shell = |s: &str| argv(&["/bin/zsh", "--emulate", "sh", "--no-rcs", "-c", s]);
        let (risky, _) = store(r#"{"approval_mode": "risky"}"#);
        assert!(matches!(risky.ask(&shell("rm -rf src"), "lavoro", ""), Ask::Pending(_)));
        assert_eq!(risky.ask(&shell("ls -la"), "lavoro", ""), Ask::Run);
        assert_eq!(risky.ask(&shell("git push"), "lavoro", ""), Ask::Run, "blocked by the sandbox: no card");
        let (always, _) = store(r#"{"approval_mode": "always"}"#);
        assert!(matches!(always.ask(&shell("ls -la"), "lavoro", ""), Ask::Pending(_)));
        assert!(matches!(always.ask(&shell("curl x"), "lavoro", ""), Ask::Pending(_)), "Sempre asks for everything");
        let listing = always.listing();
        assert_eq!(listing["pending"][0]["command"], "ls -la");
        assert_eq!(listing["pending"][0]["reason"], "approvi ogni comando");
    }

    /// 6a, 2026-12-04: «Sempre» gave its reason in Italian with the app in English.
    #[test]
    fn the_reason_always_gives_follows_the_language() {
        let ask = || must_ask("always", &Risk::Safe, "ls", &[]);
        assert_eq!(earendel_i18n::in_language(true, ask).as_deref(), Some("you approve every command"));
        assert_eq!(earendel_i18n::in_language(false, ask).as_deref(), Some("approvi ogni comando"));
    }

    /// Terminale di Arc, «Chiedi»: a command that goes outside the project is a card even with
    /// «Approvazione dei comandi: Mai», with the reason the job gave; «Consenti sempre» ends it.
    #[test]
    fn going_outside_is_asked_whatever_the_approval_mode() {
        let shell = |s: &str| argv(&["/bin/zsh", "--emulate", "sh", "--no-rcs", "-c", s]);
        let (gate, file) = store("{}");
        assert_eq!(gate.ask(&shell("curl -O https://example.com/a.zip"), "lavoro", "c1"), Ask::Run, "the ordinary gate asks nothing by default");
        // A job's shell line arrives as /bin/sh -c line (live 2026-11-27: the card showed the JSON list).
        assert_eq!(shown(&argv(&["/bin/sh", "-c", "npm install express jest supertest"])), "npm install express jest supertest");
        assert_eq!(shown(&argv(&["python3", "main.py", "a b"])), r#"["python3","main.py","a b"]"#, "one program keeps its argument boundaries");
        let Ask::Pending(id) = gate.ask_outside(&shell("curl -O https://example.com/a.zip"), "usa la rete", "lavoro", "c1") else { panic!("asks") };
        let listing = gate.listing();
        assert_eq!((listing["pending"][0]["command"].as_str(), listing["pending"][0]["reason"].as_str(), listing["pending"][0]["chat"].as_str()),
                   (Some("curl -O https://example.com/a.zip"), Some("usa la rete"), Some("c1")));
        assert_eq!(listing["pending"][0]["can_always"], false, "one command at a time: no «Consenti sempre» on this card");
        assert_eq!(CommandApprovals::answer(&gate, &id), None, "waiting for the person");
        let answered = gate.answer("POST", &format!("{ROUTE}/{id}"), br#"{"allow": true, "always": true}"#);
        assert_eq!((answered.0, answered.1["always"].clone()), (200, json!(false)), "an «always» sent anyway is only this once");
        assert_eq!(CommandApprovals::answer(&gate, &id), Some(true));
        assert!(!std::fs::read_to_string(&file).unwrap().contains("allow_commands"), "nothing is remembered");
        assert!(matches!(gate.ask_outside(&shell("curl -O https://example.com/a.zip"), "usa la rete", "lavoro", "c1"), Ask::Pending(_)), "asked again the next time");
        // «Consenti sempre» given to a command inside the sandbox does not open it outside, nor the reverse.
        let (allowed, _) = store(r#"{"approval_mode": "risky", "allow_commands": ["rm -rf build"]}"#);
        assert_eq!(allowed.ask(&shell("rm -rf build"), "lavoro", ""), Ask::Run);
        assert!(matches!(allowed.ask_outside(&shell("rm -rf build"), "legge o scrive fuori", "lavoro", ""), Ask::Pending(_)));
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// N12.31: with the shell's key, «Consenti sempre» from a card (a page) runs the command this
    /// once and holds the addition for the shell to confirm; nothing is written until then.
    #[test]
    fn with_the_shells_key_allow_always_is_held_for_the_shell() {
        let shell = |s: &str| argv(&["/bin/zsh", "--emulate", "sh", "--no-rcs", "-c", s]);
        let (gate, file) = store(r#"{"approval_mode": "risky"}"#);
        let gate = gate.confirmed_by_shell();
        let Ask::Pending(id) = gate.ask(&shell("rm -rf build"), "lavoro", "") else { panic!("asks") };
        let (code, row) = gate.answer("POST", &format!("{ROUTE}/{id}"), br#"{"allow": true, "always": true}"#);
        assert_eq!((code, row["allowed"].clone(), row["always"].clone()), (200, json!(true), json!(false)), "{row}");
        assert!(row["change_id"].is_string() && row["expires_at"].is_i64(), "{row}");
        assert_eq!(CommandApprovals::answer(&gate, &id), Some(true), "allowed this once");
        assert!(!std::fs::read_to_string(&file).unwrap().contains("allow_commands"), "not kept yet");
        assert!(matches!(gate.ask(&shell("rm -rf build"), "lavoro", ""), Ask::Pending(_)), "asked again next time");
        // The chat's card («Consenti sempre» on a v1 card) goes the same way.
        assert!(matches!(gate.keep("make clean"), Kept::Held { .. }));
        assert!(!std::fs::read_to_string(&file).unwrap().contains("make clean"));
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn allow_deny_and_allow_always() {
        let shell = |s: &str| argv(&["/bin/zsh", "--emulate", "sh", "--no-rcs", "-c", s]);
        let (gate, file) = store(r#"{"approval_mode": "risky", "personality": "concisa"}"#);
        let Ask::Pending(id) = gate.ask(&shell("rm -rf build"), "lavoro", "") else { panic!("asks") };
        assert_eq!(CommandApprovals::answer(&gate, &id), None, "waiting");
        assert_eq!(gate.answer("POST", &format!("{ROUTE}/{id}"), br#"{"allow": false}"#).0, 200);
        assert_eq!(CommandApprovals::answer(&gate, &id), Some(false), "Nega");
        assert_eq!(gate.answer("POST", &format!("{ROUTE}/{id}"), br#"{"allow": true}"#).0, 404, "answered once");
        let Ask::Pending(id) = gate.ask(&shell("rm -rf build"), "lavoro", "") else { panic!("asks again") };
        assert_eq!(gate.answer("POST", &format!("{ROUTE}/{id}"), br#"{"allow": true, "always": true}"#).1["always"], true);
        assert_eq!(CommandApprovals::answer(&gate, &id), Some(true));
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved["allow_commands"], json!(["rm -rf build"]));
        assert_eq!(saved["personality"], "concisa", "other keys kept");
        assert_eq!(gate.ask(&shell("rm -rf build"), "lavoro", ""), Ask::Run, "always allowed now");
        assert!(matches!(gate.ask(&shell("rm -rf src"), "lavoro", ""), Ask::Pending(_)), "only that command");
        assert!(matches!(gate.ask(&shell("rm  -rf build"), "lavoro", ""), Ask::Pending(_)), "exactly that text");
        assert!(matches!(gate.ask(&argv(&["rm", "-rf build"]), "lavoro", ""), Ask::Pending(_)), "another argv is another command");
        assert_eq!(shown(&argv(&["rm", "-rf build"])), r#"["rm","-rf build"]"#);
        // A command that writes through a redirection is never kept for always.
        let Ask::Pending(id) = gate.ask(&shell("echo x > main.rs"), "lavoro", "") else { panic!("asks") };
        assert_eq!(gate.answer("POST", &format!("{ROUTE}/{id}"), br#"{"allow": true, "always": true}"#).1["always"], false);
        assert_eq!(gate.answer("POST", &format!("{ROUTE}/x"), b"{}").0, 400);
    }

    /// A card's answer whose reply was lost: the app sends it again with the card's answer id and
    /// gets the answer taken, never «too late» (audit 2026-11-29, chat cards).
    #[test]
    fn a_repeat_with_the_cards_answer_id_gets_the_answer_taken() {
        let shell = |s: &str| argv(&["/bin/zsh", "--emulate", "sh", "--no-rcs", "-c", s]);
        let (gate, _) = store(r#"{"approval_mode": "risky"}"#);
        let Ask::Pending(id) = gate.ask(&shell("rm -rf build"), "lavoro", "") else { panic!("asks") };
        let post = |body: &str| gate.answer("POST", &format!("{ROUTE}/{id}"), body.as_bytes());
        let (code, first) = post(r#"{"allow": true, "always": true, "answer_id": "k-1"}"#);
        assert_eq!((code, first["always"].clone(), first.get("repeat")), (200, json!(true), None));
        let (code, again) = post(r#"{"allow": false, "answer_id": "k-1"}"#);
        assert_eq!((code, again["allowed"].clone(), again["always"].clone(), again["repeat"].clone()), (200, json!(true), json!(true), json!(true)), "the answer taken counts");
        assert_eq!(CommandApprovals::answer(&gate, &id), Some(true));
        assert_eq!(post(r#"{"allow": true, "answer_id": "k-2"}"#).0, 404, "another answer id");
        assert_eq!(post(r#"{"allow": true}"#).0, 404, "no answer id");
        // Expired before any answer: nobody's answer was taken, so the card's id gets a 404.
        let Ask::Pending(late) = gate.ask(&shell("rm -rf dist"), "lavoro", "") else { panic!("asks") };
        gate.lock().iter_mut().filter(|p| p.id == late).for_each(|p| p.at -= Duration::from_secs(31 * 60));
        assert_eq!(gate.answer("POST", &format!("{ROUTE}/{late}"), br#"{"allow": true, "answer_id": "k-3"}"#).0, 404);
    }

    /// final25, register 183: the card never appeared; the app shows it on the chat that asked
    /// (ai/final26-settings), which the list now names.
    #[test]
    fn a_waiting_command_names_the_chat_that_asked() {
        let (gate, _) = store(r#"{"approval_mode": "risky"}"#);
        let Ask::Pending(_) = gate.ask(&argv(&["rm", "-r", "build"]), "lavoro", "chat-bb") else { panic!("asks") };
        let row = gate.listing()["pending"][0].clone();
        assert_eq!(row["chat_id"], json!("chat-bb"), "{row}");
    }

    #[test]
    fn an_unanswered_request_expires_as_a_no() {
        let (gate, _) = store(r#"{"approval_mode": "risky", "approval_minutes": 2}"#);
        let Ask::Pending(id) = gate.ask(&argv(&["rm", "x"]), "chat", "c1") else { panic!("asks") };
        gate.lock().iter_mut().for_each(|p| p.at -= Duration::from_secs(121));
        assert_eq!(CommandApprovals::answer(&gate, &id), Some(false));
        assert_eq!(gate.listing()["pending"], json!([]));
        assert_eq!(CommandApprovals::answer(&gate, "unknown"), Some(false));
    }
}
