use super::*;

/// New read arguments may all succeed without changing a project. This is
/// advisory only. Shell syntax is not used to authorize or block any call.
#[derive(Default)]
pub(super) struct InspectionRun {
    version: String,
    turns: usize,
}

impl InspectionRun {
    pub(super) fn observe(&mut self, before: &str, after: &str, calls: &[Value]) -> Option<usize> {
        if self.version != before || before != after {
            self.turns = 0;
            self.version = after.to_owned();
        }
        if before != after || calls.is_empty() || !calls.iter().all(is_inspection) {
            self.turns = 0;
            return None;
        }
        self.turns += 1;
        (self.turns % 6 == 0).then_some(self.turns)
    }
}

fn is_inspection(call: &Value) -> bool {
    let f = &call["function"];
    match f["name"].as_str() {
        Some("read_file" | "list_files" | "search_files") => true,
        Some("run_command") => {
            let cmd = f["arguments"]["command"].as_str().unwrap_or_default();
            let head = cmd.split_ascii_whitespace().next().unwrap_or_default().rsplit('/').next();
            matches!(head, Some("cat" | "head" | "tail" | "ls" | "nl" | "wc" | "sed" | "awk"
                | "grep" | "rg" | "diff" | "find" | "stat"))
        }
        _ => false,
    }
}

/// Count turns, not individual images. Rendering a new preview can be a
/// successful command even when the version to be delivered has not changed.
#[derive(Default)]
pub(super) struct PreviewRun {
    version: String,
    turns: usize,
}

impl PreviewRun {
    pub(super) fn advise(&mut self, version: &str, viewed: bool) -> bool {
        if self.version != version {
            self.version = version.to_owned();
            self.turns = 0;
        }
        if !viewed {
            return false;
        }
        self.turns += 1;
        self.turns == 3
    }
}

#[test]
fn repeated_previews_only_prompt_once_per_unchanged_version() {
    let mut run = PreviewRun::default();
    for version in ["first", "edited"] {
        assert!(!run.advise(version, true));
        assert!(!run.advise(version, false)); // An intervening command may make another preview.
        assert!(!run.advise(version, true));
        assert!(run.advise(version, true));
        assert!(!run.advise(version, true));
    }
    assert!(!run.advise("new", true));
    assert!(!run.advise("changed by shell", false));
    assert!(!run.advise("changed by shell", true));
    assert!(!run.advise("changed by shell", true));
}

/// Repeated reads do not add versions. A new pair or an out-of-turn edit starts a new episode.
#[derive(Default)]
pub(super) struct EditCycle {
    versions: std::collections::VecDeque<String>,
    advised: BTreeSet<(String, (String, String))>,
}

impl EditCycle {
    pub(super) fn restored(&mut self, before: &str, after: &str) -> bool {
        if self.versions.back().is_some_and(|last| last != before) {
            *self = Self::default();
        }
        if before == after {
            return false;
        }
        if self.versions.is_empty() {
            self.versions.push_back(before.to_owned());
        }
        if self.versions.len() == 4 {
            self.versions.pop_front();
        }
        self.versions.push_back(after.to_owned());
        let alternating = self.versions.len() == 4
            && self.versions[0] == self.versions[2] && self.versions[1] == self.versions[3];
        if !alternating {
            self.advised.clear();
        }
        alternating
    }

    pub(super) fn first_advice(&mut self, state: String, key: (String, String)) -> bool {
        self.advised.insert((state, key))
    }
}

impl Job {
    /// `spent(phase, since)`.
    pub fn spent(&self, phase: &str, since: f64) {
        let now = monotonic();
        self.tl(|t| *t.phase_seconds.entry(phase.to_string()).or_insert(0.0) += now - since);
    }

    /// The latest deadline the job may reach: its first limit stretched once (DEADLINE_STRETCH), the
    /// room developer_runtime gives the chat turn.
    fn deadline_ceiling(st: &mut crate::developer_job::State) -> f64 {
        let base = *st.tl.base_limit.get_or_insert(st.deadline - st.started);
        st.started + base * dt::DEADLINE_STRETCH
    }

