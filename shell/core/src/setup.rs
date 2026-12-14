//! The lines `earendel-setup setup-runner mac-setup.sh` prints (host/crates/setup/src/setup_runner.rs):
//! `EARENDEL_SETUP {json}` (a step: stage, phase, message, detail, download bytes),
//! `EARENDEL_DETAIL {"text"}`, `EARENDEL_HEARTBEAT …`, `EARENDEL_DOCKER_CHATS …`. The start-up
//! screen shows the step and its detail; a `phase: "error"` is setup's failure.

use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SetupLine {
    Step {
        stage: String,
        phase: String,
        message: String,
        detail: String,
        /// 0..=100 when the step is a download with a known size.
        percent: Option<f64>,
    },
    Detail { text: String },
    Heartbeat,
    /// Anything else, kept for the log.
    Other { text: String },
}

impl SetupLine {
    pub fn is_failure(&self) -> bool {
        matches!(self, SetupLine::Step { phase, .. } if phase == "error")
    }

    pub fn is_ready(&self) -> bool {
        matches!(self, SetupLine::Step { stage, .. } if stage == "ready")
    }
}

fn text(v: &serde_json::Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().trim().to_string()
}

fn number(v: &serde_json::Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

pub fn parse(line: &str) -> SetupLine {
    let line = line.trim_end_matches(['\r', '\n']);
    let (prefix, rest) = line.split_once(' ').unwrap_or((line, ""));
    let json = || serde_json::from_str::<serde_json::Value>(rest).ok().filter(|v| v.is_object());
    match prefix {
        "EARENDEL_HEARTBEAT" => SetupLine::Heartbeat,
        "EARENDEL_DETAIL" => match json() {
            Some(v) => SetupLine::Detail { text: text(&v, "text") },
            None => SetupLine::Other { text: line.to_string() },
        },
        "EARENDEL_SETUP" => match json() {
            Some(v) => {
                let percent = match (number(&v["done_bytes"]), number(&v["total_bytes"])) {
                    (Some(done), Some(total)) if total > 0.0 => Some((done / total * 100.0).clamp(0.0, 100.0)),
                    _ => number(&v["percent"]).map(|p| p.clamp(0.0, 100.0)),
                };
                let phase = text(&v, "phase");
                SetupLine::Step {
                    stage: text(&v, "stage"),
                    phase: if phase.is_empty() { "active".into() } else { phase },
                    message: text(&v, "message"),
                    detail: text(&v, "detail"),
                    percent,
                }
            }
            None => SetupLine::Other { text: line.to_string() },
        },
        _ => SetupLine::Other { text: line.to_string() },
    }
}

/// What the setup page (6d, `#/setup`) receives besides setup-runner's own lines
/// (shell/bridge.d.ts `earendel.setup`): `:exit <code>` when setup ends, then `EARENDEL_SHELL
/// {state, reason?}` while the shell waits for the host. Every way the sequence ends gives the page a
/// line it treats as final: a non-zero `:exit`, `gave-up` with the reason the person reads, or `ready`.
pub mod page {
    use crate::readiness::{Reason, Readiness};

    pub fn shell(state: &str, reason: Option<&str>) -> String {
        let mut v = serde_json::json!({ "state": state });
        if let Some(reason) = reason.filter(|r| !r.is_empty()) {
            v["reason"] = reason.into();
        }
        format!("EARENDEL_SHELL {v}")
    }

    /// How setup ended, as the page reads it. `code` None means it was killed by `signal`; `failure`
    /// is the reason of an error step setup printed (setup may still exit 0 after one).
    pub fn ended(code: Option<i32>, signal: Option<i32>, failure: Option<&str>) -> Vec<String> {
        match (code, failure) {
            (Some(0), None) => vec![":exit 0".into()],
            (Some(0), Some(reason)) => vec![":exit 0".into(), shell("gave-up", Some(reason))],
            (Some(code), _) => vec![format!(":exit {code}")],
            (None, _) => {
                let why = match signal {
                    Some(sig) => format!("Setup was stopped (signal {sig}). Try again runs it again."),
                    None => "Setup ended without an exit code. Try again runs it again.".into(),
                };
                vec![shell("gave-up", Some(&why))]
            }
        }
    }

    /// Setup could not even start (its program is missing or not executable).
    pub fn not_started(error: &str) -> Vec<String> {
        vec![shell("gave-up", Some(&format!("Setup could not start: {error}")))]
    }

    /// Keeps `line` for the replay of this run (each load of the setup page gets them all). Heartbeats
    /// are not kept; a step that only repeats the previous one's stage and phase (a download's
    /// percent) replaces it; past `limit` the oldest technical line goes first. Steps, `:exit` and the
    /// shell's own lines are never dropped, so a replay always ends as the run did.
    pub fn keep(lines: &mut Vec<String>, line: String, limit: usize) {
        if line.starts_with("EARENDEL_HEARTBEAT") {
            return;
        }
        let key = |l: &str| match super::parse(l) {
            super::SetupLine::Step { stage, phase, .. } if l.starts_with("EARENDEL_SETUP") => Some((stage, phase)),
            _ => None,
        };
        if let (Some(new), Some(last)) = (key(&line), lines.last().and_then(|l| key(l))) {
            if new == last {
                *lines.last_mut().unwrap() = line;
                return;
            }
        }
        lines.push(line);
        while lines.len() > limit {
            let final_or_step = |l: &String| l.starts_with("EARENDEL_SETUP") || l.starts_with(":exit") || l.starts_with("EARENDEL_SHELL");
            match lines.iter().position(|l| !final_or_step(l)) {
                Some(i) => {
                    lines.remove(i);
                }
                None => break,
            }
        }
    }

    /// One look at the host while the shell waits (a technical line on the page).
    pub fn waiting(state: &Readiness) -> String {
        match state {
            Readiness::HostDown => shell("host-down", None),
            Readiness::HostNotAnswering { detail } => shell("not-answering", Some(detail)),
            Readiness::NoToken | Readiness::Unauthorized => shell("no-token", None),
            Readiness::ChatUnavailable { status } => shell("not-answering", Some(&format!("HTTP {status}"))),
            Readiness::Waiting { reasons, .. } => {
                let names: Vec<String> = reasons
                    .iter()
                    .map(|r| match r {
                        Reason::EngineUnreachable => "engine_unreachable".into(),
                        Reason::NoChatModel => "no_chat_model".into(),
                        Reason::SetupRunning => "setup_running".into(),
                        Reason::Other(name) => name.clone(),
                    })
                    .collect();
                shell("waiting", Some(&names.join(", ")))
            }
            Readiness::Ready { .. } => shell("ready", None),
        }
    }

    /// The shell stopped waiting: what the person reads.
    pub fn gave_up(state: &Readiness) -> String {
        let reason = match state {
            Readiness::HostDown => "Earendel's local service did not start. Try again runs setup again.",
            Readiness::HostNotAnswering { .. } => "Earendel's local service started but does not answer. Try again runs setup again.",
            Readiness::NoToken | Readiness::Unauthorized => "Earendel's local service did not create the chat's key. Try again runs setup again.",
            Readiness::ChatUnavailable { .. } => "Another Earendel (an older version) may be running. Quit it, then try again.",
            Readiness::Waiting { .. } | Readiness::Ready { .. } => "Earendel is not ready yet. Try again runs setup again.",
        };
        shell("gave-up", Some(reason))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_with_its_download() {
        let l = parse(r#"EARENDEL_SETUP {"stage":"models","phase":"downloading","message":"Scarico Gemma","detail":"","done_bytes":50,"total_bytes":200}"#);
        assert_eq!(l, SetupLine::Step { stage: "models".into(), phase: "downloading".into(), message: "Scarico Gemma".into(), detail: "".into(), percent: Some(25.0) });
    }

    #[test]
    fn failure_and_ready() {
        assert!(parse(r#"EARENDEL_SETUP {"stage":"chat","phase":"error","message":"Manca earendel-host nel pacchetto.","detail":""}"#).is_failure());
        assert!(parse(r#"EARENDEL_SETUP {"stage":"ready","phase":"done","message":"Earendel è pronto.","detail":""}"#).is_ready());
    }

    #[test]
    fn detail_heartbeat_and_other() {
        assert_eq!(parse(r#"EARENDEL_DETAIL {"text":"engine on 11434"}"#), SetupLine::Detail { text: "engine on 11434".into() });
        assert_eq!(parse("EARENDEL_HEARTBEAT {}"), SetupLine::Heartbeat);
        assert_eq!(parse("EARENDEL_DOCKER_CHATS none"), SetupLine::Other { text: "EARENDEL_DOCKER_CHATS none".into() });
        assert_eq!(parse("EARENDEL_SETUP not-json"), SetupLine::Other { text: "EARENDEL_SETUP not-json".into() });
    }

    #[test]
    fn every_end_of_the_sequence_gives_the_page_a_final_line() {
        use super::page::*;
        use crate::readiness::{Reason, Readiness};
        assert_eq!(ended(Some(0), None, None), [":exit 0"]);
        assert_eq!(ended(Some(3), None, None), [":exit 3"]);
        assert_eq!(ended(Some(3), None, Some("no disk")), [":exit 3"]);
        assert_eq!(ended(Some(0), None, Some("no disk")), [":exit 0", r#"EARENDEL_SHELL {"reason":"no disk","state":"gave-up"}"#]);
        assert!(ended(None, Some(9), None)[0].contains(r#""state":"gave-up""#) && ended(None, Some(9), None)[0].contains("signal 9"));
        assert!(not_started("No such file")[0].contains("Setup could not start: No such file"));
        assert_eq!(waiting(&Readiness::HostDown), r#"EARENDEL_SHELL {"state":"host-down"}"#);
        assert_eq!(waiting(&Readiness::NoToken), r#"EARENDEL_SHELL {"state":"no-token"}"#);
        assert_eq!(
            waiting(&Readiness::Waiting { reasons: vec![Reason::NoChatModel, Reason::Other("x".into())], engine: true, models: false }),
            r#"EARENDEL_SHELL {"reason":"no_chat_model, x","state":"waiting"}"#
        );
        assert_eq!(waiting(&Readiness::Ready { protocol: "1.1.0".into(), host_version: "v".into() }), r#"EARENDEL_SHELL {"state":"ready"}"#);
        for state in [Readiness::HostDown, Readiness::NoToken, Readiness::ChatUnavailable { status: 404 }, Readiness::HostNotAnswering { detail: "t".into() }] {
            let line = gave_up(&state);
            assert!(line.starts_with(r#"EARENDEL_SHELL {"reason":""#) && line.ends_with(r#""state":"gave-up"}"#), "{line}");
        }
    }

    #[test]
    fn the_replay_keeps_steps_and_the_end_and_drops_old_technical_lines() {
        use super::page::keep;
        let step = |stage: &str, phase: &str, pct: u32| format!(r#"EARENDEL_SETUP {{"stage":"{stage}","phase":"{phase}","message":"m","detail":"","percent":{pct}}}"#);
        let mut lines = Vec::new();
        keep(&mut lines, "EARENDEL_HEARTBEAT 1".into(), 4);
        keep(&mut lines, step("engine", "active", 0), 4);
        keep(&mut lines, step("models", "downloading", 10), 4);
        keep(&mut lines, step("models", "downloading", 55), 4);
        assert_eq!(lines, [step("engine", "active", 0), step("models", "downloading", 55)]);
        keep(&mut lines, "a plain line".into(), 4);
        keep(&mut lines, "another plain line".into(), 4);
        keep(&mut lines, ":exit 0".into(), 4);
        assert_eq!(lines, [step("engine", "active", 0), step("models", "downloading", 55), "another plain line".to_string(), ":exit 0".to_string()]);
        keep(&mut lines, r#"EARENDEL_SHELL {"state":"ready"}"#.into(), 4);
        assert_eq!(lines.last().unwrap(), r#"EARENDEL_SHELL {"state":"ready"}"#);
        assert!(lines.contains(&":exit 0".to_string()) && lines.len() == 4);
    }
}
