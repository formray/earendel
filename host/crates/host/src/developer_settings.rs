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

/// The families of the host's steering a job runs with (earendel_job::harness_rules): `env`, the
/// value of `EARENDEL_RULES_OFF`, when set (bench runs); else the file's `"rule_…": false` keys (the
/// Capacità page's switches); else all on. A missing or damaged file means all on.
pub fn rules_at(path: &std::path::Path, env: Option<&str>) -> earendel_job::harness_rules::Rules {
    use earendel_job::harness_rules::Rules;
    if let Some(rules) = Rules::from_env_value(env) {
        return rules;
    }
    let value = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok());
    Rules::from_settings(value.as_ref())
}

/// `"brief": true` asks for the separate brief before the tool loop (the Capacità page's switch, the
/// same as `EARENDEL_BRIEF=1`); `false` keeps it off; anything else leaves the job's default (off).
pub fn brief_at(path: &std::path::Path) -> Option<bool> {
    let value = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())?;
    value.get("brief").and_then(Value::as_bool)
}

/// Whether a new job runs the separate brief: `EARENDEL_BRIEF` (`env`) when set, else the file's
/// switch ([`brief_at`]), else off (0.5.0's default; B14: the new chat's runner asked every job for it).
pub fn brief_for_job(env: Option<&str>, path: &std::path::Path) -> bool {
    match env {
        Some(value) => crate::developer_runtime::jobs::brief_wanted(Some(value)),
        None => brief_at(path).unwrap_or(false),
    }
}

/// A switch that is off unless the file says `"key": true` (`env_report`, `turn_clock`: the study of
/// 2026-12-08, earendel_job::env_report). A missing or damaged file means off.
pub fn switch_on_at(path: &std::path::Path, key: &str) -> bool {
    let value = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok());
    matches!(value.as_ref().and_then(|v| v.get(key)), Some(Value::Bool(true)))
}

/// A default-off switch for a new job: the environment variable `env` when it says on or off (the
/// bench, tests), else the file's key ([`switch_on_at`]).
pub fn switch_for_job(env: Option<&str>, path: &std::path::Path, key: &str) -> bool {
    earendel_job::env_report::switch_value(env).unwrap_or_else(|| switch_on_at(path, key))
}

/// `use_app` for a new job: `EARENDEL_USE_APP` when it says on or off, else on unless the file says
/// `"use_app": false` (on by default, founder 2026-12-10). A missing or damaged file means on.
pub fn use_app_for_job(env: Option<&str>, path: &std::path::Path) -> bool {
    on_by_default_for_job(env, path, earendel_job::app_use::KEY)
}

/// A switch on by default for a new job: the variable `env` when it says on or off, else on unless the
/// file says `"key": false`. A missing or damaged file means on (`use_app`, `self_check`).
pub fn on_by_default_for_job(env: Option<&str>, path: &std::path::Path, key: &str) -> bool {
    earendel_job::env_report::switch_value(env).unwrap_or_else(|| {
        let value = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok());
        !matches!(value.as_ref().and_then(|v| v.get(key)), Some(Value::Bool(false)))
    })
}