    /// Builder parts that ran one after another for memory give the job back the time they waited,
    /// up to [`Self::deadline_ceiling`]. final22 gym: four parts in series took 30 of the 60 minutes
    /// (the longest 18), and the job ran out of time with a program right on all four modules.
    pub fn extend_deadline(&self, waited: f64) {
        self.with_state(|st| {
            let ceiling = Self::deadline_ceiling(st);
            let extended = (st.deadline + waited).min(ceiling);
            if extended <= st.deadline {
                return;
            }
            let gained = extended - st.deadline;
            st.deadline = extended;
            let limit = (st.deadline - st.started).round_ties_even();
            st.history.push(Value::from_iter([
                ("phase", s("deadline_extended")),
                ("waited_s", json!(gained.round_ties_even() as i64)),
                ("limit_s", json!(limit as i64)),
            ]));
        })
    }

    /// Time the job spent waiting, not working (the person's answer to a question or an approval, the
    /// engine loading the model) is given back to its deadline, beyond the stretch ceiling (audit
    /// 2026-11-29: it was charged to the job's hour); the host moves its turn's ceiling after the job
    /// (developer_runtime/owned.rs).
    pub fn pause_clock(&self, waited: f64, why: &str) {
        if !(waited >= 1.0) {
            return;
        }
        self.with_state(|st| {
            st.deadline += waited;
            st.history.push(Value::from_iter([("phase", s("clock_paused")), ("why", s(why)), ("waited_s", json!(waited.round() as i64))]));
        })
    }

    /// Once, when every measured turn so far was slower than SLOW_ACTOR_TOKENS_PER_S.
    pub fn stretch_deadline(&self) {
        self.with_state(|st| {
            let speeds = st.tl.speeds.clone();
            let fastest = speeds.iter().copied().fold(f64::NAN, |a, b| if a.is_nan() || b > a { b } else { a });
            if st.tl.stretched || speeds.len() < 2 || fastest >= dt::SLOW_ACTOR_TOKENS_PER_S {
                return;
            }
            st.tl.stretched = true;
            st.deadline = Self::deadline_ceiling(st);
            let limit = (st.deadline - st.started).round_ties_even();
            st.history.push(Value::from_iter([
                ("phase", s("deadline_stretched")),
                ("tokens_per_s", py::float(dt::round1(fastest))),
                ("limit_s", json!(limit as i64)),
            ]));
        })
    }

    pub(super) fn with_summary(&self, mut value: Value) -> Value {
        for (k, v) in self.summary_fields() {
            py::set(&mut value, k, v);
        }
        value
    }

    /// A read-only request's sources a command changed, added or removed since the job started
    /// (sorted paths); empty for any other request.
    pub(super) fn readonly_changes(&self, h: &Host<'_>) -> JR<Vec<String>> {
        if !self.with_state(|st| st.source_readonly) {
            return Ok(Vec::new());
        }
        let now = file_hashes(&h.workspace.list_files()?);
        let start = self.with_state(|st| st.tl.start_hashes.clone());
        let mut changed: BTreeSet<String> = now.iter().filter(|(path, hash)| start.get(*path) != Some(hash)).map(|(path, _)| path.clone()).collect();
        changed.extend(start.keys().filter(|path| !now.contains_key(*path)).cloned());
        Ok(changed.into_iter().collect())
    }

    pub(super) fn stop_result(&self, reason: &str) -> Value {
        self.with_state(|st| {
            Value::from_iter([
                ("ok", json!(false)),
                ("reason", s(reason)),
                ("history", Value::Array(st.history.clone())),
                ("review_status", s(&st.review_status)),
                ("model_review", st.review_report.clone()),
            ])
        })
    }

    /// The person wrote in the job's chat while it runs (final2, 2026-11-25: the correction waited
    /// until the job ended). It reaches the model at its next turn ([`Self::take_corrections`]).
    pub fn add_correction(&self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        // Stop new assignments even when a model request is already in flight.
        // A correction cannot grant permissions disabled for this job.
        if crate::developer_subagent::declined(text) {
            self.attrs.lock().unwrap_or_else(|e| e.into_inner()).delegate = false;
        }
        self.tl(|t| t.corrections.push(text.to_string()));
        self.history_push(Value::from_iter([("phase", s("person_message")), ("chars", json!(text.chars().count()))]));
    }

    /// The person's messages the model never saw (they came during its last turn, or at a Stop): named
    /// in the delivery as not applied, so the chat's «lo passo al lavoro» is not left unkept.
    pub(super) fn unread_corrections(&self, acceptance: &mut Value) {
        for text in self.tl(|t| std::mem::take(&mut t.corrections)) {
            let note = trf!("mi hai scritto «{}» quando avevo già finito: non l\u{2019}ho applicato. Rimandamelo e continuo dallo stesso progetto", text);
            self.delivery_note(note.clone());
            if !acceptance["notes"].is_array() {
                acceptance["notes"] = json!([]);
            }
            if let Some(notes) = acceptance["notes"].as_array_mut().filter(|n| !n.contains(&json!(note))) {
                notes.push(json!(note));
            }
        }
    }

