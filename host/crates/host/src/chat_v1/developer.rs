//! The developer job's settings for the new chat's pages (6b's gap B.2): `developer-settings.json`,
//! which the Swift app wrote itself. `GET /earendel/chat/v1/developer-settings` answers the file as a
//! job reads it (`engine`: `tools` unless the file says `plan`; `delegate`: on unless it says
//! `false`). `PATCH` takes those two keys, refuses a value a job would not read as given (`400`),
//! keeps every other key of the file and answers the new settings. Neither key gives Arc more room
//! (the engine and the helpers run under the same terminal level and approvals), so nothing waits
//! for the shell.

use super::arc::Answer;
use crate::developer_settings::{delegate_at, engine_at, ENGINES};
use serde_json::{json, Map, Value};
use std::path::Path;

pub const ROUTE: &str = "/earendel/chat/v1/developer-settings";

fn error(status: u16, code: &str, message: &str) -> Answer {
    Answer { status, body: json!({"error": {"code": code, "message": message}}) }
}

/// The settings as a job reads them.
pub fn view(path: &Path) -> Value {
    let engine = engine_at(Ok(path.to_path_buf())).unwrap_or_else(|_| crate::developer_settings::DEFAULT.to_string());
    json!({"engine": engine, "delegate": delegate_at(path)})
}

/// The file's keys as written (none when it is missing or damaged).
fn raw(path: &Path) -> Map<String, Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn checked(value: &Value) -> Result<Map<String, Value>, String> {
    let Some(patch) = value.as_object() else { return Err("the body is not an object".into()) };
    for (k, v) in patch {
        match k.as_str() {
            "engine" if v.as_str().is_some_and(|e| ENGINES.contains(&e)) => {}
            "engine" => return Err(format!("engine: one of {}", ENGINES.join(", "))),
            "delegate" if v.is_boolean() => {}
            "delegate" => return Err("delegate: true or false".into()),
            other => return Err(format!("unknown setting: {other}")),
        }
    }
    Ok(patch.clone())
}

fn write(path: &Path, value: &Map<String, Value>) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let temporary = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(&temporary, text).map_err(|e| e.to_string())?;
    std::fs::rename(&temporary, path).map_err(|e| e.to_string())
}

/// `GET /developer-settings`.
pub fn get(path: &Path) -> Answer {
    Answer { status: 200, body: view(path) }
}

/// `PATCH /developer-settings`: applied (`200` with the settings) or refused (`400`).
pub fn patch(path: &Path, body: &[u8]) -> Answer {
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return error(400, "invalid", "the body is not JSON") };
    let patch = match checked(&value) {
        Ok(p) => p,
        Err(why) => return error(400, "invalid", &why),
    };
    let mut next = raw(path);
    next.extend(patch);
    match write(path, &next) {
        Ok(()) => get(path),
        Err(e) => error(500, "storage", &e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-devsettings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("developer-settings.json")
    }

    #[test]
    fn the_page_reads_what_a_job_reads_and_writes_keeping_the_files_other_keys() {
        let path = scratch("rw");
        assert_eq!(get(&path).body, json!({"engine": "tools", "delegate": true}), "no file: the defaults");
        std::fs::write(&path, r#"{"engine": "goose", "note": 1}"#).unwrap();
        assert_eq!(get(&path).body["engine"], "tools", "an unknown engine reads as the default");
        let changed = patch(&path, br#"{"engine": "plan", "delegate": false}"#);
        assert_eq!((changed.status, changed.body.clone()), (200, json!({"engine": "plan", "delegate": false})));
        let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(file, json!({"engine": "plan", "delegate": false, "note": 1}));
        // What a job reads from the same file.
        assert_eq!(engine_at(Ok(path.clone())).unwrap(), "plan");
        assert!(!delegate_at(&path));
        assert_eq!(patch(&path, br#"{"delegate": true}"#).body, json!({"engine": "plan", "delegate": true}));
    }

    #[test]
    fn a_value_a_job_would_not_read_as_given_is_refused() {
        let path = scratch("bad");
        for body in [&br#"{"engine": "goose"}"#[..], br#"{"engine": true}"#, br#"{"delegate": "no"}"#, br#"{"speed": 1}"#, b"[]", b"not json"] {
            let answer = patch(&path, body);
            assert_eq!(answer.status, 400, "{}", String::from_utf8_lossy(body));
            assert_eq!(answer.body["error"]["code"], "invalid");
        }
        assert!(!path.exists(), "nothing written");
    }
}
