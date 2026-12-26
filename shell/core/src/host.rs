//! The host the shell starts itself, with its key (N12.31, chat protocol §4.6). The shell makes 32
//! random bytes at each launch and keeps them in memory; `earendel-host` reads them from a pipe on
//! descriptor 3 (`EARENDEL_SHELL_KEY_FD`) before anything else. The shell sends the key back, as hex
//! in `X-Earendel-Shell-Confirm`, only to confirm a change the person agreed to in its own sheet.
//! A host the shell did not start has no key and would apply a page's loosening at once: a bundle
//! never opens the chat on one (`before_start`).

use std::path::Path;

/// The descriptor the host reads its key from.
pub const KEY_FD: i32 = 3;
/// What the host answers when its key could not be read (exactly 32 bytes from `KEY_FD`).
pub const KEY_EXIT: i32 = 78;
pub const CONFIRM_HEADER: &str = "X-Earendel-Shell-Confirm";

/// The launch's key. Never printed: `Debug` shows nothing of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Key([u8; 32]);

impl Key {
    pub fn new(bytes: [u8; 32]) -> Key {
        Key(bytes)
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The header's value: 64 lowercase hex characters.
    pub fn header(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(…)")
    }
}

/// A held change's id as the page passes it: it goes into a keyed request's path, so only letters,
/// digits, `-` and `_` (no `/`, `.`, `?`, `%`), at most 128.
pub fn valid_change_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What listens on the host's port now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listener {
    pub pid: u32,
    /// Its program is this app's host binary.
    pub ours: bool,
    /// Its program's name, for the sentence when it is not ours.
    pub name: String,
}

/// What to do before the chat may open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Before {
    /// Nothing there: start the host with the key.
    Start,
    /// The host this run started is alive: keep it (it may be running jobs).
    Keep,
    /// Stop this pid (this app's host, from an earlier launch or one being restarted), then decide again.
    Replace(u32),
    /// Another program holds the port: never opened (the person reads why).
    Refuse(String),
}

/// `child`: the host this run started, while it lives. `restarting`: the services' restart (N3.6),
/// which replaces even this run's host. A host from an earlier launch has another key, so it is
/// always replaced, never kept.
pub fn before_start(child: Option<u32>, listener: Option<&Listener>, restarting: bool, port: u16, english: bool) -> Before {
    if let Some(pid) = child {
        return if restarting { Before::Replace(pid) } else { Before::Keep };
    }
    match listener {
        None => Before::Start,
        Some(l) if l.ours => Before::Replace(l.pid),
        Some(l) => Before::Refuse(if english {
            format!("Earendel's port {port} is used by {} (pid {}): quit it, then try again.", l.name, l.pid)
        } else {
            format!("La porta {port} di Earendel è occupata da {} (pid {}): chiudilo, poi riprova.", l.name, l.pid)
        }),
    }
}

/// What the environment is made from.
#[derive(Clone, Copy)]
pub struct HostEnv<'a> {
    pub scripts: &'a Path,
    pub support: &'a Path,
    pub root: &'a Path,
    /// The interpreter and its version, when one was found.
    pub python: Option<(&'a str, &'a str)>,
    /// The shell's own PATH.
    pub path: &'a str,
    /// `scripts/python/bin/python3` exists.
    pub bundled_python: bool,
    pub memory_gb: u64,
    pub app_version: &'a str,
    /// `scripts/earendel-engine` exists.
    pub embedded_engine: bool,
    /// `model-engine.json`'s contents.
    pub engine_settings: Option<&'a str>,
    /// `EARENDEL_MODEL_ENGINE` as the shell got it.
    pub model_engine_env: Option<&'a str>,
    /// Open WebUI's port for an isolated test (`EARENDEL_SHELL_CHAT_PORT` with
    /// `EARENDEL_TEST_ISOLATION`); None: 47322, as `mac-setup.sh` gives it.
    pub chat_port: Option<u16>,
    /// The port the shell talks to the host on (`EARENDEL_SHELL_PORT`, else [`PORT`]).
    pub port: u16,
}

/// The host's port when nothing else is chosen.
pub const PORT: u16 = 47321;

