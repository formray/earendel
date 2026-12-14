use super::*;
use super::commands::{display_text, WorkspaceReply};

/// Rust workspaces return owned text. Legacy adapters may return a tagged
/// string or another value whose historical text is part of the tool reply.
pub(super) fn workspace_text(value: Value) -> String {
    match value {
        Value::String(text) => text,
        legacy => display_text(&legacy).into_owned(),
    }
}

impl Job {
    /// Remove one project source (run 1b: a sample written for try_input_variants shipped in the zip).
    /// Only sources: the workspace refuses build/, host files and anything that is not a regular file.
    pub fn delete_file(&self, h: &Host<'_>, path: &Value, turn: i64) -> JR<Value> {
        let rows = h.workspace.list_files()?;
        let mut paths: Vec<String> = Vec::new();
        for row in rows.as_array().into_iter().flatten() {
            paths.push(display_text(py::idx(row, "path")?).into_owned());
        }
        paths.sort();
        paths.dedup();
        // prepare_support validates imported receipts, then stores its own definition.
        if self.with_state(|st| st.support.get("path") == Some(path)) {
            return Ok(Value::from_iter([("ok", json!(false)), ("reason", Reason::ReadOnlyHostSupport.value()), ("path", path.clone()), ("detail", s("This file is the host's and stays: leave it, it is not delivered as yours."))]));
        }
        let Some(wanted) = path.as_str().filter(|p| paths.iter().any(|q| q == *p)) else {
            return Ok(json!({"ok": false, "reason": Reason::FileMissing.as_str(), "files": paths}));
        };
        // The file of the run the person will be shown (the last clean run of the program): said
        // once before it goes, because the delivery repeats that command and it would fail for them
        // (collaudo-unica 2026-11-25: sample.txt deleted, «./build/app --top 3 sample.txt» delivered).
        let history = Value::Array(self.with_state(|st| st.history.clone()));
        let shown = dt::example_from(&history).and_then(|e| e["command"].as_str().map(str::to_string));
        if let Some(command) = shown.filter(|c| dt::file_arguments(c).iter().any(|f| *f == wanted) && self.rule(Family::EditRefusals)) {
            let first = self.tl(|t| t.kept_examples.insert(wanted.to_owned()));
            if first {
                self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("delete")), ("path", path.clone()), ("ok", json!(false)), ("reason", Reason::FileOfTheShownRun.value())]));
                return Ok(Value::from_iter([("ok", json!(false)), ("reason", Reason::FileOfTheShownRun.value()), ("path", path.clone()),
                    ("detail", Value::String(format!("The person will be shown your run `{command}` as the example to repeat, and it needs {wanted}. Keep the file, or run the program on a file that stays. To delete it anyway, call delete_file again.")))]));
            }
        }
        let outcome = if h.workspace.has("delete_file") { h.workspace.delete_file(path).map(|_| ()) } else { Err(JobError::value("delete_unavailable")) };
        match outcome {
            Ok(()) => {}
            Err(error) if error.is("OSError") || error.is("ValueError") => {
                let reason = error.message().to_string();
                self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("delete")), ("path", path.clone()), ("ok", json!(false)), ("reason", s(&reason))]));
                let mut failure = Value::from_iter([("ok", json!(false)), ("reason", s(&reason)), ("path", path.clone())]);
                if let Some(detail) = self.write_refusal_detail(&reason, h.workspace.terminal() == "open") {
                    failure["detail"] = s(&detail);
                }
                return Ok(failure);
            }
            Err(error) => return Err(error),
        }
        self.current_review(h)?; // a changed source invalidates any earlier review
        self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("delete")), ("path", path.clone()), ("ok", json!(true))]));
        Ok(Value::from_iter([("ok", json!(true)), ("path", path.clone()), ("deleted", json!(true))]))
    }

    /// Run a test or command on the files as they were before the last change, then put the current
    /// files back (run 2: a regression test could not be shown to fail on the old code).
    pub async fn on_previous<'s, F, R>(&'s self, h: &Host<'_>, turn: i64, run: F, shown: impl FnOnce(Value) -> JR<Value>) -> JR<Value>
    where
        F: FnOnce() -> R,
        R: std::future::Future<Output = JR<Value>> + 's,
    {
        let previous = self.with_state(|st| st.tl.previous_sources.clone());
        let Some(previous) = previous.filter(|p| !p.is_empty()) else {
            return Ok(Reason::NoPreviousSource.with_detail("No earlier version yet: on=previous needs a change made with write_file, apply_edit or delete_file in this job."));
        };
        let current = self.source_snapshot(h)?;
        let mut files: Vec<&String> = previous.keys().collect();
        files.sort();
        self.history_push(json!({"step": turn, "phase": "previous_source", "files": files}));
        let ran = match self.replace_sources(h, &previous) {
            Ok(()) => run().await,
            Err(error) => Err(error),
        };
        let restored = self.replace_sources(h, &current);
        if restored.is_err() {
            self.history_push(json!({"step": turn, "phase": "previous_source", "ok": false, "reason": Reason::RestoreFailed.as_str()}));
        }
        restored?;
        let mut result = shown(ran?)?;
        if py::plain_dict(&result).is_none() {
            result = Value::Object(Map::new());
        }
        result["on"] = s("previous");
        result["note"] = s(dt::PREVIOUS_NOTE);
        Ok(result)
    }

    fn replace_sources(&self, h: &Host<'_>, files: &Map<String, Value>) -> JR<()> {
        let present = self.source_snapshot(h)?;
        let mut gone: Vec<&String> = present.keys().filter(|p| !files.contains_key(*p)).collect();
        gone.sort();
        for path in gone {
            h.workspace.delete_file(&s(path))?;
        }
        let mut wanted: Vec<(&String, &Value)> = files.iter().collect();
        wanted.sort_by(|a, b| a.0.cmp(b.0));
        for (path, text) in wanted {
            if present.get(path) != Some(text) {
                h.workspace.write_file(&s(path), text)?;
            }
        }
        Ok(())
    }

    /// build/app older than the source (run 1b: rust_test does not rebuild it, and an old binary ran):
    /// the host runs rust_build first. Returns (note, failure feedback or None).
    pub async fn rebuild_if_stale(&self, h: &Host<'_>, turn: i64) -> JR<(Option<String>, Option<Value>)> {
        if self.inputs.runtime() != Some(Runtime::Rust) {
            return Ok((None, None));
        }
        let state = self.source_state(h)?;
        if self.with_state(|st| st.tl.app_state.as_deref() == Some(state.as_str())) {
            return Ok((None, None));
        }
        // A Cargo package is rebuilt with cargo (build 22, m3: rust_build found no main.rs; build 23: a
        // Cargo.toml naming macroquad beside a root main.rs never went through cargo).
        let cargo = h.workspace.read_file(&s("Cargo.toml")).is_ok();
        let check = Value::from_iter([("profile", json!(if cargo { CheckProfile::CargoBuild } else { CheckProfile::RustBuild })), ("path", s(""))]);
        let row = self.run_one_check(h, &check, turn, "rebuild").await?;
        if !WorkspaceReply::read(&row).flag("ok") {
            let mut feedback = self.check_feedback(h, &check, &row)?;
            feedback["note"] = s("build/app was older than the source, and rebuilding it failed: fix the build.");
            return Ok((None, Some(feedback)));
        }
        if let Some(path) = row["local_executable"].as_str() {
            return Ok((None, Some(json!({"ok": false, "reason": "missing_built_program", "local_executable": path,
                "detail": "Cargo built the executable at the local path shown. It exceeds the download budget for build/app. Use the project's own launch command."}))));
        }
        Ok((Some("build/app was older than the source: the host ran rust_build first.".to_string()), None))
    }

    /// `_build_text(path)`: a text file a run wrote under build/ (Workspace.read_output never follows a
    /// link), or None.
    pub fn build_text(&self, h: &Host<'_>, path: &Value) -> JR<Option<String>> {
        if !h.workspace.has("read_output") {
            return Ok(None);
        }
        match h.workspace.read_output(path, self.a().max_input_bytes) {
            Ok(text) => Ok(Some(workspace_text(text))),
            Err(error) if error.is("OSError") || error.is("ValueError") || error.is("UnicodeError") => Ok(None),
            Err(error) => Err(error),
        }
    }
}
