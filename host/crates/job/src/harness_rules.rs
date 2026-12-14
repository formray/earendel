//! The host's own steering of the developer job, in families a person can turn off one by one
//! (founder rule 2026-12-09: every change that could improve results is a switch in Settings, so
//! that it can be measured). Inventory, origins and measurements:
//! docs/research/harness-rules-inventory.md.
//!
//! Every family is on by default: a job with no setting behaves exactly as before. Off means the
//! host does not intervene there: no note, no refusal, no early stop, no sentence of the opening
//! about it. What keeps a job from damaging files or the Mac (sandbox levels, path checks, protected
//! paths) and what makes a job end (the turn limit, the deadline, the stop of a degenerate stream,
//! the stop after three identical engine failures) is not a family: it is never switched.
//!
//! Where the value comes from: `EARENDEL_RULES_OFF` when set (bench runs: `all`, or a comma list of
//! family names), else developer-settings.json (`"rule_host_notes": false` …, the Capacità page's
//! switches), else all on.

use serde_json::Value;

/// One family of host steering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// Advice the host adds to the conversation or to a tool result: turns left, «every check
    /// passed», «your last turns changed nothing», a restored version already checked, `reflect`
    /// after failed checks, `same_failure`, the undo `note`.
    HostNotes,
    /// The refusal of a whole rewrite of an existing file (`edit_required`, also before its content),
    /// the refusal to delete the file of the shown run (`file_of_the_shown_run`), and the sentences
    /// of the opening and of write_file's description that announce them.
    EditRefusals,
    /// The plan shown again every [`crate::tool_loop::PLAN_REMINDER_CALLS`] calls, the note to mark a
    /// step doing, and «Plan first: call update_plan» in the opening.
    PlanReminders,
    /// The `repeated_call` guard, the delivery after [`crate::tool_loop::NO_PROGRESS_TURNS`] turns
    /// that change nothing and after [`crate::tool_loop::QUIET_TURNS_AFTER_PASS`] quiet turns once
    /// every check passed, and the opening's «Never repeat a call».
    StopRules,
    /// Sentences of the opening written for one past case or that prescribe a verification ritual
    /// ([`OPENING_CASES`]).
    OpeningCases,
    /// The one rework after finish ([`crate::tool_loop::REWORKS_PER_JOB`]): off, a finish is
    /// delivered with the facts of what ran, never sent back.
    Rework,
}

impl Family {
    pub const ALL: [Family; 6] = [Family::HostNotes, Family::EditRefusals, Family::PlanReminders, Family::StopRules, Family::OpeningCases, Family::Rework];

    /// The name in `EARENDEL_RULES_OFF`.
    pub const fn name(self) -> &'static str {
        match self {
            Family::HostNotes => "host_notes",
            Family::EditRefusals => "edit_refusals",
            Family::PlanReminders => "plan_reminders",
            Family::StopRules => "stop_rules",
            Family::OpeningCases => "opening_cases",
            Family::Rework => "rework",
        }
    }

    /// The key in developer-settings.json and the Capacità row's id.
    pub const fn key(self) -> &'static str {
        match self {
            Family::HostNotes => "rule_host_notes",
            Family::EditRefusals => "rule_edit_refusals",
            Family::PlanReminders => "rule_plan_reminders",
            Family::StopRules => "rule_stop_rules",
            Family::OpeningCases => "rule_opening_cases",
            Family::Rework => "rule_rework",
        }
    }

    pub fn from_name(name: &str) -> Option<Family> {
        let name = name.trim();
        Family::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(name) || f.key().eq_ignore_ascii_case(name))
    }

    const fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// Which families are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    off: u8,
}

impl Default for Rules {
    /// All on: today's behaviour.
    fn default() -> Self {
        Rules::ALL_ON
    }
}

/// The environment variable that overrides the settings file (bench runs, never the app).
pub const ENV: &str = "EARENDEL_RULES_OFF";

impl Rules {
    pub const ALL_ON: Rules = Rules { off: 0 };
    pub const ALL_OFF: Rules = Rules { off: 0b11_1111 };

    pub fn on(self, family: Family) -> bool {
        self.off & family.bit() == 0
    }

    pub fn with(self, family: Family, on: bool) -> Rules {
        Rules { off: if on { self.off & !family.bit() } else { self.off | family.bit() } }
    }

