//! The session token (contract §2): 256 random bits, hex, in `chat/session-token` (mode 0600).

use crate::store::{hex, random_bytes, R};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

fn fresh() -> String {
    hex(&random_bytes(32))
}

/// The token in `file`, made at the first start; in memory only when `file` is None.
pub fn load_or_create(file: Option<&Path>) -> R<String> {
    let Some(file) = file else { return Ok(fresh()) };
    if let Ok(text) = std::fs::read_to_string(file) {
        let token = text.trim();
        if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(token.to_string());
        }
    }
    rotate(Some(file))
}

/// A new token, written atomically with mode 0600 (the old one is refused from now on).
pub fn rotate(file: Option<&Path>) -> R<String> {
    let token = fresh();
    if let Some(file) = file {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = file.with_extension(format!("part-{}", crate::store::new_id()));
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        f.write_all(token.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&temp, file)?;
    }
    Ok(token)
}

/// Equal without an early exit on the first different byte.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}
