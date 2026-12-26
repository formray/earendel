//! The chat's terminal (contract §4.3): the person's own shell on a PTY on this Mac, as Terminal.app
//! would run it (founder, 2026-11-30: the job's terminal is the Mac's own). Output goes out on SSE
//! (`output` frames, base64 bytes, numbered for `Last-Event-ID`), input, resize and close are
//! commands. Closing a normal PTY ends its shell. For an explicitly persistent
//! session this host owns just the client PTY, never the outer session.

pub(crate) mod assignments;
mod managed;
mod remote;
pub(crate) mod sessions;

use crate::api::{Body, Reply};
use crate::model::{TerminalInfo, TerminalLevel, TerminalSize};
use crate::service::FencedTerminal;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{mpsc, watch};

/// At most this many terminals at once.
pub const MAX_TERMINALS: usize = 16;
/// Output kept for a client that reconnects (bytes, per terminal).
pub const KEPT_BYTES: usize = 1 << 20;
const READ_CHUNK: usize = 16 * 1024;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Out {
    /// (seq, bytes), oldest first.
    chunks: VecDeque<(i64, Vec<u8>)>,
    bytes: usize,
    last: i64,
    /// (seq of the exit frame, exit code)
    exit: Option<(i64, i64)>,
}

pub struct Term {
    info: Mutex<TerminalInfo>,
    /// The fence of a shell at a fenced level, held until the shell has ended.
    fence: Mutex<Option<Box<dyn FencedTerminal>>>,
    master: File,
    pgid: i32,
    out: Mutex<Out>,
    seq: watch::Sender<i64>,
}

impl Term {
    pub fn info(&self) -> TerminalInfo {
        lock(&self.info).clone()
    }

    fn ended(&self) -> bool {
        lock(&self.out).exit.is_some()
    }

    /// Stops what runs in the foreground, as Ctrl-C does.
    pub fn interrupt(&self) -> std::io::Result<()> {
        self.input(b"\x03")
    }

    /// Writes the person's keys.
    pub fn input(&self, bytes: &[u8]) -> std::io::Result<()> {
        (&self.master).write_all(bytes)
    }

    pub fn resize(&self, size: &TerminalSize) -> std::io::Result<()> {
        let ws = winsize(size.cols as u16, size.rows as u16);
        // SAFETY: TIOCSWINSZ reads one winsize from the pointer given.
        if unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &ws) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut info = lock(&self.info);
        info.cols = size.cols;
        info.rows = size.rows;
        Ok(())
    }

    /// Hangs up the shell and what runs in its foreground, then kills them if they stay.
    fn hang_up(&self) {
        if self.ended() {
            return;
        }
        // SAFETY: plain syscalls on ids this terminal made.
        let foreground = unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) };
        let groups = [self.pgid, foreground];
        for g in groups.iter().filter(|g| **g > 1) {
            unsafe { libc::killpg(*g, libc::SIGHUP) };
        }
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            for g in groups.iter().filter(|g| **g > 1) {
                unsafe { libc::killpg(*g, libc::SIGKILL) };
            }
        });
    }

    fn push(&self, bytes: Vec<u8>) {
        let mut out = lock(&self.out);
        out.last += 1;
        let seq = out.last;
        out.bytes += bytes.len();
        out.chunks.push_back((seq, bytes));
        while out.bytes > KEPT_BYTES && out.chunks.len() > 1 {
            if let Some((_, old)) = out.chunks.pop_front() {
                out.bytes -= old.len();
            }
        }
        drop(out);
        self.seq.send_replace(seq);
    }

    fn exited(&self, code: i64) {
        let mut out = lock(&self.out);
        out.last += 1;
        out.exit = Some((out.last, code));
        let seq = out.last;
        drop(out);
        lock(&self.info).exit_code = Some(code);
        self.seq.send_replace(seq);
    }
}

#[derive(Default)]
pub struct Terminals(Mutex<HashMap<String, Arc<Term>>>);

impl Drop for Terminals {
    fn drop(&mut self) {
        for t in lock(&self.0).values() {
            t.hang_up();
        }
    }
}

fn winsize(cols: u16, rows: u16) -> libc::winsize {
    libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 }
}