    /// The families that are off, by name (journal and bench records).
    pub fn off_names(self) -> Vec<&'static str> {
        Family::ALL.into_iter().filter(|f| !self.on(*f)).map(Family::name).collect()
    }

    /// `EARENDEL_RULES_OFF`'s value: `all`, `none`, or family names separated by commas. `None` when
    /// unset or blank, so the settings file decides. An unknown name is ignored.
    pub fn from_env_value(value: Option<&str>) -> Option<Rules> {
        let value = value.map(str::trim).filter(|v| !v.is_empty())?;
        if value.eq_ignore_ascii_case("all") {
            return Some(Rules::ALL_OFF);
        }
        if value.eq_ignore_ascii_case("none") {
            return Some(Rules::ALL_ON);
        }
        Some(value.split(',').filter_map(Family::from_name).fold(Rules::ALL_ON, |rules, f| rules.with(f, false)))
    }

    /// The families developer-settings.json turns off (`"rule_host_notes": false`); anything else,
    /// a missing or damaged file included, leaves a family on.
    pub fn from_settings(settings: Option<&Value>) -> Rules {
        Family::ALL.into_iter().fold(Rules::ALL_ON, |rules, f| {
            let off = matches!(settings.and_then(|s| s.get(f.key())), Some(Value::Bool(false)));
            rules.with(f, !off)
        })
    }

    /// The rules of a job outside the app (the bench runner, tests): the environment, else all on.
    pub fn from_env() -> Rules {
        Rules::from_env_value(std::env::var(ENV).ok().as_deref()).unwrap_or_default()
    }

    /// The opening without the sentences of the families that are off. Each removal is a fixed
    /// sentence of `jobs_texts/tools_tool_instruction.txt`; a test checks every one is found at
    /// every terminal level, so none fails in silence.
    pub fn opening(self, system: &str) -> String {
        let mut out = system.to_string();
        for (family, from, to) in OPENING_REMOVALS {
            if !self.on(*family) {
                out = out.replace(from, to);
            }
        }
        out
    }

    /// write_file's description without the sentence that announces the rewrite refusal.
    pub fn tool_description(self, name: &str, description: &str) -> Option<String> {
        (name == "write_file" && !self.on(Family::EditRefusals) && description.contains(WRITE_FILE_REFUSAL)).then(|| description.replace(WRITE_FILE_REFUSAL, WRITE_FILE_FREE))
    }
}

/// write_file's description sentence about the rewrite refusal, and what it says when the refusal is off.
pub const WRITE_FILE_REFUSAL: &str = "Create a file, or rewrite one made in this job. A file the project had before: use apply_edit on the lines to change; its whole rewrite (40+ lines) is first refused unless the person asked for one.";
pub const WRITE_FILE_FREE: &str = "Create a file, or rewrite a whole file. For a few lines of an existing file, apply_edit is shorter.";

/// The opening's sentences of [`Family::OpeningCases`], each with the case it came from (inventory).
pub const OPENING_CASES: [&str; 4] = [
    // how_to_work 5: run on every example, compare character by character; a realistic sample with
    // other headers, separators and decimal commas; local time.
    "5. Run the program the way the user will: with run_command, on every example the\n   request gives, and compare its output with the expected output character by\n   character. Your own tests encode your reading of the request; the examples are\n   the user's. A mismatch means the program is wrong, whatever the tests say.\n   When the program reads files the person already has and the request does not fix\n   their format, also run it on one sample written the way such files really look, not\n   the way you assumed: a header worded differently from your guess (other case, accents,\n   units such as (€) or (°C), underscores), a ; separator, decimal commas, a blank last\n   line. It must still work. Where the request fixes the format, the request wins.\n   When it shows the time of day, it shows the Mac's local time, not UTC.\n",
    "  \"Learns from data\" means parameters fitted on data, not a fixed formula.\n",
    "- Values stored and written back but never computed with (identifiers, codes) stay text\n  as written: as numbers they lose leading zeros.\n",
    "Passing runs are enough: once the program has run on the request's examples (or on\none realistic sample when the request gives none) and its checks passed, call finish\nin that turn. Do not run again what already passed on unchanged files, and do not\nbuild tests for cases the request does not name: the person asks for them in the chat.\n",
];

