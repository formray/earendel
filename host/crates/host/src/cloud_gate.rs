//! The host's side of the cloud gate (design docs/design/cloud-models.md). The gate itself, with
//! the keys, the budget and the egress record, lives in the model engine (`earendel-engine`,
//! `cloud` module); the host only:
//!
//! - remembers, per account and per chat, whether the person chose a cloud model for it
//!   (`cloud-chats/<account>.json`, the account as the Projects folder names it; the chat's next
//!   request then names that model; no entry means the chat's own local model). A choice is saved
//!   only for a chat Open WebUI shows the caller (checked by the route), and each account reads
//!   and writes only its own file;
//! - passes the app's Settings changes to the engine with the engine's admin token (the app never
//!   sees that token, the engine never sees the person's sign-in), and «Continua con ChatGPT» /
//!   «Scollega» the same way: the engine opens the browser and keeps the tokens, the app sees only
//!   the row's state;
//! - puts the gate's state in the status bar (`GET /earendel/status` → `cloud`).
//!
//! Developer jobs never reach this path (they are dispatched before it): project files stay on the
//! Mac until per-project consent exists (design §5 rule 3).

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const ROUTE: &str = "/earendel/cloud";
/// A Mac-wide record, dispatched only by the native session gate, never by `answer_in`.
pub const HISTORY: &str = "/earendel/cloud/history";
pub const CONFIG: &str = "/earendel/cloud/config";
pub const KEY: &str = "/earendel/cloud/key";
/// «Collega» (final26 point 25): the engine asks the provider which models the key can use.
pub const CONNECT: &str = "/earendel/cloud/connect";
/// «Usa per Light/Medium/Heavy» (engine role_files.rs): admin, like the cloud settings.
pub const USE_FOR: &str = "/earendel/models/use";
/// «Scarica» from the catalog, and its cancel (engine offer_downloads.rs): admin.
pub const DOWNLOAD: &str = "/earendel/models/download";
pub const DOWNLOAD_CANCEL: &str = "/earendel/models/download/cancel";
/// «Aggiungi file modello»: a GGUF on this Mac read and measured for each level (admin).
pub const INSPECT: &str = "/earendel/models/inspect";
/// «Rimuovi» on a downloaded model (the engine refuses any file it did not download).
pub const REMOVE: &str = "/earendel/models/remove";
/// Settings › Models › External models folder: choose or remove it (admin).
pub const EXTERNAL: &str = "/earendel/models/external";
pub const CHAT: &str = "/earendel/cloud/chat";
pub const CHATGPT_CONNECT: &str = "/earendel/cloud/chatgpt/connect";
pub const CHATGPT_DISCONNECT: &str = "/earendel/cloud/chatgpt/disconnect";
pub const CHOICES_DIR: &str = "cloud-chats";
/// The key for the chat the native app has not created yet (its first turn has no chat id).
pub const NEW_CHAT: &str = "new";
/// The engine's admin token file (the engine makes it, see `earendel_engine::cloud::ADMIN_FILE`).
pub const ADMIN_FILE: &str = "engine-admin-key";
const MAX_CHOICES: usize = 2000;

pub fn is_route(route: &str) -> bool {
    route == ROUTE || route == CONFIG || route == KEY || route == CHAT || route == CONNECT || route == USE_FOR || route == DOWNLOAD || route == DOWNLOAD_CANCEL || route == INSPECT || route == REMOVE || route == EXTERNAL || route == CHATGPT_CONNECT || route == CHATGPT_DISCONNECT
}

/// Earendel's support folder (`EARENDEL_SUPPORT_DIR`, as the engine reads it).
pub fn support_dir() -> PathBuf {
    crate::resident_model::io::support_dir()
}

/// The account's key: the first 24 hex digits of SHA-256 of the Open WebUI user id (as
/// `workspace::account` names the Projects folder).
pub fn account_key(user_id: &str) -> String {
    pycompat::text::sha256_hex(user_id.as_bytes())[..24].to_string()
}