/// Why a terminal could not start or be used: (status, code, message).
pub type Refusal = (u16, &'static str, String);

/// What a terminal starts: `shell` with exactly `env`, in `cwd`, then `typed` as if the person typed
/// it. Without a fence it is a login shell (`-zsh`, as Terminal does); with one, the fence's command.
pub struct Launch {
    pub shell: String,
    pub env: BTreeMap<String, String>,
    pub cwd: PathBuf,
    pub typed: Option<String>,
    pub conversation_id: Option<String>,
    pub level: TerminalLevel,
    pub fence: Option<Box<dyn FencedTerminal>>,
}

impl Terminals {
    /// The terminals opened for `conversation` (every one with None), oldest first.
    pub fn list(&self, conversation: Option<&str>) -> Vec<TerminalInfo> {
        let mut all: Vec<TerminalInfo> = lock(&self.0).values().map(|t| t.info()).filter(|t| conversation.is_none() || t.conversation_id.as_deref() == conversation).collect();
        all.sort_by_key(|t| t.created_at);
        all
    }

    pub fn get(&self, id: &str) -> Option<Arc<Term>> {
        lock(&self.0).get(id).cloned()
    }

    /// Hangs up and forgets `id`; false when there is no such terminal.
    pub fn close(&self, id: &str) -> bool {
        let Some(t) = lock(&self.0).remove(id) else { return false };
        t.hang_up();
        true
    }

    /// Starts `launch` on a new PTY of `cols`×`rows`.
    pub fn open(&self, launch: Launch, cols: i64, rows: i64) -> Result<TerminalInfo, Refusal> {
        self.open_pty(launch, cols, rows, None)
    }

    fn open_pty(&self, mut launch: Launch, cols: i64, rows: i64, client: Option<Vec<String>>) -> Result<TerminalInfo, Refusal> {
        if lock(&self.0).len() >= MAX_TERMINALS {
            return Err((409, "too_many", format!("at most {MAX_TERMINALS} terminals at once")));
        }
        let (master, mut child) = spawn(&launch, cols as u16, rows as u16, client).map_err(|e| (503, "unavailable", format!("the shell did not start: {e}")))?;
        let reader = master.try_clone().map_err(|e| (503, "unavailable", e.to_string()))?;
        let info = TerminalInfo {
            id: crate::store::new_id(),
            shell: launch.shell,
            cwd: launch.cwd.display().to_string(),
            cols,
            rows,
            created_at: crate::store::now_ms(),
            conversation_id: launch.conversation_id,
            level: launch.level,
            exit_code: None,
        };
        if let Some(fence) = launch.fence.as_mut() {
            fence.started(child.id() as i32);
        }
        let (seq, _) = watch::channel(0);
        let term = Arc::new(Term {
            info: Mutex::new(info.clone()),
            fence: Mutex::new(launch.fence),
            master,
            pgid: child.id() as i32,
            out: Mutex::new(Out::default()),
            seq,
        });
        lock(&self.0).insert(info.id.clone(), term.clone());
        // The PTY keeps it until the shell, past its profile, reads its first line.
        if let Some(line) = launch.typed {
            let _ = term.input(line.as_bytes());
        }
        // The shell's end: its code, and the end of its fence, whose sweep also ends what it left
        // running on the PTY (which would keep the output open).
        let waiter = {
            let term = term.clone();
            std::thread::spawn(move || {
                let code = match child.wait() {
                    Ok(s) => s.code().map(i64::from).unwrap_or_else(|| {
                        use std::os::unix::process::ExitStatusExt;
                        128 + i64::from(s.signal().unwrap_or(0))
                    }),
                    Err(_) => -1,
                };
                drop(lock(&term.fence).take());
                code
            })
        };
        std::thread::spawn(move || {
            let mut reader = reader;
            let mut buf = vec![0u8; READ_CHUNK];
            loop {
                match reader.read(&mut buf) {
                    // EIO once every holder of the PTY's other end has gone.
                    Ok(0) | Err(_) => break,
                    Ok(n) => term.push(buf[..n].to_vec()),
                }
            }
            // The exit frame comes after the last output.
            term.exited(waiter.join().unwrap_or(-1));
        });
        Ok(info)
    }
}

fn spawn(launch: &Launch, cols: u16, rows: u16, client: Option<Vec<String>>) -> std::io::Result<(File, std::process::Child)> {
    let (mut master, mut slave) = (0, 0);
    let ws = winsize(cols, rows);
    // SAFETY: openpty writes the two descriptors it opens; name and termios may be null.
    if unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &ws as *const _ as *mut _) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: both were just opened and are owned here only.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    // The shell must not inherit the PTY's own end.
    unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
    let argv = match (&launch.fence, client) {
        (Some(fence), _) => fence.command(&launch.shell, &tty_name(&slave)?)?,
        (None, Some(command)) => command,
        (None, None) => {
            let name = Path::new(&launch.shell).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            vec![format!("-{name}")]
        }
    };
    let program = if launch.fence.is_some() { argv[0].clone() } else { launch.shell.clone() };
    let mut cmd = Command::new(program);
    cmd.arg0(&argv[0])
        .args(&argv[1..])
        .current_dir(&launch.cwd)
        .env_clear()
        .envs(&launch.env)
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            // A shell in a terminal starts with the job-control signals at their defaults, as
            // Terminal.app's does: a host started from a script's background job ignores SIGINT and
            // SIGQUIT, and the shell and its commands would inherit that (^C would stop nothing).
            for sig in [libc::SIGINT, libc::SIGQUIT, libc::SIGTSTP, libc::SIGTTIN, libc::SIGTTOU, libc::SIGCHLD] {
                libc::signal(sig, libc::SIG_DFL);
            }
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = cmd.spawn()?;
    // The parent's copies of the PTY's other end close with the command.
    drop(cmd);
    Ok((File::from(master), child))
}

