//! Impostazioni of Arc that the host applies (packaging/ArcSettings.swift writes them): one JSON
//! file, `arc-settings.json`, beside developer-settings.json, read at each job, each connector
//! write and each chat request (the chat's filter reads the same file through
//! [`ENV`]). A missing file, key or a damaged value is today's behaviour; numbers are clamped to the
//! ranges the app offers, so no value outside them reaches a job.

use serde_json::Value;
use std::path::{Path, PathBuf};

pub const FILE: &str = "arc-settings.json";
/// The chat's environment names the file here (scripts/context_budget.py `arc_choices`).
pub const ENV: &str = "EARENDEL_ARC_SETTINGS";

/// One concrete, checkable instruction per personality; the chat's filter puts it at the end of the
/// person's turn and it is the last of a job's context lines (live final28p: a «Tono: …» line in the system head
/// changed nothing). The filter keeps the same lines (`PERSONALITIES` in context_budget.py, checked by
/// a test below).
pub const PERSONALITIES: [(&str, &str); 4] = [
    ("concisa", "Personalità scelta dalla persona: concisa. Rispondi con al massimo 40 parole in tutto, senza introduzione, elenchi né riepilogo: solo la risposta."),
    ("calorosa", "Personalità scelta dalla persona: calorosa. Apri con una frase di incoraggiamento rivolta alla persona, resta preciso e chiudi offrendo un aiuto in più."),
    ("didattica", "Personalità scelta dalla persona: didattica. Spiega in passi numerati, ognuno con il suo perché, e chiudi con un esempio concreto."),
    ("tecnica", "Personalità scelta dalla persona: tecnica. Usa i termini tecnici esatti e i nomi propri delle cose, senza analogie né frasi di cortesia."),
];
/// [`PERSONALITIES`] when Earendel is in English (`PERSONALITIES_EN` in context_budget.py).
pub const PERSONALITIES_EN: [(&str, &str); 4] = [
    ("concisa", "Personality the person chose: concise. Answer in at most 40 words in all, with no introduction, lists or summary: only the answer."),
    ("calorosa", "Personality the person chose: warm. Open with a sentence of encouragement addressed to the person, stay precise and close by offering further help."),
    ("didattica", "Personality the person chose: teaching. Explain in numbered steps, each with its reason, and close with a concrete example."),
    ("tecnica", "Personality the person chose: technical. Use the exact technical terms and the proper names of things, without analogies or courtesy phrases."),
];

/// (key, lowest, highest, today's value).
pub const LIMITS: [(&str, i64, i64, i64); 6] = [
    ("max_turns", 20, 200, earendel_job::developer_tools::MAX_TURNS),
    ("generation_retries", 0, 3, earendel_job::developer_tools::GENERATION_RETRIES as i64),
    ("read_limit_kb", 8, 128, (earendel_job::developer_tools::READ_LIMIT_BYTES / 1024) as i64),
    // 16 KiB by default since the audit of 2026-11-29 (3 KiB hid a failed run's error), up to the 32 KiB
    // the sandbox keeps of each stream (exec.rs MAX_OUTPUT_BYTES); the rest is read with command_status.
    ("output_excerpt_bytes", 1024, 32768, earendel_job::developer_tools::OUTPUT_EXCERPT_BYTES as i64),
    ("max_helpers", 1, 4, 4),
    // Impostazioni › Modelli › Sotto-agenti: a subagent's steps. No minutes since 2026-11-29 (founder:
    // no time cap cuts a slow model); a `helper_minutes` an older build wrote is not read.
    ("helper_turns", 4, 40, earendel_job::developer_subagent::MAX_TURNS),
];

/// A helper's thinking: "off" (none), "normal" (today's budget) or "deep" (four times it).
pub const HELPER_EFFORTS: [(&str, i64); 3] = [("off", 0), ("normal", earendel_job::developer_subagent::THINK_BUDGET_BYTES), ("deep", 4 * earendel_job::developer_subagent::THINK_BUDGET_BYTES)];