/// The Capacità switches a new job runs with, from the settings file at `path`, each variable winning
/// when set: the toolset (`EARENDEL_TOOLSET` already sets the job's default, so only the file's choice
/// is passed), the steering families (`EARENDEL_RULES_OFF`), `report_environment`
/// (`EARENDEL_ENV_REPORT`) and the turn clock (`EARENDEL_TURN_CLOCK`). The app's own jobs and the new
/// chat's read them here (C8: the chat's never did).
pub fn job_switches(path: &std::path::Path) -> earendel_job::job_runner::Switches {
    use earendel_job::env_report as er;
    let env = |name: &str| std::env::var(name).ok();
    earendel_job::job_runner::Switches {
        small_toolset: small_toolset_at(path),
        rules: rules_at(path, env(earendel_job::harness_rules::ENV).as_deref()),
        env_report: switch_for_job(env(er::ENV_REPORT_SWITCH).as_deref(), path, er::ENV_REPORT_KEY),
        turn_clock: switch_for_job(env(er::TURN_CLOCK_SWITCH).as_deref(), path, er::TURN_CLOCK_KEY),
        web_data: switch_for_job(env(earendel_job::developer_tools::WEB_DATA_SWITCH).as_deref(), path, earendel_job::developer_tools::WEB_DATA_KEY),
        use_app: use_app_for_job(env(earendel_job::app_use::SWITCH).as_deref(), path),
        self_check: on_by_default_for_job(env(earendel_job::self_check::SWITCH).as_deref(), path, earendel_job::self_check::KEY),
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

    /// 2026-12-09: the steering families are on with no file, off one by one with `false`, and the
    /// environment (bench runs) wins over the file.
    #[test]
    fn the_rules_are_on_unless_the_file_or_the_environment_turns_them_off() {
        use earendel_job::harness_rules::{Family, Rules};
        let dir = std::env::temp_dir().join(format!("earendel-settings-{}", io::uuid4_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        assert_eq!(rules_at(&file, None), Rules::ALL_ON, "no file");
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(rules_at(&file, None), Rules::ALL_ON, "a damaged file");
        std::fs::write(&file, "{\"rule_stop_rules\": false, \"rule_host_notes\": true}").unwrap();
        assert_eq!(rules_at(&file, None), Rules::ALL_ON.with(Family::StopRules, false));
        assert_eq!(rules_at(&file, Some("all")), Rules::ALL_OFF, "the environment wins");
        assert_eq!(rules_at(&file, Some("none")), Rules::ALL_ON);
        assert_eq!(rules_at(&file, Some(" ")), Rules::ALL_ON.with(Family::StopRules, false), "a blank variable leaves the file");
        assert_eq!(brief_at(&file), None);
        std::fs::write(&file, "{\"brief\": true}").unwrap();
        assert_eq!(brief_at(&file), Some(true));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 2026-12-10: use_app is on with no file, a damaged file or anything but `false`; the variable
    /// wins when it says on or off.
    #[test]
    fn use_app_is_on_unless_the_file_or_the_variable_says_off() {
        let dir = std::env::temp_dir().join(format!("earendel-settings-{}", io::uuid4_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        assert!(use_app_for_job(None, &file), "no file: on");
        for (text, want) in [("{}", true), ("not json", true), (r#"{"use_app": "false"}"#, true), (r#"{"use_app": true}"#, true), (r#"{"use_app": false}"#, false)] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(use_app_for_job(None, &file), want, "{text}");
            assert!(use_app_for_job(Some("1"), &file), "{text}: the variable turns it on");
            assert!(!use_app_for_job(Some("0"), &file), "{text}: the variable turns it off");
            assert_eq!(use_app_for_job(Some("maybe"), &file), want, "{text}: an unclear variable leaves the file");
        }
        std::fs::write(&file, r#"{"use_app": false}"#).unwrap();
        assert!(!job_switches(&file).use_app || std::env::var(earendel_job::app_use::SWITCH).is_ok(), "job_switches reads it");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Study 2026-12-08: `env_report` and `turn_clock` are off unless the file says `true`; the
    /// environment variable wins when it says on or off, so the bench never needs the person's file.
    #[test]
    fn default_off_switches_read_true_only_and_the_variable_wins() {
        let dir = std::env::temp_dir().join(format!("earendel-settings-{}", io::uuid4_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        for key in ["env_report", "turn_clock", "web_data"] {
            assert!(!switch_on_at(&file, key), "no file: off");
            for (text, want) in [("{}", false), ("not json", false), (r#"{"K": false}"#, false), (r#"{"K": "true"}"#, false), (r#"{"K": true}"#, true)] {
                std::fs::write(&file, text.replace('K', key)).unwrap();
                assert_eq!(switch_on_at(&file, key), want, "{text}");
                assert_eq!(switch_for_job(None, &file, key), want, "{text}: no variable, the file decides");
                assert!(switch_for_job(Some("1"), &file, key), "{text}: the variable turns it on");
                assert!(!switch_for_job(Some("0"), &file, key), "{text}: the variable turns it off");
                assert_eq!(switch_for_job(Some("maybe"), &file, key), want, "{text}: an unclear variable leaves the file");
            }
        }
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
