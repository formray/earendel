//! Arc's settings for the new chat's pages (6b's gap B.1) and the shell's confirmation of a change
//! that loosens Arc's limits (N12.31, agreed with session 7).
//!
//! `GET /earendel/chat/v1/arc-settings` answers `arc-settings.json` as the host reads it (unknown or
//! damaged values at their defaults, numbers clamped). `PATCH` takes some of those keys, refuses a
//! value the host would not read as given (`400`), keeps every other key of the file and answers the
//! new settings. A change that loosens Arc's limits (a more open terminal, a less strict approval, a
//! command added to the always-allowed ones) is held when the shell started this host with its key:
//! `409 {error: {code: "needs_confirmation"}, change_id, expires_at}`, for two minutes and one use.
//! The shell reads it (`GET …/settings/pending/{id}`) and confirms it (`POST …/confirm`) with
//! `X-Earendel-Shell-Confirm`, never from a page. A host with no key applies every change, as the
//! Swift app's own file writes do today.

use crate::arc_settings::{ArcSettings, HELPER_EFFORTS, LIMITS, PERSONALITIES};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const ROUTE: &str = "/earendel/chat/v1/arc-settings";
pub const PENDING: &str = "/earendel/chat/v1/settings/pending/";
/// How long a held change waits for the person.
pub const HOLD: Duration = Duration::from_secs(120);

const TERMINAL: [&str; 3] = ["ask", "protected", "open"];
const APPROVAL: [&str; 3] = ["always", "risky", "never"];

/// An answer: status and JSON body.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub body: Value,
}

fn answer(status: u16, body: Value) -> Answer {
    Answer { status, body }
}

fn error(status: u16, code: &str, message: &str) -> Answer {
    answer(status, json!({"error": {"code": code, "message": message}}))
}

/// The settings as the page reads them (`chat-ui/src/settings/arc.ts` `parseArc`).
pub fn view(s: &ArcSettings) -> Value {
    let effort = HELPER_EFFORTS.iter().find(|(_, bytes)| *bytes == s.helper_think_bytes).map_or("normal", |(id, _)| id);
    json!({
        "personality": s.personality,
        "time_zone": s.time_zone,
        "redact_secrets": s.redact_secrets,
        "approval_minutes": s.approval_minutes,
        "approval_mode": s.approval_mode,
        "allow_commands": s.allow_commands,
        "terminal_level": s.terminal_level,
        "helper_effort": effort,
        "job_thinking": s.job_thinking,
        "prewarm_documents": s.prewarm_documents,
        "format_answers_in_chat": s.format_answers_in_chat,
        "max_turns": s.max_turns,
        "generation_retries": s.generation_retries,
        "read_limit_kb": s.read_limit_bytes / 1024,
        "output_excerpt_bytes": s.output_excerpt_bytes,
        "max_helpers": s.max_helpers,
        "helper_turns": s.helper_turns,
    })
}

fn raw(path: &Path) -> Map<String, Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// The patch's keys, each with a value the host reads as given; Err names the first that is not.
/// A number out of its range is refused, never clamped (6b: an import from a file would be cut
/// down without a word).
fn checked(patch: &Value) -> Result<Map<String, Value>, String> {
    let Some(patch) = patch.as_object() else { return Err("the body is not an object".into()) };
    let in_range = |key: &str, v: &Value, min: i64, max: i64| -> Result<bool, String> {
        match v.as_i64() {
            Some(n) if (min..=max).contains(&n) => Ok(true),
            Some(_) => Err(format!("{key} must be a whole number from {min} to {max}")),
            None => Ok(false),
        }
    };
    let one_of = |v: &Value, choices: &[&str]| v.as_str().is_some_and(|s| choices.contains(&s));
    for (key, v) in patch {
        let ok = match key.as_str() {
            "personality" => v.as_str().is_some_and(|p| p.is_empty() || PERSONALITIES.iter().any(|(id, _)| *id == p)),
            "time_zone" => v.as_str().is_some_and(|z| z.is_empty() || earendel_job::developer_tools::zone_offset(z, 0).is_some()),
            "redact_secrets" | "prewarm_documents" | "format_answers_in_chat" => v.is_boolean(),
            "approval_minutes" => in_range(key, v, 2, 30)?,
            "approval_mode" => one_of(v, &APPROVAL),
            "terminal_level" => one_of(v, &TERMINAL),
            "helper_effort" => v.as_str().is_some_and(|e| HELPER_EFFORTS.iter().any(|(id, _)| *id == e)),
            "allow_commands" => v.as_array().is_some_and(|a| a.len() <= 100 && a.iter().all(|c| c.as_str().is_some_and(|c| !c.is_empty() && c.chars().count() <= 300))),
            "job_thinking" => v.as_object().is_some_and(|m| m.len() <= 50 && m.values().all(Value::is_string)),
            k if let Some(&(_, min, max, _)) = LIMITS.iter().find(|l| l.0 == k) => in_range(key, v, min, max)?,
            _ => return Err(format!("{key} is not one of Arc's settings")),
        };
        if !ok {
            return Err(format!("{key} has a value the host does not take"));
        }
    }
    Ok(patch.clone())
}

