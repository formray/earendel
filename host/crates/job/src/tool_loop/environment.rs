use super::*;

impl Job {
    /// `report_environment` ([`crate::env_report`]): the model's words become a fact of the delivery,
    /// each distinct report once and at most [`crate::env_report::LISTED_PER_JOB`]; every report is
    /// a row of the job. Never refused and never judged: the job goes on.
    pub(super) fn report_environment(&self, arguments: &Value, turn: i64) -> Value {
        use crate::env_report as er;
        let Some(problem) = er::problem_text(get(arguments, "problem")) else {
            return Reason::InvalidArguments.with_detail("Say in `problem` what failed and its error, in one sentence.");
        };
        self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("environment_report")), ("problem", s(&problem))]));
        let note = trf!("Problema dell’ambiente segnalato da Arc: {}", problem);
        let listed = self.tl(|t| {
            if t.delivery_notes.contains(&note) {
                return true;
            }
            if t.environment_reports >= er::LISTED_PER_JOB {
                return false;
            }
            t.environment_reports += 1;
            t.delivery_notes.push(note.clone());
            true
        });
        Value::from_iter([("ok", json!(true)), ("listed", json!(listed))])
    }

    /// The turn clock ([`crate::env_report::turn_line`]): appended to the newest tool result, the one
    /// this turn sends for the first time, so the prefix the engine has cached stays as it was. With
    /// no tool result to carry it (the first turn, a turn after a model message without calls) the
    /// line is left out: a new user message would make Qwen's renderer reread the prompt (M1.15).
    pub(super) fn turn_clock(&self, turn: i64, max_turns: i64) {
        if !self.a().turn_clock {
            return;
        }
        let elapsed = self.with_state(|st| monotonic() - st.started);
        let line = crate::env_report::turn_line(turn, max_turns, elapsed);
        self.tl(|t| {
            if let Some(message) = t.exchanges.last_mut().and_then(|last| last.last_mut()) {
                if get(message, "role").as_str() == Some("tool") {
                    let content = py::str_of(get(message, "content"));
                    message["content"] = Value::String(format!("{content}\n[host] {line}"));
                }
            }
        });
    }
}