pub fn account_ok(account: &str) -> bool {
    account.len() == 24 && account.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

fn choices_path(dir: &Path, account: &str) -> Option<PathBuf> {
    account_ok(account).then(|| dir.join(CHOICES_DIR).join(format!("{account}.json")))
}

/// True when some account has chosen a cloud model for some chat (no sign-in lookup otherwise).
pub fn any_choices(dir: &Path) -> bool {
    !refused(dir) && std::fs::read_dir(dir.join(CHOICES_DIR)).map(|mut d| d.next().is_some()).unwrap_or(false)
}

/// A chat id as Open WebUI makes them (or [`NEW_CHAT`]).
pub fn chat_id_ok(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// A cloud model name as the engine lists them.
pub fn cloud_name_ok(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("cloud/") else { return false };
    let Some((provider, model)) = rest.split_once('/') else { return false };
    matches!(provider, "anthropic" | "openai" | "xai" | "chatgpt")
        && (1..=80).contains(&model.len())
        && model.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
}

/// Under test isolation the founder's real support folder is never read or written.
fn refused(dir: &Path) -> bool {
    crate::resident_model::io::test_isolation() && crate::resident_model::io::in_real_support(dir)
}

/// Project the engine's private log onto a closed response schema. No raw fields or
/// free-form strings (request IDs, errors, message content) pass through to Settings.
fn history_entry(row: &Value) -> Option<Value> {
    let provider = row["provider"].as_str()?;
    let outcome = row["outcome"].as_str()?;
    let model = row["model"].as_str()?;
    if !matches!(provider, "anthropic" | "xai" | "openai" | "custom" | "chatgpt")
        || !matches!(outcome, "ok" | "failed_before_answer" | "interrupted" | "refused_by_provider")
        || !(1..=80).contains(&model.len())
        || !model.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_' | b':'))
        || ["sk-", "xai-", "bearer:", "req_", "req-"].iter().any(|p| model.to_ascii_lowercase().starts_with(*p))
    {
        return None;
    }
    let estimated = row.get("usage_estimated").map_or(Some(false), Value::as_bool)?;
    let source = row.get("cost_source").map_or(Some(""), Value::as_str)?;
    let source = match source {
        "" | "unknown" => if estimated { "estimated" } else { "unknown" },
        "provider" | "calculated" | "estimated" | "plan" | "none" => source,
        _ => return None,
    };
    let source = if outcome == "failed_before_answer" { "none" }
        else if provider == "chatgpt" { "plan" } else { source };
    let cost = row["cost_usd"].as_f64().filter(|x| x.is_finite() && *x >= 0.0)?;
    Some(json!({
        "t": row["t"].as_u64()?, "provider":provider, "model":model, "outcome":outcome,
        "input_tokens":row["input_tokens"].as_u64()?, "output_tokens":row["output_tokens"].as_u64()?,
        "cost_usd":cost, "cost_source":source, "usage_estimated":estimated, "elapsed_ms":row["elapsed_ms"].as_u64()?,
    }))
}

/// Read a bounded tail of each regular log, newest first. The fixed names are resolved
/// against the open support folder so rotation and symlinks cannot redirect the read.
pub(crate) fn history(dir: &Path, method: &str) -> (i64, Value) {
    use rustix::fs::{open, openat, Mode, OFlags};
    use std::io::{Seek, SeekFrom};
    use std::os::unix::fs::MetadataExt;
    const LIMIT: usize = 30;
    const TAIL: u64 = 256 * 1024;
    if method != "GET" {
        return (405, json!({}));
    }
    if refused(dir) {
        return (403, json!({}));
    }
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let Ok(parent) = open(dir, flags | OFlags::DIRECTORY, Mode::empty()) else {
        return (200, json!({"records":[]}));
    };
    let mut records = Vec::new();
    let mut previous = None;
    for name in ["cloud-egress.jsonl", "cloud-egress.1.jsonl"] {
        let Ok(fd) = openat(&parent, name, flags, Mode::empty()) else { continue };
        let mut file = std::fs::File::from(fd);
        let Ok(meta) = file.metadata() else { continue };
        if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o022 != 0
            || meta.uid() != rustix::process::geteuid().as_raw() || previous == Some((meta.dev(), meta.ino())) {
            continue;
        }
        previous = Some((meta.dev(), meta.ino()));
        let start = meta.len().saturating_sub(TAIL);
        let mut bytes = Vec::new();
        if file.seek(SeekFrom::Start(start)).is_err() || file.take(TAIL).read_to_end(&mut bytes).is_err() {
            continue;
        }
        let mut lines = bytes.split(|&b| b == b'\n');
        if start > 0 {
            lines.next(); // The first line may have been cut by the seek.
        }
        for line in lines.rev().filter(|l| !l.is_empty() && l.len() <= 16 * 1024) {
            let Ok(row) = serde_json::from_slice::<Value>(line) else { continue };
            if let Some(record) = history_entry(&row) {
                records.push(record);
                if records.len() == LIMIT {
                    break;
                }
            }
        }
        if records.len() == LIMIT {
            break;
        }
    }
    (200, json!({"records":records}))
}

pub fn load_choices(dir: &Path, account: &str) -> BTreeMap<String, String> {
    if refused(dir) {
        return BTreeMap::new();
    }
    let Some(path) = choices_path(dir, account) else { return BTreeMap::new() };
    let Ok(text) = std::fs::read_to_string(path) else { return BTreeMap::new() };
    let Ok(Value::Object(o)) = serde_json::from_str::<Value>(&text) else { return BTreeMap::new() };
    o.into_iter()
        .filter_map(|(k, v)| v.as_str().filter(|n| chat_id_ok(&k) && cloud_name_ok(n)).map(|n| (k.clone(), n.to_string())))
        .collect()
}

fn save_choices(dir: &Path, account: &str, map: &BTreeMap<String, String>) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if refused(dir) {
        return Err(std::io::Error::other("test isolation: the real support folder"));
    }
    let path = choices_path(dir, account).ok_or_else(|| std::io::Error::other("invalid account"))?;
    let folder = dir.join(CHOICES_DIR);
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder)?;
    let tmp = folder.join(format!(".{account}.{}.tmp", std::process::id()));
    let text = serde_json::to_string(&map.iter().map(|(k, v)| (k.clone(), json!(v))).collect::<Map<String, Value>>())?;
    {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(tmp, path)
}

/// The cloud model this chat request should name, if the person chose one for its chat.
pub fn choice_for<'a>(choices: &'a BTreeMap<String, String>, chat_id: &str) -> Option<&'a str> {
    let key = if chat_id.is_empty() { NEW_CHAT } else { chat_id };
    choices.get(key).map(String::as_str)
}

/// Names the chat's cloud model in `body` (an Open WebUI completion request); false when the
/// chat has no cloud choice.
pub fn choose_model(body: &mut Value, choices: &BTreeMap<String, String>) -> bool {
    let chat_id = body.get("chat_id").and_then(Value::as_str).unwrap_or("").to_string();
    let Some(model) = choice_for(choices, &chat_id).map(str::to_string) else { return false };
    if !body.is_object() { return false; }
    crate::task_loop::view::set_completion_model(body, &model);
    true
}

/// True when this request names a cloud model.
pub fn names_cloud(body: &Value) -> bool {
    body.get("model").and_then(Value::as_str).is_some_and(|m| m.starts_with("cloud/"))
}

fn admin_token(dir: &Path) -> Option<String> {
    if refused(dir) {
        return None;
    }
    let text = std::fs::read_to_string(dir.join(ADMIN_FILE)).ok()?;
    let t = text.trim();
    (t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit())).then(|| t.to_string())
}

/// [`engine_port`] for a developer job's hold (cloud_projects.rs).
pub(crate) fn engine_port_for_jobs() -> Option<u16> {
    engine_port()
}

/// [`admin_token`] for a developer job's hold (cloud_projects.rs): the host asks the engine itself.
pub(crate) fn admin_token_for_jobs(dir: &Path) -> Option<String> {
    admin_token(dir)
}

/// The engine's admin token for the host's own calls to the engine's controls (job declarations, a
/// prewarm's cancel), read from Earendel's support folder.
pub(crate) fn host_admin_token() -> Option<String> {
    admin_token(&support_dir())
}

/// The model engine's port (`OLLAMA_URL`), unless test isolation keeps the live one closed.
fn engine_port() -> Option<u16> {
    let port = earendel_job::job_runner::Endpoint::parse(&crate::chat_agent::ollama_url()).ok()?.port;
    (!crate::resident_model::io::refuse_live_ollama(port)).then_some(port)
}

/// Earendel's own chat's selector (chat protocol §4.2): the engine downloads one of Arc's models by
/// its caller name, as the native app's selector asks (`{"model": …}`). The chat's session token is
/// the gate (one person, this Mac); the engine's admin token is the host's.
pub fn download_chat_model(model: &str) -> Result<Value, (u16, String)> {
    let port = engine_port().ok_or((503, "the engine is not reachable".to_string()))?;
    let admin = admin_token(&support_dir()).ok_or((503, "the engine's admin token is missing".to_string()))?;
    match engine_call_within(port, "POST", DOWNLOAD, Some(&json!({"model": model})), Some(&admin), engine_read_timeout(DOWNLOAD)) {
        Some((200, v)) => Ok(v),
        Some((status, v)) => Err((status, v["error"].as_str().or(v["detail"].as_str()).or(v["reason"].as_str()).unwrap_or("the engine refused").to_string())),
        None => Err((503, "the engine is not reachable".into())),
    }
}

