//! `.earendel/routines.json` in a project folder: host-owned (the sandbox never lets a model
//! write `.earendel`), replaced atomically, never silently reset when damaged.

use super::Routine;
use serde_json::{json, Value};
use std::path::Path;

pub const FILE: &str = ".earendel/routines.json";

pub fn load(project: &Path) -> Result<Vec<Routine>, String> {
    let text = match std::fs::read_to_string(project.join(FILE)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("routines unreadable: {e}")),
    };
    let value: Value = serde_json::from_str(&text).map_err(|e| format!("routines damaged: {e}"))?;
    if value["format"] != 1 {
        return Err("routines: unknown format".into());
    }
    value["routines"].as_array().ok_or("routines: no list")?.iter().map(Routine::from_json).collect()
}

pub fn save(project: &Path, routines: &[Routine]) -> Result<(), String> {
    let path = project.join(FILE);
    let dir = path.parent().ok_or("routines: no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let body = json!({"format": 1, "routines": routines.iter().map(|r| {
        let mut data = r.to_json();
        if !r.recent_events.is_empty() { data["recent_events"] = json!(r.recent_events); }
        data
    }).collect::<Vec<_>>()});
    let text = serde_json::to_string_pretty(&body).map_err(|e| e.to_string())? + "\n";
    let temp = dir.join(format!(".routines.{}.tmp", std::process::id()));
    std::fs::write(&temp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        e.to_string()
    })
}
