//! The chat's session token (chat-protocol.md §2): `<support>/chat/session-token`, 64 hex
//! characters, made by the host at its first start. The shell only reads it; a missing or
//! malformed file means the host has not made it yet, and the shell asks again.

use std::path::{Path, PathBuf};

pub fn path(support: &Path) -> PathBuf {
    support.join("chat").join("session-token")
}

/// The token, or None when the file is missing or not a token (yet).
pub fn read(support: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path(support)).ok()?;
    let token = text.trim();
    (token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())).then(|| token.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-shell-token-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("chat")).unwrap();
        dir
    }

    #[test]
    fn missing_file_is_none() {
        let dir = scratch("missing");
        assert_eq!(read(&dir), None);
    }

    #[test]
    fn reads_a_token_with_a_newline() {
        let dir = scratch("ok");
        let t = "ab".repeat(32);
        std::fs::write(path(&dir), format!("{t}\n")).unwrap();
        assert_eq!(read(&dir), Some(t));
    }

    #[test]
    fn refuses_a_partial_or_foreign_file() {
        let dir = scratch("bad");
        std::fs::write(path(&dir), "abc").unwrap();
        assert_eq!(read(&dir), None);
        std::fs::write(path(&dir), "z".repeat(64)).unwrap();
        assert_eq!(read(&dir), None);
    }
}
