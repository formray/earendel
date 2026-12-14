//! Two switches from the study of 2026-12-08 (output/studio-post-x-2026-12-08/RAPPORTO.md, proposal 4),
//! both off by default so a job runs as before until a person or the bench turns one on:
//!
//! - `report_environment` ([`NAME`]): the model says in one call that the Mac's environment, not its
//!   code, is in the way (a program missing, permission denied, a port it may not use, a full disk).
//!   The report is listed among the delivery's facts; the job goes on and the host judges nothing
//!   (founder decision 2026-11-25). Live 2026-11-26: `dd` missing failed 19 commands and «listen
//!   EPERM» came back 27 times in one job, and nobody saw it without reading the journal.
//! - The turn line ([`turn_line`]): «turn 12 of 80 · elapsed 340s» on the newest tool result of every
//!   turn after the first, beside the notes at 10 and 3 turns left that stay as they were.
//!
//! The app reads developer-settings.json (`env_report`, `turn_clock`, Capacità page); the bench and
//! tests set [`ENV_REPORT_SWITCH`] and [`TURN_CLOCK_SWITCH`], which win over the file when set.

use serde_json::{json, Value};
use std::sync::OnceLock;

pub const NAME: &str = "report_environment";
/// (required, optional).
pub const ARGUMENTS: (&[&str], &[&str]) = (&["problem"], &[]);
/// What one report keeps of the model's words.
pub const PROBLEM_CHARS: usize = 300;
/// Distinct reports listed in the delivery; later ones are kept in the job's rows only.
pub const LISTED_PER_JOB: usize = 5;
pub const ENV_REPORT_SWITCH: &str = "EARENDEL_ENV_REPORT";
pub const TURN_CLOCK_SWITCH: &str = "EARENDEL_TURN_CLOCK";
/// The keys of developer-settings.json (absent: off).
pub const ENV_REPORT_KEY: &str = "env_report";
pub const TURN_CLOCK_KEY: &str = "turn_clock";

/// A switch's value as an environment variable gives it: `1`, `true`, `on` → on; `0`, `false`,
/// `off` → off; anything else (or unset) → `None`, the setting decides.
pub fn switch_value(value: Option<&str>) -> Option<bool> {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "true" | "on" | "yes") => Some(true),
        Some("0" | "false" | "off" | "no") => Some(false),
        _ => None,
    }
}

/// A switch from the environment variable `name`, off when it says nothing.
pub fn from_env(name: &str) -> bool {
    switch_value(std::env::var(name).ok().as_deref()).unwrap_or(false)
}

/// Short and generic on purpose: the opening is already long and local models read it every turn.
pub fn tool() -> &'static Value {
    static CELL: OnceLock<Value> = OnceLock::new();
    CELL.get_or_init(|| {
        json!({"type": "function", "function": {
            "name": NAME,
            "description": "Report a problem of this Mac's environment, not of your code, that you cannot fix in the project: a missing program, permission denied, a port you may not use, a full disk. The person sees it in the delivery. The job goes on.",
            "parameters": {"type": "object", "properties": {
                "problem": {"type": "string", "description": "What failed and its error, in one sentence."}
            }, "required": ["problem"]}}})
    })
}

/// The line the model reads on a turn when the turn clock is on.
pub fn turn_line(turn: i64, max_turns: i64, elapsed_s: f64) -> String {
    format!("turn {turn} of {max_turns} · elapsed {}s", elapsed_s.max(0.0).round() as i64)
}

/// The model's words for the delivery: one line, trimmed, at most [`PROBLEM_CHARS`] characters;
/// None when nothing is left.
pub fn problem_text(value: &Value) -> Option<String> {
    let text = value.as_str()?.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return None;
    }
    Some(if text.chars().count() > PROBLEM_CHARS { format!("{}…", text.chars().take(PROBLEM_CHARS - 1).collect::<String>()) } else { text })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_is_on_only_when_its_variable_says_so() {
        for on in ["1", "true", "ON", " yes "] {
            assert_eq!(switch_value(Some(on)), Some(true), "{on}");
        }
        for off in ["0", "false", "Off", "no"] {
            assert_eq!(switch_value(Some(off)), Some(false), "{off}");
        }
        for unset in [None, Some(""), Some("2"), Some("maybe")] {
            assert_eq!(switch_value(unset), None, "{unset:?}");
        }
    }

    #[test]
    fn the_turn_line_names_the_turn_the_limit_and_the_seconds() {
        assert_eq!(turn_line(12, 80, 340.4), "turn 12 of 80 · elapsed 340s");
        assert_eq!(turn_line(2, 80, -1.0), "turn 2 of 80 · elapsed 0s");
    }

    #[test]
    fn a_problem_is_one_bounded_line() {
        assert_eq!(problem_text(&json!("  dd:\n command not found ")).as_deref(), Some("dd: command not found"));
        assert_eq!(problem_text(&json!("   ")), None);
        assert_eq!(problem_text(&json!(3)), None);
        let long = problem_text(&json!("x".repeat(400))).unwrap();
        assert_eq!(long.chars().count(), PROBLEM_CHARS);
    }

    #[test]
    fn the_description_stays_short() {
        let description = tool()["function"]["description"].as_str().unwrap();
        assert!(description.len() < 300, "{}", description.len());
    }
}