/// One request to the engine on loopback: (status, JSON body).
pub fn engine_call(port: u16, method: &str, path: &str, body: Option<&Value>, admin: Option<&str>) -> Option<(u16, Value)> {
    engine_call_within(port, method, path, body, admin, Duration::from_secs(10))
}

/// How long the host waits for the engine's answer on `route`. «Usa per» and reading a GGUF measure
/// the file with a separate llama-server (engine role_files.rs, up to 120 s): those two wait for it;
/// every other route (the status bar, a job's hold) stays short so a stalled engine is seen at once.
pub fn engine_read_timeout(route: &str) -> Duration {
    if route == USE_FOR || route == INSPECT { Duration::from_secs(150) } else { Duration::from_secs(10) }
}

/// [`engine_call`] with the read limit given.
pub fn engine_call_within(port: u16, method: &str, path: &str, body: Option<&Value>, admin: Option<&str>, read_timeout: Duration) -> Option<(u16, Value)> {
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2)).ok()?;
    s.set_read_timeout(Some(read_timeout)).ok()?;
    let payload = body.map(Value::to_string).unwrap_or_default();
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n", payload.len());
    if let Some(token) = admin {
        head.push_str(&format!("X-Earendel-Admin: {token}\r\n"));
    }
    head.push_str("\r\n");
    // One write: a peer that answers after its first read must not leave the body unread.
    head.push_str(&payload);
    s.write_all(head.as_bytes()).ok()?;
    let mut raw = vec![];
    s.take(4 << 20).read_to_end(&mut raw).ok()?;
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_ascii_lowercase();
    let status: u16 = head.split_whitespace().nth(1)?.parse().ok()?;
    let mut rest = raw[split + 4..].to_vec();
    if head.contains("transfer-encoding: chunked") {
        let mut out = vec![];
        let mut i = 0;
        while let Some(end) = rest.get(i..).and_then(|r| r.windows(2).position(|w| w == b"\r\n")).map(|p| p + i) {
            let size = usize::from_str_radix(std::str::from_utf8(&rest[i..end]).ok()?.trim(), 16).ok()?;
            if size == 0 || end + 2 + size > rest.len() {
                break;
            }
            out.extend_from_slice(&rest[end + 2..end + 2 + size]);
            i = end + 2 + size + 2;
        }
        rest = out;
    }
    Some((status, serde_json::from_slice(&rest).unwrap_or(Value::Null)))
}

/// The gate's state for the status bar, with this account's choices; `None` when the engine has
/// no gate (Ollama) or does not answer.
pub fn bar_state(account: Option<&str>) -> Option<Value> {
    let (status, mut v) = engine_call(engine_port()?, "GET", ROUTE, None, None)?;
    if status != 200 || !v.is_object() || v.get("providers").is_none() {
        return None;
    }
    v["chats"] = json!(account.map(|a| load_choices(&support_dir(), a)).unwrap_or_default());
    Some(v)
}

/// `/earendel/cloud…` for the signed-in person whose account key is `account` (the caller checked
/// the sign-in and, for `POST /earendel/cloud/chat`, that Open WebUI shows them the chat):
/// `GET /earendel/cloud`, `POST /earendel/cloud/config`, `POST /earendel/cloud/key`,
/// `GET|POST /earendel/cloud/chat`.
pub fn answer(account: &str, method: &str, route: &str, body: &[u8]) -> (i64, Value) {
    answer_in(&support_dir(), engine_port(), account, method, route, body)
}

/// Whether a request changes the engine for everyone on this Mac (keys, providers, the levels'
/// models, downloads, removals): only an Open WebUI admin may send it. A chat's own choice
/// (`POST /earendel/cloud/chat`) and the reads stay open to any signed-in person.
pub fn admin_only(method: &str, route: &str) -> bool {
    method == "POST" && route != CHAT && is_route(route)
}

/// [`answer`] with the support folder and engine port given (tests pass scratch ones).
pub fn answer_in(dir: &Path, port: Option<u16>, account: &str, method: &str, route: &str, body: &[u8]) -> (i64, Value) {
    if !account_ok(account) {
        return (403, json!({"reason": "authentication_required"}));
    }
    let parsed: Value = if body.is_empty() { json!({}) } else { serde_json::from_slice(body).unwrap_or(Value::Null) };
    if method == "POST" && !parsed.is_object() {
        return (400, json!({"reason": "invalid_json"}));
    }
    match (method, route) {
        ("GET", CHAT) => (200, json!({"chats": load_choices(dir, account)})),
        ("POST", CHAT) => {
            let id = parsed["chat_id"].as_str().unwrap_or("");
            if !chat_id_ok(id) {
                return (400, json!({"reason": "invalid_chat_id"}));
            }
            let mut choices = load_choices(dir, account);
            match &parsed["model"] {
                Value::Null => {
                    choices.remove(id);
                }
                Value::String(m) if cloud_name_ok(m) => {
                    if !choices.contains_key(id) && choices.len() >= MAX_CHOICES {
                        return (400, json!({"reason": "too_many_chats"}));
                    }
                    choices.insert(id.to_string(), m.clone());
                }
                _ => return (400, json!({"reason": "invalid_model"})),
            }
            // The app's new chat got its id: its choice moves there.
            if id != NEW_CHAT && parsed["from_new"] == json!(true) {
                choices.remove(NEW_CHAT);
            }
            match save_choices(dir, account, &choices) {
                Ok(()) => (200, json!({"chats": choices})),
                Err(e) => (500, json!({"reason": "not_saved", "detail": e.to_string()})),
            }
        }
        ("GET", ROUTE) | ("POST", CONFIG) | ("POST", KEY) | ("POST", CONNECT) | ("POST", USE_FOR) | ("POST", DOWNLOAD) | ("POST", DOWNLOAD_CANCEL) | ("POST", INSPECT) | ("POST", REMOVE) | ("POST", EXTERNAL) | ("POST", CHATGPT_CONNECT) | ("POST", CHATGPT_DISCONNECT) => {
            let Some(port) = port else { return (404, json!({"reason": "engine_unavailable"})) };
            let admin = if method == "POST" {
                match admin_token(dir) {
                    Some(t) => Some(t),
                    None => return (503, json!({"reason": "engine_admin_token_missing"})),
                }
            } else {
                None
            };
            match engine_call_within(port, method, route, (method == "POST").then_some(&parsed), admin.as_deref(), engine_read_timeout(route)) {
                Some((status, mut v)) => {
                    if status == 200 && v.is_object() {
                        v["chats"] = json!(load_choices(dir, account));
                    }
                    (status as i64, v)
                }
                None => (502, json!({"reason": "engine_unavailable"})),
            }
        }
        _ => (404, json!({})),
    }
}


