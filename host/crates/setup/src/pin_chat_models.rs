//! Port of `scripts/pin-chat-models.py`: show only the Earendel chat models in the menu. Ollama
//! keeps every model.
//!
//! The Open WebUI plug-ins stay Python (STATE D5, D7): [`file_tool_source`] and
//! [`budget_source`] build their source text from the same `scripts/*.py` files, byte for byte as
//! the Python functions do (universal-newline reads, the same `import` lines dropped by prefix,
//! the same one-shot `str.replace` calls).

use earendel_i18n::{tr, trf};
use crate::http::{self, PyResult, Request};
use crate::py::{self, dict, s};
use crate::pyjson;
use earendel_data::pyjson::{py_eq, Val};
use earendel_host::chat_context::{self, Profile};
use earendel_host::resident_model::io::{self, PyExc};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

pub const CHAT_MODELS: [&str; 3] = ["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding"];
/// Menu labels. The id stays the Ollama model, so the weights stay recognizable.
/// The two groups of the chat's model selector (Open WebUI shows a model's `meta.tags`).
pub use earendel_host::provider_icons::{CLOUD_GROUP, CLOUD_PLAN_GROUP, LOCAL_GROUP};
/// The engine's name of a cloud model: `cloud/<provider>/<id>` (engine cloud/mod.rs PREFIX).
pub const CLOUD_PREFIX: &str = "cloud/";

pub const VISIBLE_NAMES: [(&str, &str); 3] = [("qwen3.5:9b", "Arc Light"), ("qwen3.8:27b", "Arc Medium"), ("qwen3.6:35b-coding", "Arc Heavy")];
pub const RETIRED_MODELS: [&str; 1] = ["qwen3.5:4b"];
pub const DEFAULT_MODEL: &str = CHAT_MODELS[0];
pub const TASK_MODEL: &str = CHAT_MODELS[0];
pub const FILE_TOOL_ID: &str = "write_file";
/// `pin-chat-models` exits with this when the chat refuses the first-run password in `.env` (the
/// person changed it in the chat, or `.env` no longer matches webui.db): nothing could be changed,
/// the chat keeps the previous start's menu, and mac-setup.sh opens it with a warning.
pub const EXIT_SIGN_IN_REFUSED: i32 = 3;
/// Done, with the session made on this Mac because the chat refused `.env`'s first-run password
/// (the native chat): mac-setup.sh then never writes that password as the way in.
pub const EXIT_DONE_WITH_SESSION: i32 = 4;
/// `pin-chat-models`' exit status once it got in: 1 when something is not done, else 0, or
/// [`EXIT_DONE_WITH_SESSION`] when it got in with the session made on this Mac.
pub fn finished(failed: bool, with_session: bool) -> i32 {
    if failed {
        1
    } else if with_session {
        EXIT_DONE_WITH_SESSION
    } else {
        0
    }
}

/// The host's session search (earendel_host::session_search), a tool server of the chat.
pub const SESSIONS_TOOL_ID: &str = "server:mcp:earendel-sessioni";
pub const SEE_IMAGE_ID: &str = "see_image";
pub const BUDGET_ID: &str = "context_budget";
/// The new chat's way into Open WebUI's code (scripts/earendel_bridge.py): an action on no model.
pub const BRIDGE_ID: &str = "earendel_bridge";
/// Arc's instructions: one text for the setup and the host (chat_context::ARC_SYSTEM).
pub const FILE_SYSTEM: &str = chat_context::ARC_SYSTEM;
/// The same in English: the chat filter picks one by Earendel's language at each request.
pub const FILE_SYSTEM_EN: &str = chat_context::ARC_SYSTEM_EN;

pub const TITLE_PROMPT: &str = "### Task:
Give this chat a short title in the same language as the user.
### Rules:
- The title comes from what the user actually wrote.
- A greeting stays a greeting. Ciao stays Ciao. Hello stays Hello.
- Do not invent a topic that is not in the message.
- Two to five words.
- No emojis and no quotation marks.
- Reply with only this JSON object: {\"title\":\"...\"}
### Chat History:
<chat_history>
{{MESSAGES:END:2}}
</chat_history>";

// One memory, Earendel's (founder's decision after live test final26): Open WebUI's own stays off
// and its rows stay; import_chat_memories proposes them on the Memoria page. Open WebUI's «Novità»
// (its own release notes, in English) stays closed (ui.showChangelog false, final26).
// SQLite (the chat's webui.db, EARENDEL_CHAT_DB): the same rows as scripts/pin-chat-models.py
// writes there. A settings value that is not an object starts again from {}; "ui" is made first
// where missing (json_set would skip the user otherwise).
const SQLITE_SETTINGS: &str =
    "CASE WHEN settings IS NULL OR json_valid(settings) = 0 OR json_type(settings) <> 'object' THEN '{}' ELSE settings END";

fn disable_chat_memory_sqlite() -> String {
    format!(
        "
UPDATE config SET value = 'false' WHERE key = 'memories.enable';
UPDATE config SET value = 'false' WHERE key = 'memories.background_review.enable';
UPDATE \"user\" SET settings = json_set({SQLITE_SETTINGS}, '$.memory', json('false'));
"
    )
}

/// Open WebUI's memories in its SQLite file, opened read-only: `[]` when it has no `memory` table.
fn chat_memories_sqlite(path: &Path) -> Result<Vec<(String, String, String)>, String> {
    let db = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())?;
    db.busy_timeout(std::time::Duration::from_secs(30)).map_err(|e| e.to_string())?;
    let present: i64 = db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'memory'", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    if present == 0 {
        return Ok(Vec::new());
    }
    let mut query = db.prepare("SELECT user_id, id, content FROM memory ORDER BY created_at").map_err(|e| e.to_string())?;
    let rows = query
        .query_map([], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?)))
        .map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for row in rows {
        if let (Some(user), Some(id), Some(content)) = row.map_err(|e| e.to_string())? {
            found.push((user, id, content));
        }
    }
    Ok(found)
}

fn full_file_context_sqlite() -> String {
    format!(
        "
UPDATE \"user\" SET settings = {SQLITE_SETTINGS};
UPDATE \"user\" SET settings = json_set(settings, '$.ui', json('{{}}'))
 WHERE json_type(settings, '$.ui') IS NOT 'object';
UPDATE \"user\" SET settings = json_set(settings, '$.ui.defaultUploadContext', 'full');
"
    )
}

fn hide_release_notes_sqlite() -> String {
    format!(
        "
UPDATE \"user\" SET settings = {SQLITE_SETTINGS};
UPDATE \"user\" SET settings = json_set(settings, '$.ui', json('{{}}'))
 WHERE json_type(settings, '$.ui') IS NOT 'object';
UPDATE \"user\" SET settings = json_set(settings, '$.ui.showChangelog', json('false'));
"
    )
}

const RETIRE_SAVED_MODEL_SQLITE: &str = "
UPDATE \"user\" SET settings = json_set(settings, '$.ui.models', json('[\"qwen3.5:9b\"]'))
 WHERE json_valid(settings) AND json_extract(settings, '$.ui.models[0]') = 'qwen3.5:4b';
";

/// Runs `sql` on an existing SQLite file; a missing file is an error, never created.
fn sqlite_script(path: &Path, sql: &str) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("missing {}", path.display()));
    }
    let db = rusqlite::Connection::open(path).map_err(|e| e.to_string())?;
    db.busy_timeout(std::time::Duration::from_secs(30)).map_err(|e| e.to_string())?;
    db.execute_batch(sql).map_err(|e| e.to_string())
}

fn public_read() -> Val {
    Val::List(vec![dict(vec![("principal_type", s("anyone")), ("principal_id", s("*")), ("permission", s("read"))])])
}

fn prompt(title: [&str; 2], content: &str) -> Val {
    dict(vec![("title", Val::List(vec![s(title[0]), s(title[1])])), ("content", s(content))])
}

fn italian_prompts() -> Val {
    Val::List(vec![
        prompt(["Riassumi un testo", "in poche frasi"], "Riassumi in poche frasi quello che ti incollo."),
        prompt(["Cerca sul web", "e dimmi solo il punto"], "Cerca sul web e dimmi solo il punto, in una frase."),
        prompt(["Fammi una nota", "da scaricare"], "Crea una nota breve, con un titolo e tre righe."),
    ])
}

fn english_prompts() -> Val {
    Val::List(vec![
        prompt(["Summarize a text", "in a few sentences"], "Summarize, in a few sentences, whatever I paste."),
        prompt(["Search the web", "and give me the point"], "Search the web and give me only the point, in one sentence."),
        prompt(["Make a note", "I can download"], "Create a short note, with a title and three lines."),
    ])
}

// ----------------------------------------------------------------------------- plug-in sources

/// `Path.read_text(encoding="utf-8")`: strict UTF-8, universal newlines.
pub fn read_text(path: &Path) -> PyResult<String> {
    let data = std::fs::read(path).map_err(|e| PyExc::from_io(&e, Some(path)))?;
    let text = match std::str::from_utf8(&data) {
        Ok(t) => t.to_string(),
        Err(e) => return Err(pyjson::unicode_error("utf-8", &data, e.valid_up_to(), e.error_len(), 0)),
    };
    Ok(io::universal_newlines(&text))
}

/// `'\n'.join(line for line in text.split('\n') if not line.startswith(prefixes))`.
fn drop_lines(text: &str, prefixes: &[&str]) -> String {
    text.split('\n').filter(|line| !prefixes.iter().any(|p| line.starts_with(p))).collect::<Vec<_>>().join("\n")
}

/// `str.replace(old, new, 1)`.
fn replace_once(text: &str, old: &str, new: &str) -> String {
    text.replacen(old, new, 1)
}

/// `file_tool_source()`: the `write_file` Open WebUI tool.
pub fn file_tool_source(scripts: &Path) -> PyResult<String> {
    let developer = read_text(&scripts.join("developer_intent.py"))?;
    let frontend = read_text(&scripts.join("frontend_prototype.py"))?;
    let contract = read_text(&scripts.join("file_contract.py"))?;
    let contract = drop_lines(&contract, &["from frontend_prototype import ", "from developer_intent import "]);
    let writer = read_text(&scripts.join("write_file_tool.py"))?;
    let writer = drop_lines(&writer, &["from file_contract import ", "from frontend_prototype import "]);
    Ok(format!("{developer}\n{frontend}\n{contract}\n{writer}"))
}

/// `budget_source()`: the chat runs this filter by itself. The choice and the calculator go with
/// it. `chat_num_ctx` is the module global `CHAT_NUM_CTX` (a test may patch it).
pub fn budget_source(scripts: &Path, chat_num_ctx: i128) -> PyResult<String> {
    let developer = read_text(&scripts.join("developer_intent.py"))?;
    let frontend = read_text(&scripts.join("frontend_prototype.py"))?;
    let contract = read_text(&scripts.join("file_contract.py"))?;
    let contract = drop_lines(&contract, &["from frontend_prototype import ", "from developer_intent import "]);
    let calculator = read_text(&scripts.join("calculator.py"))?;
    let rea = read_text(&scripts.join("rea_intent.py"))?;
    let reasoning = read_text(&scripts.join("reasoning.py"))?;
    let budget = read_text(&scripts.join("context_budget.py"))?;
    let budget = replace_once(&budget, "CHAT_NUM_CTX = 262144", &format!("CHAT_NUM_CTX = {chat_num_ctx}"));
    let budget = replace_once(&budget, "ARC_SYSTEM = \"\"", &format!("ARC_SYSTEM = {}", serde_json::to_string(FILE_SYSTEM).unwrap_or_default()));
    let budget = replace_once(&budget, "ARC_SYSTEM_EN = \"\"", &format!("ARC_SYSTEM_EN = {}", serde_json::to_string(FILE_SYSTEM_EN).unwrap_or_default()));
    let reasoning = replace_once(&reasoning, "from calculator import answer_matches, extract\n", "");
    let reasoning = replace_once(
        &reasoning,
        "from file_contract import requested_file, file_instruction, FILE_FAILURE, restrict_text_export\n",
        "",
    );
    let reasoning = drop_lines(&reasoning, &["from developer_intent import ", "from rea_intent import ", "from file_contract import "]);
    let budget = replace_once(&budget, "from reasoning import _text_of, apply_request, choose\n", "");
    let budget = replace_once(&budget, "from file_contract import requested_file, SKILL_INPUT_ERROR, SKILL_UNAVAILABLE\n", "");
    let budget = drop_lines(&budget, &["from file_contract import ", "from frontend_prototype import ", "from developer_intent import "]);
    Ok(format!("{developer}\n{rea}\n{frontend}\n{contract}\n{calculator}\n{reasoning}\n{budget}"))
}

/// The photo filter as installed: the engine's `port` written into every `ENGINE_PORT = 0`. The
/// filter puts it on the address the chat was given (OLLAMA_BASE_URL), which a container started
/// again by `docker start` keeps from its creation, with the old port after the engine moved.
pub fn see_image_source(source: &str, port: Option<u16>) -> String {
    match port {
        Some(port) => source.replace("\nENGINE_PORT = 0\n", &format!("\nENGINE_PORT = {port}\n")),
        None => source.to_string(),
    }
}

/// The scripts folder: `$EARENDEL_SCRIPTS_DIR`, else the executable's folder when it holds the
/// plug-in sources, else `../Resources` beside it (the app bundle).
pub fn scripts_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("EARENDEL_SCRIPTS_DIR") {
        return PathBuf::from(d);
    }
    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."));
    if exe.join("context_budget.py").is_file() {
        return exe;
    }
    let resources = exe.join("../Resources");
    if resources.join("context_budget.py").is_file() {
        return resources;
    }
    exe
}

// ----------------------------------------------------------------------------- admin requests

/// What `request()` returns as payload: decoded JSON, `None` for an empty body, or the raw text of
/// an error body that is not JSON.
#[derive(Debug, Clone)]
pub enum Payload {
    None,
    Json(Val),
    Text(String),
}

