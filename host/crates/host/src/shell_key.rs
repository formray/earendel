//! The Tauri shell's confirmation key (N12.31, agreed with session 7): when the shell starts the
//! host it passes 32 random bytes on a pipe whose descriptor `EARENDEL_SHELL_KEY_FD` names. The host
//! reads them once at start, closes the pipe and removes the variable, so no command a job runs
//! inherits either. A host started without the variable (the 0.5.x Swift app, the bench, tests) has
//! no key and behaves as before. The key is kept in memory only; the shell sends it back as 64
//! lowercase hex characters in `X-Earendel-Shell-Confirm`, and only with no `Origin` and no
//! `Sec-Fetch-Site` (never from a page).

use std::io::Read;
use std::sync::OnceLock;

pub const ENV: &str = "EARENDEL_SHELL_KEY_FD";
pub const HEADER: &str = "x-earendel-shell-confirm";
pub const LEN: usize = 32;

static KEY: OnceLock<Option<[u8; LEN]>> = OnceLock::new();

/// Reads the key when the shell passed one (call first in `main`, before any thread starts).
/// Err: the variable is set but the key could not be read; the host must not start.
pub fn read_at_start() -> Result<(), String> {
    let Ok(fd) = std::env::var(ENV) else {
        let _ = KEY.set(None);
        return Ok(());
    };
    std::env::remove_var(ENV);
    let key = read_fd(&fd)?;
    let _ = KEY.set(Some(key));
    Ok(())
}

/// Exactly 32 bytes from the descriptor `fd` (a decimal number above 2), which is then closed.
pub fn read_fd(fd: &str) -> Result<[u8; LEN], String> {
    use std::os::fd::FromRawFd;
    let number: i32 = fd.trim().parse().map_err(|_| format!("{ENV} is not a file descriptor: {fd:?}"))?;
    if number <= 2 {
        return Err(format!("{ENV} names a standard stream ({number})"));
    }
    // SAFETY: the shell opened this descriptor for the host alone; it is owned (and closed) here once.
    let mut pipe = unsafe { std::fs::File::from_raw_fd(number) };
    let mut key = [0u8; LEN];
    let mut got = 0;
    while got < LEN {
        match pipe.read(&mut key[got..]) {
            Ok(0) => return Err(format!("the shell's key ended after {got} of {LEN} bytes")),
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("the shell's key could not be read: {e}")),
        }
    }
    Ok(key)
}

/// The key, when the shell started this host with one.
pub fn key() -> Option<[u8; LEN]> {
    KEY.get().copied().flatten()
}

/// Whether `presented` (the header's value) is `key`, compared in constant time.
pub fn matches(key: &[u8; LEN], presented: &str) -> bool {
    let presented = presented.trim();
    let expected: String = key.iter().map(|b| format!("{b:02x}")).collect();
    earendel_chat::token::same(presented, &expected)
}

/// Whether a request carries the shell's key the shell's way: the right key, no `Origin` and no
/// `Sec-Fetch-Site` (a browser always sends one of them on the calls a page makes).
pub fn from_shell(key: &[u8; LEN], presented: Option<&str>, origin: Option<&str>, fetch_site: Option<&str>) -> bool {
    origin.map_or(true, str::is_empty) && fetch_site.map_or(true, str::is_empty) && presented.is_some_and(|p| matches(key, p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::fd::IntoRawFd;

    fn pipe_with(bytes: &[u8]) -> String {
        let (reader, mut writer) = std::io::pipe().unwrap();
        writer.write_all(bytes).unwrap();
        drop(writer);
        reader.into_raw_fd().to_string()
    }

    #[test]
    fn the_key_is_read_whole_from_the_pipe_and_a_short_one_is_refused() {
        let key: Vec<u8> = (0..32).collect();
        assert_eq!(read_fd(&pipe_with(&key)).unwrap().to_vec(), key);
        let short = read_fd(&pipe_with(&key[..20])).unwrap_err();
        assert!(short.contains("20 of 32"), "{short}");
        assert!(read_fd("1").is_err(), "a standard stream is never the key's pipe");
        assert!(read_fd("x").is_err());
    }

    #[test]
    fn only_the_shell_way_counts() {
        let key = [7u8; LEN];
        let hex = "07".repeat(32);
        assert!(from_shell(&key, Some(&hex), None, None));
        assert!(!from_shell(&key, Some(&"08".repeat(32)), None, None), "a wrong key");
        assert!(!from_shell(&key, Some(&hex), Some("tauri://localhost"), None), "from a page");
        assert!(!from_shell(&key, Some(&hex), None, Some("same-origin")), "from a browser");
        assert!(!from_shell(&key, None, None, None));
    }
}