#[derive(Debug, Clone, PartialEq)]
pub struct ArcSettings {
    pub personality: String,
    /// An IANA zone; "" is the Mac's.
    pub time_zone: String,
    pub redact_secrets: bool,
    /// How long a connector write waits for a yes (connectors.rs `PENDING_TTL`), 2 to 30 minutes.
    pub approval_minutes: u64,
    /// "never" (default, as before), "risky" or "always" (command_approval.rs).
    pub approval_mode: String,
    /// Commands the person allowed for good («Consenti sempre»), as command_approval::shown writes them.
    pub allow_commands: Vec<String>,
    /// How open a job's terminal is (founder decisions 2026-11-26 and 2026-11-29): "open" (the
    /// default: the Mac's own terminal, no sandbox), "protected" (a normal terminal in the project
    /// folder, closed outside) or "ask" (protected, and what goes outside is asked one command at a time).
    pub terminal_level: String,
    pub max_turns: i64,
    pub generation_retries: usize,
    pub read_limit_bytes: usize,
    pub output_excerpt_bytes: usize,
    pub max_helpers: usize,
    pub helper_turns: i64,
    /// Thinking bytes of a helper's turn (HELPER_EFFORTS); 0 is no thinking.
    pub helper_think_bytes: i64,
    /// Read an attached document before its question (task_loop/prewarm.rs). Off by default: live
    /// final28a it made the first answer slower (LEARNINGS 2026-11-03).
    pub prewarm_documents: bool,
    /// The router reads that an answer to read in the chat is chat whatever its format (JSON, YAML, a
    /// table), and file only when a file is asked for (chat_agent `router_system`). On by default since
    /// 0.6.0-rc.15 (founder 2026-12-09: quick check 15/15 with it on, 14/15 off).
    pub format_answers_in_chat: bool,
    /// How much Arc thinks while it works, per model (Impostazioni › Modelli; earendel_core::thinking
    /// level ids, or `effort:<value>`): a model not here keeps its line of the table (Automatico:
    /// the job's measured rules).
    pub job_thinking: std::collections::BTreeMap<String, String>,
}

/// A stored choice may be from the previous model in the same slot. An unavailable
/// table must not discard a valid choice. Match the composer when a table is present.
pub(crate) fn available_level<'a>(value: &'a str, row: &'a Value) -> Option<&'a str> {
    use earendel_core::thinking::{AUTO, OFF, ON};
    let id = value.strip_prefix("effort:").unwrap_or(value);
    if id.is_empty() || id == AUTO { return None; }
    let Some(levels) = row["levels"].as_array() else { return Some(id) };
    let id = match id { "off" | "none" | "false" => OFF, "on" | "true" => ON, other => other };
    if levels.iter().any(|l| l["id"] == id) { return Some(id); }
    // The engine orders named efforts from lowest to highest.
    if id == OFF {
        return levels.first()?.get("id")?.as_str().filter(|l| *l != ON);
    }
    None
}

impl ArcSettings {
    pub(crate) fn job_level_in(&self, chosen: Option<&str>, model: &str, row: &Value) -> Option<String> {
        let default = row["job_default"].as_str();
        if !row["levels"].is_array() { return self.job_level(chosen, model, default); }
        use earendel_core::thinking::{OFF, ON, OLD_LEVELS};
        [chosen, self.job_thinking.get(model).map(String::as_str), default].into_iter().flatten()
            .filter(|l| level_shape(l) && !OLD_LEVELS.contains(l))
            .find_map(|l| available_level(l, row))
            .map(|l| if l == OFF || l == ON { l.to_string() } else { format!("effort:{l}") })
    }