/// The environment the host had when `mac-setup.sh` started it (`ensure_task_loop`'s own variables,
/// what the script exported before, what the shell gave the script), now given by the shell, plus the
/// key's descriptor. Everything else the shell's own environment passes on.
pub fn host_env(e: &HostEnv) -> Vec<(String, String)> {
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let mut search = String::new();
    if e.bundled_python {
        search.push_str(&path(&e.scripts.join("python/bin")));
        search.push(':');
    }
    search.push_str("/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin");
    if !e.path.is_empty() {
        search.push(':');
        search.push_str(e.path);
    }
    let mut env: Vec<(String, String)> = vec![
        ("EARENDEL_SHELL_KEY_FD".into(), KEY_FD.to_string()),
        ("EARENDEL_SCRIPTS_DIR".into(), path(e.scripts)),
        // The host stops once its own bundle's app is gone (host app_watch.rs).
        ("EARENDEL_HOST_FOLLOW".into(), "Earendel".into()),
        ("EARENDEL_CHAT_UPSTREAM".into(), format!("http://127.0.0.1:{}", e.chat_port.unwrap_or(47322))),
        ("EARENDEL_OPENWEBUI_DIR".into(), path(&e.scripts.join("open-webui"))),
        ("EARENDEL_OPENWEBUI_DATA".into(), path(&e.support.join("open-webui"))),
        ("EARENDEL_OPENWEBUI_ENV_FILE".into(), path(&e.root.join(".env"))),
        // Python must not write __pycache__ inside the signed app (it breaks the notarized seal).
        ("PYTHONDONTWRITEBYTECODE".into(), "1".into()),
        ("PATH".into(), search),
        // 256K context on every Mac; under 32 GB one model at a time (founder decision 2026-10-29).
        ("EARENDEL_NUM_CTX".into(), "262144".into()),
        ("EARENDEL_MODEL_SLOTS".into(), if e.memory_gb < 32 { "1" } else { "2" }.into()),
        ("EARENDEL_ROOT".into(), path(e.root)),
        // One support folder for every part: the host and what it starts read the shell's own.
        ("EARENDEL_SUPPORT_DIR".into(), path(e.support)),
        ("EARENDEL_APP_VERSION".into(), e.app_version.into()),
        // The host opens a due routine run in the app's own chat (routines/http.rs host_runs): no
        // native app is left to claim it as 0.5's did (rc.10 live: «Running» and no chat opened).
        ("EARENDEL_ROUTINES_RUNNER".into(), "host".into()),
        ("EARENDEL_WINDOW".into(), "1".into()),
    ];
    // The host listens where the shell looks for it (the host's only port variable).
    if e.port != PORT {
        env.push(("EARENDEL_TEST_TASK_LOOP_PORT".into(), e.port.to_string()));
    }
    if let Some((bin, version)) = e.python {
        env.push(("EARENDEL_PYTHON".into(), bin.into()));
        env.push(("EARENDEL_PYTHON_VERSION".into(), version.into()));
    }
    let names_ollama = e.engine_settings.is_some_and(|s| {
        serde_json::from_str::<serde_json::Value>(s).ok().is_some_and(|v| v["engine"].as_str() == Some("ollama"))
    });
    if e.model_engine_env.is_none_or(str::is_empty) && e.embedded_engine && !names_ollama {
        env.push(("EARENDEL_MODEL_ENGINE".into(), "embedded".into()));
    }
    env
}

/// Why a host the shell started ended before answering, for the setup page.
pub fn exit_reason(code: Option<i32>, log_tail: &str, english: bool) -> String {
    let last = log_tail.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let said = if last.is_empty() { String::new() } else { format!(" ({last})") };
    match (code, english) {
        (Some(KEY_EXIT), true) => format!("Earendel's local service could not read the app's key{said}. Try again starts it again."),
        (Some(KEY_EXIT), false) => format!("Il servizio locale di Earendel non ha potuto leggere la chiave dell'app{said}. Riprova lo avvia di nuovo."),
        (Some(code), true) => format!("Earendel's local service stopped with exit code {code}{said}. Try again starts it again."),
        (Some(code), false) => format!("Il servizio locale di Earendel si è fermato con codice {code}{said}. Riprova lo avvia di nuovo."),
        (None, true) => format!("Earendel's local service stopped{said}. Try again starts it again."),
        (None, false) => format!("Il servizio locale di Earendel si è fermato{said}. Riprova lo avvia di nuovo."),
    }
}