impl Payload {
    pub fn dict(&self) -> Option<&Val> {
        match self {
            Payload::Json(v @ Val::Dict(_)) => Some(v),
            _ => None,
        }
    }
}

/// The module globals and its I/O.
pub struct Pins {
    pub chat_url: String,
    pub ollama_url: String,
    pub email: String,
    pub password: String,
    pub scripts: PathBuf,
    pub profile: Profile,
    /// Lines written to stderr, in order (also echoed when `echo`).
    pub messages: RefCell<Vec<String>>,
    pub echo: bool,
    /// `EARENDEL_CHAT_DB`: the chat's SQLite file, where its settings rows go. `None` only for a
    /// value built without a chat (`plugin-source model-body`, tests): nothing is written then.
    pub chat_db: Option<PathBuf>,
    /// The engine's cloud pass (earendel_address::CLOUD_PASS_FILE): the chat's connection to the
    /// engine sends it, so the chat's cloud models answer. None leaves the connection's headers as
    /// they are.
    pub engine_pass: Option<String>,
}

fn decode(raw: &[u8]) -> PyResult<String> {
    std::str::from_utf8(raw).map(str::to_string).map_err(|e| pyjson::unicode_error("utf-8", raw, e.valid_up_to(), e.error_len(), 0))
}

/// The chat's connections to the engine (the entries of `urls` on the engine's `port`) send the cloud
/// pass in their own headers (Open WebUI's per-connection `headers`, sent with every model request):
/// the engine answers a cloud model only for a request that carries it. Any other server's entry
/// never carries it (a header left from an earlier port is taken away). The rest of each entry's
/// settings is kept. True when something changed.
fn with_engine_pass(configs: &mut Val, urls: &[Val], port: u16, pass: &str) -> bool {
    let header = earendel_address::CLOUD_PASS_HEADER;
    if !matches!(configs, Val::Dict(_)) {
        *configs = Val::Dict(vec![]);
    }
    let mut changed = false;
    for (i, url) in urls.iter().enumerate() {
        let key = i.to_string();
        let ours = url.as_str().and_then(earendel_address::local_port) == Some(port);
        let mut entry = configs.get(&key).cloned().filter(|e| matches!(e, Val::Dict(_))).unwrap_or(Val::Dict(vec![]));
        let mut headers = entry.get("headers").cloned().filter(|h| matches!(h, Val::Dict(_))).unwrap_or(Val::Dict(vec![]));
        let has = headers.get(header).and_then(Val::as_str);
        let key_is_pass = entry.get("key").and_then(Val::as_str) == Some(pass);
        if ours && (has != Some(pass) || !key_is_pass) {
            // The header on the chat's requests, the key (sent as `Authorization: Bearer`) on every
            // other request Open WebUI makes to the engine, its text completions included.
            headers.set(header, Val::Str(pass.to_string()));
            entry.set("key", Val::Str(pass.to_string()));
        } else if !ours && (has.is_some() || key_is_pass) {
            if let Val::Dict(pairs) = &mut headers {
                pairs.retain(|(k, _)| k != header);
            }
            if key_is_pass {
                entry.set("key", Val::Str(String::new()));
            }
        } else {
            continue;
        }
        entry.set("headers", headers);
        configs.set(&key, entry);
        changed = true;
    }
    changed
}

/// The `str()` of a value used in an f-string or a header.
fn text_of(v: &Val) -> String {
    py::str_of(v)
}

impl Pins {
    /// As the module computes its globals at import (`CHAT_URL`, `OLLAMA_URL`, credentials).
    pub fn from_env() -> PyResult<Pins> {
        Pins::from_env_with(chat_context::chat_db())
    }

    /// The chat runs inside the app and keeps its rows in SQLite: without that file
    /// (`EARENDEL_CHAT_DB`) the command line stops, naming it. Nothing here writes through Docker
    /// (the chat in Docker left on 2026-11-29, and its psql path with it).
    pub fn from_env_with(chat_db: Option<PathBuf>) -> PyResult<Pins> {
        if chat_db.is_none() {
            return Err(PyExc::new("SystemExit", "EARENDEL_CHAT_DB is not set: it names the chat's SQLite file (webui.db)"));
        }
        let profile = Profile::from_env()?;
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
        Ok(Pins {
            chat_url: env("CHAT_URL", "http://127.0.0.1:47321").trim_end_matches('/').to_string(),
            ollama_url: env("OLLAMA_URL", &earendel_address::url()).trim_end_matches('/').to_string(),
            email: env("EARENDEL_EMAIL", ""),
            password: env("EARENDEL_PASSWORD", ""),
            scripts: scripts_dir(),
            profile,
            messages: RefCell::new(Vec::new()),
            echo: true,
            chat_db,
            engine_pass: earendel_address::cloud_pass_in(&earendel_address::support_dir()).ok(),
        })
    }

    fn say(&self, text: &str) {
        if self.echo {
            eprintln!("{text}");
        }
        self.messages.borrow_mut().push(text.to_string());
    }

    /// `request(method, url, body=None, token=None, timeout=20)`.
    pub fn request(&self, method: &str, url: &str, body: Option<&Val>, token: Option<&str>, timeout: f64) -> PyResult<(u16, Payload)> {
        let data = body.map(|b| py::dumps(b, true, None).into_bytes());
        let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
        if let Some(t) = token.filter(|t| !t.is_empty()) {
            headers.push(("Authorization".into(), format!("Bearer {t}")));
        }
        let req = Request { url: url.into(), method: Some(method.into()), data, headers, timeout: Some(timeout) };
        match http::urlopen(&req) {
            Ok(mut response) => {
                let raw = decode(&response.read_all()?)?;
                let payload = if raw.is_empty() { Payload::None } else { Payload::Json(pyjson::loads_str(&raw)?) };
                Ok((response.status, payload))
            }
            Err(e) if e.http.is_some() => {
                let (_, code, _, body) = e.http.clone().unwrap_or_default();
                let raw = decode(&body)?;
                let parsed = if raw.is_empty() {
                    Payload::None
                } else {
                    match pyjson::loads_str(&raw) {
                        Ok(v) => Payload::Json(v),
                        Err(j) if j.kind() == "JSONDecodeError" => Payload::Text(raw),
                        Err(other) => return Err(other),
                    }
                };
                Ok((code, parsed))
            }
            Err(e) => Err(e),
        }
    }

    fn post(&self, path: &str, body: &Val, token: &str) -> PyResult<(u16, Payload)> {
        self.request("POST", &format!("{}{path}", self.chat_url), Some(body), Some(token), 20.0)
    }

    fn get(&self, path: &str, token: &str) -> PyResult<(u16, Payload)> {
        self.request("GET", &format!("{}{path}", self.chat_url), None, Some(token), 20.0)
    }

    fn post_empty(&self, path: &str, token: &str) -> PyResult<(u16, Payload)> {
        self.request("POST", &format!("{}{path}", self.chat_url), None, Some(token), 20.0)
    }

    pub fn sign_in(&self) -> PyResult<Option<String>> {
        Ok(self.sign_in_status()?.ok())
    }

    /// Open WebUI's `/api/config` says `onboarding` while it has no account (0.11.4 main.py): the
    /// admin from .env was never made, so a refused sign-in is no changed password.
    fn chat_has_no_account(&self) -> PyResult<bool> {
        let (status, payload) = self.request("GET", &format!("{}/api/config", self.chat_url), None, None, 20.0)?;
        Ok(status == 200 && payload.dict().and_then(|d| d.get("onboarding")).is_some_and(|v| v.truthy()))
    }