// ---------------------------------------------------------------------------------------------
// The chat's model selector after «Collega» (final26 point 26)

/// Arc's tools in the chat when nothing better is known: what earendel-setup's pinning writes for
/// Arc's own models at start (pin_chat_models.rs `model_body`, with the file tool installed).
pub const FILE_TOOL_ID: &str = "write_file";
pub const SESSIONS_TOOL_ID: &str = "server:mcp:earendel-sessioni";

fn default_arc_tools() -> Value {
    json!({
        "toolIds": [FILE_TOOL_ID, SESSIONS_TOOL_ID],
        "defaultFeatureIds": ["web_search"],
        "capabilities": {"web_search": true, "file_upload": true, "vision": true},
        "builtinTools": {"web_search": true, "memory": false, "files": true, "time": true, "user_input": false, "knowledge": false,
                         "chats": false, "subagents": false, "image_generation": false, "code_interpreter": false, "notes": false,
                         "channels": false, "tasks": false, "automations": false, "calendar": false, "notifications": false},
    })
}

/// The tool fields of Arc's own record in Open WebUI (`existing` is `/api/v1/models/all`), so a
/// cloud model gets the same composer and the same tools as Arc (design docs/design/cloud-tools.md
/// §3.1): web search on by default, `write_file` and the sessions search, and only web, files and
/// time among Open WebUI's built-in tools (a record without `builtinTools` turns every built-in
/// category on). Arc's first active model with these fields wins; the start-up values otherwise.
pub fn arc_tools(existing: &Value) -> Value {
    let mut tools = default_arc_tools();
    let arc = existing.as_array().into_iter().flatten().find(|r| {
        r["is_active"] == json!(true)
            && r["id"].as_str().is_some_and(|id| crate::chat_agent::CHAT_MODELS.contains(&id))
            && r["meta"]["builtinTools"].is_object()
    });
    if let Some(meta) = arc.map(|r| &r["meta"]) {
        for key in ["toolIds", "defaultFeatureIds", "capabilities", "builtinTools"] {
            if !meta[key].is_null() {
                tools[key] = meta[key].clone();
            }
        }
    }
    tools
}

/// Arc's tool ids a cloud model may have: all but the sessions search, whose results (the person's
/// other chats, the journals of jobs on projects without cloud consent) would leave the Mac
/// (security review 2026-11-02, S1; Memoria leaves only with its own «cloud» switch).
pub fn cloud_tool_ids(ids: &Value) -> Value {
    Value::Array(ids.as_array().into_iter().flatten().filter(|id| id.as_str() != Some(SESSIONS_TOOL_ID)).cloned().collect())
}

/// Open WebUI's built-in tool categories (0.11.4, `utils/tools.py`); a record that leaves one out
/// has it on.
pub const BUILTIN_CATEGORIES: [&str; 16] = ["web_search", "memory", "files", "time", "user_input", "knowledge", "chats", "subagents",
    "image_generation", "code_interpreter", "notes", "channels", "tasks", "automations", "calendar", "notifications"];
/// The built-in categories a cloud model may have: they read nothing the person keeps on this Mac.
pub const CLOUD_BUILTINS: [&str; 3] = ["web_search", "time", "user_input"];

/// Arc's built-in tools (`builtinTools`) as a cloud model may have them: web search, time and the
/// question card keep Arc's values; every category that reads what the person keeps on this Mac
/// (their uploads, knowledge, past chats, notes, memories…) is off, and every category is named,
/// since Open WebUI turns on one left out.
pub fn cloud_builtin_tools(arc: &Value) -> Value {
    Value::Object(
        BUILTIN_CATEGORIES
            .iter()
            .map(|k| {
                let on = CLOUD_BUILTINS.contains(k) && arc.get(*k).and_then(Value::as_bool).unwrap_or(*k != "user_input");
                (k.to_string(), json!(on))
            })
            .collect(),
    )
}

/// Takes the sessions search out of a request that goes to a cloud model (`tool_ids`, as Open
/// WebUI's frontend sends them): the record's default is not enough, since a chat whose cloud model
/// comes from the chip still sends the local model's tools, and a client may send any list. True
/// when something was removed.
pub fn drop_cloud_tools(body: &mut Value) -> bool {
    let Some(ids) = body.get_mut("tool_ids").and_then(Value::as_array_mut) else { return false };
    let before = ids.len();
    ids.retain(|id| id.as_str() != Some(SESSIONS_TOOL_ID));
    ids.len() != before
}

/// The selector's record of a cloud model, as earendel-setup's pinning writes it at start
/// (pin_chat_models.rs `cloud_model_body`): active, its short name, its provider's icon with the
/// small cloud (the messages leave the Mac), tagged with its group and its provider, with Arc's
/// tools ([`arc_tools`]). The warning is in the icon and the group, not the name (t3code proposal).
pub fn selector_record(name: &str, label: &str, provider: &str, arc: &Value) -> Value {
    use crate::provider_icons::{cloud_tags, family_of, icon_data_url, CLOUD_GROUP, CLOUD_PLAN_GROUP};
    let family = family_of(name);
    // A model of the person's ChatGPT plan (ai/chatgpt-signin) has its own group, as at start.
    let about = if family == "chatgpt" {
        crate::language::tr("Nel cloud, con il tuo piano ChatGPT: i messaggi di questa chat vanno a OpenAI.").to_string()
    } else {
        crate::language::trf!("Nel cloud: i messaggi di questa chat vanno a {}.", provider)
    };
    let [_, tag] = cloud_tags(family);
    // Literal consts, so the i18n table check sees which texts are used.
    let group = if family == "chatgpt" { crate::language::tr(CLOUD_PLAN_GROUP) } else { crate::language::tr(CLOUD_GROUP) };
    let mut meta = json!({"tags": [{"name": group}, {"name": tag}], "description": about, "profile_image_url": icon_data_url(family)});
    for key in ["toolIds", "defaultFeatureIds", "capabilities", "builtinTools"] {
        meta[key] = arc[key].clone();
    }
    meta["toolIds"] = cloud_tool_ids(&arc["toolIds"]);
    meta["builtinTools"] = cloud_builtin_tools(&arc["builtinTools"]);
    // Open WebUI assumes the composer capability is on when the record omits it.
    let mut capabilities = arc["capabilities"].as_object().cloned().unwrap_or_default();
    capabilities.insert("code_interpreter".into(), json!(false));
    meta["capabilities"] = Value::Object(capabilities);
    json!({
        "id": name,
        "name": label,
        "base_model_id": null,
        "meta": meta,
        "params": {"function_calling": "native"},
        "is_active": true,
        "access_grants": [{"principal_type": "anyone", "principal_id": "*", "permission": "read"}],
    })
}

