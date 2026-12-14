//! The host follows the app (`EARENDEL_HOST_FOLLOW=Earendel`, set by mac-setup): once the app has
//! been gone for two checks 5 s apart (Quit, a crash or Force Quit) the host sends itself SIGTERM.
//! The app is the one of the host's own bundle ([`app_running`]); the engine and the resident
//! monitor follow it the same way.
//! With the chat without Docker, `chat_server::stop_with_host` then stops Open WebUI and the host
//! ends; so Quit leaves no host and no chat using memory or ports (live test 2026-10-30: five
//! processes were still running 40 s after Quit).

use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Two misses in a row stop the host; one is tolerated (the app restarting).
pub struct AppWatch {
    misses: u32,
    limit: u32,
}

impl AppWatch {
    pub fn new(limit: u32) -> AppWatch {
        AppWatch { misses: 0, limit: limit.max(1) }
    }

    /// `alive`: the app was seen at this check. True: stop now.
    pub fn observe(&mut self, alive: bool) -> bool {
        self.misses = if alive { 0 } else { self.misses + 1 };
        self.misses >= self.limit
    }
}

/// The app this program was started for: `<bundle>/Contents/MacOS/<name>` when the program runs from
/// the same bundle's `Contents/Resources` (the host, the engine and the resident monitor do); `None`
/// outside a bundle (a checkout, a test), where any process named `name` counts.
pub fn own_app(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let resources = exe.parent()?;
    let contents = resources.parent()?;
    (resources.file_name()? == "Resources" && contents.file_name()? == "Contents").then(|| contents.join("MacOS").join(name))
}

/// The executable of `pid` (`proc_pidpath`).
fn executable(pid: i32) -> Option<PathBuf> {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is writable for the size passed.
    let n = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    (n > 0).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(&buffer[..n as usize])))
}

/// This program's own app runs: a process of this user named exactly `name` (`pgrep -a -x`: its own
/// ancestors too, since the Tauri shell starts the host as its child) whose
/// executable is [`own_app`] (live 2026-11-30: a monitor that counted any app named Earendel outlived
/// its own by hours beside a newer build). A failed check counts as running.
pub fn app_running(name: &str) -> bool {
    app_running_at(name, own_app(name).as_deref())
}

/// [`app_running`] for the app at `app`; `None`: any process of this user named `name`.
pub fn app_running_at(name: &str, app: Option<&Path>) -> bool {
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() }.to_string();
    let out = match earendel_child::command("/usr/bin/pgrep").args(["-a", "-x", "-U", &uid, name]).stderr(std::process::Stdio::null()).output() {
        Ok(out) => out,
        Err(_) => return true,
    };
    match out.status.code() {
        Some(0) => {}
        Some(1) => return false,
        _ => return true,
    }
    let Some(app) = app else { return true };
    let app = app.canonicalize().unwrap_or_else(|_| app.to_path_buf());
    String::from_utf8_lossy(&out.stdout).split_whitespace().filter_map(|p| p.parse::<i32>().ok()).any(|pid| match executable(pid) {
        Some(path) => path.canonicalize().unwrap_or(path) == app,
        // Gone between pgrep and this look, or not readable: only an unreadable one counts.
        None => (unsafe { libc::kill(pid, 0) }) == 0,
    })
}

/// Starts the watch when `EARENDEL_HOST_FOLLOW` names the app.
pub fn follow_from_env() {
    let Some(app) = std::env::var("EARENDEL_HOST_FOLLOW").ok().filter(|n| !n.is_empty()) else { return };
    let _ = std::thread::Builder::new().name("follow the app".into()).spawn(move || {
        let mut watch = AppWatch::new(2);
        loop {
            std::thread::sleep(Duration::from_secs(5));
            if watch.observe(app_running(&app)) {
                eprintln!("{app} is no longer running: stopping the host");
                unsafe {
                    libc::raise(libc::SIGTERM);
                }
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_stops_two_checks_after_the_app_is_gone() {
        let mut w = AppWatch::new(2);
        assert!(!w.observe(true));
        assert!(!w.observe(false), "one miss is tolerated (the app restarting)");
        assert!(!w.observe(true), "back: the count starts again");
        assert!(!w.observe(false));
        assert!(w.observe(false));
    }

    #[test]
    fn a_process_that_does_not_exist_is_not_running() {
        assert!(!app_running("earendel-no-such-process-name"));
    }

    /// S7 (Tauri shell, 2026-12-04): the shell starts the host as its own child, so the app is the
    /// host's ancestor, and macOS `pgrep` leaves out its own ancestors unless asked (`-a`): the host
    /// stopped itself ten seconds after start. Here this test process is the ancestor of `pgrep`.
    #[test]
    fn an_app_that_is_an_ancestor_of_the_check_is_running() {
        let mut name = [0u8; 64];
        // SAFETY: the buffer is as long as said; proc_name writes at most that many bytes.
        let len = unsafe { libc::proc_name(std::process::id() as i32, name.as_mut_ptr().cast(), name.len() as u32) };
        assert!(len > 0, "this process's name");
        let name = String::from_utf8_lossy(&name[..len as usize]).to_string();
        let exe = std::env::current_exe().unwrap();
        assert!(app_running_at(&name, Some(&exe)), "{name} at {}", exe.display());
    }

    /// Only the app at the bundle's own path counts: a process of the same name from elsewhere does not.
    #[test]
    fn the_app_is_the_one_at_its_own_path() {
        let dir = std::env::temp_dir().join(format!("earendel-app-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = dir.join("earendel-watched");
        std::fs::copy("/bin/sleep", &app).unwrap();
        let mut running = std::process::Command::new(&app).arg("30").spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let here = app_running_at("earendel-watched", Some(&app));
        let elsewhere = app_running_at("earendel-watched", Some(&dir.join("other/earendel-watched")));
        let any = app_running_at("earendel-watched", None);
        running.kill().unwrap();
        let _ = running.wait();
        let gone = app_running_at("earendel-watched", Some(&app));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(here && any, "the app at its path runs");
        assert!(!elsewhere, "the same name at another path is another app");
        assert!(!gone, "killed, it is gone");
    }
}