    /// The level a job thinks at: the one the person chose for it in the chat (`chosen`, not
    /// Automatico), else this model's in Impostazioni › Modelli, else the model's line of the
    /// engine's table (`table_default`, earendel_core::thinking `job_default`), else none (the
    /// measured rules).
    pub fn job_level(&self, chosen: Option<&str>, model: &str, table_default: Option<&str>) -> Option<String> {
        // The chat's old token levels only capped thinking, never turned it on: no choice.
        let usable = |l: &&str| level_shape(l) && *l != earendel_core::thinking::AUTO && !earendel_core::thinking::OLD_LEVELS.contains(l);
        chosen.filter(usable)
            .or_else(|| self.job_thinking.get(model).map(String::as_str).filter(usable))
            .map(str::to_string)
            // The table names an effort bare («medium»); a job's level names it `effort:…`.
            .or_else(|| table_default.filter(usable).map(|l| {
                use earendel_core::thinking::{OFF, ON};
                if l == OFF || l == ON || l.starts_with("effort:") { l.to_string() } else { format!("effort:{l}") }
            }))
    }
}

impl Default for ArcSettings {
    fn default() -> Self {
        ArcSettings::from_value(&Value::Null)
    }
}

impl ArcSettings {
    pub fn from_value(v: &Value) -> ArcSettings {
        let number = |key: &str| {
            let (_, low, high, standard) = LIMITS.iter().find(|l| l.0 == key).copied().unwrap_or((key, 0, 0, 0));
            v.get(key).and_then(Value::as_i64).map(|n| n.clamp(low, high)).unwrap_or(standard)
        };
        let personality = v.get("personality").and_then(Value::as_str).filter(|p| PERSONALITIES.iter().any(|(id, _)| id == p)).unwrap_or("");
        let zone = v.get("time_zone").and_then(Value::as_str).unwrap_or("");
        let zone = if earendel_job::developer_tools::zone_offset(zone, 0).is_some() { zone } else { "" };
        ArcSettings {
            personality: personality.to_string(),
            time_zone: zone.to_string(),
            // On from the start (founder decision 2026-11-02): only the person's «off» stops it.
            redact_secrets: v.get("redact_secrets").and_then(Value::as_bool).unwrap_or(true),
            approval_minutes: v.get("approval_minutes").and_then(Value::as_u64).map(|n| n.clamp(2, 30)).unwrap_or(30),
            approval_mode: v.get("approval_mode").and_then(Value::as_str).filter(|m| ["never", "risky", "always"].contains(m)).unwrap_or("never").to_string(),
            terminal_level: v.get("terminal_level").and_then(Value::as_str).filter(|l| ["protected", "ask", "open"].contains(l)).unwrap_or(earendel_sandbox::terminal::DEFAULT_LEVEL).to_string(),
            allow_commands: v.get("allow_commands").and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).filter(|c| !c.is_empty() && c.chars().count() <= 300).take(100).map(str::to_string).collect())
                .unwrap_or_default(),
            max_turns: number("max_turns"),
            generation_retries: number("generation_retries") as usize,
            read_limit_bytes: number("read_limit_kb") as usize * 1024,
            output_excerpt_bytes: number("output_excerpt_bytes") as usize,
            max_helpers: number("max_helpers") as usize,
            helper_turns: number("helper_turns"),
            helper_think_bytes: v.get("helper_effort").and_then(Value::as_str).and_then(|e| HELPER_EFFORTS.iter().find(|(id, _)| *id == e))
                .map(|(_, bytes)| *bytes).unwrap_or(HELPER_EFFORTS[1].1),
            prewarm_documents: v.get("prewarm_documents").and_then(Value::as_bool).unwrap_or(false),
            format_answers_in_chat: v.get("format_answers_in_chat").and_then(Value::as_bool).unwrap_or(true),
            job_thinking: v.get("job_thinking").and_then(Value::as_object).map(|m| m.iter()
                .filter(|(model, _)| !model.is_empty() && model.len() <= 200)
                .filter_map(|(model, level)| level.as_str().filter(|l| level_shape(l)).map(|l| (model.clone(), l.to_string())))
                .take(50).collect()).unwrap_or_default(),
        }
    }

    pub fn read_at(path: &Path) -> ArcSettings {
        let value = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok());
        ArcSettings::from_value(&value.unwrap_or(Value::Null))
    }

    /// This Mac's choices (production): a missing support folder is today's behaviour.
    pub fn current() -> ArcSettings {
        path().map(|p| ArcSettings::read_at(&p)).unwrap_or_default()
    }

    /// The tone line, or None for Arc as it is.
    pub fn personality_line(&self) -> Option<&'static str> {
        let lines = if earendel_i18n::english() { &PERSONALITIES_EN } else { &PERSONALITIES };
        lines.iter().find(|(id, _)| *id == self.personality).map(|(_, line)| *line)
    }

    /// Today's line for a job or a chat answer, in the chosen zone (the Mac's when "").
    pub fn today_line(&self) -> String {
        if self.time_zone.is_empty() {
            earendel_job::developer_tools::today_line()
        } else {
            earendel_job::developer_tools::today_line_in(&self.time_zone)
        }
    }
}