/// The cloud models (names, sorted) the selector was last written for by the status bar's poll.
static SELECTOR_SEEN: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

/// Whether the selector should be written again for the cloud models in `status`, kept in `seen`:
/// true once per new set of names. The ChatGPT plan's models arrive after the sign-in, from a read
/// in the background, after any config change (live final27: the chat's header showed
/// «cloud/chatgpt/gpt-6.1-terra», a model without a selector record).
pub fn selector_due_in(status: &Value, seen: &std::sync::Mutex<Option<Vec<String>>>) -> bool {
    let Some(models) = status["models"].as_array() else { return false };
    let mut names: Vec<String> = models.iter().filter_map(|m| m["name"].as_str().map(str::to_string)).collect();
    names.sort();
    let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
    if seen.as_ref() == Some(&names) {
        return false;
    }
    *seen = Some(names);
    true
}

/// [`selector_due_in`] for this process.
pub fn selector_due(status: &Value) -> bool {
    selector_due_in(status, &SELECTOR_SEEN)
}

/// The selector could not be written (Open WebUI did not answer): the next poll tries again.
pub fn selector_forget() {
    *SELECTOR_SEEN.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// What to write so the selector matches the engine right after a change, without a restart:
/// `(path, body)` for each usable cloud model (`status.models`), created or updated, and each
/// cloud record the engine no longer offers, turned off. `existing` is `/api/v1/models/all`.
pub fn selector_updates(status: &Value, existing: &Value) -> Vec<(&'static str, Value)> {
    let known = |id: &str| existing.as_array().is_some_and(|a| a.iter().any(|r| r["id"] == id));
    let usable: Vec<&Value> = status["models"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let arc = arc_tools(existing);
    let mut out = Vec::new();
    for m in &usable {
        let (Some(name), Some(label)) = (m["name"].as_str(), m["label"].as_str()) else { continue };
        if !name.starts_with("cloud/") {
            continue;
        }
        let path = if known(name) { "/api/v1/models/model/update" } else { "/api/v1/models/create" };
        out.push((path, selector_record(name, label, m["provider"].as_str().unwrap_or(""), &arc)));
    }
    for r in existing.as_array().into_iter().flatten() {
        let Some(id) = r["id"].as_str().filter(|id| id.starts_with("cloud/")) else { continue };
        if r["is_active"] == json!(true) && !usable.iter().any(|m| m["name"] == id) {
            let mut off = r.clone();
            off["is_active"] = json!(false);
            out.push(("/api/v1/models/model/update", off));
        }
    }
    out
}

#[cfg(test)]
mod selector_tests {
    use super::*;

    /// Changes to the engine for everyone (keys, models, downloads, removals) are an admin's; a
    /// chat's own choice and the reads are any signed-in person's.
    #[test]
    fn the_status_poll_writes_the_selector_once_per_new_set_of_cloud_models() {
        let seen = std::sync::Mutex::new(None);
        let keys = json!({"models": [{"name": "cloud/xai/grok-4.7", "label": "Grok 4.7", "provider": "xAI"}]});
        assert!(selector_due_in(&keys, &seen));
        assert!(!selector_due_in(&keys, &seen), "the same models: nothing to write");
        // The plan's models come later, from the background read after the sign-in.
        let plan = json!({"models": [{"name": "cloud/xai/grok-4.7", "label": "Grok 4.7", "provider": "xAI"},
                                     {"name": "cloud/chatgpt/gpt-6.1-terra", "label": "GPT-6.1 Terra", "provider": "ChatGPT", "plan": true}]});
        assert!(selector_due_in(&plan, &seen));
        let created = selector_updates(&plan, &json!([]));
        assert!(created.iter().any(|(path, r)| *path == "/api/v1/models/create" && r["id"] == "cloud/chatgpt/gpt-6.1-terra"
            && r["name"] == "GPT-6.1 Terra"));
        assert!(!selector_due_in(&json!({"providers": {}}), &seen), "no model list: nothing to decide");
    }

    #[test]
    fn only_an_admin_changes_the_engine() {
        for route in [CONFIG, KEY, CONNECT, USE_FOR, DOWNLOAD, DOWNLOAD_CANCEL, INSPECT, REMOVE, EXTERNAL, CHATGPT_CONNECT, CHATGPT_DISCONNECT] {
            assert!(admin_only("POST", route), "{route}");
        }
        assert!(!admin_only("POST", CHAT) && !admin_only("GET", ROUTE) && !admin_only("GET", CHAT));
        assert!(!admin_only("POST", "/earendel/other"), "not a gate route");
    }

    #[test]
    fn after_collega_the_chosen_models_are_written_and_the_dropped_ones_turned_off() {
        let status = json!({"models": [{"name": "cloud/anthropic/claude-opus-5-5", "label": "Claude Opus 5.5", "provider": "Anthropic"},
                                       {"name": "cloud/xai/grok-4.7", "label": "Grok 4.7", "provider": "xAI"}]});
        let existing = json!([{"id": "cloud/xai/grok-4.7", "is_active": false}, {"id": "cloud/openai/gpt-6-luna", "is_active": true, "name": "x"},
                              {"id": "qwen3.5:9b", "is_active": true}]);
        let updates = selector_updates(&status, &existing);
        let summary: Vec<(&str, &str, bool)> = updates.iter().map(|(p, b)| (*p, b["id"].as_str().unwrap(), b["is_active"] == json!(true))).collect();
        assert_eq!(summary, vec![("/api/v1/models/create", "cloud/anthropic/claude-opus-5-5", true), ("/api/v1/models/model/update", "cloud/xai/grok-4.7", true),
                                 ("/api/v1/models/model/update", "cloud/openai/gpt-6-luna", false)], "Arc's own models are never touched");
        let opus = &updates[0].1;
        assert_eq!(opus["name"], "Claude Opus 5.5", "short: the icon and the group say where it goes");
        assert_eq!(opus["meta"]["tags"], json!([{"name": "Nel cloud"}, {"name": "Anthropic"}]));
        assert_eq!(opus["meta"]["profile_image_url"], crate::provider_icons::icon_data_url("anthropic"));
        assert!(selector_updates(&json!({"models": []}), &json!([])).is_empty());
        let plan = selector_record("cloud/chatgpt/gpt-test", "GPT Test", "ChatGPT", &arc_tools(&json!([])));
        assert_eq!((plan["meta"]["tags"].clone(), plan["name"].clone()), (json!([{"name": "Nel cloud · ChatGPT"}, {"name": "ChatGPT"}]), json!("GPT Test")));
        assert_eq!(plan["meta"]["profile_image_url"], crate::provider_icons::icon_data_url("openai"), "the plan is OpenAI's");
    }
}

#[cfg(test)]
mod arc_tools_tests {
    use super::*;

    /// Arc's record as the live final27 chat database holds it (read-only, 2026-11-02).
    fn arc_record() -> Value {
        json!({"id": "qwen3.5:9b", "is_active": true, "meta": {
            "capabilities": {"web_search": true, "file_upload": true, "vision": true}, "tags": [{"name": "Sul Mac"}],
            "toolIds": ["write_file", "server:mcp:earendel-sessioni"], "defaultFeatureIds": ["web_search"],
            "builtinTools": {"web_search": true, "memory": false, "files": true, "time": true, "user_input": false, "knowledge": false,
                             "chats": false, "subagents": false, "image_generation": false, "code_interpreter": false, "notes": false,
                             "channels": false, "tasks": false, "automations": false, "calendar": false, "notifications": false}}})
    }

    /// Live final27l: the cloud records written after «Collega» had no `toolIds`, `builtinTools` or
    /// `defaultFeatureIds`, so a cloud chat had no web search by default, no `write_file`, and every
    /// Open WebUI built-in tool (memory, notes, channels…) went to the provider. Now each cloud
    /// record carries Arc's own tool fields.
    #[test]
    fn a_cloud_record_has_arcs_tools_and_composer() {
        let mut arc = arc_record();
        arc["meta"]["toolIds"] = json!(["server:mcp:earendel-sessioni"]); // this Mac without the file tool
        let existing = json!([{"id": "cloud/xai/grok-4.3", "is_active": true, "meta": {"capabilities": {"web_search": true}}}, arc,
                              {"id": "qwen3-vl:8b", "is_active": true, "meta": {"builtinTools": {"memory": true}}}]);
        let status = json!({"models": [{"name": "cloud/xai/grok-4.3", "label": "Grok 4.3", "provider": "xAI"},
                                       {"name": "cloud/chatgpt/gpt-test", "label": "GPT Test", "provider": "ChatGPT"}]});
        let updates = selector_updates(&status, &existing);
        assert_eq!(updates.len(), 2);
        for (_, record) in &updates {
            let meta = &record["meta"];
            assert_eq!(meta["toolIds"], json!([]), "Arc's tools as this Mac has them, without the sessions search");
            assert_eq!(meta["defaultFeatureIds"], json!(["web_search"]), "web search on from the first message");
            assert_eq!(meta["builtinTools"], cloud_builtin_tools(&arc["meta"]["builtinTools"]), "not every built-in category");
            let mut expected = arc["meta"]["capabilities"].clone();
            expected["code_interpreter"] = json!(false);
            assert_eq!(meta["capabilities"], expected, "the selector advertises only the interpreter the cloud record permits");
            assert_eq!(record["params"]["function_calling"], "native", "tools travel in the request");
        }
        assert_eq!(updates[0].1["meta"]["description"], "Nel cloud: i messaggi di questa chat vanno a xAI.", "the notice stays");
        assert_eq!(updates[1].1["meta"]["tags"], json!([{"name": "Nel cloud · ChatGPT"}, {"name": "ChatGPT"}]), "its group, then its provider");
    }

    /// Security review 2026-11-02 (S1): a cloud record carried `server:mcp:earendel-sessioni`, so a
    /// cloud model could call `cerca_sessioni` and receive the person's other chats and the journals
    /// of jobs on projects without cloud consent. A cloud record keeps `write_file` (what comes in)
    /// and never the sessions search (what would go out).
    #[test]
    fn a_cloud_record_never_carries_the_sessions_search() {
        for existing in [json!([]), json!([arc_record()])] {
            let record = selector_record("cloud/anthropic/claude-haiku-5-5", "Claude Haiku 5.5", "Anthropic", &arc_tools(&existing));
            assert_eq!(record["meta"]["toolIds"], json!([FILE_TOOL_ID]), "{existing}");
        }
    }

    /// Open WebUI's built-in tools that read what the person keeps on this Mac (their uploads,
    /// knowledge, past chats, notes, memories…) are never on in a cloud record, whatever Arc's own
    /// record says. Every category is named (a missing one counts as on); web search and time keep
    /// Arc's values.
    #[test]
    fn a_cloud_record_offers_no_built_in_tool_that_reads_the_persons_stored_data() {
        let mut everything = arc_record();
        for (_, v) in everything["meta"]["builtinTools"].as_object_mut().unwrap() {
            *v = json!(true);
        }
        let mut partial = arc_record();
        partial["meta"]["builtinTools"] = json!({"web_search": true, "files": true});
        for existing in [json!([]), json!([arc_record()]), json!([everything]), json!([partial])] {
            let record = selector_record("cloud/anthropic/claude-haiku-5-5", "Claude Haiku 5.5", "Anthropic", &arc_tools(&existing));
            let tools = record["meta"]["builtinTools"].as_object().unwrap();
            assert_eq!(tools.len(), 16, "every category named: {existing}");
            let on: Vec<&str> = tools.iter().filter(|(_, v)| **v != json!(false)).map(|(k, _)| k.as_str()).collect();
            assert!(on.iter().all(|k| ["web_search", "time", "user_input"].contains(k)), "{on:?} for {existing}");
            assert_eq!(tools["files"], json!(false));
            assert_eq!(tools["web_search"], json!(true), "web search stays as Arc has it");
        }
    }

    /// The record is only the default: each request to a cloud model loses the sessions search
    /// in the host (a chip-chosen chat sends the local model's `tool_ids`).
    #[test]
    fn a_cloud_request_loses_the_sessions_search() {
        let mut body = json!({"model": "cloud/anthropic/claude-haiku-5-5", "tool_ids": [FILE_TOOL_ID, SESSIONS_TOOL_ID]});
        assert!(drop_cloud_tools(&mut body));
        assert_eq!(body["tool_ids"], json!([FILE_TOOL_ID]));
        assert!(!drop_cloud_tools(&mut body), "nothing left to remove");
        assert!(!drop_cloud_tools(&mut json!({"model": "cloud/xai/grok-4.3"})), "no tool_ids");
    }

    #[test]
    fn without_arcs_record_the_start_up_values_are_used() {
        let tools = arc_tools(&json!([{"id": "qwen3.5:9b", "is_active": false, "meta": {"builtinTools": {"memory": true}}}]));
        assert_eq!(tools, arc_tools(&json!(null)));
        assert_eq!(tools["toolIds"], json!([FILE_TOOL_ID, SESSIONS_TOOL_ID]));
        assert_eq!(tools["defaultFeatureIds"], json!(["web_search"]));
        let on: Vec<&String> = tools["builtinTools"].as_object().unwrap().iter().filter(|(_, v)| **v == json!(true)).map(|(k, _)| k).collect();
        assert_eq!(on, ["web_search", "files", "time"]);
        assert_eq!(arc_tools(&json!([arc_record()]))["builtinTools"], tools["builtinTools"], "the same values Arc's live record has");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("earendel-cloud-gate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn cloud_history_projects_only_safe_fields_and_classifies_old_records() {
        let dir = scratch("history");
        let mut row = json!({"t": 41, "provider":"xai", "model":"grok-4.3", "outcome":"ok",
            "input_tokens":11, "output_tokens":4, "cost_usd":0.001, "elapsed_ms":201, "usage_estimated":false});
        let expected = { let mut v = row.clone(); v["cost_source"] = json!("provider"); v };
        row["request_id"] = json!("private");
        row["key"] = json!("private");
        row["message"] = json!("private");
        row["cost_source"] = json!("provider");
        assert_eq!(history_entry(&row), Some(expected));
        row.as_object_mut().unwrap().remove("cost_source");
        assert_eq!(history_entry(&row).unwrap()["cost_source"], "unknown");
        row["usage_estimated"] = json!(true);
        assert_eq!(history_entry(&row).unwrap()["cost_source"], "estimated");
        row["provider"] = json!("chatgpt");
        assert_eq!(history_entry(&row).unwrap()["cost_source"], "plan");
        row["outcome"] = json!("failed_before_answer");
        assert_eq!(history_entry(&row).unwrap()["cost_source"], "none");
        for (k, bad) in [("model", json!("bad/slash")), ("model", json!("sk-test-secret")),
                         ("outcome", json!("private")), ("provider", json!("unknown")),
                         ("input_tokens", json!(-10)), ("cost_usd", json!(-0.2)), ("cost_source", json!("private"))] {
            let mut invalid = row.clone();
            invalid[k] = bad;
            assert!(history_entry(&invalid).is_none(), "{k}");
        }
        assert_eq!(history(&dir, "POST").0, 405);
        assert_eq!(history(&dir, "GET"), (200, json!({"records":[]})));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        assert_eq!(answer_in(&dir, None, &account_key("admin"), "GET", HISTORY, b"").0, 404);
    }

    #[test]
    fn cloud_history_tails_rotated_files_newest_first_and_skips_links_and_bad_lines() {
        let dir = scratch("rotated-history");
        let rows = |range: std::ops::Range<u64>| range.map(|t| format!("{}\n", json!({"t":t, "provider":"anthropic",
            "model":"claude-haiku-5-5", "outcome":"ok", "cost_source":"calculated", "usage_estimated":false,
            "elapsed_ms":42, "input_tokens":40, "output_tokens":8, "cost_usd":0.005}))).collect::<String>();
        let live = dir.join("cloud-egress.jsonl");
        let old = dir.join("cloud-egress.1.jsonl");
        std::fs::write(&old, rows(1..32)).unwrap();
        std::fs::write(&live, format!("{}\nbad json\n{}", rows(32..34), rows(34..36))).unwrap();
        let (code, v) = history(&dir, "GET");
        assert_eq!(code, 200);
        let records = v["records"].as_array().unwrap();
        assert_eq!(records.iter().map(|r| r["t"].as_u64().unwrap()).collect::<Vec<_>>(), (6..36).rev().collect::<Vec<_>>());
        assert!(records.iter().all(|r| r["cost_source"] == "calculated"));
        std::fs::rename(&live, dir.join("other")).unwrap();
        std::os::unix::fs::symlink(dir.join("other"), &live).unwrap();
        assert_eq!(history(&dir, "GET").1["records"][0]["t"], 31);
        std::fs::rename(&old, dir.join("other-rotated")).unwrap();
        std::os::unix::fs::symlink(dir.join("other-rotated"), &old).unwrap();
        assert_eq!(history(&dir, "GET").1, json!({"records":[]}));
    }

    #[test]
    fn a_chat_names_its_cloud_model_only_when_chosen() {
        let mut choices = BTreeMap::new();
        choices.insert("abc-1".to_string(), "cloud/anthropic/claude-sonnet-5-5".to_string());
        choices.insert(NEW_CHAT.to_string(), "cloud/openai/gpt-x".to_string());
        let mut chosen = json!({"chat_id": "abc-1", "model": "qwen3.5:9b"});
        assert!(choose_model(&mut chosen, &choices));
        assert_eq!(chosen["model"], "cloud/anthropic/claude-sonnet-5-5");
        let mut other = json!({"chat_id": "zzz", "model": "qwen3.5:9b"});
        assert!(!choose_model(&mut other, &choices));
        assert_eq!(other["model"], "qwen3.5:9b", "no choice: the local model stays");
        let mut first = json!({"model": "qwen3.5:9b"});
        assert!(choose_model(&mut first, &choices), "the app's new chat");
        assert_eq!(first["model"], "cloud/openai/gpt-x");
        assert!(names_cloud(&first) && !names_cloud(&other));
    }

    #[test]
    fn cloud_choice_reaches_the_per_message_dispatch_used_by_the_chat() {
        let local = "qwen3.6:35b-coding";
        let selected = "cloud/chatgpt/test-model";
        let choices = BTreeMap::from([("chat-id".to_owned(), selected.to_owned())]);
        let mut current = json!({"chat_id":"chat-id","model":local,"message_ids":[
            {"model_id":local,"message_id":"response-a","modelIdx":0},
            {"model_id":"other","message_id":"response-b","modelIdx":1}]});
        assert!(choose_model(&mut current, &choices));
        assert_eq!(current["message_ids"], json!([
            {"model_id":selected,"message_id":"response-a","modelIdx":0},
            {"model_id":"other","message_id":"response-b","modelIdx":1}]));
        let mut legacy = json!({"chat_id":"chat-id","model":local,"message_ids":{local:"response-a"}});
        assert!(choose_model(&mut legacy, &choices));
        assert_eq!(legacy["message_ids"],json!([{ "model_id":selected,"message_id":"response-a" }]));
    }

    #[test]
    fn choices_are_saved_private_validated_and_moved_from_the_new_chat() {
        let dir = scratch("choices");
        let me = account_key("user-1");
        let post = |b: Value| answer_in(&dir, None, &me, "POST", CHAT, b.to_string().as_bytes());
        assert_eq!(post(json!({"chat_id": "new", "model": "cloud/anthropic/claude-opus-5-5"})).0, 200);
        let (code, v) = post(json!({"chat_id": "c-42", "model": "cloud/anthropic/claude-opus-5-5", "from_new": true}));
        assert_eq!(code, 200);
        assert_eq!(v["chats"], json!({"c-42": "cloud/anthropic/claude-opus-5-5"}));
        assert_eq!(post(json!({"chat_id": "c-42", "model": "qwen3.5:9b"})).0, 400, "only cloud names");
        assert_eq!(post(json!({"chat_id": "../x", "model": "cloud/anthropic/m"})).0, 400);
        assert_eq!(post(json!({"chat_id": "c-42", "model": "cloud/mistral/m"})).0, 400, "known providers only");
        let (_, v) = post(json!({"chat_id": "c-42", "model": null}));
        assert_eq!(v["chats"], json!({}), "back to local");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(choices_path(&dir, &me).unwrap()).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(dir.join(CHOICES_DIR)).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn each_account_sees_and_changes_only_its_own_choices() {
        let dir = scratch("accounts");
        let (a, b) = (account_key("user-a"), account_key("user-b"));
        assert_ne!(a, b);
        let (code, _) = answer_in(&dir, None, &a, "POST", CHAT, br#"{"chat_id": "new", "model": "cloud/anthropic/claude-opus-5-5"}"#);
        assert_eq!(code, 200);
        assert_eq!(answer_in(&dir, None, &b, "GET", CHAT, b"").1["chats"], json!({}), "B does not see A's choice");
        assert_eq!(load_choices(&dir, &b), BTreeMap::new(), "B's first chat stays on the Mac");
        assert_eq!(load_choices(&dir, &a).get(NEW_CHAT).map(String::as_str), Some("cloud/anthropic/claude-opus-5-5"));
        assert_eq!(answer_in(&dir, None, "../x", "GET", CHAT, b"").0, 403, "no account, no file");
        assert!(any_choices(&dir));
    }

    #[test]
    fn every_admin_route_goes_to_the_engine() {
        // A route the gate takes (is_route) but does not forward answered 404 with an empty body, and
        // Settings › Models › External models folder said «Not saved: {}» (rc.14 screen walk, 2026-12-09).
        let dir = scratch("forwarded");
        let me = account_key("user-1");
        for route in [CONFIG, KEY, CONNECT, USE_FOR, DOWNLOAD, DOWNLOAD_CANCEL, INSPECT, REMOVE, EXTERNAL, CHATGPT_CONNECT, CHATGPT_DISCONNECT] {
            let (code, v) = answer_in(&dir, None, &me, "POST", route, br#"{}"#);
            assert_eq!((code, v["reason"].clone()), (404, json!("engine_unavailable")), "{route} is sent to the engine");
        }
    }

    #[test]
    fn settings_need_the_engine_and_its_token() {
        let dir = scratch("settings");
        let me = account_key("user-1");
        assert_eq!(answer_in(&dir, None, &me, "GET", ROUTE, b"").0, 404);
        // An engine that answers 200 and records the admin header it got.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(3) {
                let mut stream = stream.unwrap();
                // The whole request (head and body), so closing never resets an unread body.
                let mut got = vec![];
                let mut buf = [0u8; 8192];
                loop {
                    let n = stream.read(&mut buf).unwrap();
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    let Some(end) = text.find("\r\n\r\n") else {
                        if n == 0 { break } else { continue }
                    };
                    let length = text[..end].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                    if n == 0 || got.len() >= end + 4 + length {
                        break;
                    }
                }
                *log.lock().unwrap() = String::from_utf8_lossy(&got).to_string();
                let body = r#"{"enabled":true,"providers":{}}"#;
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let (code, _) = answer_in(&dir, Some(port), &me, "POST", CONFIG, br#"{"enabled": true}"#);
        assert_eq!(code, 503, "no admin token yet: nothing is sent");
        let token = "ab".repeat(32);
        std::fs::write(dir.join(ADMIN_FILE), format!("{token}\n")).unwrap();
        let (code, v) = answer_in(&dir, Some(port), &me, "POST", CONFIG, br#"{"enabled": true}"#);
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["chats"], json!({}));
        let sent = seen.lock().unwrap().clone();
        assert!(sent.starts_with("POST /earendel/cloud/config "), "{sent}");
        assert!(sent.contains(&format!("X-Earendel-Admin: {token}")));
        let (code, _) = answer_in(&dir, Some(port), &me, "GET", ROUTE, b"");
        assert_eq!(code, 200);
        assert!(!seen.lock().unwrap().contains("X-Earendel-Admin"), "reads carry no token");
        // «Continua con ChatGPT»: passed on with the token, like every other change.
        let (code, _) = answer_in(&dir, Some(port), &me, "POST", CHATGPT_CONNECT, b"{}");
        assert_eq!(code, 200);
        let sent = seen.lock().unwrap().clone();
        assert!(sent.starts_with("POST /earendel/cloud/chatgpt/connect ") && sent.contains(&format!("X-Earendel-Admin: {token}")), "{sent}");
        assert!(is_route(CHATGPT_DISCONNECT) && cloud_name_ok("cloud/chatgpt/gpt-6.1-sol"));
    }

    /// Audit 2026-11-29: «Usa per» and reading an added GGUF start a measuring llama-server in the
    /// engine (up to 120 s); the 10 s read limit turned a slow measure into «engine_unavailable»
    /// while the engine went on and saved the choice. Only those two routes wait longer.
    #[test]
    fn measuring_routes_wait_for_the_measure_and_the_others_stay_short() {
        assert!(engine_read_timeout(USE_FOR) >= Duration::from_secs(150));
        assert!(engine_read_timeout(INSPECT) >= Duration::from_secs(150));
        for route in [ROUTE, CONFIG, KEY, CONNECT, DOWNLOAD, DOWNLOAD_CANCEL, REMOVE, CHATGPT_CONNECT, "/earendel/cloud/job"] {
            assert_eq!(engine_read_timeout(route), Duration::from_secs(10), "{route}");
        }
        // An engine that answers after 300 ms: a 100 ms read limit gives up, a longer one gets the answer.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 8192];
                let _ = stream.read(&mut buf);
                std::thread::sleep(Duration::from_millis(300));
                let body = r#"{"applied":true}"#;
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            }
        });
        assert!(engine_call_within(port, "POST", USE_FOR, Some(&json!({})), None, Duration::from_millis(100)).is_none());
        let answered = engine_call_within(port, "POST", USE_FOR, Some(&json!({})), None, Duration::from_secs(5));
        assert_eq!(answered.map(|(s, v)| (s, v["applied"].clone())), Some((200, json!(true))));
    }
}
