use super::*;
use std::process::Command;
use std::time::SystemTime;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        // Tests run in parallel and macOS's clock ticks in microseconds: a counter keeps names apart.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("earendel-chat-server-{}-{n}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Temp(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(temp: &Path, search: Search) -> Config {
    Config {
        python: PathBuf::from("/usr/bin/true"),
        bundle: temp.join("open-webui"),
        data: temp.join("support/open-webui"),
        env_file: temp.join("support/.env"),
        port: 47322,
        ollama: "http://127.0.0.1:11434".into(),
        search,
        voice: Voice::default(),
        connectors: None,
        sessions: None,
        tables: None,
    }
}

#[test]
fn the_chat_is_told_where_the_host_reads_tables() {
    let temp = std::env::temp_dir().join(format!("earendel-chat-tables-{}", std::process::id()));
    let off = config(&temp, Search::Off).child_env(&[]);
    assert_eq!(get(&off, crate::tables_route::URL_ENV), None);
    let on = Config { tables: Some(("http://127.0.0.1:47321/earendel/tables".into(), "k".repeat(64))), ..config(&temp, Search::Off) }.child_env(&[]);
    assert_eq!(get(&on, crate::tables_route::URL_ENV), Some("http://127.0.0.1:47321/earendel/tables"));
    assert_eq!(get(&on, crate::tables_route::KEY_ENV).map(str::len), Some(64));
    // Recordings, videos and scans: the host's media route, same port and key.
    assert_eq!(get(&on, crate::media_route::URL_ENV), Some("http://127.0.0.1:47321/earendel/media"));
    assert_eq!(get(&on, crate::media_route::KEY_ENV), get(&on, crate::tables_route::KEY_ENV));
    assert_eq!(get(&off, crate::media_route::URL_ENV), None);
}

fn get<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
    env.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// A shell script as the supervised program; a free port so no wait.
fn shell(temp: &Path, script: &str) -> Spec {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    Spec {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        env: vec![("ONLY".into(), "this".into())],
        cwd: temp.to_path_buf(),
        log: temp.join("chat.log"),
        pid_file: temp.join("chat.pid"),
        port,
        backoff: Duration::from_millis(10),
        max_backoff: Duration::from_millis(40),
        healthy_after: Duration::from_secs(60),
        port_wait: Duration::from_secs(5),
    }
}

fn gone(pid: i32, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    !alive(pid)
}