/// arc-settings.json in the folder of developer-settings.json.
pub fn path() -> Option<PathBuf> {
    crate::developer_settings::current_path().ok()?.parent().map(|d| d.join(FILE))
}

/// A level id of earendel_core::thinking (letters, at most 16) or `effort:<value>`.
fn level_shape(level: &str) -> bool {
    match level.strip_prefix("effort:") {
        Some(v) => !v.is_empty() && v.len() <= 16 && v.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b)),
        None => !level.is_empty() && level.len() <= 16 && level.bytes().all(|b| b.is_ascii_lowercase()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Impostazioni › Modelli › «Quanto pensa Arc mentre lavora» (2026-11-29): the chat's choice for the
    /// job first, then the model's, else the measured rules.
    #[test]
    fn old_reasoning_choices_follow_the_new_model_in_the_slot() {
        let row = earendel_core::thinking::describe(earendel_core::thinking::FAMILIES.iter()
            .find(|f| f.id == "muse-glimmer").unwrap());
        let settings = ArcSettings::from_value(&json!({"job_thinking":{"heavy":"spento"}}));
        assert_eq!(settings.job_level_in(None, "heavy", &row).as_deref(), Some("effort:low"));
        assert_eq!(settings.job_level_in(Some("effort:max"), "heavy", &row).as_deref(), Some("effort:low"));
        assert_eq!(settings.job_level_in(Some("effort:high"), "heavy", &row).as_deref(), Some("effort:high"));
        assert_eq!(ArcSettings::default().job_level_in(Some("acceso"), "heavy", &row).as_deref(), Some("effort:medium"));
        assert_eq!(settings.job_level_in(None, "heavy", &Value::Null).as_deref(), Some("spento"));
    }

    #[test]
    fn a_jobs_level_is_the_chats_choice_then_the_models_then_none() {
        let s = ArcSettings::from_value(&json!({"job_thinking": {"qwen3.6:35b-coding": "acceso", "qwen3.5:9b": "auto", "x": "../etc", "y": 3}}));
        assert_eq!(s.job_level(None, "qwen3.6:35b-coding", None).as_deref(), Some("acceso"));
        assert_eq!(s.job_level(Some("spento"), "qwen3.6:35b-coding", None).as_deref(), Some("spento"));
        assert_eq!(s.job_level(Some("auto"), "qwen3.6:35b-coding", None).as_deref(), Some("acceso"), "Automatico in the chat: the model's");
        assert_eq!(s.job_level(None, "qwen3.5:9b", None), None, "Automatico: the measured rules");
        assert_eq!(s.job_level(None, "qwen3.8:27b", None), None);
        // The table's line, set from the measurements, when the person chose nothing.
        assert_eq!(s.job_level(None, "qwen3.8:27b", Some("acceso")).as_deref(), Some("acceso"));
        assert_eq!(s.job_level(None, "qwen3.8:27b", Some("auto")), None);
        // Gemma 4 (Medium) jobs: Off by the table (measured 2026-11-29); the chat's On for the job wins.
        assert_eq!(s.job_level(None, "qwen3.8:27b", Some("spento")).as_deref(), Some("spento"));
        assert_eq!(s.job_level(Some("acceso"), "qwen3.8:27b", Some("spento")).as_deref(), Some("acceso"));
        assert_eq!(s.job_level(None, "qwen3.6:35b-coding", Some("spento")).as_deref(), Some("acceso"), "the person's setting wins");
        assert!(!s.job_thinking.contains_key("x") && !s.job_thinking.contains_key("y"));
        assert!(ArcSettings::default().job_thinking.is_empty());
        assert_eq!(s.job_level(Some("alto"), "qwen3.5:9b", None), None, "an old level picked in an older chat: no choice");
    }

    /// rc.14 walk, 2026-12-09: an Inkling 2 Mini job's journal said «acceso», no effort. The engine's
    /// table gives Inkling's job default as the bare effort «medium» (earendel_core::thinking
    /// `job_default`, founder 2026-12-05: medium where the model has it); the job reads only
    /// `effort:…` (developer_tools::chosen_thinking), so the level was dropped and the turn sent
    /// `think: true`. The table's effort reaches the job's model call as that effort.
    #[test]
    fn the_tables_named_effort_is_the_effort_a_job_sends() {
        use earendel_job::developer_tools::chosen_thinking;
        let s = ArcSettings::default();
        let level = s.job_level(None, "qwen3.8:27b", Some("medium"));
        assert_eq!(level.as_deref(), Some("effort:medium"));
        assert_eq!(level.as_deref().and_then(chosen_thinking), Some(json!("medium")), "the job's `think`, as its body sends it");
        // On, Off and Automatico in the table keep their meaning; the person's choice still wins.
        assert_eq!(s.job_level(None, "qwen3.8:27b", Some("spento")).as_deref().and_then(chosen_thinking), Some(json!(false)));
        assert_eq!(s.job_level(None, "qwen3.8:27b", Some("acceso")).as_deref().and_then(chosen_thinking), Some(json!(true)));
        assert_eq!(s.job_level(None, "qwen3.8:27b", Some("auto")), None);
        assert_eq!(s.job_level(Some("effort:low"), "qwen3.8:27b", Some("medium")).as_deref(), Some("effort:low"));
    }

    #[test]
    fn no_file_or_damaged_values_are_todays_behaviour() {
        let today = ArcSettings::read_at(Path::new("/nonexistent/arc-settings.json"));
        assert_eq!(today, ArcSettings::default());
        assert_eq!((today.max_turns, today.generation_retries, today.read_limit_bytes, today.output_excerpt_bytes), (80, 1, 32 * 1024, 16 * 1024));
        // The page wrote only values other than the default, so no file holds the old 3072 unasked.
        assert_eq!(ArcSettings::from_value(&json!({"output_excerpt_bytes": 32768})).output_excerpt_bytes, 32768);
        assert_eq!(ArcSettings::from_value(&json!({"output_excerpt_bytes": 999999})).output_excerpt_bytes, 32768);
        // «Oscura i segreti» on from the start (founder decision 2026-11-02).
        assert_eq!((today.max_helpers, today.approval_minutes, today.redact_secrets), (4, 30, true));
        // Arc's terminal (founder decision 2026-11-29): open unless the person chose another level; a
        // chosen level is kept; an unknown word is the default. This pinned «protected» until then.
        assert_eq!(today.terminal_level, "open");
        for (written, read) in [("open", "open"), ("ask", "ask"), ("protected", "protected"), ("wide", "open")] {
            assert_eq!(ArcSettings::from_value(&json!({"terminal_level": written})).terminal_level, read);
        }
        assert_eq!(ArcSettings::from_value(&json!({"terminal_level": true})).terminal_level, "open");
        assert_eq!((today.helper_turns, today.helper_think_bytes), (10, 8 * 1024));
        // No time cap on a helper (founder, 2026-11-29): the minutes an older build wrote change nothing.
        let helpers = ArcSettings::from_value(&json!({"helper_turns": 99, "helper_minutes": 2, "helper_effort": "off"}));
        assert_eq!((helpers.helper_turns, helpers.helper_think_bytes), (40, 0));
        assert_eq!(helpers, ArcSettings::from_value(&json!({"helper_turns": 99, "helper_effort": "off"})));
        assert!(LIMITS.iter().all(|(key, ..)| *key != "helper_minutes"));
        assert_eq!(ArcSettings::from_value(&json!({"helper_effort": "deep"})).helper_think_bytes, 32 * 1024);
        assert!(today.personality_line().is_none() && today.time_zone.is_empty());
        // Live final28a: the prewarm made the first answer slower (74.67 s against 48 s): off until on.
        assert!(!today.prewarm_documents);
        assert!(ArcSettings::from_value(&json!({"prewarm_documents": true})).prewarm_documents);
        // The router's rule for answers in a format (chat_agent `router_system`): on by default since
        // 0.6.0-rc.15 (founder 2026-12-09, quick check 15/15 with it on), off only when the person turns it off.
        assert!(today.format_answers_in_chat);
        assert!(!ArcSettings::from_value(&json!({"format_answers_in_chat": false})).format_answers_in_chat);
        assert!(ArcSettings::from_value(&json!({"format_answers_in_chat": "yes"})).format_answers_in_chat);
        let odd = ArcSettings::from_value(&json!({"personality": "un prompt lungo", "time_zone": "../../etc/passwd", "max_turns": 100000,
                                                  "generation_retries": -3, "read_limit_kb": "molto", "max_helpers": 0, "approval_minutes": 9999}));
        assert_eq!((odd.personality.as_str(), odd.time_zone.as_str(), odd.max_turns, odd.generation_retries), ("", "", 200, 0));
        assert_eq!((odd.read_limit_bytes, odd.max_helpers, odd.approval_minutes), (32 * 1024, 1, 30));
    }

    #[test]
    fn choices_are_read() {
        let dir = std::env::temp_dir().join(format!("arc-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        std::fs::write(&file, r#"{"personality": "tecnica", "time_zone": "Asia/Tokyo", "max_turns": 120, "read_limit_kb": 64, "redact_secrets": true, "approval_minutes": 5}"#).unwrap();
        let s = ArcSettings::read_at(&file);
        assert_eq!(s.personality_line(), Some(PERSONALITIES[3].1));
        assert_eq!((s.time_zone.as_str(), s.max_turns, s.read_limit_bytes, s.redact_secrets, s.approval_minutes), ("Asia/Tokyo", 120, 65536, true, 5));
        assert!(s.today_line().ends_with("time zone Asia/Tokyo.</today>"), "{}", s.today_line());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The English app tells the model its personality in English (2026-11-29: Italian lines reached
    /// the model in the English app).
    #[test]
    fn the_tone_line_follows_the_language() {
        let s = ArcSettings::from_value(&json!({"personality": "concisa"}));
        earendel_i18n::FORCED.with(|f| f.set(Some(true)));
        let english = s.personality_line();
        earendel_i18n::FORCED.with(|f| f.set(Some(false)));
        let italian = s.personality_line();
        earendel_i18n::FORCED.with(|f| f.set(None));
        assert_eq!(english, Some(PERSONALITIES_EN[0].1));
        assert_eq!(italian, Some(PERSONALITIES[0].1));
    }

    #[test]
    fn the_chat_filter_has_the_same_tone_lines() {
        let filter = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../scripts/context_budget.py")).unwrap();
        for (id, line) in PERSONALITIES.iter().chain(PERSONALITIES_EN.iter()) {
            assert!(filter.contains(&format!("\"{id}\": \"{line}\"")), "{id}");
        }
        assert!(filter.contains(&format!("\"{ENV}\"")));
    }
}