/// A held change as the host describes it (`GET /settings/pending/{id}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// Ask the person, with the host's own words.
    Ask { title: String, text: String },
    /// Unknown, expired or already used (404): nothing to confirm.
    Gone,
    /// The host refused the shell (403: not its key) or answered something else.
    Refused(String),
}

pub fn held(status: u16, body: Option<&serde_json::Value>) -> Held {
    match status {
        200 => {
            let field = |k: &str| body.and_then(|b| b[k].as_str()).filter(|t| !t.is_empty()).map(str::to_string);
            match (field("title"), field("text")) {
                (Some(title), Some(text)) => Held::Ask { title, text },
                _ => Held::Refused("the host described no change".into()),
            }
        }
        404 => Held::Gone,
        403 => Held::Refused("the host refused the shell's key (403)".into()),
        other => Held::Refused(format!("the host answered HTTP {other}")),
    }
}

/// The confirm's answer (`POST …/confirm`): applied, gone meanwhile, or refused.
pub fn confirmed(status: u16) -> Result<bool, String> {
    match status {
        200 => Ok(true),
        404 => Ok(false),
        403 => Err("the host refused the shell's key (403)".into()),
        other => Err(format!("the host answered HTTP {other}")),
    }
}

/// The sheet's buttons: the change is applied only by the first.
pub fn confirm_buttons(english: bool) -> (&'static str, &'static str) {
    if english {
        ("Allow", "Cancel")
    } else {
        ("Consenti", "Annulla")
    }
}

/// The chat protocol that knows the shell's key (§4.6, 1.15): major and minor compared as numbers.
pub fn key_protocol(protocol: &str) -> bool {
    let mut parts = protocol.split('.').map(|p| p.parse::<u32>());
    match (parts.next(), parts.next()) {
        (Some(Ok(major)), Some(Ok(minor))) => (major, minor) >= (1, 15),
        _ => false,
    }
}

/// Why the chat is not opened on a host that does not know the key.
pub fn too_old(protocol: Option<&str>, english: bool) -> String {
    let p = protocol.filter(|p| !p.is_empty()).unwrap_or("?");
    if english {
        format!("The Earendel service speaks chat protocol {p}; this app needs 1.15 or later to confirm changes safely. Reinstall Earendel.")
    } else {
        format!("Il servizio di Earendel parla il protocollo della chat {p}; quest'app richiede la 1.15 o successiva per confermare le modifiche in sicurezza. Reinstalla Earendel.")
    }
}