/// `current` with `patch`, each patched key written as the host reads it (numbers clamped).
fn merged(current: &Map<String, Value>, patch: &Map<String, Value>) -> (Map<String, Value>, ArcSettings) {
    let mut out = current.clone();
    for (k, v) in patch {
        out.insert(k.clone(), v.clone());
    }
    let after = ArcSettings::from_value(&Value::Object(out.clone()));
    let shown = view(&after);
    for k in patch.keys() {
        if let Some(v) = shown.get(k) {
            out.insert(k.clone(), v.clone());
        }
    }
    (out, after)
}

/// Whether `after` gives Arc more room than `before` (N12.31).
pub fn loosens(before: &ArcSettings, after: &ArcSettings) -> bool {
    let rank = |list: &[&str], v: &str| list.iter().position(|x| *x == v).unwrap_or(0);
    rank(&TERMINAL, &after.terminal_level) > rank(&TERMINAL, &before.terminal_level)
        || rank(&APPROVAL, &after.approval_mode) > rank(&APPROVAL, &before.approval_mode)
        || after.allow_commands.iter().any(|c| !before.allow_commands.contains(c))
}

fn write(path: &Path, value: &Map<String, Value>) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let temporary = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(&temporary, text).map_err(|e| e.to_string())?;
    std::fs::rename(&temporary, path).map_err(|e| e.to_string())
}

/// A loosening change waiting for the person.
#[derive(Debug, Clone)]
struct Held {
    patch: Map<String, Value>,
    /// Commands to add to `allow_commands` as it is when confirmed («Consenti sempre» on a card).
    add: Vec<String>,
    changes: Vec<Value>,
    until: Instant,
    expires_at: i64,
}

/// The held changes (one store per host).
#[derive(Default)]
pub struct Store(Mutex<HashMap<String, Held>>);

static STORE: std::sync::OnceLock<Store> = std::sync::OnceLock::new();

pub fn store() -> &'static Store {
    STORE.get_or_init(Store::default)
}

/// `GET /arc-settings`: the settings, and under `held` the changes waiting for the shell
/// (`{change_id, expires_at, changes}`), so a page can offer the app's confirmation again.
pub fn get(path: &Path, store: &Store, now: Instant) -> Answer {
    let mut body = view(&ArcSettings::read_at(path));
    let mut all = store.0.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|_, h| h.until > now);
    let mut held: Vec<(&String, &Held)> = all.iter().collect();
    held.sort_by_key(|(_, h)| h.expires_at);
    body["held"] = held.iter().map(|(id, h)| json!({"change_id": id, "expires_at": h.expires_at, "changes": h.changes})).collect();
    answer(200, body)
}

/// «Consenti sempre» on a command card when the shell holds a key: the addition waits for the
/// shell like a loosening PATCH (the command itself ran once). Returns `(change_id, expires_at)`.
pub fn hold_command(store: &Store, path: &Path, command: &str, now: Instant) -> (String, i64) {
    let before = ArcSettings::read_at(path);
    let mut after = before.clone();
    if !after.allow_commands.iter().any(|c| c == command) {
        after.allow_commands.push(command.to_string());
    }
    keep(store, Held { patch: Map::new(), add: vec![command.to_string()], changes: changes(&before, &after), until: now, expires_at: 0 }, now)
}

fn keep(store: &Store, mut held: Held, now: Instant) -> (String, i64) {
    let id = earendel_chat::store::new_id();
    held.until = now + HOLD;
    held.expires_at = earendel_chat::store::now_ms() + HOLD.as_millis() as i64;
    let expires_at = held.expires_at;
    let mut all = store.0.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|_, h| h.until > now);
    all.insert(id.clone(), held);
    (id, expires_at)
}