/// (family, sentence, replacement) applied to the opening when the family is off.
pub const OPENING_REMOVALS: &[(Family, &str, &str)] = &[
    (Family::PlanReminders, "0. Plan first: call update_plan with the steps you will take, and keep it current.\n   Read the skills", "0. Read the skills"),
    (Family::EditRefusals, "\n   A file the project had before this job, or any file once the work came back\n   for a problem, is changed with apply_edit, one call per place: its whole\n   rewrite (40 lines or more) costs minutes and is refused at first, as soon as\n   write_file names it, unless the person asked for a rewrite. A file you\n   created in this job you may rewrite.", ""),
    (Family::StopRules, " Never repeat a call whose result\n   you already have: if something failed, change the code or the approach first.", ""),
    (Family::OpeningCases, OPENING_CASES[0], ""),
    (Family::OpeningCases, "6. Make at most", "5. Make at most"),
    (Family::OpeningCases, OPENING_CASES[1], ""),
    (Family::OpeningCases, OPENING_CASES[2], ""),
    (Family::OpeningCases, OPENING_CASES[3], ""),
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn all_on_by_default_and_from_an_unset_or_blank_environment() {
        assert_eq!(Rules::default(), Rules::ALL_ON);
        assert_eq!(Rules::from_env_value(None), None);
        assert_eq!(Rules::from_env_value(Some("  ")), None);
        assert!(Family::ALL.iter().all(|f| Rules::default().on(*f)));
    }

    #[test]
    fn the_environment_turns_off_all_or_named_families() {
        assert_eq!(Rules::from_env_value(Some("all")), Some(Rules::ALL_OFF));
        assert!(Family::ALL.iter().all(|f| !Rules::ALL_OFF.on(*f)));
        assert_eq!(Rules::from_env_value(Some("none")), Some(Rules::ALL_ON));
        let some = Rules::from_env_value(Some("host_notes, rule_rework,unknown")).unwrap();
        assert_eq!(some.off_names(), vec!["host_notes", "rework"]);
    }

    #[test]
    fn the_settings_file_turns_off_only_with_false() {
        assert_eq!(Rules::from_settings(None), Rules::ALL_ON);
        assert_eq!(Rules::from_settings(Some(&json!({"rule_stop_rules": "no", "rule_rework": 0}))), Rules::ALL_ON);
        let rules = Rules::from_settings(Some(&json!({"rule_stop_rules": false, "rule_plan_reminders": true})));
        assert_eq!(rules.off_names(), vec!["stop_rules"]);
    }

    /// Every sentence a family removes is in the opening at every terminal level and with the small
    /// toolset; all on leaves the opening byte for byte; each family removes only its own sentences.
    #[test]
    fn every_removal_is_found_at_every_level_and_all_on_changes_nothing() {
        use crate::developer_tools::{instruction_with, small_toolset_instruction, TOOL_INSTRUCTION};
        for level in ["open", "protected", "strict", "ask"] {
            for web in [false, true] {
                let base = instruction_with(TOOL_INSTRUCTION, level, web);
                for system in [base.clone(), small_toolset_instruction(&base)] {
                    assert_eq!(Rules::ALL_ON.opening(&system), system, "{level}");
                    for (family, from, _) in OPENING_REMOVALS {
                        assert!(system.contains(from), "{level} {family:?}: {from:?} not found");
                    }
                    let off = Rules::ALL_OFF.opening(&system);
                    assert!(!off.contains("Plan first") && !off.contains("is refused at first") && !off.contains("Never repeat a call"), "{level}");
                    assert!(!off.contains("Passing runs are enough") && !off.contains("leading zeros") && !off.contains("character by\n   character"), "{level}");
                    assert!(off.contains("5. Make at most") && !off.contains("6. Make at most"), "{level}");
                    for family in Family::ALL {
                        let one = Rules::ALL_ON.with(family, false).opening(&system);
                        let expected = OPENING_REMOVALS.iter().filter(|(f, _, _)| *f == family).fold(system.clone(), |s, (_, from, to)| s.replace(from, to));
                        assert_eq!(one, expected, "{level} {family:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn write_files_description_drops_the_refusal_only_when_its_family_is_off() {
        let tools: Value = serde_json::from_str(include_str!("jobs_texts/tools_tools.json")).unwrap();
        let description = tools.as_array().unwrap().iter().find(|t| t["function"]["name"] == "write_file").unwrap()["function"]["description"].as_str().unwrap().to_string();
        assert!(description.contains(WRITE_FILE_REFUSAL));
        assert_eq!(Rules::ALL_ON.tool_description("write_file", &description), None);
        let off = Rules::ALL_ON.with(Family::EditRefusals, false).tool_description("write_file", &description).unwrap();
        assert!(!off.contains("refused") && off.contains(WRITE_FILE_FREE));
        assert_eq!(Rules::ALL_OFF.tool_description("apply_edit", &description), None);
    }
}