/// The private preview deliberately clears inherited EARENDEL_* variables.
/// Accept a trusted OpenSSH config only as the leading launch option. An
/// incomplete option must still reach the host for rejection, never fall
/// through to the account's default SSH settings.
pub fn ssh_config(mut args: impl Iterator<Item = std::ffi::OsString>) -> Option<std::ffi::OsString> {
    (args.next()? == "--earendel-ssh-config").then(|| args.next().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_config_is_explicit_and_never_derived_from_a_project_or_url() {
        let parse = |values: &[&str]| ssh_config(values.iter().map(std::ffi::OsString::from));
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&["earendel://open", "--earendel-ssh-config", "project"]), None);
        assert_eq!(parse(&["--earendel-ssh-config"]), Some("".into()));
        assert_eq!(parse(&["--earendel-ssh-config", "/home/test config", "--earendel-preview-background"]), Some("/home/test config".into()));
    }

    #[test]
    fn the_key_is_trusted_only_on_a_host_that_knows_it() {
        // Chat protocol 1.15 brought the shell's key (§4.6); b17's host is older and answers 403.
        for ok in ["1.15.0", "1.15.2", "1.16", "2.0.0"] {
            assert!(key_protocol(ok), "{ok}");
        }
        for old in ["1.14.9", "1.2.0", "1.9", "0.99.0", "", "one.fifteen", "1"] {
            assert!(!key_protocol(old), "{old:?}");
        }
        let why = too_old(Some("1.14.0"), true);
        assert!(why.contains("1.14.0") && why.contains("1.15"), "{why}");
        assert!(too_old(None, false).contains("1.15"));
    }

    #[test]
    fn the_key_goes_back_as_lowercase_hex_and_is_never_printed() {
        let mut bytes = [0u8; 32];
        bytes[0] = 0xAB;
        bytes[31] = 0x01;
        let key = Key::new(bytes);
        let hex = key.header();
        assert_eq!(hex.len(), 64);
        assert!(hex.starts_with("ab") && hex.ends_with("01") && hex.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(format!("{key:?}"), "Key(…)", "Debug shows nothing of the key");
    }

    #[test]
    fn a_change_id_cannot_steer_a_keyed_request() {
        assert!(valid_change_id("chg_3f9a-01"));
        assert!(valid_change_id("0193f3c2a8e47b4f9d1c"));
        for bad in ["", "../clients/approve", "a/b", "a.b", "a?x=1", "a%2F", "a b", "a#b", &"x".repeat(129)] {
            assert!(!valid_change_id(bad), "{bad:?} refused");
        }
    }

    #[test]
    fn only_a_host_this_run_started_is_opened() {
        let ours = Listener { pid: 501, ours: true, name: "earendel-host".into() };
        let other = Listener { pid: 777, ours: false, name: "python3".into() };
        assert_eq!(before_start(None, None, false, 47321, true), Before::Start);
        assert_eq!(before_start(None, Some(&ours), false, 47321, true), Before::Replace(501), "an earlier launch's host has another key");
        assert_eq!(before_start(Some(900), Some(&Listener { pid: 900, ..ours.clone() }), false, 47321, true), Before::Keep, "Try again keeps this run's host");
        assert_eq!(before_start(Some(900), None, false, 47321, true), Before::Keep, "still starting: kept");
        assert_eq!(before_start(Some(900), Some(&ours), true, 47321, true), Before::Replace(900), "a restart replaces this run's host first");
        match before_start(None, Some(&other), false, 47321, true) {
            Before::Refuse(why) => assert!(why.contains("47321") && why.contains("python3") && why.contains("777"), "{why}"),
            got => panic!("another program's port is refused, got {got:?}"),
        }
        match before_start(None, Some(&other), false, 47321, false) {
            Before::Refuse(why) => assert!(why.contains("porta 47321"), "{why}"),
            got => panic!("{got:?}"),
        }
    }

    #[test]
    fn the_host_gets_what_mac_setup_gave_it() {
        let input = HostEnv {
            scripts: Path::new("/A/Resources"),
            support: Path::new("/S"),
            root: Path::new("/R"),
            python: Some(("/A/Resources/python/bin/python3", "3.12.4")),
            path: "/usr/bin:/bin",
            bundled_python: true,
            memory_gb: 64,
            app_version: "0.6.0",
            embedded_engine: true,
            engine_settings: None,
            model_engine_env: None,
            chat_port: None,
            port: PORT,
        };
        let env = host_env(&input);
        let get = |env: &[(String, String)], k: &str| env.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        let at = |k: &str| get(&env, k);
        assert_eq!(at("EARENDEL_SHELL_KEY_FD").as_deref(), Some("3"));
        assert_eq!(at("EARENDEL_SCRIPTS_DIR").as_deref(), Some("/A/Resources"));
        assert_eq!(at("EARENDEL_HOST_FOLLOW").as_deref(), Some("Earendel"));
        assert_eq!(at("EARENDEL_CHAT_UPSTREAM").as_deref(), Some("http://127.0.0.1:47322"));
        assert_eq!(at("EARENDEL_PYTHON").as_deref(), Some("/A/Resources/python/bin/python3"));
        assert_eq!(at("EARENDEL_PYTHON_VERSION").as_deref(), Some("3.12.4"));
        assert_eq!(at("EARENDEL_OPENWEBUI_DIR").as_deref(), Some("/A/Resources/open-webui"));
        assert_eq!(at("EARENDEL_OPENWEBUI_DATA").as_deref(), Some("/S/open-webui"));
        assert_eq!(at("EARENDEL_OPENWEBUI_ENV_FILE").as_deref(), Some("/R/.env"));
        // What the script exported before starting the host, and what the shell gave the script.
        assert_eq!(at("PYTHONDONTWRITEBYTECODE").as_deref(), Some("1"), "no __pycache__ inside the signed app");
        assert_eq!(at("PATH").as_deref(), Some("/A/Resources/python/bin:/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin:/usr/bin:/bin"));
        assert_eq!(at("EARENDEL_NUM_CTX").as_deref(), Some("262144"));
        assert_eq!(at("EARENDEL_MODEL_SLOTS").as_deref(), Some("2"));
        assert_eq!(at("EARENDEL_MODEL_ENGINE").as_deref(), Some("embedded"));
        assert_eq!(at("EARENDEL_ROOT").as_deref(), Some("/R"));
        assert_eq!(at("EARENDEL_SUPPORT_DIR").as_deref(), Some("/S"), "the host's support folder is the shell's");
        assert_eq!(at("EARENDEL_TEST_TASK_LOOP_PORT"), None, "the default port needs no variable");
        assert_eq!(at("EARENDEL_APP_VERSION").as_deref(), Some("0.6.0"));
        assert_eq!(at("EARENDEL_ROUTINES_RUNNER").as_deref(), Some("host"), "a due routine run opens in the app's own chat");
        assert_eq!(at("EARENDEL_WINDOW").as_deref(), Some("1"));

        // A test's own port: the host listens where the shell looks for it.
        let elsewhere = host_env(&HostEnv { port: 47421, ..input });
        assert_eq!(get(&elsewhere, "EARENDEL_TEST_TASK_LOOP_PORT").as_deref(), Some("47421"));

        // A test's own Open WebUI port (isolated runs only): never the person's 47322.
        let isolated = host_env(&HostEnv { chat_port: Some(47432), ..input });
        assert_eq!(get(&isolated, "EARENDEL_CHAT_UPSTREAM").as_deref(), Some("http://127.0.0.1:47432"));
        let small = host_env(&HostEnv { memory_gb: 16, ..input });
        assert_eq!(get(&small, "EARENDEL_MODEL_SLOTS").as_deref(), Some("1"), "under 32 GB one model at a time");
        let ollama = host_env(&HostEnv { engine_settings: Some(r#"{"engine": "ollama"}"#), ..input });
        assert_eq!(get(&ollama, "EARENDEL_MODEL_ENGINE"), None, "model-engine.json naming Ollama keeps it");
        let chosen = host_env(&HostEnv { model_engine_env: Some("ollama"), ..input });
        assert_eq!(get(&chosen, "EARENDEL_MODEL_ENGINE"), None, "a value already given is the person's: left as it is");
        let no_engine = host_env(&HostEnv { embedded_engine: false, ..input });
        assert_eq!(get(&no_engine, "EARENDEL_MODEL_ENGINE"), None);
        let none = host_env(&HostEnv { python: None, bundled_python: false, ..input });
        assert!(!none.iter().any(|(k, _)| k.starts_with("EARENDEL_PYTHON")), "no interpreter found: none named");
        assert_eq!(get(&none, "PATH").as_deref(), Some("/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin:/usr/bin:/bin"));
        assert!(!env.iter().any(|(_, v)| v.len() == 64 && v.chars().all(|c| c.is_ascii_hexdigit())), "the key is never in the environment");
    }

    #[test]
    fn a_host_that_could_not_read_its_key_says_so() {
        let why = exit_reason(Some(KEY_EXIT), "starting\nshell key: read 0 of 32 bytes from fd 3\n", true);
        assert!(why.contains("key") && why.contains("read 0 of 32 bytes"), "{why}");
        let other = exit_reason(Some(1), "boom: address in use\n", true);
        assert!(other.contains("exit code 1") && other.contains("address in use"), "{other}");
        let it = exit_reason(None, "", false);
        assert!(it.contains("servizio locale"), "{it}");
    }
    #[test]
    fn a_held_change_is_shown_with_the_hosts_words_only() {
        let body = serde_json::json!({"id": "c1", "expires_at": 1, "title": "Loosen Arc's limits?", "text": "Job terminal: Ask → Open", "changes": []});
        assert_eq!(held(200, Some(&body)), Held::Ask { title: "Loosen Arc's limits?".into(), text: "Job terminal: Ask → Open".into() });
        assert_eq!(held(404, None), Held::Gone, "unknown, expired or used");
        assert!(matches!(held(403, None), Held::Refused(_)), "not the host's key");
        assert!(matches!(held(200, Some(&serde_json::json!({"title": "x"}))), Held::Refused(_)), "no text: nothing shown");
        assert_eq!(confirmed(200), Ok(true));
        assert_eq!(confirmed(404), Ok(false), "expired between the question and the yes");
        assert!(confirmed(403).is_err());
    }
}