fn read_pid(path: &Path, within: Duration) -> i32 {
    let deadline = Instant::now() + within;
    loop {
        if let Some(pid) = std::fs::read_to_string(path).ok().and_then(|t| t.trim().parse().ok()) {
            return pid;
        }
        assert!(Instant::now() < deadline, "no pid in {}", path.display());
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_chat_keeps_its_data_in_sqlite_and_chroma_under_application_support() {
    let temp = Temp::new();
    let env = config(&temp.0, Search::Off).child_env(&[]);
    let data = temp.0.join("support/open-webui").display().to_string();
    assert_eq!(get(&env, "DATA_DIR"), Some(data.as_str()));
    assert_eq!(get(&env, "DATABASE_URL"), Some(format!("sqlite:///{data}/webui.db").as_str()));
    assert_eq!(get(&env, "VECTOR_DB"), Some("chroma"));
    assert_eq!(get(&env, "STATIC_DIR"), Some(format!("{data}/static").as_str()));
    let frontend = temp.0.join("open-webui/site-packages/open_webui/frontend").display().to_string();
    assert_eq!(get(&env, "FRONTEND_BUILD_DIR"), Some(frontend.as_str()));
    assert!(env.iter().all(|(k, v)| !k.starts_with("QDRANT") && !v.contains("postgres")), "{env:?}");
}

#[test]
fn the_chat_downloads_nothing_and_uses_the_local_engine() {
    let temp = Temp::new();
    let env = config(&temp.0, Search::Off).child_env(&[]);
    assert_eq!(get(&env, "OFFLINE_MODE"), Some("true"));
    assert_eq!(get(&env, "ENABLE_VERSION_UPDATE_CHECK"), Some("false"));
    assert_eq!(get(&env, "RAG_EMBEDDING_MODEL_AUTO_UPDATE"), Some("false"));
    assert_eq!(get(&env, "OLLAMA_BASE_URL"), Some("http://127.0.0.1:11434"));
    assert_eq!(get(&env, "RAG_EMBEDDING_ENGINE"), Some("ollama"));
    assert_eq!(get(&env, "RAG_OLLAMA_BASE_URL"), Some("http://127.0.0.1:11434"));
    assert_eq!(get(&env, "RAG_EMBEDDING_MODEL"), Some("qwen3-embedding:4b"));
    assert_eq!(get(&env, "ENABLE_OPENAI_API"), Some("false"));
    // Browsers reach the chat only from its own page: a page on another loopback port does not.
    assert_eq!(get(&env, "CORS_ALLOW_ORIGIN"), Some(format!("http://127.0.0.1:{0};http://localhost:{0}", crate::task_loop::LISTEN.1).as_str()));
}

/// Open WebUI puts an attachment's text into the last user message by default, so at every new
/// question the document moves: the earlier question loses it and the engine rereads it all.
/// In the system message it stays at the start of the prompt, the same at every turn.
#[test]
fn attached_documents_stay_in_the_system_message() {
    let temp = Temp::new();
    let env = config(&temp.0, Search::Off).child_env(&[]);
    assert_eq!(get(&env, "RAG_SYSTEM_CONTEXT"), Some("true"));
}

/// S4 row 43 (2026-10-29): Open WebUI's default of 256 tool calls per answer let a chat loop until
/// stopped, and the fix capped every answer at 6, which also cut a model doing what was asked (live
/// 2026-11-29: research used the rounds, the PDF asked for never came). The engine catches the loop
/// now (facade.rs answer_now); Open WebUI's stop sits above the engine's backstop.
#[test]
fn open_webui_s_tool_stop_sits_above_the_engine_s_backstop() {
    let temp = Temp::new();
    let env = config(&temp.0, Search::Off).child_env(&[]);
    let stop: usize = get(&env, "CHAT_RESPONSE_MAX_TOOL_CALL_ITERATIONS").unwrap().parse().unwrap();
    assert_eq!(stop, CHAT_TOOL_CALL_ITERATIONS);
    assert!(stop > CHAT_TOOL_ROUNDS_BACKSTOP + 1, "{stop}");
}

#[test]
fn web_search_goes_to_the_built_in_search_searxng_or_nowhere() {
    let temp = Temp::new();
    let off = config(&temp.0, Search::Off).child_env(&[]);
    assert_eq!(get(&off, "ENABLE_WEB_SEARCH"), Some("false"));
    assert_eq!(get(&off, "WEB_SEARCH_ENGINE"), None);
    let url = "http://127.0.0.1:47321/earendel/web/search".to_string();
    let external = config(&temp.0, Search::External { url: url.clone(), key: "k".into() }).child_env(&[]);
    assert_eq!(get(&external, "ENABLE_WEB_SEARCH"), Some("true"));
    assert_eq!(get(&external, "WEB_SEARCH_ENGINE"), Some("external"));
    assert_eq!(get(&external, "EXTERNAL_WEB_SEARCH_URL"), Some(url.as_str()));
    assert_eq!(get(&external, "EXTERNAL_WEB_SEARCH_API_KEY"), Some("k"));
    assert_eq!(get(&external, "BYPASS_WEB_SEARCH_EMBEDDING_AND_RETRIEVAL"), Some("true"));
    let searxng = config(&temp.0, Search::Searxng { url: "http://127.0.0.1:8888/search".into() }).child_env(&[]);
    assert_eq!(get(&searxng, "WEB_SEARCH_ENGINE"), Some("searxng"));
    assert_eq!(get(&searxng, "SEARXNG_QUERY_URL"), Some("http://127.0.0.1:8888/search"));
    assert_eq!(get(&searxng, "BYPASS_WEB_SEARCH_WEB_LOADER"), Some("true"));
}

#[test]
fn the_connectors_reach_the_chat_as_one_mcp_server_only_when_on() {
    let temp = Temp::new();
    let off = config(&temp.0, Search::Off).child_env(&[]);
    assert_eq!(get(&off, "TOOL_SERVER_CONNECTIONS"), None);
    let connection = crate::connectors::open_webui_connection(47321, "0123456789abcdef0123456789abcdef");
    let on = Config { connectors: Some(connection.clone()), ..config(&temp.0, Search::Off) }.child_env(&[]);
    assert_eq!(get(&on, "TOOL_SERVER_CONNECTIONS"), Some(connection.as_str()));
    // The session search is one more server beside them, and stays when the connectors are off.
    let sessions = crate::session_search::open_webui_connection(47321, "fedcba9876543210fedcba9876543210");
    let both = Config { connectors: Some(connection.clone()), sessions: Some(sessions.clone()), ..config(&temp.0, Search::Off) }.child_env(&[]);
    let listed: serde_json::Value = serde_json::from_str(get(&both, "TOOL_SERVER_CONNECTIONS").unwrap()).unwrap();
    let ids: Vec<&str> = listed.as_array().unwrap().iter().map(|s| s["info"]["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [crate::connectors::OPEN_WEBUI_ID, crate::session_search::OPEN_WEBUI_ID]);
    let alone = Config { sessions: Some(sessions.clone()), ..config(&temp.0, Search::Off) }.child_env(&[]);
    assert_eq!(get(&alone, "TOOL_SERVER_CONNECTIONS"), Some(serde_json::json!([sessions]).to_string().as_str()));
}

#[test]
fn the_search_settings_prefer_the_built_in_search() {
    let vars = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    };
    assert_eq!(Search::from_vars(vars(&[])), Search::Off);
    assert_eq!(Search::from_vars(vars(&[("EARENDEL_SEARXNG_QUERY_URL", "s")])), Search::Searxng { url: "s".into() });
    // A URL without its key is not enough for the external engine.
    assert_eq!(Search::from_vars(vars(&[("EARENDEL_WEB_SEARCH_URL", "u"), ("EARENDEL_SEARXNG_QUERY_URL", "s")])),
        Search::Searxng { url: "s".into() });
    assert_eq!(Search::from_vars(vars(&[("EARENDEL_WEB_SEARCH_URL", "u"), ("EARENDEL_WEB_SEARCH_KEY", "k"), ("EARENDEL_SEARXNG_QUERY_URL", "s")])),
        Search::External { url: "u".into(), key: "k".into() });
}

#[test]
fn only_the_account_and_secret_come_from_the_env_file() {
    let dotenv = parse_dotenv("POSTGRES_PASSWORD=pg\nWEBUI_SECRET_KEY=s=1\n# note\n\nWEBUI_ADMIN_EMAIL=a@earendel.local\nOTHER=x\n");
    assert_eq!(dotenv[1], ("WEBUI_SECRET_KEY".into(), "s=1".into()));
    let temp = Temp::new();
    let env = config(&temp.0, Search::Off).child_env(&dotenv);
    assert_eq!(get(&env, "WEBUI_SECRET_KEY"), Some("s=1"));
    assert_eq!(get(&env, "WEBUI_ADMIN_EMAIL"), Some("a@earendel.local"));
    assert_eq!(get(&env, "POSTGRES_PASSWORD"), None);
    assert_eq!(get(&env, "OTHER"), None);
}

#[test]
fn a_spec_needs_the_secret() {
    let temp = Temp::new();
    let config = config(&temp.0, Search::Off);
    std::fs::create_dir_all(config.env_file.parent().unwrap()).unwrap();
    std::fs::write(&config.env_file, "WEBUI_ADMIN_EMAIL=a\n").unwrap();
    assert!(config.spec().unwrap_err().contains("WEBUI_SECRET_KEY"));
    std::fs::write(&config.env_file, "WEBUI_SECRET_KEY=k\n").unwrap();
    let spec = config.spec().unwrap();
    assert_eq!(spec.program, PathBuf::from("/usr/bin/true"));
    assert_eq!(spec.args[0..2], ["-I".into(), "-B".into()] as [OsString; 2]);
    assert_eq!(spec.args[2], OsString::from(temp.0.join("open-webui/serve.py")));
    assert_eq!(spec.args[4..], ["--port".into(), "47322".into()] as [OsString; 2]);
    assert_eq!(spec.log, temp.0.join("support/open-webui.log"));
}

#[test]
fn an_incomplete_bundle_is_refused() {
    let temp = Temp::new();
    let config = config(&temp.0, Search::Off);
    assert!(config.check().unwrap_err().contains("serve.py"));
    std::fs::create_dir_all(config.site_packages().join("open_webui")).unwrap();
    std::fs::write(config.bundle.join("serve.py"), "").unwrap();
    assert!(config.check().unwrap_err().contains("open_webui/__init__.py"));
    std::fs::write(config.site_packages().join("open_webui/__init__.py"), "").unwrap();
    assert_eq!(config.check(), Ok(()));
}

#[test]
fn a_crashing_chat_is_started_again_and_logged() {
    let temp = Temp::new();
    let runs = temp.0.join("runs");
    let spec = shell(&temp.0, &format!("echo \"run $ONLY $HOME\" >> '{}'; echo out-line; exit 3", runs.display()));
    let log = spec.log.clone();
    let supervisor = Supervisor::start(spec);
    assert!(supervisor.wait_starts(3, Duration::from_secs(20)), "starts: {}", supervisor.starts());
    assert!(supervisor.stop(Duration::from_secs(5)));
    let text = std::fs::read_to_string(&runs).unwrap();
    // Only the given environment reaches the child.
    assert!(text.lines().all(|line| line == "run this "), "{text}");
    let log = std::fs::read_to_string(log).unwrap();
    assert!(log.contains("out-line"), "{log}");
    assert!(log.contains("[earendel-host] the chat ended (exit status: 3); starting it again"), "{log}");
}

#[test]
fn stopping_ends_the_chat_and_its_children_and_no_restart_follows() {
    let temp = Temp::new();
    let inner = temp.0.join("inner.pid");
    let spec = shell(&temp.0, &format!("sleep 300 & echo $! > '{}'; wait", inner.display()));
    let pid_file = spec.pid_file.clone();
    let supervisor = Supervisor::start(spec);
    assert!(supervisor.wait_starts(1, Duration::from_secs(10)));
    let child = supervisor.pid().unwrap();
    let grandchild = read_pid(&inner, Duration::from_secs(10));
    assert_eq!(read_pid(&pid_file, Duration::from_secs(5)), child);
    assert!(supervisor.stop(Duration::from_secs(5)));
    assert!(gone(child, Duration::from_secs(5)));
    assert!(gone(grandchild, Duration::from_secs(5)), "the group was not stopped");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(supervisor.starts(), 1);
    assert!(!pid_file.exists());
}

#[test]
fn a_leftover_named_in_the_pid_file_is_stopped_first_and_nothing_else() {
    let temp = Temp::new();
    let mut spec = shell(&temp.0, "sleep 300; :");
    spec.args.push(temp.0.join("serve.py").into());
    let mut leftover = Command::new(&spec.program);
    leftover.args(&spec.args);
    std::os::unix::process::CommandExt::process_group(&mut leftover, 0);
    let mut leftover = leftover.spawn().unwrap();
    let leftover_pid = leftover.id();
    // Reaped at once, as launchd reaps a real leftover (an unreaped zombie would look alive).
    let (ended, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || ended.send(leftover.wait().unwrap()).unwrap());
    // Even the same interpreter with the same launcher appearing in a different argument is foreign.
    let mut foreign = Command::new(&spec.program);
    foreign.args(["-c", "sleep 301; :"]).arg(temp.0.join("serve.py"));
    std::os::unix::process::CommandExt::process_group(&mut foreign, 0);
    let mut stranger = foreign.spawn().unwrap();
    std::fs::write(&spec.pid_file, format!("{leftover_pid}\n")).unwrap();
    let supervisor = Supervisor::start(spec.clone());
    assert!(supervisor.wait_starts(1, Duration::from_secs(20)));
    assert!(done.recv_timeout(Duration::from_secs(5)).is_ok(), "the leftover was not stopped");
    // A pid file naming another program never stops it.
    assert!(supervisor.stop(Duration::from_secs(5)));
    std::fs::write(&spec.pid_file, format!("{}\n", stranger.id())).unwrap();
    let log = spec.log.clone();
    let second = Supervisor::start(spec);
    assert!(second.wait_starts(1, Duration::from_secs(20)), "{}", std::fs::read_to_string(&log).unwrap_or_default());
    assert!(second.stop(Duration::from_secs(5)));
    assert!(stranger.try_wait().unwrap().is_none(), "an unrelated process was stopped");
    kill_group(stranger.id() as i32, libc::SIGTERM);
    let _ = stranger.wait();
}

#[test]
fn an_orphan_still_listening_without_a_pidfile_is_replaced_even_if_it_ignores_term() {
    let temp = Temp::new();
    let mut spec = shell(&temp.0, "");
    spec.program = "/usr/bin/python3".into();
    let script = temp.0.join("serve.py");
    std::fs::write(&script, "import os, signal, socket, sys, time\nif os.getenv('STALE'): signal.signal(signal.SIGTERM, signal.SIG_IGN)\ns = socket.socket()\ns.bind(('127.0.0.1', int(sys.argv[1])))\ns.listen()\ntime.sleep(75)\n").unwrap();
    spec.args = vec![script.into(), spec.port.to_string().into()];
    spec.port_wait = Duration::from_millis(50);
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args).env("STALE", "1");
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().unwrap();
    let start = Instant::now();
    while !port_in_use(spec.port) && start.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let ready = port_in_use(spec.port);
    let supervisor = Supervisor::start(spec);
    let replaced = ready && supervisor.wait_starts(1, Duration::from_secs(40));
    let _ = child.kill();
    let _ = child.wait();
    assert!(supervisor.stop(Duration::from_secs(5)));
    assert!(replaced, "the orphan was still on the chat port");
}

#[test]
fn the_chat_waits_for_its_port_to_be_free() {
    let temp = Temp::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut spec = shell(&temp.0, "sleep 300");
    spec.port = listener.local_addr().unwrap().port();
    let supervisor = Supervisor::start(spec);
    assert!(!supervisor.wait_starts(1, Duration::from_millis(700)), "started while the port was taken");
    drop(listener);
    assert!(supervisor.wait_starts(1, Duration::from_secs(10)));
    assert!(supervisor.stop(Duration::from_secs(5)));
}

#[test]
fn the_native_chat_shows_both_names_and_docker_keeps_its_rewrite() {
    use crate::task_loop::view;
    let config = br#"{"name": "Earendel (Open WebUI)", "version": "0.11.4"}"#;
    let native: serde_json::Value = serde_json::from_slice(&view::shown_name_for(config, true)).unwrap();
    assert_eq!(native["name"], "Earendel · Open WebUI");
    assert_eq!(native["version"], "0.11.4");
    let docker: serde_json::Value = serde_json::from_slice(&view::shown_name_for(config, false)).unwrap();
    assert_eq!(docker["name"], "earendel");
    assert_eq!(view::shown_name_for(b"not json", true), b"not json");
    assert_eq!(view::shown_title(b"<head><title>Open WebUI</title>", true), b"<head><title>Earendel \xc2\xb7 Open WebUI</title>".to_vec());
    assert_eq!(view::shown_title(b"<head><title>Open WebUI</title>", false), b"<head><title>earendel</title>".to_vec());
}

#[test]
fn the_native_chat_is_named_earendel_with_open_webui() {
    let temp = Temp::new();
    let env = config(&temp.0, Search::Off).child_env(&[]);
    // Open WebUI appends " (Open WebUI)": "Earendel (Open WebUI)" in its manifest and mails.
    assert_eq!(get(&env, "WEBUI_NAME"), Some("Earendel"));
}

#[test]
fn the_built_in_search_is_used_when_its_key_file_exists() {
    let temp = Temp::new();
    let file = temp.0.join("web-search-key");
    assert_eq!(Search::built_in(&file, 47321), Search::Off);
    std::fs::write(&file, "short\n").unwrap();
    assert_eq!(Search::built_in(&file, 47321), Search::Off);
    let key = "0123456789abcdef".repeat(4);
    std::fs::write(&file, format!("{key}\n")).unwrap();
    assert_eq!(Search::built_in(&file, 47321),
        Search::External { url: "http://127.0.0.1:47321/earendel/web/search".into(), key });
}


#[test]
fn community_sharing_is_off() {
    let temp = Temp::new();
    let env = config(&temp.0, Search::Off).child_env(&[]);
    assert_eq!(get(&env, "ENABLE_COMMUNITY_SHARING"), Some("false"));
}

#[test]
fn voice_goes_to_the_engines_audio_api_or_is_hidden() {
    let temp = Temp::new();
    let both = Config { voice: Voice { stt: true, tts: true }, ..config(&temp.0, Search::Off) }.child_env(&[]);
    let audio = format!("{}/v1", config(&temp.0, Search::Off).ollama.trim_end_matches('/'));
    assert_eq!(get(&both, "AUDIO_STT_ENGINE"), Some("openai"));
    assert_eq!(get(&both, "AUDIO_STT_OPENAI_API_BASE_URL"), Some(audio.as_str()));
    assert_eq!(get(&both, "AUDIO_TTS_ENGINE"), Some("openai"));
    assert_eq!(get(&both, "AUDIO_TTS_OPENAI_API_BASE_URL"), Some(audio.as_str()));
    let ui: serde_json::Value = serde_json::from_str(get(&both, "DEFAULT_INTERFACE_SETTINGS").unwrap()).unwrap();
    assert_eq!(ui["voiceInterruption"], true, "speaking over Arc stops it");
    // No ffmpeg in the bundle: the audio goes on as recorded, the engine decodes it.
    assert_eq!(get(&both, "BYPASS_PYDUB_PREPROCESSING"), Some("true"));
    assert_eq!(get(&both, "AUDIO_STT_SUPPORTED_CONTENT_TYPES"), Some("audio/*,video/mp4,video/quicktime,video/x-m4v,video/webm"), "a video upload is read like a recording");
    for hidden in ["USER_PERMISSIONS_CHAT_STT", "USER_PERMISSIONS_CHAT_TTS", "USER_PERMISSIONS_CHAT_CALL"] {
        assert_eq!(get(&both, hidden), None, "{hidden}");
    }
    // Listening without a voice: dictation stays, the conversation and read-aloud are hidden.
    let stt = Config { voice: Voice { stt: true, tts: false }, ..config(&temp.0, Search::Off) }.child_env(&[]);
    assert_eq!(get(&stt, "USER_PERMISSIONS_CHAT_STT"), None);
    assert_eq!(get(&stt, "USER_PERMISSIONS_CHAT_TTS"), Some("false"));
    assert_eq!(get(&stt, "USER_PERMISSIONS_CHAT_CALL"), Some("false"));
    assert_eq!(get(&stt, "DEFAULT_INTERFACE_SETTINGS"), None);
    let none = config(&temp.0, Search::Off).child_env(&[]);
    assert_eq!(get(&none, "AUDIO_STT_ENGINE"), None);
    assert_eq!(get(&none, "USER_PERMISSIONS_CHAT_STT"), Some("false"));
    assert_eq!(get(&none, "BYPASS_PYDUB_PREPROCESSING"), None);
}

#[test]
fn the_bundled_voice_is_found_beside_the_chat() {
    let temp = Temp::new();
    let bundle = temp.0.join("Resources/open-webui");
    std::fs::create_dir_all(&bundle).unwrap();
    assert_eq!(voice_sides(&bundle), Voice::default());
    std::fs::create_dir_all(temp.0.join("Resources/voice")).unwrap();
    std::fs::write(temp.0.join("Resources/voice/voice.json"), b"not json").unwrap();
    assert_eq!(voice_sides(&bundle), Voice::default(), "an unreadable manifest ships no voice");
    std::fs::write(temp.0.join("Resources/voice/voice.json"), br#"{"stt": {"program": "bin/whisper-server"}}"#).unwrap();
    assert_eq!(voice_sides(&bundle), Voice { stt: true, tts: false });
}

fn chat_db(path: &Path) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch("CREATE TABLE config (key TEXT PRIMARY KEY, value JSON NOT NULL, updated_at BIGINT);").unwrap();
    db
}

fn saved(db: &rusqlite::Connection, key: &str) -> Option<String> {
    db.query_row("SELECT value FROM config WHERE key = ?1", [key], |r| r.get(0)).ok()
}

/// Open WebUI reads a saved value before the environment: a chat created earlier keeps
/// community sharing on and its old speech engine (faster-whisper "base") unless its database
/// says otherwise.
#[test]
fn saved_settings_follow_the_environment_in_an_existing_chat() {
    let temp = Temp::new();
    let cfg = Config { voice: Voice { stt: true, tts: true }, ..config(&temp.0, Search::Off) };
    std::fs::create_dir_all(&cfg.data).unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(false), "no database yet: the environment applies");
    let db = chat_db(&cfg.data.join("webui.db"));
    db.execute("INSERT INTO config (key, value, updated_at) VALUES ('ui.enable_community_sharing', 'true', 1), ('audio.stt.engine', '\"\"', 1), ('audio.tts.engine', '\"\"', 1), ('memories.enable', 'true', 1)", []).unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    assert_eq!(saved(&db, "ui.enable_community_sharing").as_deref(), Some("false"));
    assert_eq!(saved(&db, "audio.stt.engine").as_deref(), Some("\"openai\""));
    assert_eq!(saved(&db, "audio.tts.engine").as_deref(), Some("\"openai\""));
    let audio = format!("{}/v1", cfg.ollama.trim_end_matches('/'));
    assert_eq!(saved(&db, "audio.stt.openai.api_base_url"), Some(serde_json::to_string(&audio).unwrap()));
    assert_eq!(saved(&db, "audio.tts.openai.api_base_url"), Some(serde_json::to_string(&audio).unwrap()));
    assert_eq!(saved(&db, "memories.enable").as_deref(), Some("true"), "other settings are left alone");
    let ui: serde_json::Value = serde_json::from_str(&saved(&db, "ui.default_interface_settings").unwrap()).unwrap();
    assert_eq!(ui["voiceInterruption"], true);
}

/// The engine moved off 11434 (Ollama holds it, earendel-address): a chat created earlier saved the
/// engine's old address, and a saved value wins over the environment, so the chat would keep asking
/// Ollama. Earendel's loopback entry follows the engine; a server the person added stays.
#[test]
fn the_saved_engine_address_follows_the_engine() {
    let temp = Temp::new();
    let cfg = Config { ollama: "http://127.0.0.1:11435".into(), ..config(&temp.0, Search::Off) };
    std::fs::create_dir_all(&cfg.data).unwrap();
    let db = chat_db(&cfg.data.join("webui.db"));
    db.execute("INSERT INTO config (key, value, updated_at) VALUES \
                ('ollama.base_urls', '[\"http://127.0.0.1:11434\", \"http://10.0.0.5:11434\"]', 1), \
                ('rag.ollama.base_url', '\"http://localhost:11434\"', 1)", []).unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    assert_eq!(saved(&db, "ollama.base_urls").as_deref(), Some(r#"["http://127.0.0.1:11435","http://10.0.0.5:11434"]"#));
    assert_eq!(saved(&db, "rag.ollama.base_url").as_deref(), Some(r#""http://127.0.0.1:11435""#));
    // Nothing saved, or no loopback entry: the engine's address is there.
    db.execute("DELETE FROM config", []).unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    assert_eq!(saved(&db, "ollama.base_urls").as_deref(), Some(r#"["http://127.0.0.1:11435"]"#));
    db.execute("UPDATE config SET value = '[\"http://10.0.0.5:11434\"]' WHERE key = 'ollama.base_urls'", []).unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    assert_eq!(saved(&db, "ollama.base_urls").as_deref(), Some(r#"["http://10.0.0.5:11434","http://127.0.0.1:11435"]"#));
}

/// The person added their own Ollama (127.0.0.1:11434) beside the engine, which moved to 11435
/// because that Ollama holds 11434: it is a local address too, but not Earendel's, and stays at
/// every start. When the engine moves again, only Earendel's entry follows; when it is back on
/// 11434, where the person's entry points, Earendel's entry follows too and keeps its own settings
/// (Open WebUI merges the same models from two entries; the person's prefix stays off Arc's).
#[test]
fn a_local_ollama_the_person_added_stays() {
    let temp = Temp::new();
    let at = |port: u16| Config { ollama: format!("http://127.0.0.1:{port}"), ..config(&temp.0, Search::Off) };
    std::fs::create_dir_all(&at(11435).data).unwrap();
    let db = chat_db(&at(11435).data.join("webui.db"));
    db.execute("INSERT INTO config (key, value, updated_at) VALUES \
                ('ollama.base_urls', '[\"http://127.0.0.1:11435\", \"http://127.0.0.1:11434\"]', 1), \
                ('ollama.api_configs', '{\"0\": {\"prefix_id\": \"\"}, \"1\": {\"prefix_id\": \"mine\"}}', 1), \
                ('rag.ollama.base_url', '\"http://127.0.0.1:11435\"', 1)", []).unwrap();
    assert_eq!(at(11435).pin_saved_settings(), Ok(true));
    assert_eq!(saved(&db, "ollama.base_urls").as_deref(), Some(r#"["http://127.0.0.1:11435","http://127.0.0.1:11434"]"#));
    assert_eq!(at(11436).pin_saved_settings(), Ok(true));
    assert_eq!(saved(&db, "ollama.base_urls").as_deref(), Some(r#"["http://127.0.0.1:11436","http://127.0.0.1:11434"]"#));
    assert_eq!(saved(&db, "rag.ollama.base_url").as_deref(), Some(r#""http://127.0.0.1:11436""#));
    assert_eq!(at(11434).pin_saved_settings(), Ok(true));
    assert_eq!(saved(&db, "ollama.base_urls").as_deref(), Some(r#"["http://127.0.0.1:11434","http://127.0.0.1:11434"]"#));
    assert_eq!(saved(&db, "ollama.api_configs").as_deref(), Some(r#"{"0": {"prefix_id": ""}, "1": {"prefix_id": "mine"}}"#));
}

/// Prova guidata 2026-11-27: the app in English read English answers with Sara, the Italian voice
/// ("voice": "it" in every request). The chat's default voice follows the app's language; a voice
/// the person picks in Impostazioni › Voce is the app's (VoiceSettings.chatScript) and stays.
#[test]
fn the_default_voice_follows_the_apps_language() {
    let temp = Temp::new();
    for (english, voice) in [(true, "af_heart"), (false, "it")] {
        crate::language::FORCED.with(|f| f.set(Some(english)));
        let cfg = Config { voice: Voice { stt: true, tts: true }, ..config(&temp.0, Search::Off) };
        assert_eq!(get(&cfg.child_env(&[]), "AUDIO_TTS_VOICE"), Some(voice), "english {english}");
        std::fs::create_dir_all(&cfg.data).unwrap();
        let path = cfg.data.join("webui.db");
        let _ = std::fs::remove_file(&path);
        let db = chat_db(&path);
        db.execute("INSERT INTO config (key, value, updated_at) VALUES ('audio.tts.voice', '\"it\"', 1)", []).unwrap();
        assert_eq!(cfg.pin_saved_settings(), Ok(true));
        assert_eq!(saved(&db, "audio.tts.voice"), Some(serde_json::to_string(voice).unwrap()), "english {english}");
    }
    crate::language::FORCED.with(|f| f.set(None));
}

#[test]
fn a_saved_interruption_choice_and_other_defaults_are_kept() {
    let temp = Temp::new();
    let cfg = Config { voice: Voice { stt: true, tts: true }, ..config(&temp.0, Search::Off) };
    std::fs::create_dir_all(&cfg.data).unwrap();
    let db = chat_db(&cfg.data.join("webui.db"));
    db.execute(r#"INSERT INTO config (key, value, updated_at) VALUES ('ui.default_interface_settings', '{"chatDirection": "LTR"}', 1)"#, []).unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    let ui: serde_json::Value = serde_json::from_str(&saved(&db, "ui.default_interface_settings").unwrap()).unwrap();
    assert_eq!(ui, serde_json::json!({"chatDirection": "LTR", "voiceInterruption": true}));
    db.execute(r#"UPDATE config SET value = '{"voiceInterruption": false}' WHERE key = 'ui.default_interface_settings'"#, []).unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    let ui: serde_json::Value = serde_json::from_str(&saved(&db, "ui.default_interface_settings").unwrap()).unwrap();
    assert_eq!(ui["voiceInterruption"], false, "the admin's choice stays");
}

/// `tool_server.connections`: saved as `[]` in an existing chat, so the environment never reaches it.
#[test]
fn earendels_tool_servers_are_merged_into_the_saved_ones() {
    let temp = Temp::new();
    let connectors = crate::connectors::open_webui_connection(47321, "0123456789abcdef0123456789abcdef");
    let sessions = crate::session_search::open_webui_connection(47321, "fedcba9876543210fedcba9876543210");
    let cfg = Config { connectors: Some(connectors.clone()), sessions: Some(sessions.clone()), ..config(&temp.0, Search::Off) };
    std::fs::create_dir_all(&cfg.data).unwrap();
    let db = chat_db(&cfg.data.join("webui.db"));
    let servers = |db: &rusqlite::Connection| -> Vec<serde_json::Value> { serde_json::from_str(&saved(db, "tool_server.connections").unwrap()).unwrap() };
    let ids = |list: &[serde_json::Value]| -> Vec<String> { list.iter().map(|s| s["info"]["id"].as_str().unwrap_or("").to_string()).collect() };
    let ours = [crate::connectors::OPEN_WEBUI_ID.to_string(), crate::session_search::OPEN_WEBUI_ID.to_string()];

    // Saved as `[]`: Earendel's two servers are added.
    db.execute("INSERT INTO config (key, value, updated_at) VALUES ('tool_server.connections', '[]', 1), ('memories.enable', 'true', 1)", []).unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    assert_eq!(ids(&servers(&db)), ours);
    assert_eq!(servers(&db)[1], sessions);
    // ai/deferred-tools keeps each tool's switch in the host's connectors store, never in this entry:
    // the merge rewrites the entry (address, key, headers) and cannot undo a switch.
    let entry = &servers(&db)[0];
    for key in ["tools", "function_name_filter_list", "tool_ids"] {
        assert!(entry.get(key).is_none() && entry["config"].get(key).is_none(), "no per-tool list in the chat's entry: {entry}");
    }
    assert_eq!(entry["config"], serde_json::json!({"enable": true}));

    // A server the person added stays first; a stale Earendel entry (old key) is replaced.
    let mine = serde_json::json!({"type": "mcp", "url": "http://127.0.0.1:9000/mcp", "info": {"id": "mio-server", "name": "Mio"}});
    let mut stale = sessions.clone();
    stale["key"] = serde_json::json!("old");
    db.execute("UPDATE config SET value = ?1 WHERE key = 'tool_server.connections'", [serde_json::json!([mine, stale]).to_string()]).unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    let list = servers(&db);
    assert_eq!(ids(&list), ["mio-server".to_string(), ours[0].clone(), ours[1].clone()]);
    assert_eq!(list[0], mine);
    assert_eq!(list[2]["key"], sessions["key"]);

    // Two more starts: the same list, no doubles; other settings untouched.
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    assert_eq!(servers(&db), list);
    assert_eq!(saved(&db, "memories.enable").as_deref(), Some("true"));

    // A saved value that is not a list is the person's business: left as it is.
    db.execute("UPDATE config SET value = '\"strano\"' WHERE key = 'tool_server.connections'", []).unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    assert_eq!(saved(&db, "tool_server.connections").as_deref(), Some("\"strano\""));
}

#[test]
fn a_database_without_the_config_table_is_left_alone() {
    let temp = Temp::new();
    let cfg = config(&temp.0, Search::Off);
    std::fs::create_dir_all(&cfg.data).unwrap();
    let db = rusqlite::Connection::open(cfg.data.join("webui.db")).unwrap();
    db.execute_batch("CREATE TABLE other (x);").unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(false));
    let tables: i64 = db.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0)).unwrap();
    assert_eq!(tables, 1);
}

fn own_group() -> i32 {
    unsafe { libc::getpgid(0) }
}

#[test]
fn the_owner_of_the_chat_port_is_told_apart() {
    // Reserve the port throughout both checks so another parallel test cannot take it.
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    socket.bind(&address.into()).unwrap();
    let port = socket.local_addr().unwrap().as_socket().unwrap().port();
    assert_eq!(owner(port, None), Owner::Nobody);
    socket.listen(128).unwrap();
    // This test process listens: ours only when the chat's process group is this one.
    assert_eq!(owner(port, Some(own_group())), Owner::Ours);
    match owner(port, None) {
        Owner::Other { pid, name } => {
            assert_eq!(pid, std::process::id() as i32);
            assert!(!name.is_empty());
        }
        other => panic!("{other:?}"),
    }
    match owner(port, Some(own_group() + 1_000_000)) {
        Owner::Other { .. } => {}
        other => panic!("{other:?}"),
    }
    drop(socket);
}

#[test]
fn the_refusal_names_the_port_and_the_program() {
    let text = refusal(47322, &Owner::Other { pid: 4242, name: "com.docker.backend".into() }).unwrap();
    assert!(text.contains("47322") && text.contains("com.docker.backend") && text.contains("4242"), "{text}");
    assert!(text.contains("earendel-open-webui"), "{text}");
    for english in [true, false] {
        let unseen = earendel_i18n::in_language(english, || refusal(47322, &Owner::Other { pid: 0, name: "unknown".into() })).unwrap();
        assert!(unseen.contains("sudo lsof -nP -iTCP:47322 -sTCP:LISTEN") && !unseen.contains("pid 0"), "{unseen}");
    }
    assert_eq!(refusal(47322, &Owner::Ours), None);
    assert_eq!(refusal(47322, &Owner::Nobody), None);
}

#[test]
fn a_non_docker_listener_gets_its_own_recovery_instruction_in_both_languages() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let holder = owner(port, None);
    for (english, action) in [(true, "Quit"), (false, "Chiudi")] {
        let message = earendel_i18n::in_language(english, || refusal(port, &holder)).unwrap();
        assert!(message.contains(action) && message.contains(&port.to_string()) &&
                message.contains(&std::process::id().to_string()) && !message.contains("Docker"), "{message}");
    }
}

/// The old Docker container (restart: unless-stopped on 127.0.0.1:47322) can hold the chat port:
/// the supervisor never starts the chat onto it and says who holds it; once the port is free the
/// chat starts.
#[test]
fn a_foreign_program_on_the_chat_port_is_never_used() {
    let temp = Temp::new();
    let mut spec = shell(&temp.0, "sleep 30");
    let stranger = std::net::TcpListener::bind(("127.0.0.1", spec.port)).unwrap();
    spec.port_wait = Duration::from_millis(50);
    let supervisor = Supervisor::start(spec.clone());
    // How long to wait for the report, not what is checked: naming the holder runs lsof, which took
    // over 5 s on a loaded Mac (a full run of 44 s instead of 8, 2026-11-01). The test ends as soon as
    // the stranger is named.
    let deadline = Instant::now() + Duration::from_secs(30);
    while supervisor.foreign().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let foreign = supervisor.foreign().expect("the stranger is reported");
    assert!(foreign.contains(&std::process::id().to_string()), "{foreign}");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(supervisor.starts(), 0, "nothing is started onto a port another program holds");
    let log = std::fs::read_to_string(&spec.log).unwrap_or_default();
    assert!(log.contains(&spec.port.to_string()), "{log}");
    drop(stranger);
    assert!(supervisor.wait_starts(1, Duration::from_secs(30)), "the chat starts once the port is free");
    assert_eq!(supervisor.foreign(), None);
    assert!(supervisor.stop(Duration::from_secs(5)));
}

#[test]
fn the_proxy_answers_503_with_the_message_instead_of_another_programs_chat() {
    let answer = crate::task_loop::http::port_taken("occupata");
    assert_eq!(answer.status, 503);
    assert_eq!(answer.headers["x-earendel-chat"], "port-taken");
    assert_eq!(answer.payload, b"occupata");
    // A host that runs no chat never refuses.
    assert_eq!(upstream_refusal(), None);
}

#[test]
fn a_large_chat_log_keeps_several_previous_runs_and_never_follows_a_link() {
    let temp = Temp::new();
    let log = temp.0.join("chat.log");
    for n in 0..3 {
        std::fs::write(&log, format!("run {n} ").repeat((LOG_LIMIT as usize) / 6 + 1)).unwrap();
        rotate(&log);
    }
    // Before: one .1 only, overwritten at each rotation; now the earlier runs stay too.
    assert!(std::fs::read_to_string(temp.0.join("chat.log.1")).unwrap().starts_with("run 2"));
    assert!(std::fs::read_to_string(temp.0.join("chat.log.2")).unwrap().starts_with("run 1"));
    // A small log stays where it is.
    std::fs::write(&log, "short").unwrap();
    rotate(&log);
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "short");
    // A link in place of the log is not written through.
    std::fs::remove_file(&log).unwrap();
    let outside = temp.0.join("outside.txt");
    std::fs::write(&outside, "keep").unwrap();
    std::os::unix::fs::symlink(&outside, &log).unwrap();
    note(&log, "hello");
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep");
}

/// Open WebUI's fetch_url returns the whole page when `web.fetch.max_content_length` is unset (null
/// in the live final7 database): one long page fills the Heavy context the answer reasons over. The
/// chat reads at most what the host's own page tool shows, in the environment and in a database
/// saved earlier (a saved value wins). Since final26 that was 4000 characters for every model; audit
/// 2026-11-29: 40,000 (about ten printed pages), and the engine keeps of it what the model's served
/// context holds (chat_page_chars), saying so in the answer.
#[test]
fn a_fetched_page_reaches_the_chat_cut_to_the_page_tool_size() {
    let temp = Temp::new();
    let url = "http://127.0.0.1:47321/earendel/web/search".to_string();
    let limit = CHAT_PAGE_CHARS.to_string();
    assert_eq!(CHAT_PAGE_CHARS, 40_000);
    let external = config(&temp.0, Search::External { url, key: "k".into() }).child_env(&[]);
    assert_eq!(get(&external, "WEB_FETCH_MAX_CONTENT_LENGTH"), Some(limit.as_str()));
    let cfg = config(&temp.0, Search::Off);
    std::fs::create_dir_all(&cfg.data).unwrap();
    let db = chat_db(&cfg.data.join("webui.db"));
    db.execute("INSERT INTO config (key, value, updated_at) VALUES ('web.fetch.max_content_length', 'null', 1)", []).unwrap();
    assert_eq!(cfg.pin_saved_settings(), Ok(true));
    // Stored as Open WebUI stores a number (web.search.result_count is an integer in the live database).
    let stored: (i64, String) = db
        .query_row("SELECT value, typeof(value) FROM config WHERE key = 'web.fetch.max_content_length'", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(stored, (CHAT_PAGE_CHARS as i64, "integer".to_string()));
}

/// The chat's filter reads the Memoria profiles from the folder the host keeps (personal_memory.rs).
#[test]
fn the_chat_is_told_where_the_memoria_profiles_are() {
    let temp = Temp::new();
    let env = config(&temp.0, Search::Off).child_env(&[]);
    let dir = get(&env, crate::personal_memory::ENV).unwrap_or_default();
    assert_eq!(dir, crate::personal_memory::dir().display().to_string());
    assert!(dir.ends_with(crate::personal_memory::DIR), "{dir}");
}

/// Live H-022: an attached .mov was never read. The chat's database kept
/// `audio.stt.supported_content_types` as `[]` from its first start, a saved value wins over the
/// environment, so a video took Open WebUI's «stored as-is» path and never reached the host's
/// media reader. The list is saved whenever that reader is wired, with or without the voice.
#[test]
fn a_saved_empty_upload_list_still_sends_videos_to_the_media_reader() {
    for voice in [Voice { stt: true, tts: true }, Voice::default()] {
        let temp = Temp::new();
        let cfg = Config { voice, tables: Some(("http://127.0.0.1:47321/earendel/tables".into(), "k".into())), ..config(&temp.0, Search::Off) };
        std::fs::create_dir_all(&cfg.data).unwrap();
        let db = chat_db(&cfg.data.join("webui.db"));
        db.execute("INSERT INTO config (key, value, updated_at) VALUES ('audio.stt.supported_content_types', '[]', 1)", []).unwrap();
        assert_eq!(cfg.pin_saved_settings(), Ok(true));
        let list: Vec<String> = serde_json::from_str(&saved(&db, "audio.stt.supported_content_types").unwrap()).unwrap();
        assert!(list.contains(&"video/quicktime".to_string()) && list.contains(&"audio/*".to_string()), "{list:?}");
        assert_eq!(get(&cfg.child_env(&[]), "AUDIO_STT_SUPPORTED_CONTENT_TYPES"), Some(list.join(",").as_str()));
    }
}

/// First start of 89a50780 (2026-11-26, the Mac busy with the test suite): the chat began to listen
/// between the list of listeners and the probe of the port, and the setup stopped on «port 47322 is
/// held by a program I cannot see (pid 0)». It was Earendel's own chat.
#[test]
fn a_chat_that_starts_listening_between_the_two_checks_is_ours() {
    let me = std::process::id() as i32;
    let mut asked = 0;
    let listeners = || {
        asked += 1;
        if asked == 1 { Vec::new() } else { vec![me] }
    };
    assert_eq!(owner_from(listeners, || true, Some(own_group()), Duration::from_millis(1)), Owner::Ours);
    // A port that answers with no listener ever listed is still another program's.
    match owner_from(Vec::new, || true, Some(own_group()), Duration::from_millis(1)) {
        Owner::Other { pid: 0, .. } => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(owner_from(Vec::new, || false, None, Duration::from_millis(1)), Owner::Nobody);
}

/// A new Mac: nothing wrote `.env` (0.5's `mac-setup.sh` did), so the host writes the first-run account
/// once, private, and the chat's command reads it; an existing `.env` is never replaced.
#[test]
fn a_new_mac_gets_the_chat_account_once_and_the_chat_starts() {
    use std::os::unix::fs::PermissionsExt;
    let temp = Temp::new();
    let config = config(&temp.0, Search::Off);
    assert!(config.spec().is_err(), "no .env: the chat cannot start");
    assert_eq!(first_run_env(&config.env_file, "Giulia Rossi"), Ok(true));
    let text = std::fs::read_to_string(&config.env_file).unwrap();
    let env = parse_dotenv(&text);
    let get = |k: &str| env.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone()).unwrap_or_default();
    assert_eq!(get("WEBUI_ADMIN_EMAIL"), "giuliarossi@earendel.local");
    assert_eq!(get("WEBUI_ADMIN_NAME"), "Giulia Rossi");
    assert_eq!((get("WEBUI_SECRET_KEY").len(), get("WEBUI_ADMIN_PASSWORD").len(), get("POSTGRES_PASSWORD").len()), (64, 36, 48));
    assert_eq!(std::fs::metadata(&config.env_file).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(config.spec().is_ok(), "the chat starts with it");
    assert_eq!(first_run_env(&config.env_file, "Other"), Ok(false));
    assert_eq!(std::fs::read_to_string(&config.env_file).unwrap(), text, "kept as it is");
    let leftovers = std::fs::read_dir(config.env_file.parent().unwrap()).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().contains("pending")).count();
    assert_eq!(leftovers, 0);
    let unnamed = Temp::new();
    first_run_env(&unnamed.0.join(".env"), "").unwrap();
    assert!(std::fs::read_to_string(unnamed.0.join(".env")).unwrap().contains("WEBUI_ADMIN_EMAIL=utente@earendel.local"));
}

/// The pinning waits for the chat's `/health` to answer 200: a port that is open but answers
/// otherwise (Open WebUI still starting) or nothing at all does not count.
#[test]
fn the_pinning_waits_for_the_chat_to_answer() {
    use std::io::{Read, Write};
    let serve = |reply: &'static str| {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut buf = [0u8; 256];
                let _ = s.read(&mut buf);
                let _ = s.write_all(reply.as_bytes());
            }
        });
        port
    };
    assert!(answers(serve("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"), "/health"));
    assert!(!answers(serve("HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n"), "/health"));
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert!(!answers(closed, "/health"));
}

/// The pinning reads the engine's model list (`/api/tags`) right after signing in: run while the
/// engine was not listening yet, it ended in «Connection refused» and the chat kept no bridge, filters
/// or file tool (isolated copy, 2026-12-09, runs 10 and 11). It waits for the engine too.
#[test]
fn the_pinning_waits_for_the_engine_as_well() {
    use std::io::{Read, Write};
    let serve = || {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut s = stream;
                let mut buf = [0u8; 256];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            }
        });
        port
    };
    let (chat, host, engine) = (serve(), serve(), serve());
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert!(!ready_to_pin(chat, host, closed));
    assert!(!ready_to_pin(closed, host, engine));
    assert!(ready_to_pin(chat, host, engine));
}