/// The device of a PTY's terminal end (`/dev/ttysNNN`).
fn tty_name(fd: &OwnedFd) -> std::io::Result<String> {
    let mut buf = [0 as libc::c_char; 128];
    // SAFETY: ttyname_r writes at most `buf.len()` bytes, NUL included, into `buf`.
    let code = unsafe { libc::ttyname_r(fd.as_raw_fd(), buf.as_mut_ptr(), buf.len()) };
    if code != 0 {
        return Err(std::io::Error::from_raw_os_error(code));
    }
    // SAFETY: on success the name is NUL-terminated within `buf`.
    Ok(unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned())
}

/// The SSE reply of a terminal's output from `after` (frames numbered by `seq`).
pub fn stream(term: Arc<Term>, after: i64) -> Reply {
    let (tx, rx) = mpsc::channel::<Vec<u8>>(64);
    let mut changes = term.seq.subscribe();
    tokio::spawn(async move {
        let mut sent = after;
        loop {
            let (frames, done) = {
                let out = lock(&term.out);
                let mut frames = String::new();
                let from = sent;
                for (seq, bytes) in out.chunks.iter().filter(|(s, _)| *s > from) {
                    frames.push_str(&format!("id: {seq}\nevent: output\ndata: {{\"data\":\"{}\"}}\n\n", base64(bytes)));
                    sent = *seq;
                }
                let done = match out.exit {
                    Some((seq, code)) if seq > sent => {
                        frames.push_str(&format!("id: {seq}\nevent: exit\ndata: {{\"code\":{code}}}\n\n"));
                        true
                    }
                    Some(_) => true,
                    None => false,
                };
                (frames, done)
            };
            if !frames.is_empty() && tx.send(frames.into_bytes()).await.is_err() {
                return;
            }
            if done {
                return;
            }
            match tokio::time::timeout(crate::api::KEEP_ALIVE, changes.changed()).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => return,
                Err(_) => {
                    if tx.send(b": keep-alive\n\n".to_vec()).await.is_err() {
                        return;
                    }
                }
            }
        }
    });
    Reply {
        status: 200,
        headers: vec![
            ("Content-Type".into(), "text/event-stream; charset=utf-8".into()),
            ("Cache-Control".into(), "no-store".into()),
            ("X-Accel-Buffering".into(), "no".into()),
        ],
        body: Body::Stream(rx),
    }
}

pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_is_the_standard_alphabet_with_padding() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"f"), "Zg==");
        assert_eq!(super::base64(b"fo"), "Zm8=");
        assert_eq!(super::base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(super::base64(&[0xff, 0xfe, 0x00]), "//4A");
    }
}
