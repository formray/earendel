//! A voice call's numbers in `<support>/voice.log` (`POST /voice/log`, 1.26.0), one line each, as
//! the 0.5 app's bridge wrote them (packaging/VoiceLog.swift): which input a stream came from, its
//! level, the gate and the gain, a retry without Apple's voice processing, a dead stream, what WebKit
//! did with a sentence of Arc's voice. Only the known keys are written, as numbers, 1/0 or a short
//! input name: never anything the person said.

use serde_json::Value;
use std::io::Write;
use std::path::Path;

pub const EVENTS: [&str; 6] = ["open", "retry", "dead", "level", "stop", "out"];
pub const NUMBERS: [&str; 12] = ["rms", "peak", "floor", "gain", "sent", "after", "channels", "rate", "context", "code", "volume", "ready"];
pub const FLAGS: [&str; 8] = ["plain", "open", "dead", "speaking", "running", "refused", "muted", "paused"];
/// `out`: what WebKit did with a sentence of Arc's voice.
pub const OUTCOMES: [&str; 7] = ["play", "playing", "ended", "pause", "error", "rejected", "stalled"];
/// voice.log is moved to voice.log.1 past this size, so a long call never fills the disk.
pub const LIMIT: u64 = 512 * 1024;

/// The line for a message from the page (after `stamp`), or None when it is not one of ours.
pub fn line(body: &Value, stamp: &str) -> Option<String> {
    let event = body.get("event")?.as_str().filter(|e| EVENTS.contains(e))?;
    let mut parts = vec![stamp.to_string(), event.to_string()];
    for key in NUMBERS {
        let Some(n) = body.get(key).filter(|v| v.is_number()).and_then(Value::as_f64).filter(|n| n.is_finite()) else { continue };
        parts.push(if n == n.round() { format!("{key}={n:.0}") } else { format!("{key}={n:.1}") });
    }
    for key in FLAGS {
        if let Some(b) = body.get(key).and_then(Value::as_bool) {
            parts.push(format!("{key}={}", u8::from(b)));
        }
    }
    if let Some(label) = body.get("label").and_then(Value::as_str) {
        let clean: String = label.chars().filter(|c| *c as u32 >= 0x20 && *c != '"').take(80).collect();
        parts.push(format!("input=\"{clean}\""));
    }
    if let Some(what) = body.get("what").and_then(Value::as_str).filter(|w| OUTCOMES.contains(w)) {
        parts.push(format!("what={what}"));
    }
    if let Some(name) = body.get("name").and_then(Value::as_str) {
        let clean: String = name.chars().filter(char::is_ascii_alphanumeric).take(40).collect();
        if !clean.is_empty() {
            parts.push(format!("name={clean}"));
        }
    }
    Some(parts.join(" "))
}

/// Now, local time, as the log writes it: `yyyy-MM-dd HH:mm:ss.SSS`.
pub fn stamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs() as libc::time_t;
    // SAFETY: localtime_r writes only into `tm`, which lives on this stack frame.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
        return format!("{}.{:03}", now.as_secs(), now.subsec_millis());
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec,
        now.subsec_millis()
    )
}

/// Appends `line` to `path`, first moving a log past [`LIMIT`] to `<path>.1` (the one before goes).
pub fn append(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > LIMIT) {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(path, &old)?;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(format!("{line}\n").as_bytes())
}
