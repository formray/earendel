//! The Terminal panel's shell (contract §4.3, 1.9.0): opened in the conversation's project folder with
//! the terminal's environment and the project's Python entered first, listed by conversation,
//! interrupted, and run at the person's terminal level (fenced by the host's fence, here a fake one;
//! the real one is tested in the host, `chat_v1::fence`).

mod common;

use common::*;
use earendel_chat::{ChatService, Config, FencedTerminal, TerminalFence};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn decode(b64: &str) -> Vec<u8> {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in b64.bytes().filter(|c| *c != b'=') {
        acc = (acc << 6) | T.iter().position(|t| *t == c).unwrap() as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// The terminal's text until it holds `needle` (or 10 s pass).
async fn read_until(stream: &mut Stream, needle: &str) -> String {
    let mut text = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline && !text.contains(needle) {
        let Ok(Some(frame)) = tokio::time::timeout(Duration::from_secs(10), stream.next()).await else { break };
        if frame.1 == "output" {
            text.push_str(&String::from_utf8_lossy(&decode(frame.2["data"].as_str().unwrap())));
        }
    }
    text
}

async fn type_in(svc: &ChatService, id: &str, data: &str) {
    assert_eq!(call(svc, "POST", &format!("/terminals/{id}/input"), json!({"data": data})).await.0, 204);
}

fn sh(name: &str, level: Option<&'static str>) -> ChatService {
    let terminal_level = level.map(|l| Box::new(move || l.to_string()) as Box<dyn Fn() -> String + Send + Sync>);
    service_with(name, Config { shell: Some("/bin/sh".into()), terminal_level, ..Config::default() }).0
}

/// A conversation whose last job ran in `dir`.
async fn conversation_in(svc: &ChatService, dir: &std::path::Path) -> String {
    let conv = conversation(svc).await;
    let sent = send(svc, &conv, "a", &format!("[jobin {}]", dir.display())).await;
    settled(svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    conv
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversations_terminal_opens_in_its_project_with_the_terminals_environment() {
    let svc = sh("term-project", None);
    let dir = temp_dir("term-project-dir").canonicalize().unwrap();
    std::fs::create_dir_all(dir.join("build/venv/bin")).unwrap();
    std::fs::write(dir.join("build/venv/bin/activate"), "VENV_ON=yes\n").unwrap();
    let conv = conversation_in(&svc, &dir).await;

    let (status, t) = call(&svc, "POST", "/terminals", json!({"conversation_id": conv, "cwd": "/", "env": {"JAVA_HOME": "/opt/java", "PATH": "/nowhere", "EARENDEL_X": "1"}})).await;
    assert_eq!(status, 201, "{t}");
    assert_eq!((t["cwd"].as_str(), t["conversation_id"].as_str(), t["level"].as_str()), (dir.to_str(), Some(conv.as_str()), Some("open")), "the project wins over cwd");
    let id = t["id"].as_str().unwrap().to_string();
    let mut out = Stream::open(&svc, &format!("/terminals/{id}/stream")).await;
    type_in(&svc, &id, "echo \"<$VENV_ON|$TERM_PROGRAM|$JAVA_HOME|${EARENDEL_X-none}|$(pwd)>\"; case $PATH in /nowhere*) echo PATH-$((6*7));; esac; echo done-$((2*2))\n").await;
    let text = read_until(&mut out, "done-4").await;
    let line = format!("<yes|Earendel|/opt/java|none|{}>", dir.display());
    assert!(text.contains(&line), "{line:?} in {text:?}: venv entered, terminal's variables, person's own but no reserved or Earendel's: {text}");
    assert!(!text.contains("PATH-42"), "the person's PATH is not taken: {text}");

    // Listed by conversation.
    let (_, other) = call(&svc, "POST", "/terminals", json!({})).await;
    assert_eq!(other["conversation_id"], Value::Null);
    let (_, mine) = call(&svc, "GET", &format!("/terminals?conversation={conv}"), Value::Null).await;
    assert_eq!(mine["terminals"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect::<Vec<_>>(), [id.as_str()]);
    let (_, all) = call(&svc, "GET", "/terminals", Value::Null).await;
    assert_eq!(all["terminals"].as_array().unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_project_the_terminal_opens_where_asked_or_at_home() {
    let svc = sh("term-noproject", None);
    let conv = conversation(&svc).await;
    let dir = temp_dir("term-noproject-dir");
    let (status, t) = call(&svc, "POST", "/terminals", json!({"conversation_id": conv, "cwd": dir.to_str().unwrap()})).await;
    assert_eq!((status, t["cwd"].as_str()), (201, dir.to_str()), "{t}");
    let (_, t) = call(&svc, "POST", "/terminals", json!({"conversation_id": conv})).await;
    assert_eq!(t["cwd"].as_str(), std::env::var("HOME").ok().as_deref());
    let (status, _) = call(&svc, "POST", "/terminals", json!({"conversation_id": "nope"})).await;
    assert_eq!(status, 404);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_interrupt_stops_what_runs_in_the_foreground() {
    // A host started by a script's background job (`cmd &`) ignores SIGINT; its terminal's shell must
    // not, or ^C never stops `sleep` (rc.5 chain, check.sh beside the build, 2026-12-06).
    // SAFETY: setting a signal's disposition; nothing else in this test binary relies on SIGINT.
    unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) };
    let svc = sh("term-interrupt", None);
    let (_, t) = call(&svc, "POST", "/terminals", json!({})).await;
    let id = t["id"].as_str().unwrap().to_string();
    let mut out = Stream::open(&svc, &format!("/terminals/{id}/stream")).await;
    // The ^C only once `sleep` is the foreground job: the child shell prints the marker after the
    // shell gave it the terminal, then becomes `sleep`. A fixed wait lost that race under load (the
    // ^C reached the waiting shell and sleep ran its 30 s). `$((2+3))` keeps the typed line, which
    // the terminal echoes, from matching.
    type_in(&svc, &id, "sh -c 'echo fg-$((2+3)); exec sleep 30'\n").await;
    let text = read_until(&mut out, "fg-5").await;
    assert!(text.contains("fg-5"), "{text}");
    assert_eq!(call(&svc, "POST", &format!("/terminals/{id}/interrupt"), Value::Null).await.0, 204);
    type_in(&svc, &id, "echo back-$((1+1))\n").await;
    // Within read_until's 10 s, so not after the 30 s sleep.
    let text = read_until(&mut out, "back-2").await;
    assert!(text.contains("back-2"), "{text}");
    assert_eq!(call(&svc, "POST", "/terminals/nope/interrupt", Value::Null).await.0, 404);
    assert_eq!(call(&svc, "GET", &format!("/terminals/{id}/interrupt"), Value::Null).await.0, 405);
}

/// A fence that starts `/bin/sh` saying which terminal it was given, and records its life.
struct FakeFence(Arc<Mutex<Vec<String>>>);
struct FakeFenced(Arc<Mutex<Vec<String>>>);

impl TerminalFence for FakeFence {
    fn prepare(&self, project: &std::path::Path) -> Result<Box<dyn FencedTerminal>, String> {
        self.0.lock().unwrap().push(format!("prepare {}", project.display()));
        Ok(Box::new(FakeFenced(self.0.clone())))
    }
}

impl FencedTerminal for FakeFenced {
    fn command(&self, shell: &str, tty: &str) -> std::io::Result<Vec<String>> {
        Ok(vec!["/bin/sh".into(), "-c".into(), format!("echo \"fenced $FENCE_HOME {shell} on {tty}\"; exec /bin/sh")])
    }

    fn env(&self) -> Vec<(String, String)> {
        vec![("FENCE_HOME".into(), "/private-home".into()), ("PATH".into(), "/usr/bin:/bin".into())]
    }

    fn started(&mut self, group: i32) {
        self.0.lock().unwrap().push(format!("started {}", group > 1));
    }
}

impl Drop for FakeFenced {
    fn drop(&mut self) {
        self.0.lock().unwrap().push("ended".into());
    }
}

fn fenced(name: &str, level: &'static str, fence: Option<Arc<FakeFence>>) -> ChatService {
    let terminal_fence = fence.map(|f| f as Arc<dyn TerminalFence>);
    service_with(name, Config { shell: Some("/bin/sh".into()), terminal_level: Some(Box::new(move || level.to_string())), terminal_fence, ..Config::default() }).0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fenced_level_never_opens_an_unfenced_shell() {
    let dir = temp_dir("term-fenced-dir").canonicalize().unwrap();
    for level in ["protected", "ask"] {
        // Without a fence from the host: refused.
        let svc = fenced(&format!("term-{level}-none"), level, None);
        let conv = conversation_in(&svc, &dir).await;
        let (status, body) = call(&svc, "POST", "/terminals", json!({"conversation_id": conv})).await;
        assert_eq!((status, body["error"]["code"].as_str()), (503, Some("unavailable")), "{level}: {body}");
        // Outside a project: refused before any fence is made.
        let log = Arc::new(Mutex::new(Vec::new()));
        let svc = fenced(&format!("term-{level}-fence"), level, Some(Arc::new(FakeFence(log.clone()))));
        let bare = conversation(&svc).await;
        for asked in [json!({}), json!({"cwd": dir.to_str().unwrap()}), json!({"conversation_id": bare, "cwd": dir.to_str().unwrap()})] {
            let (status, body) = call(&svc, "POST", "/terminals", asked.clone()).await;
            assert_eq!((status, body["error"]["code"].as_str()), (409, Some("no_project")), "{level} {asked}: {body}");
        }
        assert!(log.lock().unwrap().is_empty());
        let (_, list) = call(&svc, "GET", "/terminals", Value::Null).await;
        assert!(list["terminals"].as_array().unwrap().is_empty());
    }
    let svc = sh("term-open", Some("open"));
    let (status, t) = call(&svc, "POST", "/terminals", json!({})).await;
    assert_eq!((status, t["level"].as_str()), (201, Some("open")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fenced_terminal_runs_the_fences_command_until_its_shell_ends() {
    let dir = temp_dir("term-fence-run").canonicalize().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let svc = fenced("term-fence-run", "ask", Some(Arc::new(FakeFence(log.clone()))));
    let conv = conversation_in(&svc, &dir).await;
    let (status, t) = call(&svc, "POST", "/terminals", json!({"conversation_id": conv, "env": {"JAVA_HOME": "/opt/java"}})).await;
    assert_eq!((status, t["level"].as_str(), t["cwd"].as_str()), (201, Some("protected"), dir.to_str()), "{t}");
    let id = t["id"].as_str().unwrap().to_string();
    let mut out = Stream::open(&svc, &format!("/terminals/{id}/stream")).await;
    let text = read_until(&mut out, "/dev/ttys").await;
    assert!(text.contains("fenced /private-home /bin/sh on /dev/ttys"), "the fence's command, environment and own terminal: {text}");
    type_in(&svc, &id, "echo \"<$JAVA_HOME|$TERM_PROGRAM|$PATH>\"\n").await;
    let text = read_until(&mut out, "/bin>").await;
    assert!(text.contains("</opt/java|Earendel|/usr/bin:/bin>"), "{text}");
    assert_eq!(log.lock().unwrap().as_slice(), [format!("prepare {}", dir.display()), "started true".into()]);
    type_in(&svc, &id, "exit\n").await;
    for _ in 0..100 {
        if log.lock().unwrap().len() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(log.lock().unwrap().last().map(String::as_str), Some("ended"), "the fence ends with its shell");
}
