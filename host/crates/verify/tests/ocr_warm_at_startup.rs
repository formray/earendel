//! A cold OCR compiles macOS Vision's text model for the Neural Engine first: 45 to 67 s (live rc.20,
//! 2026-12-11). The host warms it once at start, in the background, so the first job's view_image
//! does not wait for it; the host answers meanwhile.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

struct Host(Child);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn get(port: u16, path: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(stream, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer
}

#[test]
fn the_host_warms_the_ocr_once_at_start_without_waiting_for_it() {
    let home = std::env::temp_dir().join(format!("earendel-ocr-warm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let home = std::fs::canonicalize(&home).unwrap();
    let calls = home.join("calls");
    // A helper that takes a minute, like a cold OCR.
    let helper = home.join("earendel-media");
    std::fs::write(&helper, format!("#!/bin/sh\necho \"$1\" >> '{}'\nsleep 60\necho '{{\"pages\":[{{\"page\":1,\"text\":\"Earendel 7\"}}]}}'\n", calls.display())).unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts");
    let mut child = Command::new(env!("CARGO_BIN_EXE_earendel-host"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", &home)
        .env("EARENDEL_TEST_ISOLATION", "1")
        .env("EARENDEL_SCRIPTS_DIR", scripts)
        .env("EARENDEL_TEST_TASK_LOOP_PORT", "0")
        .env("EARENDEL_AGENT_OFF", "1")
        .env("OLLAMA_URL", "http://127.0.0.1:1")
        .env("EARENDEL_WEB_CACHE", "off")
        .env("EARENDEL_MEDIA_BIN", &helper)
        .env("EARENDEL_MEDIA_CACHE", home.join("media-cache"))
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(home.with_extension("log")).unwrap())
        .spawn()
        .expect("earendel-host");
    let stdout = child.stdout.take().unwrap();
    let host = Host(child);
    let (ready, report) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(port) = line.strip_prefix("listening ").and_then(|p| p.parse::<u16>().ok()) {
                let _ = ready.send(port);
            }
        }
    });
    let port: u16 = report.recv_timeout(Duration::from_secs(120)).expect("the host listens");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !calls.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(2));
    let started = std::fs::read_to_string(&calls).unwrap_or_default();
    // The warm OCR still runs (a minute): the host answers all the same.
    let answer = get(port, "/earendel/identity");
    drop(host);
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(started.lines().collect::<Vec<_>>(), vec!["ocr"], "one OCR at start, no more");
    assert!(answer.starts_with("HTTP/1.1 "), "the host answers while the OCR warms: {answer}");
}