/// `PATCH /arc-settings`: applied (`200` with the settings), held for the shell (`409`), or refused.
pub fn patch(path: &Path, key: Option<&[u8; crate::shell_key::LEN]>, store: &Store, body: &[u8], now: Instant) -> Answer {
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return error(400, "invalid", "the body is not JSON") };
    let patch = match checked(&value) {
        Ok(p) => p,
        Err(why) => return error(400, "invalid", &why),
    };
    let current = raw(path);
    let before = ArcSettings::from_value(&Value::Object(current.clone()));
    let (next, after) = merged(&current, &patch);
    if key.is_some() && loosens(&before, &after) {
        let changes = changes(&before, &after);
        let (id, expires_at) = keep(store, Held { patch, add: Vec::new(), changes, until: now, expires_at: 0 }, now);
        return answer(409, json!({
            "error": {"code": "needs_confirmation", "message": earendel_i18n::pick(
                "Questa modifica dà più libertà ad Arc: la conferma l'app di Earendel.",
                "This change gives Arc more room: Earendel's app confirms it.")},
            "change_id": id,
            "expires_at": expires_at,
        }));
    }
    match write(path, &next) {
        Ok(()) => answer(200, view(&after)),
        Err(e) => error(500, "storage", &e),
    }
}

/// Who may read or confirm a held change: the shell, with its key, the shell's way.
pub struct Caller<'a> {
    pub presented: Option<&'a str>,
    pub origin: Option<&'a str>,
    pub fetch_site: Option<&'a str>,
}

fn admitted(key: Option<&[u8; crate::shell_key::LEN]>, caller: &Caller) -> Result<(), Answer> {
    let Some(key) = key else { return Err(error(404, "not_found", "this host takes no confirmation")) };
    if !crate::shell_key::from_shell(key, caller.presented, caller.origin, caller.fetch_site) {
        return Err(error(403, "forbidden", "only Earendel's app confirms a change"));
    }
    Ok(())
}

fn live(store: &Store, id: &str, now: Instant) -> Option<Held> {
    let mut all = store.0.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|_, h| h.until > now);
    all.get(id).cloned()
}

/// `GET /settings/pending/{id}`: the held change in the host's own words, for the shell's dialog.
pub fn pending(key: Option<&[u8; crate::shell_key::LEN]>, store: &Store, id: &str, caller: &Caller, now: Instant) -> Answer {
    if let Err(refused) = admitted(key, caller) {
        return refused;
    }
    let Some(held) = live(store, id, now) else { return error(404, "not_found", "no such change waits") };
    let t = earendel_i18n::pick;
    let title = t("Dare più libertà ad Arc?", "Give Arc more room?");
    let lines: Vec<String> = held.changes.iter().map(|c| format!("{}: {} → {}", c["label"].as_str().unwrap_or(""), c["before"].as_str().unwrap_or(""), c["after"].as_str().unwrap_or(""))).collect();
    let text = format!("{}\n\n{}", t("Una pagina di Earendel chiede di cambiare le impostazioni di Arc:", "An Earendel page asks to change Arc's settings:"), lines.join("\n"));
    answer(200, json!({"id": id, "expires_at": held.expires_at, "title": title, "changes": held.changes, "text": text}))
}

/// `POST /settings/pending/{id}/confirm`: applies the held change to the file as it is now, once.
pub fn confirm(path: &Path, key: Option<&[u8; crate::shell_key::LEN]>, store: &Store, id: &str, caller: &Caller, now: Instant) -> Answer {
    if let Err(refused) = admitted(key, caller) {
        return refused;
    }
    let held = {
        let mut all = store.0.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|_, h| h.until > now);
        all.remove(id)
    };
    let Some(held) = held else { return error(404, "not_found", "no such change waits") };
    let mut current = raw(path);
    if !held.add.is_empty() {
        let mut list = ArcSettings::from_value(&Value::Object(current.clone())).allow_commands;
        for command in &held.add {
            if !list.contains(command) && list.len() < 100 {
                list.push(command.clone());
            }
        }
        current.insert("allow_commands".into(), json!(list));
    }
    let (next, after) = merged(&current, &held.patch);
    match write(path, &next) {
        Ok(()) => answer(200, view(&after)),
        Err(e) => error(500, "storage", &e),
    }
}

