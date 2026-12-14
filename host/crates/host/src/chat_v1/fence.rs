//! The Terminal panel's shell at a fenced level (chat protocol §4.3): the project's sandbox at the
//! protected level ([`earendel_sandbox::fenced_shell`]), the same fence as a job's commands.

use earendel_chat::{FencedTerminal, TerminalFence};
use earendel_sandbox::fenced_shell::FencedShell;
use std::path::Path;

pub struct Fences;

struct Fenced(FencedShell);

impl TerminalFence for Fences {
    fn prepare(&self, project: &Path) -> Result<Box<dyn FencedTerminal>, String> {
        let config = earendel_sandbox::HostConfig { python: crate::task_loop::state::host_python(), support_dir: None };
        let mut workspace = earendel_sandbox::Workspace::new_at(project, &config, earendel_sandbox::terminal::Terminal::Protected).map_err(|e| e.to_string())?;
        Ok(Box::new(Fenced(workspace.fenced_shell()?)))
    }
}

impl FencedTerminal for Fenced {
    fn command(&self, shell: &str, tty: &str) -> std::io::Result<Vec<String>> {
        self.0.command(shell, tty)
    }

    fn env(&self) -> Vec<(String, String)> {
        self.0.env().to_vec()
    }

    fn started(&mut self, group: i32) {
        self.0.started(group);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use earendel_chat::model::TerminalLevel;
    use earendel_chat::terminal::{stream, Launch, Terminals};
    use earendel_chat::Body;
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};

    /// The terminal's text from the SSE frames until it holds `needle` (or 20 s pass).
    async fn read_until(rx: &mut tokio::sync::mpsc::Receiver<Vec<u8>>, text: &mut String, needle: &str) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while !text.contains(needle) {
            let Ok(Some(chunk)) = tokio::time::timeout_at(deadline, rx.recv()).await else { return };
            for line in String::from_utf8_lossy(&chunk).lines() {
                if let Some(data) = line.strip_prefix("data: {\"data\":\"").and_then(|l| l.strip_suffix("\"}")) {
                    text.push_str(&String::from_utf8_lossy(&decode(data)));
                }
            }
        }
    }

    fn decode(b64: &str) -> Vec<u8> {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0);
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

    /// A process whose whole command line is `line` (not one that only mentions it).
    fn running(line: &str) -> bool {
        std::process::Command::new("/usr/bin/pgrep").args(["-f", &format!("^{line}$")]).output().is_ok_and(|o| o.status.success())
    }

    /// A person's shell at the protected level, through a real PTY and the real sandbox: what a
    /// job's command at that level may do it may do, nothing else, until the terminal closes.
    #[tokio::test]
    async fn a_fenced_terminal_keeps_the_person_inside_the_project() {
        let base = std::env::temp_dir().join(format!("earendel-fence-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let base = Removed(base.canonicalize().unwrap());
        let base = &base.0;
        let (project, outside) = (base.join("project"), base.join("outside"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "S3CR3T-VALUE").unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();

        let started = Instant::now();
        let fence = Fences.prepare(&project).expect("the fence is made");
        eprintln!("fence prepared in {} ms", started.elapsed().as_millis());
        let shell = "/bin/zsh".to_string();
        let env = earendel_chat::workspace::shell::environment(&shell, &project, Vec::new(), &fence.env(), &BTreeMap::new());
        let terminals = Terminals::default();
        let launch = Launch { shell, env, cwd: project.clone(), typed: None, conversation_id: None, level: TerminalLevel::Protected, fence: Some(fence) };
        let info = terminals.open(launch, 80, 24).expect("the shell starts");
        let Body::Stream(mut rx) = stream(terminals.get(&info.id).unwrap(), 0).body else { panic!("a stream") };
        let term = terminals.get(&info.id).unwrap();
        let mut text = String::new();
        let lines = [
            "stty size; echo home-$HOME".to_string(),
            "echo in > inside.txt; echo in-$?".into(),
            format!("echo out > {}/x.txt; echo out-$?", outside.display()),
            format!("cat {}/secret.txt; echo read-$?", outside.display()),
            "/usr/bin/open -a Calculator; echo open-$?".into(),
            format!("/usr/bin/curl -s -m 3 http://127.0.0.1:{port}/; echo net-$?"),
            "(sleep 30123 &); echo bg-$?".into(),
            "echo \"python-$(command -v python3)\"".into(),
            "python3 -c \"import os, socket; s = socket.socket(); s.bind(('127.0.0.1', int(os.environ['EARENDEL_TEST_PORTS'].split(',')[0]))); s.listen(); print('listen-' + 'ok')\"".into(),
            "(python3 -c 'import time; time.sleep(61)' fence-keep &); echo kept-$?".into(),
        ];
        for line in &lines {
            term.input(format!("{line}\r").as_bytes()).unwrap();
        }
        read_until(&mut rx, &mut text, "kept-0").await;
        let real_home = std::env::var("HOME").unwrap();
        assert!(text.contains("24 80"), "its own terminal works: {text}");
        assert!(text.contains("home-") && !text.contains(&format!("home-{real_home}\r")), "a private home: {text}");
        assert!(text.contains("in-0") && project.join("inside.txt").is_file(), "the project is written: {text}");
        assert!(!text.contains("out-0") && !outside.join("x.txt").exists(), "nothing written outside: {text}");
        assert!(!text.contains("S3CR3T-VALUE") && !text.contains("read-0"), "nothing read outside: {text}");
        assert!(!text.contains("open-0"), "the Mac's apps are not opened: {text}");
        assert!(!text.contains("net-0") && listener.accept().is_err(), "no connection to a port it was not lent: {text}");
        assert!(running("sleep 30123"), "the background command runs while the terminal is open");
        assert!(text.contains(&format!("python-{}/.earendel/bin-", project.display())), "python3 is the host's, as in a job: {text}");
        assert!(text.contains("listen-ok"), "a server listens on a port it was lent: {text}");
        // A job's command in the same project sweeps what its own run left, not the terminal's.
        let keep = r".*python.* -c import time; time.sleep\(61\) fence-keep";
        for _ in 0..40 {
            if running(keep) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(running(keep));
        let config = earendel_sandbox::HostConfig { python: crate::task_loop::state::host_python(), support_dir: None };
        let mut job = earendel_sandbox::Workspace::new_at(&project, &config, earendel_sandbox::terminal::Terminal::Protected).unwrap();
        let ran = job.run_shell(Some("python3 -c 'print(1)'"), None, 30.0, &earendel_sandbox::runs::Input::None).unwrap();
        assert!(ran.ok, "{:?}", ran.to_json());
        assert!(running(keep), "the terminal's python survives a job's command beside it");

        assert!(terminals.close(&info.id));
        // The shell's private folder (`.earendel-tmp/<id>`); `git/` there keeps the project's git
        // settings from one command to the next.
        let privates = || std::fs::read_dir(project.join(".earendel-tmp")).unwrap().filter(|e| e.as_ref().unwrap().file_name() != "git").count();
        for _ in 0..100 {
            if !running("sleep 30123") && privates() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!running("sleep 30123") && !running(keep), "what the shell left running is swept with it");
        assert_eq!(privates(), 0, "its private folder is gone");
        assert!(!std::fs::read_dir(project.join(".earendel")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("bin-")), "its program links are gone");
    }

    /// A test's folder, removed when the test ends, passed or not.
    struct Removed(std::path::PathBuf);

    impl Drop for Removed {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
