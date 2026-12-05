//! Port of `scripts/developer_settings.py`: the developer engine, read once per job from the
//! Earendel support folder (M1.3).
//!
//! The default is the tool loop with reviewer v2 (Arc Heavy reviewing when installed). The
//! previous plan actor with review v1 stays available behind the app menu item "Usa il motore
//! di sviluppo precedente", which writes {"engine": "plan"} to developer-settings.json, until the
//! bench shows parity and it is removed. Only that explicit value selects it: a missing, damaged
//! or unknown file means the default.

use crate::resident_model::io::{self, Overrides, PyExc, PyResult, Val};
use crate::resident_model::{Config, Native, Resident};
use serde_json::Value;
use std::path::PathBuf;

pub const FILE: &str = "developer-settings.json";
pub const ENGINES: [&str; 2] = ["plan", "tools"];
pub const DEFAULT: &str = "tools";

pub fn path(resident: &Resident) -> PyResult<PathBuf> {
    if let Some(r) = resident.over.call("path", vec![]) {
        return io::path_param(&r?).ok_or_else(|| PyExc::new("TypeError", "expected a path"));
    }
    Ok(resident.support_dir()?.join(FILE))
}

pub fn engine(resident: &Resident) -> PyResult<String> {
    engine_at(path(resident))
}

/// `engine()` reading the settings file at `path` (`path()`'s result).
pub fn engine_at(path: PyResult<PathBuf>) -> PyResult<String> {
    let value = match path.and_then(|p| io::read_text(&p)).and_then(|t| io::loads_str(&t)) {
        Ok(v) => v,
        Err(e) if e.is("OSError") || e.is("ValueError") => return Ok(DEFAULT.into()),
        Err(e) => return Err(e),
    };
    let choice = match &value {
        Val::Dict(_) => io::val_get(&value, "engine")?,
        _ => None,
    };
    Ok(match choice {
        Some(Val::Str(s)) if ENGINES.contains(&s.as_str()) => s.clone(),
        _ => DEFAULT.into(),
    })
}

/// Subagents (`delegate`, developer_subagent): on unless the file says `"delegate": false` (the
/// Capacità page's switch). A missing or damaged file means on (2026-10-30: the final5 live test
/// found them never used, because nothing turned them on).
pub fn delegate_at(path: &std::path::Path) -> bool {
    let value = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok());
    !matches!(value.as_ref().and_then(|v| v.get("delegate")), Some(Value::Bool(false)))
}

/// `"toolset"`: `small` offers the small toolset (earendel_job::developer_tools::SMALL_TOOLSET_DEFERRED
/// found with find_tools), `full` the whole table; anything else (or no file) leaves the job's default.
pub fn small_toolset_at(path: &std::path::Path) -> Option<bool> {
    let value = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())?;
    match value.get("toolset").and_then(Value::as_str).map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("small") => Some(true),
        Some(v) if v.eq_ignore_ascii_case("full") => Some(false),
        _ => None,
    }
}

/// developer-settings.json in this Mac's support folder (production).
pub fn current_path() -> PyResult<PathBuf> {
    let over = Overrides::none();
    path(&Resident { cfg: Config::from_env()?, sys: &Native, over: &over })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// test_developer_engine_setting.SettingTests.test_the_tool_loop_is_the_default_and_only_explicit_plan_selects_the_previous_engine
    #[test]
    fn only_explicit_plan_selects_the_previous_engine() {
        let dir = std::env::temp_dir().join(format!("earendel-settings-{}", io::uuid4_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        let engine = || engine_at(Ok(file.clone())).unwrap();
        assert_eq!(engine(), "tools"); // no file
        for text in ["not json", "[]", "{\"engine\": \"goose\"}", "{\"engine\": true}", "{}", "{\"engine\": \"tools\"}", "\u{feff}{\"engine\": \"plan\"}"] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(engine(), "tools", "{text}");
        }
        std::fs::write(&file, "{\"engine\": \"plan\"}").unwrap();
        assert_eq!(engine(), "plan");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 0.5.0 s3: `"toolset": "small"` offers the small toolset; `"full"` keeps the whole table even
    /// when EARENDEL_TOOLSET asks for the small one; anything else leaves the job's default.
    #[test]
    fn the_toolset_setting_is_small_full_or_the_default() {
        let dir = std::env::temp_dir().join(format!("earendel-settings-{}", io::uuid4_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        assert_eq!(small_toolset_at(&file), None); // no file
        for (text, want) in [("{\"toolset\": \"small\"}", Some(true)), ("{\"toolset\": \"full\"}", Some(false)), ("{\"toolset\": 3}", None), ("{}", None), ("not json", None)] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(small_toolset_at(&file), want, "{text}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