    /// The native chat's session for .env's account, made from this Mac's own files
    /// ([`crate::session::mint_now`]: .env's `WEBUI_SECRET_KEY`, the account in webui.db) and
    /// accepted by the chat (`GET /api/v1/auths/`); `None` for the chat in Docker or when the chat
    /// does not take it. `.env` is `EARENDEL_CHAT_ENV`, else the one beside `open-webui`.
    fn session_made_here(&self) -> PyResult<Option<String>> {
        let Some(db) = self.chat_db.as_ref().filter(|p| p.is_file()) else { return Ok(None) };
        let env = std::env::var_os("EARENDEL_CHAT_ENV")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| db.parent().and_then(Path::parent).map(|support| support.join(".env")));
        let Some(token) = env.and_then(|env| crate::session::mint_now(&env, db).ok()) else { return Ok(None) };
        let (status, _) = self.get("/api/v1/auths/", &token)?;
        Ok((status == 200).then_some(token))
    }

    /// The token, or the status the chat answered when it gave none.
    fn sign_in_status(&self) -> PyResult<Result<String, u16>> {
        let body = dict(vec![("email", s(&self.email)), ("password", s(&self.password))]);
        let (status, payload) = self.request("POST", &format!("{}/api/v1/auths/signin", self.chat_url), Some(&body), None, 20.0)?;
        let token = payload.dict().and_then(|d| d.get("token")).filter(|t| t.truthy());
        match token {
            Some(t) if status == 200 => Ok(Ok(text_of(t))),
            _ => {
                self.say(tr("Non sono riuscito a entrare nella chat per sistemare il menu."));
                Ok(Err(status))
            }
        }
    }

    fn listed_models(&self) -> PyResult<Vec<(Val, bool)>> {
        let (status, payload) = self.request("GET", &format!("{}/api/tags", self.ollama_url), None, None, 5.0)?;
        let Some(d) = payload.dict().filter(|_| status == 200) else { return Ok(vec![]) };
        let mut names = Vec::new();
        let models = d.get("models").filter(|m| m.truthy()).cloned().unwrap_or(Val::List(vec![]));
        for model in iterate(&models)? {
            let name = match get(&model, "name")? {
                Some(n) if n.truthy() => Some(n),
                _ => get(&model, "model")?,
            };
            if let Some(n) = name.filter(|n| n.truthy()) {
                let pending = model.get("details").and_then(|d| d.get("format")).and_then(Val::as_str) == Some("pending");
                names.push((n, pending));
            }
        }
        Ok(names)
    }

    /// The global suggestion at setup. Per-user defaults and existing chats take precedence.
    fn default_model<'a>(&self, candidates: &[&'a str]) -> PyResult<&'a str> {
        let (status, payload) = self.request("GET", &format!("{}/earendel/downloads", self.ollama_url), None, None, 5.0)?;
        let working = payload.dict().filter(|_| status == 200).and_then(|d| d.get("working").cloned());
        if let Some(working) = working.as_ref().and_then(Val::as_str) {
            if let Some(&model) = candidates.iter().find(|&&model| model == working) {
                return Ok(model);
            }
            // The engine serves the nearest available stand-in while the working role downloads.
            if CHAT_MODELS.contains(&working) && candidates.contains(&CHAT_MODELS[1]) {
                return Ok(CHAT_MODELS[1]);
            }
        }
        Ok(if candidates.contains(&CHAT_MODELS[2]) { CHAT_MODELS[2] } else { candidates[0] })
    }

    /// The cloud models the engine lists (`/api/tags`, `format: "cloud"`): id → (label, provider).
    /// Only usable ones are listed: provider on, key saved, price known (engine cloud/mod.rs).
    pub fn cloud_models(&self) -> PyResult<Vec<(String, String, String)>> {
        let (status, payload) = self.request("GET", &format!("{}/api/tags", self.ollama_url), None, None, 5.0)?;
        let Some(d) = payload.dict().filter(|_| status == 200) else { return Ok(vec![]) };
        let models = d.get("models").filter(|m| m.truthy()).cloned().unwrap_or(Val::List(vec![]));
        let mut found = Vec::new();
        for model in iterate(&models)? {
            let text = |v: Option<Val>| v.and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
            let name = text(get(&model, "name")?);
            // The engine writes format, family and label under `details`, as Ollama does (facade.rs `tags`).
            let details = get(&model, "details")?.unwrap_or(Val::Null);
            if !name.starts_with(CLOUD_PREFIX) || text(get(&details, "format").ok().flatten()) != "cloud" {
                continue;
            }
            let label = text(get(&details, "label").ok().flatten());
            let family = text(get(&details, "family").ok().flatten());
            found.push((name.clone(), if label.is_empty() { name[CLOUD_PREFIX.len()..].to_string() } else { label }, family));
        }
        Ok(found)
    }

    /// A cloud model's record: active, its short name, its provider's icon with the small cloud (the
    /// messages leave the Mac: final26 point 26, now in the icon and the group, t3code proposal),
    /// tagged with its group and its provider, as the host's `cloud_gate::selector_record`.
    pub fn cloud_model_body(&self, model_id: &str, label: &str, family: &str, with_files: bool) -> Val {
        use earendel_host::provider_icons::{cloud_tags, icon_data_url, provider_label};
        let mut body = self.model_body(&s(model_id), true, with_files);
        let provider = provider_label(family);
        // A model of the person's ChatGPT plan (ai/chatgpt-signin) has its own group.
        let plan = family == "chatgpt";
        body.set("name", s(label));
        let mut meta = body.get("meta").cloned().unwrap_or(Val::Dict(vec![]));
        meta.set("tags", Val::List(cloud_tags(family).iter().map(|tag| dict(vec![("name", s(tag))])).collect()));
        meta.set("profile_image_url", s(&icon_data_url(family)));
        meta.set("description", s(&if plan { tr("Nel cloud, con il tuo piano ChatGPT: i messaggi di questa chat vanno a OpenAI.").to_string() } else { trf!("Nel cloud: i messaggi di questa chat vanno a {}.", provider) }));
        // Never the sessions search: its results (other chats, journals of projects without cloud
        // consent) would leave the Mac (security review 2026-11-02, S1; cloud_gate::cloud_tool_ids).
        meta.set("toolIds", Val::List(if with_files { vec![s(FILE_TOOL_ID)] } else { vec![] }));
        // Never a built-in tool that reads what the person keeps (their uploads through `files`,
        // knowledge, past chats…): its results would leave the Mac (cloud_gate::cloud_builtin_tools).
        let mut builtins = meta.get("builtinTools").cloned().unwrap_or(Val::Dict(vec![]));
        for category in earendel_host::cloud_gate::BUILTIN_CATEGORIES {
            if !earendel_host::cloud_gate::CLOUD_BUILTINS.contains(&category) {
                builtins.set(category, Val::Bool(false));
            }
        }
        meta.set("builtinTools", builtins);
        body.set("meta", meta);
        body
    }

    pub fn model_body(&self, model_id: &Val, active: bool, with_files: bool) -> Val {
        let mut meta = Val::Dict(vec![]);
        if active {
            // Impostazioni and the selector: Arc's own models are «Sul Mac» (final26 point 26).
            meta.set("tags", Val::List(vec![dict(vec![("name", s(LOCAL_GROUP))])]));
        }
        if active {
            // Past chats and jobs are searched by every Arc model (`cerca_sessioni`).
            let tools = if with_files { vec![s(FILE_TOOL_ID), s(SESSIONS_TOOL_ID)] } else { vec![s(SESSIONS_TOOL_ID)] };
            meta.set("toolIds", Val::List(tools));
        }
        if active {
            // The composer's interpreter toggle defaults to visible when this capability is absent.
            meta.set("capabilities", dict(vec![
                ("web_search", Val::Bool(true)), ("file_upload", Val::Bool(true)),
                ("vision", Val::Bool(true)), ("code_interpreter", Val::Bool(false)),
            ]));
            meta.set("defaultFeatureIds", Val::List(vec![s("web_search")]));
            // The chat only uses these. The others are large schemas the model
            // reread on every message.
            // Arc's star (earendel_host::provider_icons): the selector shows each model's provider.
            meta.set("profile_image_url", s(&earendel_host::provider_icons::icon_data_url("arc")));
            let tools: Vec<(&str, Val)> = [
                ("web_search", true),
                // Open WebUI's add_memory: off, Earendel's `ricorda` proposes on the Memoria page.
                ("memory", false),
                ("files", true),
                ("time", true),
                ("user_input", false),
                ("knowledge", false),
                ("chats", false),
                ("subagents", false),
                ("image_generation", false),
                ("code_interpreter", false),
                ("notes", false),
                ("channels", false),
                ("tasks", false),
                ("automations", false),
                ("calendar", false),
                ("notifications", false),
            ]
            .iter()
            .map(|(k, v)| (*k, Val::Bool(*v)))
            .collect();
            meta.set("builtinTools", dict(tools));
        }
        let mut params = Val::Dict(vec![]);
        if active {
            // Thinking is chosen per request by the context filter. It is not a
            // property of Arc Light, Medium, or Heavy, and it is not "off" for
            // every attached file.
            params = dict(vec![
                ("num_ctx", Val::Int(model_id.as_str().map_or(chat_context::MINIMUM_NUM_CTX, |id| self.profile.num_ctx_for(id)).into())),
                ("keep_alive", Val::int(-1)),
                ("compact_token_threshold", Val::Int(self.profile.compact_at.into())),
                ("function_calling", s("native")),
            ]);
            // Arc's instructions travel in the request (context_budget.arc_system): Open WebUI drops
            // a model's system prompt from the call after a tool result.
        }
        let name = match model_id {
            Val::Str(id) => VISIBLE_NAMES.iter().find(|(k, _)| k == id).map(|(_, v)| s(v)).unwrap_or_else(|| model_id.clone()),
            other => other.clone(),
        };
        dict(vec![
            ("id", model_id.clone()),
            ("name", name),
            ("base_model_id", Val::Null),
            ("meta", meta),
            ("params", params),
            ("is_active", Val::Bool(active)),
            ("access_grants", if active { public_read() } else { Val::List(vec![]) }),
        ])
    }

    fn upsert(&self, get_path: &str, update_path: &str, create_path: &str, body: &Val, token: &str) -> PyResult<(u16, Payload)> {
        let (status, _) = self.get(get_path, token)?;
        if status == 200 {
            self.post(update_path, body, token)
        } else {
            self.post(create_path, body, token)
        }
    }

    pub fn ensure_file_tool(&self, token: &str) -> PyResult<bool> {
        if !self.scripts.join("write_file_tool.py").is_file() {
            self.say(tr("Manca lo strumento che scrive i file."));
            return Ok(false);
        }
        let body = dict(vec![
            ("id", s(FILE_TOOL_ID)),
            ("name", s("Scrivi un file")),
            ("content", Val::Str(file_tool_source(&self.scripts)?)),
            ("meta", dict(vec![("description", s("Crea un file nella chat, pronto da scaricare."))])),
            ("access_grants", public_read()),
        ]);
        let id = FILE_TOOL_ID;
        let (status, payload) =
            self.upsert(&format!("/api/v1/tools/id/{id}"), &format!("/api/v1/tools/id/{id}/update"), "/api/v1/tools/create", &body, token)?;
        if status != 200 || payload.dict().is_none() {
            self.say(tr("Non sono riuscito a installare lo strumento che scrive i file."));
            return Ok(false);
        }
        Ok(true)
    }

    fn ensure_function(&self, id: &str, body: &Val, token: &str, failure: &str) -> PyResult<bool> {
        let (status, payload) = self.upsert(
            &format!("/api/v1/functions/id/{id}"),
            &format!("/api/v1/functions/id/{id}/update"),
            "/api/v1/functions/create",
            body,
            token,
        )?;
        let Some(d) = payload.dict().filter(|_| status == 200) else {
            self.say(failure);
            return Ok(false);
        };
        if !d.get("is_active").is_some_and(Val::truthy) {
            self.post_empty(&format!("/api/v1/functions/id/{id}/toggle"), token)?;
        }
        if !d.get("is_global").is_some_and(Val::truthy) {
            self.post_empty(&format!("/api/v1/functions/id/{id}/toggle/global"), token)?;
        }
        Ok(true)
    }

    /// The bridge, an action function: active and never global, since a global action shows its
    /// button under every answer of today's chat; one found global is turned back. It is on no
    /// model, so no button anywhere; the host calls it by id.
    pub fn ensure_bridge(&self, token: &str) -> PyResult<bool> {
        let path = self.scripts.join("earendel_bridge.py");
        if !path.is_file() {
            self.say(tr("Manca il ponte tra la nuova chat e Open WebUI."));
            return Ok(false);
        }
        let body = dict(vec![
            ("id", s(BRIDGE_ID)),
            ("name", s("Earendel bridge")),
            ("content", Val::Str(read_text(&path)?)),
            ("meta", dict(vec![("description", s(tr("Fa usare alla nuova chat la ricerca nei documenti e gli strumenti di Open WebUI.")))])),
        ]);
        let failure = tr("Non sono riuscito a installare il ponte tra la nuova chat e Open WebUI.");
        let (status, payload) = self.upsert(
            &format!("/api/v1/functions/id/{BRIDGE_ID}"),
            &format!("/api/v1/functions/id/{BRIDGE_ID}/update"),
            "/api/v1/functions/create",
            &body,
            token,
        )?;
        let Some(d) = payload.dict().filter(|_| status == 200) else {
            self.say(failure);
            return Ok(false);
        };
        if !d.get("is_active").is_some_and(Val::truthy) {
            self.post_empty(&format!("/api/v1/functions/id/{BRIDGE_ID}/toggle"), token)?;
        }
        if d.get("is_global").is_some_and(Val::truthy) {
            self.post_empty(&format!("/api/v1/functions/id/{BRIDGE_ID}/toggle/global"), token)?;
        }
        Ok(true)
    }

    pub fn ensure_vision_filter(&self, token: &str) -> PyResult<bool> {
        let path = self.scripts.join("see_image_filter.py");
        if !path.is_file() {
            self.say(tr("Manca il filtro che legge le foto."));
            return Ok(false);
        }
        let body = dict(vec![
            ("id", s(SEE_IMAGE_ID)),
            ("name", s(tr("Vede le foto"))),
            ("content", Val::Str(see_image_source(&read_text(&path)?, earendel_address::local_port(&self.ollama_url)))),
            ("meta", dict(vec![("description", s(tr("Legge le foto allegate e le passa al modello della chat.")))])),
        ]);
        self.ensure_function(SEE_IMAGE_ID, &body, token, tr("Non sono riuscito a installare il filtro che legge le foto."))
    }

    pub fn ensure_budget_filter(&self, token: &str) -> PyResult<bool> {
        if !self.scripts.join("context_budget.py").is_file() {
            self.say(tr("Manca il filtro che tiene il prompt nella finestra."));
            return Ok(false);
        }
        let body = dict(vec![
            ("id", s(BUDGET_ID)),
            ("name", s(tr("Tiene il prompt nella finestra"))),
            ("content", Val::Str(budget_source(&self.scripts, self.profile.chat_num_ctx)?)),
            ("meta", dict(vec![("description", s(tr("Accorcia solo la richiesta inviata al modello. La chat salvata resta intera.")))])),
        ]);
        self.ensure_function(BUDGET_ID, &body, token, tr("Non sono riuscito a installare il filtro del contesto."))
    }

    /// The engine's address as the chat keeps it: Open WebUI saves its Ollama connection and the
    /// documents' embedding address, and a saved value wins over the environment. The engine moves
    /// off 11434 when another program holds it (earendel-address), so Earendel's entry, and only it
    /// (earendel_address::follow: the one on the port the chat was last given, which the saved
    /// embedding address names; with none known, the one on 11434, else the first local one), is
    /// moved to the engine's port.
    /// A server the person added stays, a local Ollama on 127.0.0.1:11434 included. Nothing is
    /// written when they already match.
    pub fn ensure_engine_address(&self, token: &str) -> PyResult<bool> {
        let Some(port) = earendel_address::local_port(&self.ollama_url) else {
            return Ok(true);
        };
        // Read first: its port is the one the chat was last given. Unreadable, the connection is
        // still moved (by 11434, then the first local entry) before the failure is said.
        let (status, emb) = self.get("/api/v1/retrieval/embedding", token)?;
        let emb = emb.dict().filter(|_| status == 200).cloned();
        let saved_embedding = emb.as_ref().and_then(|e| e.get("ollama_config")).and_then(|c| c.get("url")).and_then(Val::as_str).map(str::to_string);
        // Open WebUI answers the environment's address when none was saved, and docker compose gives
        // a recreated chat the engine's new port: on the engine's port it says nothing about the old
        // one, and is treated as unknown (then 11434, then the first local entry). The corner given
        // up: a chat whose Earendel entry the person removed, leaving their own Ollama on 11434.
        let previous = saved_embedding.as_deref().and_then(earendel_address::local_port).filter(|p| *p != port);
        let (status, cfg) = self.get("/ollama/config", token)?;
        let Some(cfg) = cfg.dict().filter(|_| status == 200) else {
            self.say(tr("Non sono riuscito a leggere il collegamento della chat al motore. Riapri Earendel per riprovare."));
            return Ok(false);
        };
        if let Some(Val::List(urls)) = cfg.get("OLLAMA_BASE_URLS") {
            let texts: Vec<&str> = urls.iter().map(|u| u.as_str().unwrap_or("")).collect();
            let mut moved = urls.clone();
            let mut configs = cfg.get("OLLAMA_API_CONFIGS").cloned().unwrap_or(Val::Dict(vec![]));
            let mut changed = match earendel_address::follow(&texts, port, previous) {
                earendel_address::Follow::Keep | earendel_address::Follow::Add => false,
                earendel_address::Follow::Replace(i) => match earendel_address::with_port(texts[i], port) {
                    Some(url) => {
                        moved[i] = Val::Str(url);
                        true
                    }
                    None => false,
                },
            };
            if let Some(pass) = &self.engine_pass {
                changed |= with_engine_pass(&mut configs, &moved, port, pass);
            }
            if changed {
                let body = dict(vec![
                    ("ENABLE_OLLAMA_API", cfg.get("ENABLE_OLLAMA_API").cloned().unwrap_or(Val::Bool(true))),
                    ("OLLAMA_BASE_URLS", Val::List(moved)),
                    ("OLLAMA_API_CONFIGS", configs),
                ]);
                let (status, _) = self.post("/ollama/config/update", &body, token)?;
                if status != 200 {
                    self.say(tr("Non sono riuscito a collegare la chat al motore sulla sua porta. Riapri Earendel per riprovare."));
                    return Ok(false);
                }
            }
        }
        let Some(emb) = emb else {
            self.say(tr("Non sono riuscito a leggere la configurazione dei documenti, quindi la ricerca nei documenti può ancora chiedere la porta vecchia del motore. Riapri Earendel per riprovare."));
            return Ok(false);
        };
        let url = saved_embedding.as_deref().filter(|u| earendel_address::local_port(u) != Some(port)).and_then(|u| earendel_address::with_port(u, port));
        if let (Some(url), Some("ollama")) = (url, emb.get("RAG_EMBEDDING_ENGINE").and_then(Val::as_str)) {
            let mut ollama = emb.get("ollama_config").cloned().unwrap_or(Val::Dict(vec![]));
            ollama.set("url", Val::Str(url));
            let mut body = dict(vec![("ollama_config", ollama)]);
            for key in ["RAG_EMBEDDING_ENGINE", "RAG_EMBEDDING_MODEL", "RAG_EMBEDDING_BATCH_SIZE", "ENABLE_ASYNC_EMBEDDING", "RAG_EMBEDDING_CONCURRENT_REQUESTS"] {
                if let Some(v) = emb.get(key) {
                    body.set(key, v.clone());
                }
            }
            let (status, _) = self.post("/api/v1/retrieval/embedding/update", &body, token)?;
            if status != 200 {
                self.say(tr("Non sono riuscito a collegare la ricerca nei documenti al motore. Riapri Earendel per riprovare."));
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Documents attached to a chat are always searched: embedded (qwen3-embedding, 3.77 GB at 4096
    /// tokens, inside the engine's one memory budget) and the relevant pieces retrieved. Founder's
    /// decision 2026-10-31: before, setup turned on `BYPASS_EMBEDDING_AND_RETRIEVAL` and full
    /// context (the 18 GB embedding thrashed memory beside the chat model); an install that still has
    /// them is switched back here.
    pub fn ensure_retrieval_config(&self, token: &str) -> PyResult<bool> {
        let (status, cfg) = self.get("/api/v1/retrieval/config", token)?;
        let Some(cfg) = cfg.dict().filter(|_| status == 200) else {
            self.say(tr("Non sono riuscito a leggere la configurazione dei documenti."));
            return Ok(false);
        };
        let on = |key: &str| cfg.get(key).is_some_and(Val::truthy);
        if !on("RAG_FULL_CONTEXT") && !on("BYPASS_EMBEDDING_AND_RETRIEVAL") {
            return Ok(true);
        }
        let mut body = cfg.clone();
        body.set("RAG_FULL_CONTEXT", Val::Bool(false));
        body.set("BYPASS_EMBEDDING_AND_RETRIEVAL", Val::Bool(false));
        let (status, payload) = self.request("POST", &format!("{}/api/v1/retrieval/config/update", self.chat_url), Some(&body), Some(token), 30.0)?;
        if status != 200 || payload.dict().is_none() {
            self.say(tr("Non sono riuscito ad accendere la ricerca nei documenti."));
            return Ok(false);
        }
        Ok(true)
    }

    /// Open WebUI's own memories stay off: Earendel's Memoria keeps what the person says (and asks
    /// them to confirm a proposal). Live test final17: the chat called Open WebUI's add_memory, which
    /// embeds what it keeps (loading the documents model again) and made the model say "Ho
    /// memorizzato". The memories already there are left as they are.
    pub fn ensure_memories_off(&self, token: &str) -> PyResult<bool> {
        let (status, cfg) = self.get("/api/v1/auths/admin/config", token)?;
        let Some(cfg) = cfg.dict().filter(|_| status == 200) else {
            self.say(tr("Non sono riuscito a leggere la configurazione della chat."));
            return Ok(false);
        };
        if !cfg.get("ENABLE_MEMORIES").is_some_and(Val::truthy) {
            return Ok(true);
        }
        let mut body = cfg.clone();
        body.set("ENABLE_MEMORIES", Val::Bool(false));
        let (status, payload) = self.request("POST", &format!("{}/api/v1/auths/admin/config", self.chat_url), Some(&body), Some(token), 30.0)?;
        if status != 200 || payload.dict().is_none() {
            self.say(tr("Non sono riuscito a spegnere la memoria propria della chat."));
            return Ok(false);
        }
        Ok(true)
    }

    pub fn ensure(&self, token: &str, existing: &[(Val, Val)], model_id: &Val, active: bool, with_files: bool) -> PyResult<bool> {
        let body = self.model_body(model_id, active, with_files);
        self.ensure_body(token, existing, model_id, body, active)
    }

    pub fn ensure_body(&self, token: &str, existing: &[(Val, Val)], model_id: &Val, body: Val, active: bool) -> PyResult<bool> {
        let known = existing.iter().any(|(k, _)| py_eq(k, model_id));
        let path = if known { "/api/v1/models/model/update" } else { "/api/v1/models/create" };
        let (status, payload) = self.post(path, &body, token)?;
        let Some(d) = payload.dict().filter(|_| status == 200) else {
            self.say(&trf!("Menu: non ho potuto aggiornare {}.", text_of(model_id)));
            return Ok(false);
        };
        if !matches!(d.get("is_active"), Some(Val::Bool(b)) if *b == active) {
            self.say(&trf!("Menu: {} non è nello stato atteso.", text_of(model_id)));
            return Ok(false);
        }
        Ok(true)
    }

    pub fn ensure_titles(&self, token: &str) -> PyResult<()> {
        let (status, current) = self.get("/api/v1/tasks/config", token)?;
        let Some(current) = current.dict().filter(|_| status == 200) else {
            self.say(tr("Non sono riuscito a leggere i titoli."));
            return Ok(());
        };
        let mut current = current.clone();
        current.set("TITLE_GENERATION_PROMPT_TEMPLATE", s(TITLE_PROMPT));
        current.set("ENABLE_TITLE_GENERATION", Val::Bool(true));
        // Titles, tags and follow-ups on Light: on Heavy they would take its only slot after every
        // answer and replace the cached prompt of a long chat (a whole document reread).
        current.set("TASK_MODEL", s(TASK_MODEL));
        // A large attached document is searched with the person's own question: generating search
        // queries first would cost one more generation before the answer (final26, point 34).
        current.set("ENABLE_RETRIEVAL_QUERY_GENERATION", Val::Bool(false));
        let (status, _) = self.post("/api/v1/tasks/config/update", &current, token)?;
        if status != 200 {
            self.say(tr("Non sono riuscito a scrivere i titoli."));
        }
        Ok(())
    }

    pub fn ensure_suggestions(&self, token: &str) -> PyResult<()> {
        let english = english_prompts();
        let italian = italian_prompts();
        let body = dict(vec![
            ("suggestions", english.clone()),
            ("i18n", dict(vec![("en-US", english.clone()), ("en", english), ("it-IT", italian.clone()), ("it", italian)])),
        ]);
        let (status, payload) = self.post("/api/v1/configs/suggestions", &body, token)?;
        if status != 200 || payload.dict().is_none() {
            self.say(tr("Non sono riuscito a scrivere i suggerimenti."));
        }
        Ok(())
    }

    /// The chat's settings rows, in its SQLite file (`chat_db`).
    fn run_sql(&self, sqlite: &str, failure: &str) -> PyResult<()> {
        if let Some(path) = &self.chat_db {
            if sqlite_script(path, sqlite).is_err() {
                self.say(failure);
            }
        }
        Ok(())
    }

    /// Open WebUI's own memory off, for the instance and every user.
    pub fn disable_chat_memory(&self) -> PyResult<()> {
        self.run_sql(&disable_chat_memory_sqlite(), tr("Non sono riuscito a spegnere la memoria propria della chat."))
    }

    /// What the chat kept in Open WebUI's `memory` table becomes proposals on the Memoria page of
    /// each user (`memory_dir`, personal_memory::dir), once per row. Open WebUI's rows are only read.
    pub fn import_chat_memories(&self, memory_dir: &Path, now: i64) -> PyResult<()> {
        let rows = match &self.chat_db {
            Some(path) if !path.is_file() => return Ok(()),
            Some(path) => chat_memories_sqlite(path),
            None => return Ok(()),
        };
        match rows {
            Ok(rows) if !rows.is_empty() => {
                earendel_host::personal_memory::import_open_webui(memory_dir, &rows, now);
            }
            Ok(_) => {}
            Err(error) => self.say(&trf!("Non sono riuscito a leggere i ricordi della chat: {}", error)),
        }
        Ok(())
    }

    /// The window otherwise asks the model to search a file it already extracted.
    pub fn prefer_full_file_context(&self) -> PyResult<()> {
        self.run_sql(&full_file_context_sqlite(), tr("Non sono riuscito a impostare il contesto pieno dei file."))
    }

    /// Open WebUI's release notes stay closed: Earendel's own changes are in its menus.
    pub fn hide_release_notes(&self) -> PyResult<()> {
        self.run_sql(&hide_release_notes_sqlite(), tr("Non sono riuscito a chiudere le note di rilascio di Open WebUI."))
    }

    /// A profile can still name a model that left the menu.
    pub fn retire_saved_model(&self) -> PyResult<()> {
        self.run_sql(RETIRE_SAVED_MODEL_SQLITE, tr("Non sono riuscito a togliere il modello ritirato dal profilo."))
    }

    /// 0 done; [`EXIT_DONE_WITH_SESSION`] done with the session made on this Mac;
    /// [`EXIT_SIGN_IN_REFUSED`] when the chat refuses the first-run password and no session can be
    /// made here (the chat in Docker); 1 anything
    /// else that is not done (no chat model installed, a filter not saved, the chat not answering).
    pub fn main(&self) -> PyResult<i32> {
        if self.email.is_empty() || self.password.is_empty() {
            return Ok(0);
        }
        let mut with_session = false;
        let token = match self.sign_in_status()? {
            Ok(token) => token,
            Err(400 | 401 | 403) if self.chat_has_no_account()? => {
                self.say(tr("La chat non ha ancora un account: riprovo al prossimo avvio."));
                return Ok(1);
            }
            Err(400 | 401 | 403) => match self.session_made_here()? {
                Some(token) => {
                    self.say(tr("La chat non accetta la password del primo accesso: la configuro con la sessione di questo Mac."));
                    with_session = true;
                    token
                }
                None => return Ok(EXIT_SIGN_IN_REFUSED),
            },
            Err(_) => return Ok(1),
        };
        let mut failed = false;
        let listed = self.listed_models()?;
        let available: Vec<&str> = CHAT_MODELS.iter().copied().filter(|m| listed.iter().any(|(n, _)| n.as_str() == Some(*m))).collect();
        let ready: Vec<&str> = available.iter().copied().filter(|m| listed.iter().any(|(n, pending)| !pending && n.as_str() == Some(*m))).collect();
        if available.is_empty() {
            self.say(tr("Nessun modello della chat è installato. Riapri Earendel per completare il download."));
            return Ok(1);
        }
        // Some installations have only pending roles. Keep the menu (including cloud choices) usable.
        let default_candidates = if ready.is_empty() { &available } else { &ready };
        self.post("/api/v1/evaluations/config", &dict(vec![("ENABLE_EVALUATION_ARENA_MODELS", Val::Bool(false))]), &token)?;
        let order = Val::List(available.iter().map(|m| s(m)).collect());
        self.post(
            "/api/v1/configs/models",
            &dict(vec![
                ("DEFAULT_MODELS", s(self.default_model(default_candidates)?)),
                ("DEFAULT_PINNED_MODELS", s(&available.join(","))),
                ("MODEL_ORDER_LIST", order),
                ("DEFAULT_MODEL_METADATA", Val::Dict(vec![])),
                (
                    "DEFAULT_MODEL_PARAMS",
                    dict(vec![
                        ("num_ctx", Val::Int(chat_context::MINIMUM_NUM_CTX.into())),
                        ("compact_token_threshold", Val::Int(self.profile.compact_at.into())),
                    ]),
                ),
            ]),
            &token,
        )?;
        let (status, records) = self.get("/api/v1/models/all", &token)?;
        let mut existing: Vec<(Val, Val)> = Vec::new();
        if let (200, Payload::Json(Val::List(items))) = (status, &records) {
            for item in items.iter().filter(|i| matches!(i, Val::Dict(_))) {
                let id = item.get("id").cloned().unwrap_or(Val::Null);
                hashable(&id)?;
                match existing.iter_mut().find(|(k, _)| py_eq(k, &id)) {
                    Some(slot) => slot.1 = item.clone(),
                    None => existing.push((id, item.clone())),
                }
            }
        }
        let with_files = self.ensure_file_tool(&token)?;
        failed |= !with_files;
        failed |= !self.ensure_vision_filter(&token)?;
        failed |= !self.ensure_budget_filter(&token)?;
        failed |= !self.ensure_bridge(&token)?;
        failed |= !self.ensure_retrieval_config(&token)?;
        failed |= !self.ensure_engine_address(&token)?;
        failed |= !self.ensure_memories_off(&token)?;
        // dict.fromkeys([*names, *CHAT_MODELS])
        let mut order: Vec<Val> = Vec::new();
        for name in listed.into_iter().map(|(name, _)| name).chain(CHAT_MODELS.iter().map(|m| s(m))) {
            hashable(&name)?;
            if !order.iter().any(|o| py_eq(o, &name)) {
                order.push(name);
            }
        }
        let clouds = self.cloud_models()?;
        for name in &order {
            if let Some((id, label, family)) = name.as_str().and_then(|n| clouds.iter().find(|(id, _, _)| id == n)) {
                failed |= !self.ensure_body(&token, &existing, &s(id), self.cloud_model_body(id, label, family, with_files), true)?;
                continue;
            }
            let chosen = available.iter().any(|a| py_eq(&s(a), name));
            failed |= !self.ensure(&token, &existing, name, chosen, with_files)?;
        }
        for name in RETIRED_MODELS {
            if existing.iter().any(|(k, _)| py_eq(k, &s(name))) {
                failed |= !self.ensure(&token, &existing, &s(name), false, false)?;
            }
        }
        self.disable_chat_memory()?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        // Tests never write the person's real Memoria.
        let memory_dir = if cfg!(test) { std::env::temp_dir().join(format!("earendel-pins-memoria-{}", std::process::id())) } else { earendel_host::personal_memory::dir() };
        self.import_chat_memories(&memory_dir, now)?;
        self.retire_saved_model()?;
        self.prefer_full_file_context()?;
        self.hide_release_notes()?;
        let applied = match &self.chat_db {
            Some(path) => chat_context::apply_chat_context_sqlite(&self.profile, &chat_context::CHAT_MODELS, chat_context::SUMMARY_PROMPT, path),
            None => Ok(()),
        };
        match applied {
            Ok(()) => {}
            Err(e) if e.kind() == "SystemExit" => {
                self.say(tr("Non sono riuscito a fissare la finestra di contesto."));
                failed = true;
            }
            Err(e) => return Err(e),
        }
        self.ensure_titles(&token)?;
        self.ensure_suggestions(&token)?;
        let (status, listed) = self.get("/api/models?refresh=true", &token)?;
        match listed.dict().filter(|_| status == 200) {
            Some(d) => {
                let data = d.get("data").filter(|v| v.truthy()).cloned().unwrap_or(Val::List(vec![]));
                let mut ids = Vec::new();
                for item in iterate(&data)? {
                    if matches!(item, Val::Dict(_)) {
                        ids.push(item.get("id").cloned().unwrap_or(Val::Null));
                    }
                }
                let joined = ids.iter().enumerate().map(|(i, v)| join_item(i, v)).collect::<PyResult<Vec<_>>>()?;
                self.say(&trf!("Nel menu: {}", if ids.is_empty() { tr("(vuoto)").to_string() } else { joined.join(", ") }));
            }
            None => failed = true,
        }
        Ok(finished(failed, with_session))
    }
}

/// `", ".join(ids)`: every item must be a str.
fn join_item(index: usize, v: &Val) -> PyResult<String> {
    match v {
        Val::Str(t) => Ok(t.clone()),
        other => Err(PyExc::new("TypeError", format!("sequence item {index}: expected str instance, {} found", io::val_type(other)))),
    }
}

/// A dict key must be hashable: lists and dicts are not.
fn hashable(v: &Val) -> PyResult<()> {
    match v {
        Val::List(_) => Err(PyExc::new("TypeError", "unhashable type: 'list'")),
        Val::Dict(_) => Err(PyExc::new("TypeError", "unhashable type: 'dict'")),
        _ => Ok(()),
    }
}

/// `for item in value` for a JSON value: list items, dict keys, str characters.
fn iterate(v: &Val) -> PyResult<Vec<Val>> {
    match v {
        Val::List(items) => Ok(items.clone()),
        Val::Dict(pairs) => Ok(pairs.iter().map(|(k, _)| s(k)).collect()),
        Val::Str(text) => Ok(text.chars().map(|c| Val::Str(c.to_string())).collect()),
        other => Err(PyExc::new("TypeError", format!("'{}' object is not iterable", io::val_type(other)))),
    }
}

/// `item.get(key)`: AttributeError when the item is not a dict.
fn get(item: &Val, key: &str) -> PyResult<Option<Val>> {
    match item {
        Val::Dict(_) => Ok(item.get(key).cloned()),
        other => Err(PyExc::new("AttributeError", format!("'{}' object has no attribute 'get'", io::val_type(other)))),
    }
}

/// `python3 pin-chat-models.py`.
pub fn cli() -> i32 {
    // What it writes into the chat (model descriptions, filter names) follows the app's language.
    earendel_i18n::install();
    let outcome = Pins::from_env().and_then(|p| p.main());
    match outcome {
        Ok(code) => code,
        Err(e) => py::exit_with(&e),
    }
}

/// `earendel-setup plugin-source budget|file-tool [--num-ctx N]` prints the plug-in source (no
/// newline added); `plugin-source model-body ID-JSON ACTIVE WITH_FILES [--num-ctx N]
/// [--compact-at N]` prints `model_body(...)` as JSON. `--num-ctx`/`--compact-at` stand for the
/// module globals `CHAT_NUM_CTX`/`COMPACT_AT` (a test may patch them); by default they come
/// from `EARENDEL_NUM_CTX` as at import.
pub fn plugin_source_cli(args: &[String]) -> i32 {
    let scripts = scripts_dir();
    let option = |name: &str| -> Option<i128> {
        let i = args.iter().position(|a| a == name)?;
        args.get(i + 1).and_then(|v| io::py_int(v))
    };
    let outcome = (|| -> PyResult<String> {
        let mut profile = Profile::from_env()?;
        if let Some(n) = option("--num-ctx") {
            profile.chat_num_ctx = n;
        }
        if let Some(n) = option("--compact-at") {
            profile.compact_at = n;
        }
        match args.first().map(String::as_str) {
            Some("budget") => budget_source(&scripts, profile.chat_num_ctx),
            Some("file-tool") => file_tool_source(&scripts),
            Some("model-body") => {
                let id = pyjson::loads_str(args.get(1).map(String::as_str).unwrap_or("null"))?;
                let truthy = |i: usize| pyjson::loads_str(args.get(i).map(String::as_str).unwrap_or("false")).map(|v| v.truthy());
                let pins = Pins {
                    chat_url: String::new(),
                    ollama_url: String::new(),
                    email: String::new(),
                    password: String::new(),
                    scripts: scripts.clone(),
                    profile,
                    messages: RefCell::new(vec![]),
                    echo: false,
                    chat_db: None,
                    engine_pass: None,
                };
                Ok(py::dumps(&pins.model_body(&id, truthy(2)?, truthy(3)?), false, None))
            }
            _ => Err(PyExc::new("SystemExit", "usage: earendel-setup plugin-source budget|file-tool|model-body ...")),
        }
    })();
    match outcome {
        Ok(text) => {
            use std::io::Write;
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(text.as_bytes());
            let _ = out.flush();
            0
        }
        Err(e) if e.kind() == "SystemExit" => {
            eprintln!("{}", e.message);
            2
        }
        Err(e) => py::exit_with(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_scripts() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts")
    }

    #[test]
    fn plugin_sources_drop_only_their_import_lines() {
        let budget = budget_source(&repo_scripts(), 8192).unwrap();
        assert!(budget.contains("CHAT_NUM_CTX = 8192"));
        // Both languages of Arc's instructions: the filter picks one at each request (English app, 2026-11-29).
        assert!(budget.contains(&format!("ARC_SYSTEM = {}\n", serde_json::to_string(FILE_SYSTEM).unwrap())));
        assert!(budget.contains(&format!("ARC_SYSTEM_EN = {}\n", serde_json::to_string(FILE_SYSTEM_EN).unwrap())));
        assert!(!budget.contains("from reasoning import _text_of, apply_request, choose\n"));
        assert!(!budget.lines().any(|l| l.starts_with("from developer_intent import ")));
        let tool = file_tool_source(&repo_scripts()).unwrap();
        assert!(!tool.lines().any(|l| l.starts_with("from file_contract import ")));
    }

    /// The chat in Docker is gone (2026-11-29): without the chat's SQLite file the command line
    /// stops, naming it.
    #[test]
    fn the_command_line_needs_the_chats_sqlite_file_and_never_docker() {
        let error = Pins::from_env_with(None).err().expect("refused without EARENDEL_CHAT_DB");
        assert!(error.message.contains("EARENDEL_CHAT_DB"), "{}", error.message);
        let pins = Pins::from_env_with(Some(PathBuf::from("/nowhere/webui.db"))).unwrap();
        assert_eq!(pins.chat_db, Some(PathBuf::from("/nowhere/webui.db")));
    }

    #[test]
    fn test_only_installed_chat_models_are_enabled() {
        use crate::testing::{respond, FakeServer};
        let server = FakeServer::start(|seen, stream| {
            let body: &[u8] = match seen.path.as_str() {
                "/api/v1/auths/signin" => b"{\"token\": \"test\"}",
                "/api/tags" => b"{\"models\": [{\"name\": \"qwen3.5:9b\"}, {\"name\": \"qwen3-vl:8b\"}]}",
                "/api/v1/models/all" => b"[]",
                "/api/v1/models/create" => b"{\"is_active\": true}",
                _ => b"{\"data\": [{\"id\": \"qwen3.5:9b\"}], \"RAG_FULL_CONTEXT\": true, \"BYPASS_EMBEDDING_AND_RETRIEVAL\": true}",
            };
            respond(stream, 200, body);
        });
        let pins = Pins {
            chat_url: server.url.clone(),
            ollama_url: server.url.clone(),
            email: "test".into(),
            password: "test".into(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: None,
            engine_pass: None,
        };
        // The server above enables every model, even the entries setup asked it to disable.
        // A fresh installation must not report that configuration as complete.
        assert_eq!(pins.main().unwrap(), 1);
        let requests = server.requests();
        let config = requests.iter().find(|r| r.path.ends_with("/configs/models")).unwrap().json();
        assert_eq!(config["DEFAULT_PINNED_MODELS"], "qwen3.5:9b");
        let active: Vec<String> = requests
            .iter()
            .filter(|r| r.path.starts_with("/api/v1/models/create") || r.path.starts_with("/api/v1/models/model/update"))
            .map(|r| r.json())
            .filter(|b| b["is_active"] == true)
            .map(|b| b["id"].as_str().unwrap_or("").to_string())
            .collect();
        assert_eq!(active, vec!["qwen3.5:9b"]);
    }

    /// A password changed in the chat's settings (or a .env that no longer matches webui.db): the
    /// chat refuses the first-run password. That is its own exit code, so mac-setup.sh warns and
    /// opens the chat instead of stopping every launch; a chat that fails otherwise stays 1.
    #[test]
    fn a_refused_sign_in_has_its_own_exit_code() {
        use crate::testing::{respond, FakeServer};
        for (status, expected) in [(400u16, EXIT_SIGN_IN_REFUSED), (401, EXIT_SIGN_IN_REFUSED), (403, EXIT_SIGN_IN_REFUSED), (500, 1)] {
            let server = FakeServer::start(move |seen, stream| match seen.path.as_str() {
                "/api/v1/auths/signin" => respond(stream, status, b"{\"detail\": \"The email or password provided is incorrect.\"}"),
                _ => respond(stream, 200, b"{}"),
            });
            let pins = Pins {
                chat_url: server.url.clone(),
                ollama_url: server.url.clone(),
                email: "test".into(),
                password: "old".into(),
                scripts: repo_scripts(),
                profile: Profile::new(32768).unwrap(),
                messages: RefCell::new(vec![]),
                echo: false,
                chat_db: None,
                engine_pass: None,
            };
            assert_eq!(pins.main().unwrap(), expected, "sign-in answered {status}");
            let paths: Vec<String> = server.requests().iter().map(|r| r.path.clone()).collect();
            assert!(paths.iter().all(|p| p == "/api/v1/auths/signin" || p == "/api/config"), "nothing else is tried: {paths:?}");
        }
    }

    /// The native chat refuses the first-run password (changed in the chat): setup makes the
    /// session of .env's account from this Mac's own files (.env's key, webui.db's account) and
    /// configures the chat with it, instead of leaving the menu and filters of the last start.
    #[test]
    fn a_refused_password_on_the_native_chat_configures_it_with_the_session_made_here() {
        use crate::testing::{respond, FakeServer, TempDir};
        let temp = TempDir::new("pins-session");
        std::fs::create_dir_all(temp.path().join("open-webui")).unwrap();
        std::fs::write(temp.path().join(".env"), "WEBUI_SECRET_KEY=k\nWEBUI_ADMIN_EMAIL=test@earendel.local\nWEBUI_ADMIN_PASSWORD=old\n").unwrap();
        let db = rusqlite::Connection::open(temp.path().join("open-webui/webui.db")).unwrap();
        db.execute_batch("CREATE TABLE user (id TEXT, email TEXT, role TEXT, created_at INTEGER); INSERT INTO user VALUES ('u-1', 'test@earendel.local', 'admin', 1);").unwrap();
        drop(db);
        let server = FakeServer::start(move |seen, stream| match seen.path.as_str() {
            "/api/v1/auths/signin" => respond(stream, 400, b"{\"detail\": \"The email or password provided is incorrect.\"}"),
            "/api/tags" => respond(stream, 200, b"{\"models\": [{\"name\": \"qwen3.5:9b\"}]}"),
            "/api/v1/auths/" => {
                let minted = seen.header("Authorization").is_some_and(|a| a.starts_with("Bearer ey") && a.matches('.').count() == 2);
                if minted { respond(stream, 200, b"{\"id\": \"u-1\", \"role\": \"admin\"}") } else { respond(stream, 401, b"{}") }
            }
            "/api/v1/models/all" => respond(stream, 200, b"[]"),
            "/api/v1/models/create" => respond(stream, 200, b"{\"is_active\": true}"),
            _ => respond(stream, 200, b"{\"data\": [{\"id\": \"qwen3.5:9b\"}], \"RAG_FULL_CONTEXT\": true, \"BYPASS_EMBEDDING_AND_RETRIEVAL\": true}"),
        });
        let pins = Pins {
            chat_url: server.url.clone(),
            ollama_url: server.url.clone(),
            email: "test@earendel.local".into(),
            password: "old".into(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: Some(temp.path().join("open-webui/webui.db")),
            engine_pass: None,
        };
        assert_ne!(pins.main().unwrap(), EXIT_SIGN_IN_REFUSED, "{:?}", pins.messages.borrow());
        assert_eq!((finished(false, true), finished(false, false), finished(true, true)), (EXIT_DONE_WITH_SESSION, 0, 1));
        let requests = server.requests();
        let config = requests.iter().find(|r| r.path.ends_with("/configs/models")).expect("the menu is configured");
        let bearer = config.header("Authorization").unwrap_or("").to_string();
        assert!(bearer.starts_with("Bearer ey"), "{bearer}");
        assert!(pins.messages.borrow().iter().any(|m| m == "La chat non accetta la password del primo accesso: la configuro con la sessione di questo Mac."), "{:?}", pins.messages.borrow());
    }

    /// A first start whose admin was never made (Open WebUI creates it from .env only while it has
    /// no account): the chat refuses the sign-in AND reports onboarding. That is no changed password:
    /// no note could hold a way in, and the chat's own page would offer to create the admin, so the
    /// start stops (1) and the next one tries again, as before the refused-password warning.
    #[test]
    fn a_refused_sign_in_on_a_chat_without_accounts_stops_the_start() {
        use crate::testing::{respond, FakeServer};
        for (config, expected) in [
            (&b"{\"name\": \"Open WebUI\", \"onboarding\": true}"[..], 1),
            (&b"{\"name\": \"Open WebUI\"}"[..], EXIT_SIGN_IN_REFUSED),
        ] {
            let server = FakeServer::start(move |seen, stream| match seen.path.as_str() {
                "/api/v1/auths/signin" => respond(stream, 400, b"{\"detail\": \"The email or password provided is incorrect.\"}"),
                "/api/config" => respond(stream, 200, config),
                _ => respond(stream, 200, b"{}"),
            });
            let pins = Pins {
                chat_url: server.url.clone(),
                ollama_url: server.url.clone(),
                email: "test".into(),
                password: "new".into(),
                scripts: repo_scripts(),
                profile: Profile::new(32768).unwrap(),
                messages: RefCell::new(vec![]),
                echo: false,
                chat_db: None,
                engine_pass: None,
            };
            assert_eq!(pins.main().unwrap(), expected, "config {}", String::from_utf8_lossy(config));
        }
    }

    /// final27f: a usable cloud model, listed by the engine's `/api/tags` as facade.rs `tags` writes
    /// it (format, family and label under `details`), stays active in «Nel cloud» after the app's
    /// start. Reading `format` at the top level turned it off at every start.
    #[test]
    fn a_listed_cloud_model_stays_in_the_selector_after_start() {
        use crate::testing::{respond, FakeServer};
        let server = FakeServer::start(|seen, stream| {
            let body: &[u8] = match seen.path.as_str() {
                "/api/v1/auths/signin" => b"{\"token\": \"test\"}",
                "/api/tags" => b"{\"models\": [{\"name\": \"qwen3.5:9b\"}, {\"name\": \"cloud/anthropic/claude-haiku-5-5\", \"model\": \"cloud/anthropic/claude-haiku-5-5\", \"size\": 0, \"digest\": \"\", \"details\": {\"parent_model\": \"\", \"format\": \"cloud\", \"family\": \"anthropic\", \"families\": [\"anthropic\"], \"parameter_size\": \"\", \"quantization_level\": \"\", \"label\": \"Claude Haiku 5.5\"}}]}",
                "/api/v1/models/all" => b"[{\"id\": \"cloud/anthropic/claude-haiku-5-5\", \"is_active\": false}]",
                "/api/v1/models/create" | "/api/v1/models/model/update" => b"{\"is_active\": true}",
                _ => b"{\"data\": [{\"id\": \"qwen3.5:9b\"}], \"RAG_FULL_CONTEXT\": true, \"BYPASS_EMBEDDING_AND_RETRIEVAL\": true}",
            };
            respond(stream, 200, body);
        });
        let pins = Pins {
            chat_url: server.url.clone(),
            ollama_url: server.url.clone(),
            email: "test".into(),
            password: "test".into(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: None,
            engine_pass: None,
        };
        assert_eq!(pins.cloud_models().unwrap(), vec![("cloud/anthropic/claude-haiku-5-5".to_string(), "Claude Haiku 5.5".to_string(), "anthropic".to_string())]);
        pins.main().unwrap();
        let written: Vec<serde_json::Value> = server
            .requests()
            .iter()
            .filter(|r| r.path.starts_with("/api/v1/models/create") || r.path.starts_with("/api/v1/models/model/update"))
            .map(|r| r.json())
            .filter(|b| b["id"] == "cloud/anthropic/claude-haiku-5-5")
            .collect();
        assert_eq!(written.len(), 1);
        assert_eq!(written[0]["is_active"], true);
        assert_eq!(written[0]["name"], "Claude Haiku 5.5");
        assert_eq!(written[0]["meta"]["tags"], serde_json::json!([{"name": "Nel cloud"}, {"name": "Anthropic"}]));
        assert_eq!(written[0]["meta"]["profile_image_url"], earendel_host::provider_icons::icon_data_url("anthropic"));
    }

    /// A cloud model's record after «Collega» (the host's `cloud_gate::selector_record`) carries the
    /// same tool fields as the one written here at start (live final27l: the host's had none of them).
    #[test]
    fn cloud_records_after_collega_match_the_ones_written_at_start() {
        let pins = Pins {
            chat_url: String::new(),
            ollama_url: String::new(),
            email: String::new(),
            password: String::new(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: None,
            engine_pass: None,
        };
        let at_start: serde_json::Value = serde_json::from_str(&py::dumps(&pins.cloud_model_body("cloud/xai/grok-4.3", "Grok 4.3", "xai", true), false, None)).unwrap();
        let cloud_gate = earendel_host::cloud_gate::selector_record;
        let after = cloud_gate("cloud/xai/grok-4.3", "Grok 4.3", "xAI", &earendel_host::cloud_gate::arc_tools(&serde_json::Value::Null));
        for key in ["toolIds", "defaultFeatureIds", "capabilities", "builtinTools", "tags", "description", "profile_image_url"] {
            assert_eq!(after["meta"][key], at_start["meta"][key], "{key}");
        }
        assert_eq!(after["name"], at_start["name"]);
        assert_eq!(after["params"]["function_calling"], at_start["params"]["function_calling"]);
        assert_eq!((FILE_TOOL_ID, SESSIONS_TOOL_ID), (earendel_host::cloud_gate::FILE_TOOL_ID, earendel_host::cloud_gate::SESSIONS_TOOL_ID));
        assert_eq!(at_start["meta"]["toolIds"], serde_json::json!([FILE_TOOL_ID]), "a cloud model never gets the sessions search");
        assert_eq!(at_start["meta"]["builtinTools"]["files"], false, "nor Open WebUI's tools over the person's uploads");
        let without_files: serde_json::Value = serde_json::from_str(&py::dumps(&pins.cloud_model_body("cloud/xai/grok-4.3", "Grok 4.3", "xai", false), false, None)).unwrap();
        assert_eq!(without_files["meta"]["toolIds"], serde_json::json!([]));
    }

    /// Founder's decision 2026-10-31: document search stays on. An install with the old bypass and
    /// full context is switched back; one already right is left alone. Fails if the bypass returns.
    #[test]
    fn document_search_is_always_on_and_the_old_bypass_is_turned_off() {
        use crate::testing::{respond, FakeServer};
        for (saved, updated) in [(true, true), (false, false)] {
            let server = FakeServer::start(move |seen, stream| {
                let body = match seen.path.as_str() {
                    "/api/v1/retrieval/config" => format!("{{\"RAG_FULL_CONTEXT\": {saved}, \"BYPASS_EMBEDDING_AND_RETRIEVAL\": {saved}, \"CHUNK_SIZE\": 1000}}"),
                    _ => "{\"status\": true}".to_string(),
                };
                respond(stream, 200, body.as_bytes());
            });
            let pins = Pins {
                chat_url: server.url.clone(),
                ollama_url: server.url.clone(),
                email: "test".into(),
                password: "test".into(),
                scripts: repo_scripts(),
                profile: Profile::new(32768).unwrap(),
                messages: RefCell::new(vec![]),
                echo: false,
                chat_db: None,
                engine_pass: None,
            };
            assert!(pins.ensure_retrieval_config("t").unwrap());
            let requests = server.requests();
            let update: Vec<serde_json::Value> = requests.iter().filter(|r| r.path == "/api/v1/retrieval/config/update").map(|r| r.json()).collect();
            if updated {
                assert_eq!(update.len(), 1);
                assert_eq!(update[0]["BYPASS_EMBEDDING_AND_RETRIEVAL"], false);
                assert_eq!(update[0]["RAG_FULL_CONTEXT"], false);
                assert_eq!(update[0]["CHUNK_SIZE"], 1000, "the rest of the saved settings is kept");
            } else {
                assert!(update.is_empty(), "{update:?}");
            }
        }
        // Nothing in the setup sources turns the bypass on again.
        let source = include_str!("pin_chat_models.rs");
        assert!(!source.contains(&["\"BYPASS_EMBEDDING_AND_RETRIEVAL\", Val::Bool(", "true)"].concat()));
    }

    /// The engine moved off 11434 (Ollama holds it, earendel-address): the chat's saved connection
    /// and its documents' embedding address follow it, in Docker (host.docker.internal) as on the
    /// Mac; a server the person added stays; nothing is written when they already match.
    #[test]
    fn the_chats_engine_address_follows_the_engine() {
        use crate::testing::{respond, FakeServer};
        for (saved, updated) in [(11434, true), (11435, false)] {
            let server = FakeServer::start(move |seen, stream| {
                let body = match seen.path.as_str() {
                    "/ollama/config" => format!("{{\"ENABLE_OLLAMA_API\": true, \"OLLAMA_BASE_URLS\": [\"http://host.docker.internal:{saved}\", \"http://10.0.0.5:11434\"], \"OLLAMA_API_CONFIGS\": {{\"0\": {{\"prefix_id\": \"\"}}}}}}"),
                    "/api/v1/retrieval/embedding" => format!("{{\"status\": true, \"RAG_EMBEDDING_ENGINE\": \"ollama\", \"RAG_EMBEDDING_MODEL\": \"qwen3-embedding:4b\", \"RAG_EMBEDDING_BATCH_SIZE\": 1, \"ENABLE_ASYNC_EMBEDDING\": true, \"RAG_EMBEDDING_CONCURRENT_REQUESTS\": 0, \"ollama_config\": {{\"url\": \"http://127.0.0.1:{saved}\", \"key\": \"\"}}}}"),
                    _ => "{\"status\": true}".to_string(),
                };
                respond(stream, 200, body.as_bytes());
            });
            let pins = Pins {
                chat_url: server.url.clone(),
                ollama_url: "http://127.0.0.1:11435".into(),
                email: "test".into(),
                password: "test".into(),
                scripts: repo_scripts(),
                profile: Profile::new(32768).unwrap(),
                messages: RefCell::new(vec![]),
                echo: false,
                chat_db: None,
                engine_pass: None,
            };
            assert!(pins.ensure_engine_address("t").unwrap());
            let requests = server.requests();
            let sent = |path: &str| -> Vec<serde_json::Value> { requests.iter().filter(|r| r.path == path).map(|r| r.json()).collect() };
            let (connection, embedding) = (sent("/ollama/config/update"), sent("/api/v1/retrieval/embedding/update"));
            if updated {
                assert_eq!(connection.len(), 1);
                assert_eq!(connection[0]["OLLAMA_BASE_URLS"], serde_json::json!(["http://host.docker.internal:11435", "http://10.0.0.5:11434"]));
                assert_eq!(connection[0]["OLLAMA_API_CONFIGS"], serde_json::json!({"0": {"prefix_id": ""}}), "its settings keep their index");
                assert_eq!(connection[0]["ENABLE_OLLAMA_API"], true);
                assert_eq!(embedding.len(), 1);
                assert_eq!(embedding[0]["ollama_config"]["url"], "http://127.0.0.1:11435");
                assert_eq!(embedding[0]["RAG_EMBEDDING_MODEL"], "qwen3-embedding:4b");
                assert_eq!(embedding[0]["RAG_EMBEDDING_ENGINE"], "ollama");
            } else {
                assert!(connection.is_empty() && embedding.is_empty(), "{connection:?} {embedding:?}");
            }
        }
    }

    /// The chat's connection to the engine sends the engine's cloud pass with every model request, so
    /// the chat's cloud models answer; a server the person added never gets it (one left from an
    /// earlier port is taken away) and keeps its own settings; nothing is written once it is there.
    #[test]
    fn the_chats_connection_to_the_engine_carries_the_cloud_pass() {
        use crate::testing::{respond, FakeServer};
        let pass = "c0".repeat(32);
        let user = "http://10.0.0.5:11434";
        for (configs, expected) in [
            (serde_json::json!({"0": {"prefix_id": ""}, "1": {"prefix_id": "mine"}}),
             Some(serde_json::json!({"0": {"prefix_id": "", "key": pass, "headers": {"X-Earendel-Cloud": pass}}, "1": {"prefix_id": "mine"}}))),
            (serde_json::json!({}), Some(serde_json::json!({"0": {"key": pass, "headers": {"X-Earendel-Cloud": pass}}}))),
            (serde_json::json!({"0": {"headers": {"X-Earendel-Cloud": "old"}}, "1": {"key": pass, "headers": {"X-Earendel-Cloud": pass, "X-Mine": "1"}}}),
             Some(serde_json::json!({"0": {"key": pass, "headers": {"X-Earendel-Cloud": pass}}, "1": {"key": "", "headers": {"X-Mine": "1"}}}))),
            (serde_json::json!({"0": {"key": pass, "headers": {"X-Earendel-Cloud": pass}}}), None),
        ] {
            let saved = format!("{{\"ENABLE_OLLAMA_API\": true, \"OLLAMA_BASE_URLS\": [\"http://127.0.0.1:11435\", \"{user}\"], \"OLLAMA_API_CONFIGS\": {configs}}}");
            let server = FakeServer::start(move |seen, stream| {
                let body = match seen.path.as_str() {
                    "/ollama/config" => saved.clone(),
                    "/api/v1/retrieval/embedding" => "{\"RAG_EMBEDDING_ENGINE\": \"ollama\", \"ollama_config\": {\"url\": \"http://127.0.0.1:11435\", \"key\": \"\"}}".to_string(),
                    _ => "{\"status\": true}".to_string(),
                };
                respond(stream, 200, body.as_bytes());
            });
            let pins = Pins {
                chat_url: server.url.clone(),
                ollama_url: "http://127.0.0.1:11435".into(),
                email: "test".into(),
                password: "test".into(),
                scripts: repo_scripts(),
                profile: Profile::new(32768).unwrap(),
                messages: RefCell::new(vec![]),
                echo: false,
                chat_db: None,
                engine_pass: Some(pass.clone()),
            };
            assert!(pins.ensure_engine_address("t").unwrap());
            let connection: Vec<serde_json::Value> = server.requests().iter().filter(|r| r.path == "/ollama/config/update").map(|r| r.json()).collect();
            match expected {
                None => assert!(connection.is_empty(), "{connection:?}"),
                Some(configs) => {
                    assert_eq!(connection.len(), 1);
                    assert_eq!(connection[0]["OLLAMA_API_CONFIGS"], configs);
                    assert_eq!(connection[0]["OLLAMA_BASE_URLS"], serde_json::json!(["http://127.0.0.1:11435", user]), "the addresses stay");
                }
            }
        }
    }

    /// The bridge goes in as the file is, active and never global: a global action would show a
    /// button under every answer of today's chat.
    #[test]
    fn the_bridge_is_installed_active_and_never_global() {
        use crate::testing::{respond, FakeServer};
        for (answer, toggles) in [
            ("{\"is_active\": false, \"is_global\": true}", vec!["/api/v1/functions/id/earendel_bridge/toggle", "/api/v1/functions/id/earendel_bridge/toggle/global"]),
            ("{\"is_active\": true, \"is_global\": false}", vec![]),
        ] {
            let server = FakeServer::start(move |seen, stream| {
                let body = if seen.method == "GET" { "null".to_string() } else { answer.to_string() };
                respond(stream, if seen.method == "GET" { 404 } else { 200 }, body.as_bytes());
            });
            let pins = Pins {
                chat_url: server.url.clone(),
                ollama_url: "http://127.0.0.1:11435".into(),
                email: "test".into(),
                password: "test".into(),
                scripts: repo_scripts(),
                profile: Profile::new(32768).unwrap(),
                messages: RefCell::new(vec![]),
                echo: false,
                chat_db: None,
                engine_pass: None,
            };
            assert!(pins.ensure_bridge("t").unwrap());
            let paths: Vec<String> = server.requests().iter().filter(|r| r.method == "POST").map(|r| r.path.clone()).collect();
            assert_eq!(paths[0], "/api/v1/functions/create");
            assert_eq!(paths[1..], toggles[..], "{answer}");
            let created = server.requests().iter().find(|r| r.path == "/api/v1/functions/create").unwrap().json();
            assert_eq!(created["id"], "earendel_bridge");
            assert_eq!(created["content"], std::fs::read_to_string(repo_scripts().join("earendel_bridge.py")).unwrap());
        }
    }

    /// A chat container started again by `docker start` (an install without docker-compose.yml)
    /// keeps the OLLAMA_BASE_URL it was created with, Ollama's port once the engine has moved: the
    /// photo filter is installed with the engine's port written into every copy of ENGINE_PORT,
    /// which it puts on the address the chat was given.
    #[test]
    fn the_photo_filter_is_installed_with_the_engines_port() {
        use crate::testing::{respond, FakeServer};
        let server = FakeServer::start(|seen, stream| {
            let body = if seen.method == "GET" { "null".to_string() } else { "{\"is_active\": true, \"is_global\": true}".to_string() };
            respond(stream, if seen.method == "GET" { 404 } else { 200 }, body.as_bytes());
        });
        let pins = Pins {
            chat_url: server.url.clone(),
            ollama_url: "http://127.0.0.1:11435".into(),
            email: "test".into(),
            password: "test".into(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: None,
            engine_pass: None,
        };
        assert!(pins.ensure_vision_filter("t").unwrap());
        let created: Vec<serde_json::Value> = server.requests().iter().filter(|r| r.path == "/api/v1/functions/create").map(|r| r.json()).collect();
        assert_eq!(created.len(), 1, "{:?}", server.requests().iter().map(|r| r.path.clone()).collect::<Vec<_>>());
        let content = created[0]["content"].as_str().unwrap();
        let original = std::fs::read_to_string(repo_scripts().join("see_image_filter.py")).unwrap();
        assert!(original.contains("\nENGINE_PORT = 0\n"));
        assert_eq!(content.matches("\nENGINE_PORT = 11435\n").count(), original.matches("\nENGINE_PORT = 0\n").count());
        assert!(!content.contains("\nENGINE_PORT = 0\n"));
    }

    /// The person added their own Ollama (127.0.0.1:11434) as a second connection of a chat in
    /// Docker, beside the engine (host.docker.internal:11435) that moved because that Ollama holds
    /// 11434: it is local too, but not Earendel's, and is never rewritten. When the engine moves
    /// again only Earendel's entry follows; back on 11434 it follows too and keeps its own settings
    /// (Open WebUI merges the same models from two entries; the person's prefix stays off Arc's).
    #[test]
    fn a_local_ollama_the_person_added_stays() {
        use crate::testing::{respond, FakeServer};
        let user = "http://127.0.0.1:11434";
        for (engine, saved_engine, urls, configs) in [
            (11435, 11435, None, None),
            (11436, 11435, Some(serde_json::json!(["http://host.docker.internal:11436", user])), None),
            (11434, 11435, Some(serde_json::json!(["http://host.docker.internal:11434", user])), Some(serde_json::json!({"0": {"prefix_id": ""}, "1": {"prefix_id": "mine"}}))),
        ] {
            let server = FakeServer::start(move |seen, stream| {
                let body = match seen.path.as_str() {
                    "/ollama/config" => format!("{{\"ENABLE_OLLAMA_API\": true, \"OLLAMA_BASE_URLS\": [\"http://host.docker.internal:{saved_engine}\", \"{user}\"], \"OLLAMA_API_CONFIGS\": {{\"0\": {{\"prefix_id\": \"\"}}, \"1\": {{\"prefix_id\": \"mine\"}}}}}}"),
                    "/api/v1/retrieval/embedding" => format!("{{\"status\": true, \"RAG_EMBEDDING_ENGINE\": \"ollama\", \"RAG_EMBEDDING_MODEL\": \"qwen3-embedding:4b\", \"ollama_config\": {{\"url\": \"http://host.docker.internal:{saved_engine}\", \"key\": \"\"}}}}"),
                    _ => "{\"status\": true}".to_string(),
                };
                respond(stream, 200, body.as_bytes());
            });
            let pins = Pins {
                chat_url: server.url.clone(),
                ollama_url: format!("http://127.0.0.1:{engine}"),
                email: "test".into(),
                password: "test".into(),
                scripts: repo_scripts(),
                profile: Profile::new(32768).unwrap(),
                messages: RefCell::new(vec![]),
                echo: false,
                chat_db: None,
                engine_pass: None,
            };
            assert!(pins.ensure_engine_address("t").unwrap());
            let requests = server.requests();
            let connection: Vec<serde_json::Value> = requests.iter().filter(|r| r.path == "/ollama/config/update").map(|r| r.json()).collect();
            match urls {
                None => assert!(connection.is_empty(), "engine {engine}: {connection:?}"),
                Some(urls) => {
                    assert_eq!(connection.len(), 1, "engine {engine}");
                    assert_eq!(connection[0]["OLLAMA_BASE_URLS"], urls, "engine {engine}");
                    if let Some(configs) = configs {
                        assert_eq!(connection[0]["OLLAMA_API_CONFIGS"], configs, "engine {engine}");
                    }
                }
            }
        }
    }

    /// docker compose recreated the chat with the engine's new port in its environment, and Open
    /// WebUI answers the environment's embedding address when none was saved: it already names the
    /// engine's port and says nothing about the old one. A connection list the person once saved
    /// (on 11434) is still moved to the engine.
    #[test]
    fn a_recreated_container_still_moves_a_saved_connection() {
        use crate::testing::{respond, FakeServer};
        let server = FakeServer::start(|seen, stream| match seen.path.as_str() {
            "/api/v1/retrieval/embedding" => respond(stream, 200, b"{\"RAG_EMBEDDING_ENGINE\": \"ollama\", \"ollama_config\": {\"url\": \"http://host.docker.internal:11435\", \"key\": \"\"}}"),
            "/ollama/config" => respond(stream, 200, b"{\"ENABLE_OLLAMA_API\": true, \"OLLAMA_BASE_URLS\": [\"http://host.docker.internal:11434\"], \"OLLAMA_API_CONFIGS\": {}}"),
            _ => respond(stream, 200, b"{\"status\": true}"),
        });
        let pins = Pins {
            chat_url: server.url.clone(),
            ollama_url: "http://127.0.0.1:11435".into(),
            email: "test".into(),
            password: "test".into(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: None,
            engine_pass: None,
        };
        assert!(pins.ensure_engine_address("t").unwrap());
        let requests = server.requests();
        let connection: Vec<serde_json::Value> = requests.iter().filter(|r| r.path == "/ollama/config/update").map(|r| r.json()).collect();
        assert_eq!(connection.len(), 1);
        assert_eq!(connection[0]["OLLAMA_BASE_URLS"], serde_json::json!(["http://host.docker.internal:11435"]));
        assert!(requests.iter().all(|r| r.path != "/api/v1/retrieval/embedding/update"), "the embedding already names the engine");
    }

    /// The documents' configuration cannot be read: the chat's connection is still moved to the
    /// engine (by 11434, nothing else being known) and the failure is said.
    #[test]
    fn an_unreadable_embedding_still_moves_the_connection() {
        use crate::testing::{respond, FakeServer};
        let server = FakeServer::start(|seen, stream| match seen.path.as_str() {
            "/api/v1/retrieval/embedding" => respond(stream, 500, b"{\"detail\": \"no\"}"),
            "/ollama/config" => respond(stream, 200, b"{\"ENABLE_OLLAMA_API\": true, \"OLLAMA_BASE_URLS\": [\"http://host.docker.internal:11434\"], \"OLLAMA_API_CONFIGS\": {}}"),
            _ => respond(stream, 200, b"{\"status\": true}"),
        });
        let pins = Pins {
            chat_url: server.url.clone(),
            ollama_url: "http://127.0.0.1:11435".into(),
            email: "test".into(),
            password: "test".into(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: None,
            engine_pass: None,
        };
        assert!(!pins.ensure_engine_address("t").unwrap());
        let connection: Vec<serde_json::Value> = server.requests().iter().filter(|r| r.path == "/ollama/config/update").map(|r| r.json()).collect();
        assert_eq!(connection.len(), 1);
        assert_eq!(connection[0]["OLLAMA_BASE_URLS"], serde_json::json!(["http://host.docker.internal:11435"]));
        assert!(pins.messages.borrow().iter().any(|m| m.contains("configurazione dei documenti") || m.contains("documents")), "{:?}", pins.messages.borrow());
    }

    /// Live test final17: Open WebUI's own add_memory made the chat say "Ho memorizzato" and loaded
    /// the documents model again. Setup turns Open WebUI's memories off; Earendel's Memoria remains.
    #[test]
    fn open_webui_s_own_memories_are_turned_off() {
        use crate::testing::{respond, FakeServer};
        for (on, updated) in [(true, true), (false, false)] {
            let server = FakeServer::start(move |seen, stream| {
                let body = match seen.path.as_str() {
                    "/api/v1/auths/admin/config" if seen.method == "GET" => format!("{{\"ENABLE_MEMORIES\": {on}, \"ENABLE_SIGNUP\": false}}"),
                    _ => "{\"ok\": true}".to_string(),
                };
                respond(stream, 200, body.as_bytes());
            });
            let pins = Pins {
                chat_url: server.url.clone(),
                ollama_url: server.url.clone(),
                email: "test".into(),
                password: "test".into(),
                scripts: repo_scripts(),
                profile: Profile::new(32768).unwrap(),
                messages: RefCell::new(vec![]),
                echo: false,
                chat_db: None,
                engine_pass: None,
            };
            assert!(pins.ensure_memories_off("t").unwrap());
            let posts: Vec<serde_json::Value> = server.requests().iter().filter(|r| r.method == "POST" && r.path == "/api/v1/auths/admin/config").map(|r| r.json()).collect();
            if updated {
                assert_eq!(posts.len(), 1);
                assert_eq!(posts[0]["ENABLE_MEMORIES"], false);
                assert_eq!(posts[0]["ENABLE_SIGNUP"], false, "the rest of the settings is kept");
            } else {
                assert!(posts.is_empty());
            }
        }
    }

    /// On a fresh installation the engine advertises both downloaded and pending slots.
    /// A pending role stays selectable, but the default must name a model that can answer.
    #[test]
    fn new_chat_defaults_to_a_ready_model_and_keeps_pending_slots_selectable() {
        use crate::testing::{respond, FakeServer};
        let all = &b"{\"models\": [{\"name\": \"qwen3.5:9b\"}, {\"name\": \"qwen3.8:27b\", \"details\": {\"format\": \"pending\"}}, {\"name\": \"qwen3.6:35b-coding\", \"details\": {\"format\": \"pending\"}}]}"[..];
        let heavy_pending = br#"{"models":[{"name":"qwen3.5:9b"},{"name":"qwen3.8:27b","details":{"format":"gguf"}},{"name":"qwen3.6:35b-coding","details":{"format":"pending"}}]}"#;
        let installed = br#"{"models":[{"name":"qwen3.5:9b"},{"name":"qwen3.8:27b"},{"name":"qwen3.6:35b-coding"}]}"#;
        for (tags, working, default) in [
            (all, Some("qwen3.8:27b"), "qwen3.5:9b"),
            (all, Some("qwen3.5:9b"), "qwen3.5:9b"),
            (all, Some("qwen3.6:35b-coding"), "qwen3.5:9b"),
            (&br#"{"models":[{"name":"qwen3.5:9b","details":{"format":"pending"}},{"name":"qwen3.6:35b-coding","details":{"format":"pending"}}]}"#[..], Some("qwen3.6:35b-coding"), "qwen3.6:35b-coding"),
            (&heavy_pending[..], Some("qwen3.6:35b-coding"), "qwen3.8:27b"),
            (&installed[..], Some("qwen3.8:27b"), "qwen3.8:27b"),
            (&installed[..], Some("qwen3.6:35b-coding"), "qwen3.6:35b-coding"),
            // A working level the engine does not list (an older catalog): the old rule.
            (&b"{\"models\": [{\"name\": \"qwen3.5:9b\"}, {\"name\": \"qwen3.6:35b-coding\"}]}"[..], Some("qwen3.8:27b"), "qwen3.6:35b-coding"),
            (&b"{\"models\": [{\"name\": \"qwen3.5:9b\"}, {\"name\": \"qwen3.6:35b-coding\"}]}"[..], None, "qwen3.6:35b-coding"),
            (&b"{\"models\": [{\"name\": \"qwen3.5:9b\"}, {\"name\": \"qwen3.6:35b-coding\", \"details\": {\"format\": \"pending\"}}]}"[..], None, "qwen3.5:9b"),
            (&b"{\"models\": [{\"name\": \"qwen3.5:9b\"}, {\"name\": \"qwen3.8:27b\"}]}"[..], None, "qwen3.5:9b"),
        ] {
            let menu_has_all_roles = tags == all;
            let tags = tags.to_vec();
            let downloads = working.map(|w| format!("{{\"working\": \"{w}\", \"models\": []}}").into_bytes());
            let server = FakeServer::start(move |seen, stream| {
                let body: Vec<u8> = match seen.path.as_str() {
                    "/api/v1/auths/signin" => b"{\"token\": \"test\"}".to_vec(),
                    "/api/tags" => tags.clone(),
                    "/earendel/downloads" => match &downloads {
                        Some(b) => b.clone(),
                        None => return respond(stream, 404, b"{}"),
                    },
                    "/api/v1/models/all" => b"[]".to_vec(),
                    "/api/v1/models/create" => b"{\"is_active\": true}".to_vec(),
                    _ => b"{\"data\": [], \"RAG_FULL_CONTEXT\": true, \"BYPASS_EMBEDDING_AND_RETRIEVAL\": true}".to_vec(),
                };
                respond(stream, 200, &body);
            });
            let pins = Pins {
                chat_url: server.url.clone(),
                ollama_url: server.url.clone(),
                email: "test".into(),
                password: "test".into(),
                scripts: repo_scripts(),
                profile: Profile::new(32768).unwrap(),
                messages: RefCell::new(vec![]),
                echo: false,
                chat_db: None,
                engine_pass: None,
            };
            pins.main().unwrap();
            let config = server.requests().iter().find(|r| r.path.ends_with("/configs/models")).unwrap().json();
            assert_eq!(config["DEFAULT_MODELS"], default, "working {working:?}");
            if menu_has_all_roles {
                assert_eq!(config["DEFAULT_PINNED_MODELS"], CHAT_MODELS.join(","));
            }
        }
    }

    #[test]
    fn the_native_chat_is_configured_in_its_sqlite_file() {
        use crate::testing::{respond, FakeServer};
        let dir = std::env::temp_dir().join(format!("earendel-pins-sqlite-{}", io::uuid4_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("webui.db");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE config (key TEXT PRIMARY KEY, value JSON NOT NULL, updated_at BIGINT);
             CREATE TABLE \"user\" (id VARCHAR PRIMARY KEY, settings JSON);
             CREATE TABLE model (id TEXT PRIMARY KEY, params TEXT);
             INSERT INTO config VALUES ('memories.enable', 'false', 1), ('memories.background_review.enable', 'true', 1),
                                       ('memories.review_interval_turns', '9', 1);
             INSERT INTO \"user\" VALUES ('a', '{\"ui\": {\"models\": [\"qwen3.5:4b\"]}}'), ('b', NULL);
             INSERT INTO model VALUES ('qwen3.5:9b', '{\"temperature\": 0.6}'), ('qwen3.6:35b-coding', 'not json');",
        )
        .unwrap();
        let saved_choices = ["qwen3.6:35b-coding", "cloud/openai/chosen"];
        for model in saved_choices {
            db.execute("INSERT INTO user (id, settings) VALUES (?1, ?2)",
                       [model, &serde_json::json!({"ui": {"models": [model]}}).to_string()]).unwrap();
        }
        let server = FakeServer::start(|seen, stream| {
            let body: &[u8] = match seen.path.as_str() {
                "/api/v1/auths/signin" => b"{\"token\": \"test\"}",
                "/api/tags" => b"{\"models\": [{\"name\": \"qwen3.5:9b\"}]}",
                "/api/v1/models/all" => b"[]",
                "/api/v1/models/create" => b"{\"is_active\": true}",
                _ => b"{\"data\": [{\"id\": \"qwen3.5:9b\"}], \"RAG_FULL_CONTEXT\": true, \"BYPASS_EMBEDDING_AND_RETRIEVAL\": true}",
            };
            respond(stream, 200, body);
        });
        let pins = Pins {
            chat_url: server.url.clone(),
            ollama_url: server.url.clone(),
            email: "test".into(),
            password: "test".into(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: Some(path.clone()),
            engine_pass: None,
        };
        pins.main().unwrap();
        assert!(pins.messages.borrow().iter().all(|m| !m.starts_with("Non sono riuscito")), "{:?}", pins.messages.borrow());
        // The JSON column has NUMERIC affinity, as in Open WebUI's own file: 5 is stored as an integer.
        let value = |key: &str| -> String {
            db.query_row("SELECT CAST(value AS TEXT) FROM config WHERE key = ?1", [key], |r| r.get(0)).unwrap()
        };
        // Live test final26: this SQL turned Open WebUI's memories back on after ensure_memories_off,
        // and the chat kept «uso Zed» where the Memoria page never looks. One memory: Earendel's.
        assert_eq!(value("memories.enable"), "false");
        assert_eq!(value("memories.background_review.enable"), "false");
        assert_eq!(value("chat.context_compaction.enable"), "false");
        let defaults: serde_json::Value = serde_json::from_str(&value("models.default_params")).unwrap();
        assert_eq!(defaults["num_ctx"], 262144);
        let settings = |id: &str| -> serde_json::Value {
            serde_json::from_str(&db.query_row("SELECT settings FROM \"user\" WHERE id = ?1", [id], |r| r.get::<_, String>(0)).unwrap()).unwrap()
        };
        for model in saved_choices {
            assert_eq!(settings(model)["ui"]["models"], serde_json::json!([model]));
        }
        assert_eq!(settings("a")["memory"], false);
        assert_eq!(settings("b")["memory"], false);
        assert_eq!(settings("a")["ui"]["models"], serde_json::json!(["qwen3.5:9b"]));
        assert_eq!(settings("a")["ui"]["defaultUploadContext"], "full");
        assert_eq!(settings("b")["ui"]["defaultUploadContext"], "full");
        // final26: after a clean reset Open WebUI's own «Novità» (its release notes, in English) met
        // a new Earendel user; Open WebUI shows it while ui.showChangelog is not false.
        assert_eq!(settings("a")["ui"]["showChangelog"], false);
        assert_eq!(settings("b")["ui"]["showChangelog"], false);
        let params = |id: &str| -> serde_json::Value {
            serde_json::from_str(&db.query_row("SELECT params FROM model WHERE id = ?1", [id], |r| r.get::<_, String>(0)).unwrap()).unwrap()
        };
        assert_eq!(params("qwen3.5:9b")["temperature"], 0.6);
        // 256K for every model, chat included (founder decision 2026-10-29, 5a1ebcc1).
        assert_eq!(params("qwen3.5:9b")["num_ctx"], 32768);
        assert_eq!(params("qwen3.6:35b-coding")["num_ctx"], Profile::new(32768).unwrap().num_ctx_for("qwen3.6:35b-coding") as i64);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_chat_database_is_reported_not_created() {
        let missing = std::env::temp_dir().join(format!("earendel-pins-missing-{}/webui.db", io::uuid4_hex()));
        let pins = Pins {
            chat_url: String::new(),
            ollama_url: String::new(),
            email: String::new(),
            password: String::new(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: Some(missing.clone()),
            engine_pass: None,
        };
        pins.disable_chat_memory().unwrap();
        assert_eq!(pins.messages.borrow().as_slice(), ["Non sono riuscito a spegnere la memoria propria della chat."]);
        assert!(!missing.exists());
    }

    /// What the chat kept in Open WebUI's own `memory` table before Earendel's memory was the only
    /// one becomes proposals on the Memoria page, once; Open WebUI's rows stay as they are.
    #[test]
    fn open_webui_memories_move_to_the_memoria_page_as_proposals() {
        let dir = std::env::temp_dir().join(format!("earendel-pins-memories-{}", io::uuid4_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("webui.db");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE memory (id VARCHAR PRIMARY KEY, user_id VARCHAR, content TEXT, updated_at BIGINT, created_at BIGINT, type VARCHAR, path TEXT, meta JSON);
             INSERT INTO memory VALUES ('r1', 'user-a', 'Usa Zed come editor, non VS Code', 1, 1, 'context', NULL, NULL),
                                       ('r2', 'user-b', 'Si chiama Anna', 2, 2, 'context', NULL, NULL);",
        )
        .unwrap();
        let pins = Pins {
            chat_url: String::new(),
            ollama_url: String::new(),
            email: String::new(),
            password: String::new(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: Some(path.clone()),
            engine_pass: None,
        };
        let memory = dir.join("memory");
        pins.import_chat_memories(&memory, 5).unwrap();
        pins.import_chat_memories(&memory, 6).unwrap();
        let profile = |user: &str| earendel_host::personal_memory::load(&memory.join(format!("{}.json", earendel_host::personal_memory::key(user)))).unwrap();
        let a = profile("user-a");
        assert_eq!(a.entries.len(), 1, "imported once");
        assert_eq!((a.entries[0].text.as_str(), a.entries[0].confirmed, a.entries[0].source.as_str()), ("Usa Zed come editor, non VS Code", false, "proposal"));
        assert_eq!(profile("user-b").entries[0].text, "Si chiama Anna");
        let left: i64 = db.query_row("SELECT COUNT(*) FROM memory", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 2, "Open WebUI's rows are never deleted");
        assert!(pins.messages.borrow().is_empty(), "{:?}", pins.messages.borrow());
        // A chat database without the table (a fresh one) imports nothing and says nothing.
        let empty = dir.join("empty.db");
        rusqlite::Connection::open(&empty).unwrap().execute_batch("CREATE TABLE config (key TEXT);").unwrap();
        let pins = Pins { chat_db: Some(empty), ..pins };
        pins.import_chat_memories(&dir.join("other"), 7).unwrap();
        assert!(!dir.join("other").exists());
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn model_body_for_inactive_models_is_bare() {
        let pins = Pins {
            chat_url: String::new(),
            ollama_url: String::new(),
            email: String::new(),
            password: String::new(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: None,
            engine_pass: None,
        };
        let body = pins.model_body(&s("qwen3.5:4b"), false, false);
        assert_eq!(
            py::dumps(&body, true, None),
            "{\"id\": \"qwen3.5:4b\", \"name\": \"qwen3.5:4b\", \"base_model_id\": null, \"meta\": {}, \"params\": {}, \"is_active\": false, \"access_grants\": []}"
        );
        // Arc's own models in «Sul Mac», a cloud one in «Nel cloud» and under its provider, named
        // short, with its provider's icon (the cloud on it: the messages leave the Mac); an inactive
        // one has no group.
        let tag = |body: &Val| py::dumps(&get(&get(body, "meta").unwrap().unwrap(), "tags").unwrap().unwrap_or(Val::Null), true, None);
        assert_eq!(tag(&pins.model_body(&s("qwen3.6:35b-coding"), true, true)), "[{\"name\": \"Sul Mac\"}]");
        let cloud = pins.cloud_model_body("cloud/anthropic/claude-opus-5-5", "Claude Opus 5.5", "anthropic", true);
        assert_eq!(tag(&cloud), "[{\"name\": \"Nel cloud\"}, {\"name\": \"Anthropic\"}]");
        assert_eq!(cloud.get("name").and_then(Val::as_str), Some("Claude Opus 5.5"));
        let image = |body: &Val| get(&get(body, "meta").unwrap().unwrap(), "profile_image_url").unwrap().and_then(|v| v.as_str().map(str::to_string));
        assert_eq!(image(&cloud), Some(earendel_host::provider_icons::icon_data_url("anthropic")));
        assert_eq!(image(&pins.model_body(&s("qwen3.5:9b"), true, true)), Some(earendel_host::provider_icons::icon_data_url("arc")));
        assert!(matches!(cloud.get("is_active"), Some(Val::Bool(true))));
        let plan = pins.cloud_model_body("cloud/chatgpt/gpt-test", "GPT Test", "chatgpt", true);
        assert!(tag(&plan).contains("ChatGPT"), "{}", tag(&plan));
        assert_eq!(plan.get("name").and_then(Val::as_str), Some("GPT Test"));
        for record in [pins.model_body(&s("qwen3.6:35b-coding"), true, true), plan] {
            let meta = record.get("meta").unwrap();
            assert!(matches!(meta.get("capabilities").unwrap().get("code_interpreter"), Some(Val::Bool(false))));
            assert!(matches!(meta.get("builtinTools").unwrap().get("code_interpreter"), Some(Val::Bool(false))));
        }
        // An Arc model has the session search, with or without the file tool.
        let tools = |with_files: bool| {
            let body = pins.model_body(&s("qwen3.5:9b"), true, with_files);
            py::dumps(get(&get(&body, "meta").unwrap().unwrap(), "toolIds").unwrap().as_ref().unwrap(), true, None)
        };
        assert_eq!(tools(true), "[\"write_file\", \"server:mcp:earendel-sessioni\"]");
        assert_eq!(tools(false), "[\"server:mcp:earendel-sessioni\"]");
        // Open WebUI's memory tools (add_memory) stay off on Arc's models: `ricorda` of the same tool
        // server proposes on the Memoria page instead (live test final26).
        let body = pins.model_body(&s("qwen3.5:9b"), true, true);
        let builtin = get(&get(&body, "meta").unwrap().unwrap(), "builtinTools").unwrap().unwrap();
        assert!(matches!(builtin.get("memory"), Some(Val::Bool(false))), "{}", py::dumps(&builtin, true, None));
        assert_eq!(SESSIONS_TOOL_ID, format!("server:mcp:{}", earendel_host::session_search::OPEN_WEBUI_ID));
    }

    /// `test_chat_task_model`: titles, tags and follow-ups run on Light, not on Heavy's only slot;
    /// the rest of the tasks config is sent back as it was.
    #[test]
    fn tasks_run_on_light() {
        use crate::testing::{respond, FakeServer};
        let server = FakeServer::start(|seen, stream| {
            let body: &[u8] = match seen.path.as_str() {
                "/api/v1/tasks/config" => b"{\"TASK_MODEL\": \"\", \"ENABLE_FOLLOW_UP_GENERATION\": true}",
                _ => b"{}",
            };
            respond(stream, 200, body);
        });
        let pins = Pins {
            chat_url: server.url.clone(),
            ollama_url: server.url.clone(),
            email: String::new(),
            password: String::new(),
            scripts: repo_scripts(),
            profile: Profile::new(32768).unwrap(),
            messages: RefCell::new(vec![]),
            echo: false,
            chat_db: None,
            engine_pass: None,
        };
        pins.ensure_titles("t").unwrap();
        let requests = server.requests();
        let sent = requests.iter().find(|r| r.path == "/api/v1/tasks/config/update").unwrap().json();
        assert_eq!(sent["TASK_MODEL"], "qwen3.5:9b");
        assert_eq!(sent["ENABLE_TITLE_GENERATION"], true);
        assert_eq!(sent["ENABLE_RETRIEVAL_QUERY_GENERATION"], false, "the question is the search: no extra generation");
        assert_eq!(sent["ENABLE_FOLLOW_UP_GENERATION"], true);
    }
}