    /// The person's messages not yet seen by the model, as their own words in its context.
    pub(super) fn take_corrections(&self) -> bool {
        self.tl(|state| {
            let corrections = std::mem::take(&mut state.corrections);
            let received = !corrections.is_empty();
            for text in corrections {
                state.quiet_turns = 0;
                let note = format!("The person wrote in the chat while you work: «{text}». These are the person's own words: follow them from now on; where they differ from the request, they win.");
                let exchange = append_host_note(state, &note);
                state.delivered_corrections.push((exchange, note));
            }
            received
        })
    }

    /// Keep a stable prefix when adding notes to the current tool result.
    pub fn host_note(&self, note: &str) {
        self.tl(|state| append_host_note(state, note));
    }
}

/// A host note rides on the latest tool result. A new user message makes Qwen's renderer
/// discard earlier reasoning blocks and reread the entire prompt (M1.15).
fn append_host_note(state: &mut ToolState, note: &str) -> usize {
    let count = state.exchanges.len();
    if let Some(message) = state.exchanges.last_mut().and_then(|last| last.last_mut()) {
        if get(message, "role").as_str() == Some("tool") {
            let content = py::str_of(get(message, "content"));
            message["content"] = Value::String(format!("{content}\n[host] {note}"));
            return count - 1;
        }
    }
    let message = Value::from_iter([("role", s("user")), ("content", Value::String(format!("[host] {note}")))]);
    state.exchanges.push(vec![message]);
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::developer_job::{ClassAttrs, Kind};
    use crate::developer_jobs::JobsConfig;

    #[test]
    fn corrections_survive_compaction_in_order() {
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), json!({}), json!("model"), Value::Null);
        job.init_tool_loop(80);
        job.with_state(|st| {
            st.tl.cfg.actor_num_ctx = 0;
            st.tl.cfg.tool_context_bytes = 5000;
            st.tl.opening = vec![json!({"role":"system","content":"instructions"}), json!({"role":"user","content":"Original request"})];
        });
        let first = "Keep the heading indigo";
        let second = "Use verde for the footer";
        for (i, correction) in [first, second].iter().enumerate() {
            if i > 0 {
                job.add_exchange(vec![json!({"role":"tool","content":"ok"})]);
            }
            job.add_correction(correction);
            job.take_corrections();
        }
        let check = |view: Value| {
            let text = view.to_string();
            assert_eq!(text.matches(first).count(), 1);
            assert_eq!(text.matches(second).count(), 1);
            assert!(text.find(first) < text.find(second));
        };
        check(job.view().unwrap());
        for i in 0..15 {
            job.add_exchange(vec![json!({"role":"tool","content":format!("{i}:{}", "x".repeat(900))})]);
        }
        check(job.view().unwrap());
        job.with_state(|st| assert!(st.tl.compacted >= 2));
        job.with_state(|st| st.tl.cfg.tool_context_bytes = 120);
        assert!(job.view().is_err());
    }
}

#[cfg(test)]
mod cycle_tests {
    use super::*;
    #[test]
    fn reads_keep_a_warning_but_an_unrelated_change_starts_a_new_cycle() {
        let mut cycle = EditCycle::default();
        let probe = || ("run_check".to_owned(), "canonical arguments".to_owned());
        for (before, after) in [("A", "B"), ("B", "A")] {
            assert!(!cycle.restored(before, after));
        }
        assert!(cycle.restored("A", "B"));
        assert!(cycle.first_advice("B:1:0".into(), probe()));
        assert!(!cycle.restored("B", "B"));
        assert!(cycle.restored("B", "A"));
        assert!(cycle.restored("A", "B"));
        assert!(!cycle.first_advice("B:1:0".into(), probe()));
        assert!(cycle.first_advice("B:2:0".into(), probe()));
        assert!(!cycle.restored("C", "B"), "unexpected external edit");
        assert!(!cycle.restored("B", "C"));
        assert!(cycle.restored("C", "B"));
        assert!(cycle.first_advice("B:1:0".into(), probe()));
    }
}
