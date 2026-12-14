//! The chat inside the app: `earendel-host` runs Open WebUI from the app bundle as a supervised
//! child on 127.0.0.1:47322 (the port the task module proxies to, `EARENDEL_CHAT_UPSTREAM`).
//!
//! On when `EARENDEL_OPENWEBUI_DIR` names the bundled Open WebUI (`mac-setup.sh` always sets it;
//! a host started without it, as in tests and harnesses, runs no chat). The child is the bundled
//! Python running `serve.py` from that folder, with SQLite and embedded Chroma in Earendel's
//! Application Support folder. No Docker: the chat in Docker of releases before 0.3.1 left the
//! repository on 2026-11-29 (setup's docker-chats brings an old install's conversations over).
//!
//! The supervisor restarts the child when it exits (backoff from 1 s to 30 s, back to 1 s after a
//! minute of running), appends its output to `open-webui.log` next to the data folder, and
//! stops it with the host: SIGTERM, SIGINT or SIGHUP to the host send SIGTERM to the child's
//! process group and the host then ends as before. A host killed outright leaves the child to its
//! own watchdog (`serve.py` stops when its parent changes); the next host also stops a leftover
//! named in the pid file before it starts a new one.

use std::ffi::OsString;
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The uploads Open WebUI sends to transcription (its default is audio/* and video/webm): there the
/// host's media reader reads a recording or a video (scripts/open_webui_serve.py).
pub const UPLOAD_MEDIA_TYPES: [&str; 5] = ["audio/*", "video/mp4", "video/quicktime", "video/x-m4v", "video/webm"];

/// The launcher inside the bundled folder.
pub const LAUNCHER: &str = "serve.py";
/// Keys copied from Earendel's `.env` (the Docker service read the whole file; Postgres is gone).
pub const ENV_KEYS: [&str; 4] = ["WEBUI_SECRET_KEY", "WEBUI_ADMIN_EMAIL", "WEBUI_ADMIN_PASSWORD", "WEBUI_ADMIN_NAME"];
/// At a start the log becomes `open-webui.log.1` (older runs up to `.5`, see `log_rotation`) when
/// it is larger than this.
pub const LOG_LIMIT: u64 = 10 * 1024 * 1024;

/// What the chat's fetched pages may add to one answer's prompt. Live test final26
/// (docs/measurements/2026-11-final26-web-timing.md) held them to two pages of 4,000 characters, about
/// 7 s of prompt on Heavy, and cut the rest of every page with nothing said (audit 2026-11-29): the
/// fixed size now gives way to the served context. Open WebUI cuts a page at [`CHAT_PAGE_CHARS`]
/// (`WEB_FETCH_MAX_CONTENT_LENGTH`, about ten printed pages); the engine (earendel-engine facade,
/// `limit_pages`) keeps up to [`CHAT_PAGES_PER_ANSWER`] pages of [`chat_page_chars`] each, a quarter
/// of the model's served context in all, and the answer says when a page was cut or not read.
pub const CHAT_PAGE_CHARS: usize = 40_000;
pub const CHAT_PAGES_PER_ANSWER: usize = 5;
/// The chat's tool rounds in one answer are not capped at a small number (founder: a limit that cuts a
/// model doing what was asked is ruled out). The engine ends the tool use when the model goes round in
/// circles (a round of calls already made, or two rounds in a row that bring nothing new: facade.rs
/// `answer_now`); this many rounds is only the guard against a runaway.
pub const CHAT_TOOL_ROUNDS_BACKSTOP: usize = 40;
/// Open WebUI's own stop, above the engine's backstop: the engine's last round (the answer, or the file
/// asked for) always comes before Open WebUI's «Tool-call limit reached» with no text.
pub const CHAT_TOOL_CALL_ITERATIONS: usize = CHAT_TOOL_ROUNDS_BACKSTOP + 8;
/// Characters per token of a fetched page (final26: one 8,000-character page added ≈ 2,560 tokens).
pub const PAGE_CHARS_PER_TOKEN: f64 = 3.1;

/// The characters each fetched page keeps for a model served with `ctx` tokens: the answer's pages
/// take at most a quarter of the context, never more than Open WebUI hands on per page. Light at 32K:
/// about 5,000; a level at 256K: the whole [`CHAT_PAGE_CHARS`].
pub fn chat_page_chars(ctx: u32) -> usize {
    let quarter = ctx as f64 / 4.0 * PAGE_CHARS_PER_TOKEN;
    ((quarter / CHAT_PAGES_PER_ANSWER as f64) as usize).clamp(1_000, CHAT_PAGE_CHARS)
}

/// The model and key Open WebUI sends to the engine's `/v1/audio/*`: the engine serves loopback
/// only and asks for no key (as Ollama's API), Open WebUI needs a value to send.
pub const VOICE_MODEL: &str = "earendel";
pub const VOICE_KEY: &str = "local";
/// The voice Arc speaks with unless the person picks another (the engine's speech server knows
/// them, engine tts.rs `kokoro_voice`): Sara in Italian, Heart in English, after the app's language
/// (prova guidata 2026-11-27: English answers were read with the Italian voice).
pub fn voice_default() -> &'static str {
    crate::language::pick("it", "af_heart")
}
/// Open WebUI's user setting that lets the person interrupt Arc by speaking.
pub const VOICE_INTERRUPTION: &str = "voiceInterruption";

/// What the host needs to run the chat.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub python: PathBuf,
    pub bundle: PathBuf,
    pub data: PathBuf,
    pub env_file: PathBuf,
    pub port: u16,
    pub ollama: String,
    pub search: Search,
    /// Dictation and voice conversation: the speech servers the engine runs (`Resources/voice`).
    pub voice: Voice,
    /// `TOOL_SERVER_CONNECTIONS`: the host's connectors endpoint (`connectors::open_webui_connection`),
    /// `None` when the connectors are off (`EARENDEL_CONNECTORS=off`) or their key could not be made.
    pub connectors: Option<String>,
    /// The host's session search for the chat (`session_search::open_webui_connection`), one more
    /// `TOOL_SERVER_CONNECTIONS` entry; `None` when its key could not be made.
    pub sessions: Option<serde_json::Value>,
    /// The host's tables route for the chat's helpers (tables_route.rs): its URL and the local key.
    pub tables: Option<(String, String)>,
}

/// Which speech servers the app ships beside the chat: `Resources/voice/voice.json`, written by
/// `scripts/bundle-voice.sh` and read by the engine, which serves them as OpenAI's `/v1/audio/*`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Voice {
    /// Transcription: dictation and the voice conversation's listening.
    pub stt: bool,
    /// Speech: Arc's answers read aloud.
    pub tts: bool,
}

pub fn voice_sides(bundle: &Path) -> Voice {
    let manifest = bundle.parent().map(|p| p.join("voice/voice.json"));
    let v: serde_json::Value = manifest.and_then(|m| std::fs::read(m).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let side = |key: &str| v[key]["program"].as_str().is_some_and(|p| !p.is_empty());
    Voice { stt: side("stt"), tts: side("tts") }
}

/// Where Open WebUI's web search goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Search {
    Off,
    /// Open WebUI's "external" engine (`retrieval/web/external.py`): POST `{query, count}` with a
    /// Bearer key, answered by `[{link, title, snippet}]`. The built-in search serves this.
    External { url: String, key: String },
    /// A SearXNG instance the person runs themselves (`/search`, JSON): only when
    /// `EARENDEL_SEARXNG_QUERY_URL` is set explicitly; nothing in Earendel sets it. The default is
    /// the built-in search ([`Search::built_in`]), which needs no SearXNG.
    Searxng { url: String },
}

impl Search {
    /// `EARENDEL_WEB_SEARCH_URL` and `EARENDEL_WEB_SEARCH_KEY` (external) first, then
    /// `EARENDEL_SEARXNG_QUERY_URL`; nothing set means off.
    /// The built-in search on this host (`/earendel/web/search`, branch ai/web-search) when its key
    /// file exists: the same file its `web_search::local_key()` reads or creates (64 hex, 0600).
    /// Once that branch is merged, `local_key()` can replace this read.
    pub fn built_in(key_file: &Path, task_port: u16) -> Search {
        match std::fs::read_to_string(key_file).map(|k| k.trim().to_string()) {
            Ok(key) if key.len() >= 16 => {
                Search::External { url: format!("http://127.0.0.1:{task_port}/earendel/web/search"), key }
            }
            _ => Search::Off,
        }
    }

    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Search {
        match (var("EARENDEL_WEB_SEARCH_URL"), var("EARENDEL_WEB_SEARCH_KEY")) {
            (Some(url), Some(key)) => Search::External { url, key },
            _ => match var("EARENDEL_SEARXNG_QUERY_URL") {
                Some(url) => Search::Searxng { url },
                None => Search::Off,
            },
        }
    }
}

/// Open WebUI's data folder (`EARENDEL_OPENWEBUI_DATA`, else Application Support/Earendel/open-webui)
/// and `.env` (`EARENDEL_OPENWEBUI_ENV_FILE`, else the support folder's), as [`Config::from_env`] runs it.
pub fn files_from_env() -> (PathBuf, PathBuf) {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    // The support folder of this host (an isolated host's own, never the person's: support_dir).
    let support = crate::resident_model::io::support_dir();
    (Config::data_dir(), var("EARENDEL_OPENWEBUI_ENV_FILE").map(PathBuf::from).unwrap_or_else(|| support.join(".env")))
}

impl Config {
    /// `None` when this host runs no chat (no `EARENDEL_OPENWEBUI_DIR`); `Some(Err)` when the
    /// bundle is incomplete.
    /// Open WebUI's data folder: `EARENDEL_OPENWEBUI_DATA`, else `open-webui` in the support folder.
    pub fn data_dir() -> PathBuf {
        let support = crate::resident_model::io::support_dir();
        std::env::var_os("EARENDEL_OPENWEBUI_DATA").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| support.join("open-webui"))
    }

    pub fn from_env() -> Option<Result<Config, String>> {
        let bundle = PathBuf::from(std::env::var_os("EARENDEL_OPENWEBUI_DIR").filter(|v| !v.is_empty())?);
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let support = crate::resident_model::io::support_dir();
        let (data, env_file) = files_from_env();
        let python = match var("EARENDEL_PYTHON") {
            Some(p) => PathBuf::from(p),
            None => return Some(Err("EARENDEL_PYTHON is not set".into())),
        };
        let port = match crate::task_loop::http::upstream() {
            Ok((_, port)) => port,
            Err(e) => return Some(Err(e.msg)),
        };
        let voice_bundle = bundle.clone();
        let config = Config {
            python,
            env_file,
            bundle,
            data,
            port,
            ollama: var("EARENDEL_OLLAMA_URL").unwrap_or_else(earendel_address::url),
            search: match Search::from_vars(&var) {
                Search::Off => {
                    let port = var("EARENDEL_TEST_TASK_LOOP_PORT").and_then(|p| p.parse().ok()).unwrap_or(crate::task_loop::LISTEN.1);
                    Search::built_in(&support.join("web-search-key"), port)
                }
                chosen => chosen,
            },
            voice: voice_sides(&voice_bundle),
            connectors: (var("EARENDEL_CONNECTORS").as_deref() != Some("off"))
                .then(crate::connectors::local_key)
                .flatten()
                .map(|key| crate::connectors::open_webui_connection(crate::connectors::task_port(), key)),
            sessions: crate::session_search::local_key().map(|key| crate::session_search::open_webui_connection(crate::connectors::task_port(), key)),
            tables: crate::web_search::local_key()
                .map(|key| (format!("http://127.0.0.1:{}{}", crate::connectors::task_port(), crate::tables_route::ROUTE), key.to_string())),
        };
        Some(config.check().map(|()| config))
    }

    pub fn site_packages(&self) -> PathBuf {
        self.bundle.join("site-packages")
    }

    fn check(&self) -> Result<(), String> {
        for path in [self.bundle.join(LAUNCHER), self.site_packages().join("open_webui/__init__.py"), self.python.clone()] {
            if !path.is_file() {
                return Err(format!("missing {}", path.display()));
            }
        }
        Ok(())
    }

    pub fn log(&self) -> PathBuf {
        self.data.with_file_name("open-webui.log")
    }

    /// The child's environment: nothing inherited but what a process needs to run.
    pub fn child_env(&self, dotenv: &[(String, String)]) -> Vec<(String, String)> {
        let data = self.data.display().to_string();
        let mut env: Vec<(String, String)> = Vec::new();
        let mut set = |k: &str, v: &str| env.push((k.to_string(), v.to_string()));
        for key in ["HOME", "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL"] {
            if let Ok(value) = std::env::var(key) {
                set(key, &value);
            }
        }
        set("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
        set("PYTHONDONTWRITEBYTECODE", "1");
        set("PYTHONUNBUFFERED", "1");
        // Paths: data and the static copy in Application Support; the bundle is only read.
        set("DATA_DIR", &data);
        set("STATIC_DIR", &format!("{data}/static"));
        set("FRONTEND_BUILD_DIR", &self.site_packages().join("open_webui/frontend").display().to_string());
        set("DATABASE_URL", &format!("sqlite:///{data}/webui.db"));
        set("VECTOR_DB", "chroma");
        set("HF_HOME", &format!("{data}/cache/embedding/models"));
        set("SENTENCE_TRANSFORMERS_HOME", &format!("{data}/cache/embedding/models"));
        set("TIKTOKEN_CACHE_DIR", &format!("{data}/cache/tiktoken"));
        // No download, no update check, no telemetry.
        set("OFFLINE_MODE", "true");
        set("ENABLE_VERSION_UPDATE_CHECK", "false");
        set("SCARF_NO_ANALYTICS", "true");
        set("DO_NOT_TRACK", "true");
        set("ANONYMIZED_TELEMETRY", "false");
        set("ENV", "prod");
        // Models and embeddings through the local engine.
        set("OLLAMA_BASE_URL", &self.ollama);
        set("RAG_EMBEDDING_ENGINE", "ollama");
        set("RAG_EMBEDDING_MODEL", "qwen3-embedding:4b");
        set("RAG_OLLAMA_BASE_URL", &self.ollama);
        set("RAG_EMBEDDING_MODEL_AUTO_UPDATE", "false");
        // An attachment's text goes into the system message (Open WebUI's default is the last
        // user message): it stays at the start of every turn's prompt, so the engine reuses it.
        set("RAG_SYSTEM_CONTEXT", "true");
        // Open WebUI's own memories stay off: Earendel's Memoria keeps what the person says.
        set("ENABLE_MEMORIES", "false");
        set("ENABLE_OPENAI_API", "false");
        // A browser reaches the chat only from the chat's own page (served by the host); Open
        // WebUI's default would allow every origin.
        let port = crate::connectors::task_port();
        set("CORS_ALLOW_ORIGIN", &format!("http://127.0.0.1:{port};http://localhost:{port}"));
        set("WEBUI_NAME", "Earendel");
        set("WEBUI_AUTH", "true");
        set("DEFAULT_MODELS", "qwen3.5:9b");
        set("ENABLE_EVALUATION_ARENA_MODELS", "false");
        // No links or uploads to openwebui.com.
        set("ENABLE_COMMUNITY_SHARING", "false");
        // Dictation and voice conversation: Open WebUI's "openai" engines on the model engine's
        // `/v1/audio/*` (earendel_engine::voice), which starts each speech server when it is first
        // needed. The audio goes as recorded: no ffmpeg here, the engine decodes it with afconvert.
        // A side the app does not ship is hidden rather than failing.
        let audio = format!("{}/v1", self.ollama.trim_end_matches('/'));
        if self.voice.stt {
            set("AUDIO_STT_ENGINE", "openai");
            set("AUDIO_STT_OPENAI_API_BASE_URL", &audio);
            set("AUDIO_STT_OPENAI_API_KEY", VOICE_KEY);
            set("AUDIO_STT_MODEL", VOICE_MODEL);
        } else {
            set("USER_PERMISSIONS_CHAT_STT", "false");
            set("USER_PERMISSIONS_CHAT_CALL", "false");
        }
        if self.voice.tts {
            set("AUDIO_TTS_ENGINE", "openai");
            set("AUDIO_TTS_OPENAI_API_BASE_URL", &audio);
            set("AUDIO_TTS_OPENAI_API_KEY", VOICE_KEY);
            set("AUDIO_TTS_MODEL", VOICE_MODEL);
            set("AUDIO_TTS_VOICE", voice_default());
        } else {
            set("USER_PERMISSIONS_CHAT_TTS", "false");
            set("USER_PERMISSIONS_CHAT_CALL", "false");
        }
        if self.voice.stt || self.voice.tts {
            set("BYPASS_PYDUB_PREPROCESSING", "true");
        }
        if self.voice.stt && self.voice.tts {
            // Speaking over Arc stops it (Open WebUI's default keeps talking): every user's
            // default, which their own setting overrides.
            set("DEFAULT_INTERFACE_SETTINGS", &serde_json::json!({VOICE_INTERRUPTION: true}).to_string());
        }
        // Attached tables are carded and queried by the host (tables_route.rs), never embedded.
        if let Some((url, key)) = &self.tables {
            set(crate::tables_route::URL_ENV, url);
            set(crate::tables_route::KEY_ENV, key);
            // Attached recordings, videos and scans are read by the host too (media_route.rs), on
            // the same port with the same key.
            set(crate::media_route::URL_ENV, &url.replace(crate::tables_route::ROUTE, crate::media_route::ROUTE));
            set(crate::media_route::KEY_ENV, key);
        }
        if self.reads_media() {
            // An uploaded video goes the way of an uploaded recording (Open WebUI's default list is
            // audio/* and video/webm), to the host's reader above.
            set("AUDIO_STT_SUPPORTED_CONTENT_TYPES", &UPLOAD_MEDIA_TYPES.join(","));
        }
        // Memoria (personal_memory.rs): the chat's filter adds its saved profile to the system message.
        set(crate::personal_memory::ENV, &crate::personal_memory::dir().display().to_string());
        // Impostazioni › Chat: Arc's tone and time zone, read by the filter at each request.
        if let Some(path) = crate::arc_settings::path() {
            set(crate::arc_settings::ENV, &path.display().to_string());
        }
        // The connectors not usable yet, so the chat says how to turn on the one a question names.
        set(crate::connectors::CHAT_STATE_ENV, &crate::connectors::chat_state_path(&crate::connectors::support_dir()).display().to_string());
        // The connectors the person turns on in the app reach the chat through one MCP server on the
        // task module; it lists nothing until a service is connected (connectors.rs).
        let servers = self.tool_servers();
        if !servers.is_empty() {
            set("TOOL_SERVER_CONNECTIONS", &serde_json::Value::Array(servers).to_string());
        }
        // Open WebUI's default is 256 tool calls per answer (S4 row 43: a chat looped until stopped). The
        // loop is now caught where it happens (the engine's answer_now); this is only Open WebUI's backstop.
        set("CHAT_RESPONSE_MAX_TOOL_CALL_ITERATIONS", &CHAT_TOOL_CALL_ITERATIONS.to_string());
        match &self.search {
            Search::Off => set("ENABLE_WEB_SEARCH", "false"),
            Search::External { url, key } => {
                set("WEB_SEARCH_ENGINE", "external");
                set("EXTERNAL_WEB_SEARCH_URL", url);
                set("EXTERNAL_WEB_SEARCH_API_KEY", key);
            }
            Search::Searxng { url } => {
                set("WEB_SEARCH_ENGINE", "searxng");
                set("SEARXNG_QUERY_URL", url);
                set("SEARXNG_LANGUAGE", "it");
            }
        }
        if self.search != Search::Off {
            set("ENABLE_WEB_SEARCH", "true");
            set("BYPASS_WEB_SEARCH_WEB_LOADER", "true");
            set("BYPASS_WEB_SEARCH_EMBEDDING_AND_RETRIEVAL", "true");
            // fetch_url returns the whole page otherwise: the chat keeps its own page size.
            set("WEB_FETCH_MAX_CONTENT_LENGTH", &CHAT_PAGE_CHARS.to_string());
        }
        for (key, value) in dotenv {
            if ENV_KEYS.contains(&key.as_str()) {
                set(key, value);
            }
        }
        env
    }

    /// Earendel's tool servers for the chat: the connectors' and the session search's
    /// (session_search.rs), one list.
    pub fn tool_servers(&self) -> Vec<serde_json::Value> {
        let mut servers: Vec<serde_json::Value> =
            self.connectors.as_deref().and_then(|c| serde_json::from_str::<Vec<serde_json::Value>>(c).ok()).unwrap_or_default();
        servers.extend(self.sessions.iter().cloned());
        servers
    }

    /// Uploaded recordings and videos reach a reader: the host's (media_route.rs) or the voice's.
    fn reads_media(&self) -> bool {
        self.tables.is_some() || self.voice.stt
    }

    /// The settings above that Open WebUI also saves in its database, where a saved value wins
    /// over the environment: written into an existing `webui.db` before the chat starts, so a chat
    /// created by an earlier version follows them too. `Ok(false)` when there is no such database
    /// (a new chat takes them from the environment).
    pub fn pin_saved_settings(&self) -> Result<bool, String> {
        let path = self.data.join("webui.db");
        if !path.is_file() {
            return Ok(false);
        }
        let db = rusqlite::Connection::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        db.busy_timeout(Duration::from_secs(30)).map_err(|e| e.to_string())?;
        let columns: Vec<String> = db
            .prepare("SELECT name FROM pragma_table_info('config')")
            .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
            .map_err(|e| e.to_string())?;
        if !["key", "value", "updated_at"].iter().all(|c| columns.iter().any(|n| n == c)) {
            return Ok(false);
        }
        let mut values = vec![
            ("ui.enable_community_sharing", serde_json::json!(false)),
            ("web.fetch.max_content_length", serde_json::json!(CHAT_PAGE_CHARS)),
        ];
        let audio = format!("{}/v1", self.ollama.trim_end_matches('/'));
        // The engine's address (earendel-address): it moves off 11434 when another program holds
        // that port, and a saved address would keep the chat on the old one. Only Earendel's entry
        // follows the engine (earendel_address::follow): the one on the port the chat was last given
        // (the saved embedding address, which only Earendel writes); with none known, the one on
        // 11434, else the first local one. A server the person added stays, a local Ollama on
        // 127.0.0.1:11434 included.
        let engine = self.ollama.trim_end_matches('/').to_string();
        let saved_json = |key: &str| -> Option<serde_json::Value> {
            db.query_row("SELECT value FROM config WHERE key = ?1", [key], |r| r.get::<_, String>(0)).ok().and_then(|t| serde_json::from_str(&t).ok())
        };
        let previous = saved_json("rag.ollama.base_url").and_then(|u| u.as_str().and_then(earendel_address::local_port));
        let mut urls: Vec<serde_json::Value> = saved_json("ollama.base_urls").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        let texts: Vec<&str> = urls.iter().map(|u| u.as_str().unwrap_or("")).collect();
        let port = earendel_address::local_port(&engine).unwrap_or_else(earendel_address::port);
        match earendel_address::follow(&texts, port, previous) {
            earendel_address::Follow::Keep => {}
            earendel_address::Follow::Replace(i) => urls[i] = serde_json::json!(engine),
            earendel_address::Follow::Add => urls.push(serde_json::json!(engine)),
        }
        values.push(("ollama.base_urls", serde_json::Value::Array(urls)));
        values.push(("rag.ollama.base_url", serde_json::json!(engine)));
        if self.reads_media() {
            // Saved as `[]` at a chat's first start, it hid every video from the reader (live H-022).
            values.push(("audio.stt.supported_content_types", serde_json::json!(UPLOAD_MEDIA_TYPES)));
        }
        if self.voice.stt {
            values.push(("audio.stt.engine", serde_json::json!("openai")));
            values.push(("audio.stt.openai.api_base_url", serde_json::json!(audio)));
            values.push(("audio.stt.openai.api_key", serde_json::json!(VOICE_KEY)));
            values.push(("audio.stt.model", serde_json::json!(VOICE_MODEL)));
        }
        if self.voice.tts {
            values.push(("audio.tts.engine", serde_json::json!("openai")));
            values.push(("audio.tts.openai.api_base_url", serde_json::json!(audio)));
            values.push(("audio.tts.openai.api_key", serde_json::json!(VOICE_KEY)));
            values.push(("audio.tts.model", serde_json::json!(VOICE_MODEL)));
            values.push(("audio.tts.voice", serde_json::json!(voice_default())));
        }
        // Open WebUI seeds `tool_server.connections` from the environment only into a new database
        // (LEARNINGS 2026-11-01): Earendel's servers are merged into what is saved, the person's own
        // servers stay where they are, an Earendel server is replaced, never doubled.
        let saved: Option<String> = db.query_row("SELECT value FROM config WHERE key = 'tool_server.connections'", [], |r| r.get(0)).ok();
        let saved_list = saved.as_deref().and_then(|t| serde_json::from_str::<Vec<serde_json::Value>>(t).ok());
        if saved.is_none() || saved_list.is_some() {
            let ours = [crate::connectors::OPEN_WEBUI_ID, crate::session_search::OPEN_WEBUI_ID];
            let mut servers: Vec<serde_json::Value> =
                saved_list.unwrap_or_default().into_iter().filter(|s| !s["info"]["id"].as_str().is_some_and(|id| ours.contains(&id))).collect();
            servers.extend(self.tool_servers());
            values.push(("tool_server.connections", serde_json::Value::Array(servers)));
        }
        if self.voice.stt && self.voice.tts {
            // Merged into what is saved: other defaults stay, a saved choice is kept.
            let saved: Option<String> = db.query_row("SELECT value FROM config WHERE key = 'ui.default_interface_settings'", [], |r| r.get(0)).ok();
            let mut ui = saved.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).filter(|v| v.is_object()).unwrap_or_else(|| serde_json::json!({}));
            if ui.get(VOICE_INTERRUPTION).is_none() {
                ui[VOICE_INTERRUPTION] = serde_json::json!(true);
                values.push(("ui.default_interface_settings", ui));
            }
        }
        for (key, value) in values {
            db.execute(
                "INSERT INTO config (key, value, updated_at) VALUES (?1, ?2, strftime('%s', 'now')) \
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![key, value.to_string()],
            )
            .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(true)
    }

    /// The supervised command.
    pub fn spec(&self) -> Result<Spec, String> {
        let text = std::fs::read_to_string(&self.env_file).map_err(|e| format!("{}: {e}", self.env_file.display()))?;
        let dotenv = parse_dotenv(&text);
        if !dotenv.iter().any(|(k, v)| k == "WEBUI_SECRET_KEY" && !v.is_empty()) {
            return Err(format!("{}: WEBUI_SECRET_KEY missing", self.env_file.display()));
        }
        Ok(Spec {
            program: self.python.clone(),
            args: vec![
                "-I".into(),
                "-B".into(),
                self.bundle.join(LAUNCHER).into(),
                self.site_packages().into(),
                "--port".into(),
                self.port.to_string().into(),
            ],
            env: self.child_env(&dotenv),
            cwd: self.data.clone(),
            log: self.log(),
            pid_file: self.data.join("open-webui.pid"),
            port: self.port,
            backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(30),
            healthy_after: Duration::from_secs(60),
            port_wait: Duration::from_secs(30),
        })
    }
}

/// `KEY=value` lines as `mac-setup.sh` writes them (and the Swift window reads them).
pub fn parse_dotenv(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.to_string()))
        .collect()
}

/// One supervised program.
#[derive(Debug, Clone)]
pub struct Spec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub log: PathBuf,
    pub pid_file: PathBuf,
    pub port: u16,
    pub backoff: Duration,
    pub max_backoff: Duration,
    pub healthy_after: Duration,
    pub port_wait: Duration,
}

#[derive(Default)]
struct State {
    stopping: bool,
    pid: Option<i32>,
    starts: u32,
    /// Why the chat is not started: another program holds its port.
    foreign: Option<String>,
}

pub struct Supervisor {
    state: Mutex<State>,
    changed: Condvar,
    port: u16,
}

/// Who listens on the chat's port.
#[derive(Debug, Clone, PartialEq)]
pub enum Owner {
    Nobody,
    /// Every listener is in the chat's process group (the supervised child's pid).
    Ours,
    /// Some other program (pid 0 when `lsof` cannot name it).
    Other { pid: i32, name: String },
}

fn process_field(pid: i32, field: &str) -> String {
    earendel_child::command("/bin/ps")
        .args(["-ww", "-p", &pid.to_string(), "-o", field])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn is_leftover(spec: &Spec, pid: i32) -> bool {
    if pid <= 1 || unsafe { libc::getpgid(pid) } != pid { return false; }
    let exe = process_field(pid, "comm=");
    let args = spec.args.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ");
    let command = process_field(pid, "command=");
    // A framework Python can exec Python.app, changing argv[0]; its script and every argument must match.
    let same_program = !exe.is_empty() && (Path::new(&exe) == spec.program ||
        std::fs::canonicalize(&exe).ok().is_some_and(|path| Some(path) == std::fs::canonicalize(&spec.program).ok()));
    let framework_python = exe.ends_with("/Python.app/Contents/MacOS/Python") &&
        spec.program.file_name().is_some_and(|n| n.to_string_lossy().starts_with("python"));
    (same_program || framework_python) &&
        (command == format!("{} {args}", spec.program.display()) || command == format!("{exe} {args}"))
}

/// The owner of `port`'s listening sockets: `group` is the chat's process group, `None` when no
/// chat runs (then any listener is another program's).
pub fn owner(port: u16, group: Option<i32>) -> Owner {
    let listeners = || {
        earendel_child::command("/usr/sbin/lsof")
            .args(["-nP", "-t", &format!("-iTCP:{port}"), "-sTCP:LISTEN"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().filter_map(|p| p.parse().ok()).collect())
            .unwrap_or_default()
    };
    owner_from(listeners, || port_in_use(port), group, Duration::from_millis(300))
}

/// [`owner`] from what lists the listeners and what says the port answers. The two are asked one
/// after the other: a chat that starts to listen between them answers on the port while the list
/// is still empty (first start of 89a50780, 2026-11-26: «held by a program I cannot see (pid 0)»
/// was Earendel's own chat, and the setup stopped). The list is asked again before anything is
/// called a program that cannot be seen.
pub fn owner_from(mut listeners: impl FnMut() -> Vec<i32>, in_use: impl Fn() -> bool, group: Option<i32>, pause: Duration) -> Owner {
    let mut pids = listeners();
    if pids.is_empty() {
        if !in_use() {
            return Owner::Nobody;
        }
        for _ in 0..3 {
            std::thread::sleep(pause);
            pids = listeners();
            if !pids.is_empty() {
                break;
            }
        }
        if pids.is_empty() {
            return if in_use() { Owner::Other { pid: 0, name: crate::language::tr("un programma che non vedo").into() } } else { Owner::Nobody };
        }
    }
    for pid in pids {
        let pgid = unsafe { libc::getpgid(pid) };
        if group.is_none() || pgid < 0 || Some(pgid) != group {
            let exe = process_field(pid, "comm=");
            let name = exe.rsplit('/').next().unwrap_or("").to_string();
            return Owner::Other { pid, name: if name.is_empty() { crate::language::tr("un programma").into() } else { name } };
        }
    }
    Owner::Ours
}

/// What the person reads when another program holds the chat's port.
pub fn refusal(port: u16, owner: &Owner) -> Option<String> {
    match owner {
        Owner::Other { pid: 0, .. } => Some(crate::language::trf!(
            "Nel Terminale esegui «sudo lsof -nP -iTCP:{} -sTCP:LISTEN» per identificare il programma che occupa la porta, poi chiudilo e riapri Earendel.", port
        )),
        Owner::Other { pid, name } if name != "com.docker.backend" => Some(crate::language::trf!(
            "Chiudi {} (pid {}) per liberare la porta {} della chat, poi riapri Earendel.", name, pid, port
        )),
        Owner::Other { pid, name } => Some(crate::language::trf!(
            "Libera la porta {} della chat in Docker Desktop ({} pid {}, controlla il contenitore earendel-open-webui), poi riapri Earendel.",
            port,
            name,
            pid
        )),
        _ => None,
    }
}

fn kill_group(pid: i32, signal: i32) {
    // EPERM for a group that holds only zombies is not an error here (LEARNINGS 2026-10-27).
    unsafe {
        libc::killpg(pid, signal);
    }
}

fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

fn port_in_use(port: u16) -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(200)).is_ok()
}

fn note(log: &Path, text: &str) {
    if let Ok(mut file) = crate::log_rotation::open_append(log) {
        let _ = writeln!(file, "[earendel-host] {text}");
    }
}

/// A pid file left by a host that did not stop its child: stop that child, never another program.
fn clear_leftover(spec: &Spec) {
    let Some(pid) = std::fs::read_to_string(&spec.pid_file).ok().and_then(|t| t.trim().parse::<i32>().ok()) else {
        return;
    };
    let _ = std::fs::remove_file(&spec.pid_file);
    stop_leftover(spec, pid);
}

fn stop_leftover(spec: &Spec, pid: i32) -> bool {
    if !is_leftover(spec, pid) {
        return false;
    }
    note(&spec.log, &format!("stopping the chat left by an earlier start (pid {pid})"));
    kill_group(pid, libc::SIGTERM);
    let deadline = Instant::now() + Duration::from_secs(10);
    while alive(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    if is_leftover(spec, pid) {
        kill_group(pid, libc::SIGKILL);
    }
    true
}

fn rotate(log: &Path) {
    crate::log_rotation::rotate_if_larger(log, LOG_LIMIT, crate::log_rotation::KEEP, crate::log_rotation::BUDGET);
}

impl Supervisor {
    /// Start supervising `spec` on a thread of its own.
    pub fn start(spec: Spec) -> Arc<Supervisor> {
        let supervisor = Arc::new(Supervisor { state: Mutex::new(State::default()), changed: Condvar::new(), port: spec.port });
        let worker = supervisor.clone();
        std::thread::Builder::new()
            .name("chat-server".into())
            .spawn(move || worker.run(spec))
            .expect("chat supervisor thread");
        supervisor
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sleep `delay` unless a stop comes first; true when stopping.
    fn pause(&self, delay: Duration) -> bool {
        let guard = self.lock();
        let (guard, _) = self.changed.wait_timeout_while(guard, delay, |s| !s.stopping).unwrap_or_else(|e| e.into_inner());
        guard.stopping
    }

    fn run(&self, spec: Spec) {
        if let Some(parent) = spec.log.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::create_dir_all(&spec.cwd);
        clear_leftover(&spec);
        let mut delay = spec.backoff;
        loop {
            let waited = Instant::now();
            while port_in_use(spec.port) && waited.elapsed() < spec.port_wait {
                if self.pause(Duration::from_millis(250)) {
                    return;
                }
            }
            if self.lock().stopping {
                return;
            }
            // Still taken: never start onto a port another program holds (the old Docker chat has
            // restart: unless-stopped on 47322); a leftover chat of ours is stopped instead.
            if port_in_use(spec.port) {
                let held = owner(spec.port, None);
                if let Owner::Other { pid, .. } = &held {
                    if stop_leftover(&spec, *pid) {
                        continue;
                    }
                }
                if let Some(message) = refusal(spec.port, &held) {
                    let changed = self.lock().foreign.as_ref() != Some(&message);
                    if changed {
                        note(&spec.log, &message);
                        self.lock().foreign = Some(message);
                    }
                    if self.pause(Duration::from_secs(1)) {
                        return;
                    }
                    continue;
                }
            }
            self.lock().foreign = None;
            rotate(&spec.log);
            let log = crate::log_rotation::open_append(&spec.log);
            let spawned = log.and_then(|out| {
                let err = out.try_clone()?;
                let mut command = earendel_child::command(&spec.program);
                command.args(&spec.args).env_clear().envs(spec.env.iter().map(|(k, v)| (k, v)));
                command.current_dir(&spec.cwd).stdin(Stdio::null()).stdout(out).stderr(err);
                std::os::unix::process::CommandExt::process_group(&mut command, 0);
                command.spawn()
            });
            let began = Instant::now();
            let outcome = match spawned {
                Ok(mut child) => {
                    let pid = child.id() as i32;
                    {
                        let mut state = self.lock();
                        state.pid = Some(pid);
                        state.starts += 1;
                        self.changed.notify_all();
                        if state.stopping {
                            kill_group(pid, libc::SIGTERM);
                        }
                    }
                    let _ = std::fs::write(&spec.pid_file, format!("{pid}\n"));
                    note(&spec.log, &format!("started the chat on port {} (pid {pid})", spec.port));
                    let status = child.wait();
                    let _ = std::fs::remove_file(&spec.pid_file);
                    let mut state = self.lock();
                    state.pid = None;
                    self.changed.notify_all();
                    if state.stopping {
                        return;
                    }
                    format!("the chat ended ({})", status.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string()))
                }
                Err(error) => format!("the chat did not start: {error}"),
            };
            if began.elapsed() >= spec.healthy_after {
                delay = spec.backoff;
            }
            note(&spec.log, &format!("{outcome}; starting it again in {} s", delay.as_secs_f64()));
            if self.pause(delay) {
                return;
            }
            delay = (delay * 2).min(spec.max_backoff);
        }
    }

    /// The running child's pid.
    pub fn pid(&self) -> Option<i32> {
        self.lock().pid
    }

    /// Why the chat is not running: another program holds its port.
    pub fn foreign(&self) -> Option<String> {
        self.lock().foreign.clone()
    }

    /// Whether the proxy may use the chat port now: `Some(message)` when another program holds
    /// it. Asked at most every two seconds (`lsof`).
    pub fn upstream_refusal(&self) -> Option<String> {
        static CACHE: Mutex<Option<(Instant, Option<String>)>> = Mutex::new(None);
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, answer)) = cache.as_ref() {
            if at.elapsed() < Duration::from_secs(2) {
                return answer.clone();
            }
        }
        let answer = self.foreign().or_else(|| refusal(self.port, &owner(self.port, self.pid())));
        *cache = Some((Instant::now(), answer.clone()));
        answer
    }

    /// How many times the child was started.
    pub fn starts(&self) -> u32 {
        self.lock().starts
    }

    /// Wait until the child has been started `count` times (tests, diagnostics).
    pub fn wait_starts(&self, count: u32, timeout: Duration) -> bool {
        let guard = self.lock();
        let (guard, _) = self.changed.wait_timeout_while(guard, timeout, |s| s.starts < count).unwrap_or_else(|e| e.into_inner());
        guard.starts >= count
    }

    /// No more restarts; SIGTERM to the child's group. Does not wait.
    pub fn signal_stop(&self) -> Option<i32> {
        let mut state = self.lock();
        state.stopping = true;
        self.changed.notify_all();
        if let Some(pid) = state.pid {
            kill_group(pid, libc::SIGTERM);
        }
        state.pid
    }

    /// `signal_stop`, then wait up to `grace` for the child to end, then SIGKILL. True when it ended.
    pub fn stop(&self, grace: Duration) -> bool {
        let Some(pid) = self.signal_stop() else { return true };
        let guard = self.lock();
        let (guard, _) = self.changed.wait_timeout_while(guard, grace, |s| s.pid.is_some()).unwrap_or_else(|e| e.into_inner());
        if guard.pid.is_none() {
            return true;
        }
        drop(guard);
        kill_group(pid, libc::SIGKILL);
        let guard = self.lock();
        let (guard, _) =
            self.changed.wait_timeout_while(guard, Duration::from_secs(5), |s| s.pid.is_some()).unwrap_or_else(|e| e.into_inner());
        guard.pid.is_none()
    }
}

static SIGNALLED: AtomicI32 = AtomicI32::new(0);

extern "C" fn remember(signal: libc::c_int) {
    SIGNALLED.store(signal, Ordering::SeqCst);
}

/// SIGTERM, SIGINT and SIGHUP stop the child, then end the host the way the signal would have.
/// The host releases its port at once: the child finishes on its own (uvicorn's graceful stop).
pub fn stop_with_host(supervisor: Arc<Supervisor>) {
    on_host_signals(Some(supervisor));
}

static SIGNALS_INSTALLED: std::sync::Once = std::sync::Once::new();

/// SIGTERM, SIGINT and SIGHUP (Quit through the app watch among them) end the job's sandboxed runs
/// (their process groups, whatever carries their markers, their host files: audit 2026-11-29, a Quit
/// during a job left its processes running), stop the chat's child when this host runs it, then end
/// the host the way the signal would have. Installed once, with or without the chat.
pub fn on_host_signals(supervisor: Option<Arc<Supervisor>>) {
    let mut first = false;
    SIGNALS_INSTALLED.call_once(|| first = true);
    if !first {
        return;
    }
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        unsafe {
            libc::signal(signal, remember as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
    }
    std::thread::Builder::new()
        .name("chat-server-signals".into())
        .spawn(move || loop {
            let signal = SIGNALLED.load(Ordering::SeqCst);
            if signal != 0 {
                earendel_sandbox::live::end_all();
                // A delivered page's own server started for «Open» ends with the host.
                crate::task_loop::artifacts::stop_live(false);
                if let Some(supervisor) = &supervisor {
                    supervisor.signal_stop();
                }
                unsafe {
                    libc::signal(signal, libc::SIG_DFL);
                    libc::raise(signal);
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        })
        .expect("chat signal thread");
}

/// This host runs the chat (`EARENDEL_OPENWEBUI_DIR`): it then shows Open WebUI's name next to
/// Earendel's instead of "earendel" alone (`task_loop::view::shown_name_for`).
pub fn native() -> bool {
    std::env::var_os("EARENDEL_OPENWEBUI_DIR").is_some_and(|v| !v.is_empty())
}

static RUNNING: OnceLock<Arc<Supervisor>> = OnceLock::new();

/// The proxy's check before it talks to the chat port: `Some(message)` when this host runs the
/// chat and another program holds the port. `None` when this host runs no chat.
pub fn upstream_refusal() -> Option<String> {
    RUNNING.get()?.upstream_refusal()
}

/// `.env`'s first-run account as `mac-setup.sh`'s `write_env` makes it (0.5 ran that script before the
/// host; 0.6's shell starts the host itself, so on a new Mac nothing wrote it and Open WebUI never
/// started: no prompts, skills, knowledge or Workspace models, rc.8 2026-12-08). Written once, private
/// from creation; an existing file is kept as it is. `name`: the account's name (its email's slug).
pub fn first_run_env(path: &std::path::Path, name: &str) -> Result<bool, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if path.exists() {
        return Ok(false);
    }
    let hex = |bytes: usize| -> Result<String, String> {
        let mut buf = vec![0u8; bytes];
        let mut f = std::fs::File::open("/dev/urandom").map_err(|e| format!("/dev/urandom: {e}"))?;
        std::io::Read::read_exact(&mut f, &mut buf).map_err(|e| format!("/dev/urandom: {e}"))?;
        Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
    };
    let slug: String = name.to_lowercase().chars().filter(|c| c.is_ascii_lowercase()).collect();
    let slug = if slug.is_empty() { "utente".to_string() } else { slug };
    let name = if name.trim().is_empty() { slug.clone() } else { name.trim().to_string() };
    let text = format!(
        "POSTGRES_PASSWORD={}\nWEBUI_SECRET_KEY={}\nWEBUI_ADMIN_EMAIL={slug}@earendel.local\nWEBUI_ADMIN_PASSWORD={}\nWEBUI_ADMIN_NAME={name}\n",
        hex(24)?,
        hex(32)?,
        hex(18)?
    );
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let pending = path.with_extension(format!("pending-{}", std::process::id()));
    let written = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&pending).and_then(|mut f| f.write_all(text.as_bytes()));
    if let Err(e) = written.and_then(|_| std::fs::rename(&pending, path)) {
        let _ = std::fs::remove_file(&pending);
        return Err(format!("{}: {e}", path.display()));
    }
    Ok(true)
}

/// Called by the host's `main_with`: start the chat when this host owns it.
pub fn start_from_env() -> Option<Arc<Supervisor>> {
    let config = match Config::from_env()? {
        Ok(config) => config,
        Err(message) => {
            eprintln!("chat server: {message}");
            return None;
        }
    };
    let name = std::env::var("USER").unwrap_or_default();
    if let Err(message) = first_run_env(&config.env_file, &name) {
        eprintln!("chat server: {message}");
    }
    let spec = match config.spec() {
        Ok(spec) => spec,
        Err(message) => {
            eprintln!("chat server: {message}");
            return None;
        }
    };
    if let Err(message) = config.pin_saved_settings() {
        note(&config.log(), &format!("the chat's saved settings were not updated: {message}"));
    }
    let supervisor = Supervisor::start(spec);
    let _ = RUNNING.set(supervisor.clone());
    stop_with_host(supervisor.clone());
    pin_when_ready(&config);
    Some(supervisor)
}

/// The longest wait for the chat to answer before its pinning is given up for this start.
const PIN_WAIT: Duration = Duration::from_secs(300);

/// `earendel-setup pin-chat-models` once the chat answers, as `mac-setup.sh`'s `pin_chat_models`
/// ran it at every start of 0.5: the bridge the new chat's knowledge search and tools go through,
/// the picture and context filters, the file tool, the retrieval settings. 0.6.0's shell starts the
/// host itself (`shell_setup`), so that step no longer ran and an install made fresh had none of
/// them («Manca il ponte tra la nuova chat e Open WebUI.»). Nothing when the setup program is not
/// beside this host or `.env` names no account; its outcome goes to the chat's log.
fn pin_when_ready(config: &Config) {
    let Some(setup) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("earendel-setup"))).filter(|p| p.is_file()) else {
        return;
    };
    if crate::resident_model::io::test_isolation() && crate::resident_model::io::in_real_support(&config.env_file) {
        return;
    }
    let dotenv = std::fs::read_to_string(&config.env_file).map(|t| parse_dotenv(&t)).unwrap_or_default();
    let value = |key: &str| dotenv.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_default();
    let (email, password) = (value("WEBUI_ADMIN_EMAIL"), value("WEBUI_ADMIN_PASSWORD"));
    if email.is_empty() || password.is_empty() {
        return;
    }
    let (log, port, host) = (config.log(), config.port, crate::task_loop::app::listen_port());
    let (database, env_file) = (config.data.join("webui.db"), config.env_file.clone());
    std::thread::spawn(move || {
        let began = Instant::now();
        // The engine's port is read again on each try: it is written when the engine listens.
        while !ready_to_pin(port, host, earendel_address::port()) {
            if began.elapsed() > PIN_WAIT {
                note(&log, "the chat or the engine did not answer in time: the chat's bridge and filters were not pinned");
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        let ran = earendel_child::command(&setup)
            .arg("pin-chat-models")
            .env("CHAT_URL", format!("http://127.0.0.1:{host}"))
            .env("EARENDEL_EMAIL", email)
            .env("EARENDEL_PASSWORD", password)
            .env("EARENDEL_CHAT_DB", database)
            .env("EARENDEL_CHAT_ENV", env_file)
            .stdin(Stdio::null())
            .output();
        let outcome = match ran {
            Ok(out) => {
                let said = String::from_utf8_lossy(&out.stderr);
                let said = said.trim();
                format!("pinned the chat's bridge and filters ({}){}{}", out.status, if said.is_empty() { "" } else { ": " }, said)
            }
            Err(e) => format!("the chat's bridge and filters were not pinned: {e}"),
        };
        note(&log, &outcome);
    });
}

/// Whether the pinning can run: the chat answers, the host listens, and the engine lists its models
/// (`pin-chat-models` reads `/api/tags` first and fails on an engine that is not listening yet).
fn ready_to_pin(chat: u16, host: u16, engine: u16) -> bool {
    answers(chat, "/health") && port_in_use(host) && answers(engine, "/api/tags")
}

/// Whether the chat on `port` answers `path` with 200.
fn answers(port: u16, path: &str) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(500)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    if stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").as_bytes()).is_err() {
        return false;
    }
    let mut head = [0u8; 16];
    let n = std::io::Read::read(&mut stream, &mut head).unwrap_or(0);
    head[..n].starts_with(b"HTTP/1.1 200") || head[..n].starts_with(b"HTTP/1.0 200")
}

#[cfg(test)]
mod tests;