/// What changes, as the shell's dialog says it: `{field, label, before, after}`.
fn changes(before: &ArcSettings, after: &ArcSettings) -> Vec<Value> {
    let t = earendel_i18n::pick;
    let (b, a) = (view(before), view(after));
    // A value the page chose is shown as text: its own line breaks never make a line of the dialog.
    let plain = |s: &str| -> String { s.chars().map(|c| if c.is_control() { c.escape_default().to_string() } else { c.to_string() }).collect() };
    let shown = |field: &str, v: &Value| -> String {
        match (field, v.as_str()) {
            ("terminal_level", Some("open")) => t("Aperto (il terminale del Mac)", "Open (the Mac's own terminal)").into(),
            ("terminal_level", Some("protected")) => t("Protetto", "Protected").into(),
            ("terminal_level", Some("ask")) => t("Chiedi", "Ask").into(),
            ("approval_mode", Some("never")) => t("Non chiedere", "Never ask").into(),
            ("approval_mode", Some("risky")) => t("Solo i comandi rischiosi", "Only risky commands").into(),
            ("approval_mode", Some("always")) => t("Ogni comando", "Every command").into(),
            ("allow_commands", _) => {
                let list: Vec<&str> = v.as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                if list.is_empty() { t("nessuno", "none").into() } else { list.iter().map(|c| plain(c)).collect::<Vec<_>>().join(", ") }
            }
            (_, Some(s)) => plain(s),
            _ => v.to_string(),
        }
    };
    let label = |field: &str| -> String {
        match field {
            "terminal_level" => t("Terminale dei job", "Job terminal").into(),
            "approval_mode" => t("Approvazione dei comandi", "Command approval").into(),
            "allow_commands" => t("Comandi sempre consentiti", "Always-allowed commands").into(),
            other => other.to_string(),
        }
    };
    let Some(fields) = a.as_object() else { return Vec::new() };
    fields
        .iter()
        .filter(|(k, v)| b.get(k.as_str()) != Some(*v))
        .map(|(k, v)| json!({"field": k, "label": label(k), "before": shown(k, &b[k.as_str()]), "after": shown(k, v)}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-arc-route-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("arc-settings.json")
    }

    const KEY: [u8; 32] = [9; 32];

    fn shell(hex: &str) -> Caller<'_> {
        Caller { presented: Some(hex), origin: None, fetch_site: None }
    }

    #[test]
    fn a_page_tightens_at_once_and_keeps_the_files_other_keys() {
        let path = scratch("tighten");
        std::fs::write(&path, r#"{"terminal_level": "open", "allow_commands": ["ls", "make"], "swift_only": 3, "max_turns": 80}"#).unwrap();
        let store = Store::default();
        let now = Instant::now();
        let a = patch(&path, Some(&KEY), &store, br#"{"terminal_level": "protected", "allow_commands": ["ls"], "max_turns": 120}"#, now);
        assert_eq!(a.status, 200, "{}", a.body);
        assert_eq!((a.body["terminal_level"].clone(), a.body["allow_commands"].clone(), a.body["max_turns"].clone()), (json!("protected"), json!(["ls"]), json!(120)));
        let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((file["swift_only"].clone(), file["max_turns"].clone()), (json!(3), json!(120)), "unknown keys kept: {file}");
        assert_eq!(get(&path, &store, now).body["terminal_level"], a.body["terminal_level"]);
    }

    #[test]
    fn a_value_the_host_would_not_take_is_refused_not_defaulted() {
        let path = scratch("invalid");
        let store = Store::default();
        for body in [r#"{"terminal_level": "wide-open"}"#, r#"{"approval_mode": 1}"#, r#"{"allow_commands": "ls"}"#, r#"{"sandbox": "off"}"#, r#"[1]"#, "x",
                     // A number out of its range is refused too (6b: an import would be cut down unseen).
                     r#"{"max_turns": 500}"#, r#"{"max_turns": 19}"#, r#"{"max_helpers": 0}"#, r#"{"approval_minutes": 1}"#, r#"{"approval_minutes": 31}"#] {
            let a = patch(&path, Some(&KEY), &store, body.as_bytes(), Instant::now());
            assert_eq!(a.status, 400, "{body}: {}", a.body);
        }
        assert!(!path.exists(), "nothing written");
    }

    #[test]
    fn with_the_shells_key_a_loosening_waits_for_the_shell_once() {
        let path = scratch("loosen");
        std::fs::write(&path, r#"{"terminal_level": "ask", "approval_mode": "always", "allow_commands": ["ls"]}"#).unwrap();
        let store = Store::default();
        let now = Instant::now();
        for body in [r#"{"terminal_level": "protected"}"#, r#"{"approval_mode": "risky"}"#, r#"{"allow_commands": ["ls", "rm -rf /"]}"#] {
            let a = patch(&path, Some(&KEY), &store, body.as_bytes(), now);
            assert_eq!((a.status, a.body["error"]["code"].clone()), (409, json!("needs_confirmation")), "{body}");
            assert!(a.body["change_id"].is_string() && a.body["expires_at"].is_i64());
        }
        assert_eq!(get(&path, &store, now).body["terminal_level"], "ask", "nothing applied yet");

        let held = patch(&path, Some(&KEY), &store, br#"{"terminal_level": "open", "personality": "tecnica"}"#, now);
        let id = held.body["change_id"].as_str().unwrap().to_string();
        let hex = "09".repeat(32);
        // Not from a page, not with another key, not on a host without a key.
        let page = Caller { presented: Some(&hex), origin: Some("tauri://localhost"), fetch_site: Some("cross-site") };
        assert_eq!(pending(Some(&KEY), &store, &id, &page, now).status, 403);
        assert_eq!(pending(Some(&KEY), &store, &id, &shell(&"01".repeat(32)), now).status, 403);
        assert_eq!(pending(None, &store, &id, &shell(&hex), now).status, 404);
        assert_eq!(confirm(&path, Some(&KEY), &store, &id, &page, now).status, 403);

        let shown = pending(Some(&KEY), &store, &id, &shell(&hex), now);
        assert_eq!(shown.status, 200, "{}", shown.body);
        let fields: Vec<&str> = shown.body["changes"].as_array().unwrap().iter().map(|c| c["field"].as_str().unwrap()).collect();
        assert_eq!(fields, ["personality", "terminal_level"], "{}", shown.body);
        assert!(shown.body["text"].as_str().unwrap().contains(" → "), "{}", shown.body);

        // Meanwhile the file changed elsewhere: the held change applies to it as it is now.
        std::fs::write(&path, r#"{"terminal_level": "ask", "approval_mode": "always", "allow_commands": ["ls"], "redact_secrets": false}"#).unwrap();
        let done = confirm(&path, Some(&KEY), &store, &id, &shell(&hex), now);
        assert_eq!(done.status, 200, "{}", done.body);
        assert_eq!((done.body["terminal_level"].clone(), done.body["personality"].clone(), done.body["redact_secrets"].clone()), (json!("open"), json!("tecnica"), json!(false)));
        assert_eq!(confirm(&path, Some(&KEY), &store, &id, &shell(&hex), now).status, 404, "once");
        assert_eq!(pending(Some(&KEY), &store, &id, &shell(&hex), now).status, 404);
    }

    /// «Consenti sempre» on a card, with the shell's key: the command is held as an addition, listed
    /// with the settings, and on the shell's yes added to the list as it is then.
    #[test]
    fn a_command_kept_from_a_card_waits_for_the_shell() {
        let path = scratch("card");
        std::fs::write(&path, r#"{"allow_commands": ["ls"]}"#).unwrap();
        let store = Store::default();
        let now = Instant::now();
        let (id, _) = hold_command(&store, &path, "make test\nJob terminal: Open", now);
        let listed = get(&path, &store, now).body;
        assert_eq!(listed["held"][0]["change_id"], json!(id), "{listed}");
        assert_eq!(listed["allow_commands"], json!(["ls"]));
        let hex = "09".repeat(32);
        let shown = pending(Some(&KEY), &store, &id, &shell(&hex), now).body;
        let text = shown["text"].as_str().unwrap();
        assert_eq!(text.lines().count(), 3, "a command's own line breaks never make a line of the dialog: {text}");
        // Meanwhile the page removed «ls» and added nothing: the addition lands on the list as it is.
        std::fs::write(&path, r#"{"allow_commands": ["pwd"]}"#).unwrap();
        let done = confirm(&path, Some(&KEY), &store, &id, &shell(&hex), now);
        assert_eq!(done.body["allow_commands"], json!(["pwd", "make test\nJob terminal: Open"]), "{}", done.body);
        assert_eq!(get(&path, &store, now).body["held"], json!([]));
    }

    #[test]
    fn a_held_change_expires() {
        let path = scratch("expire");
        let store = Store::default();
        let now = Instant::now();
        let held = patch(&path, Some(&KEY), &store, br#"{"allow_commands": ["make"]}"#, now);
        let id = held.body["change_id"].as_str().unwrap().to_string();
        let hex = "09".repeat(32);
        let later = now + HOLD + Duration::from_secs(1);
        assert_eq!(pending(Some(&KEY), &store, &id, &shell(&hex), later).status, 404);
        assert_eq!(confirm(&path, Some(&KEY), &store, &id, &shell(&hex), later).status, 404);
        assert!(get(&path, &store, later).body["allow_commands"].as_array().unwrap().is_empty());
    }

    #[test]
    fn without_the_shells_key_every_change_applies_as_today() {
        let path = scratch("nokey");
        let store = Store::default();
        let a = patch(&path, None, &store, br#"{"terminal_level": "open", "approval_mode": "never", "allow_commands": ["make"]}"#, Instant::now());
        assert_eq!(a.status, 200, "{}", a.body);
        assert_eq!(a.body["allow_commands"], json!(["make"]));
    }
}
