//! A bounded sequence in one launched window. Re-observe rather than replaying a
//! possibly delivered input. Stop at the first uncertain result, with the last tree.
use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Step {
    Click { target: String },
    Type { target: String, text: String },
    Wait { target: String },
}

impl Step {
    fn target(&self) -> &str {
        match self {
            Self::Click { target } | Self::Type { target, .. } | Self::Wait { target } => target,
        }
    }

    fn matches(&self, c: &Control) -> bool {
        let role = match self {
            Self::Click { .. } => matches!(c.role.as_str(), "AXButton" | "AXCheckBox" | "AXRadioButton"),
            Self::Type { .. } => matches!(c.role.as_str(), "AXTextField" | "AXTextArea"),
            Self::Wait { .. } => false,
        };
        role && (c.label == self.target() || (c.label.is_empty() && c.value == self.target()))
    }
}

// At most eight pauses of a quarter second while a control is being replaced.
const READS: usize = 9;

// Only a final wait can observe a replacement. No input is ever
// forwarded to a window selected by this mechanism.
struct Transition<'a> {
    before: Vec<i64>,
    expected: &'a str,
}

impl Session {
    pub(super) fn sequence(&mut self, args: &Value, stopped: &dyn Fn() -> bool) -> Result<Value, String> {
        let invalid = "Use 1–6 steps: click or type by exact label, or wait for visible text. Only type takes text.";
        let steps = args["steps"].as_array().filter(|v| (1..=6).contains(&v.len())).ok_or(invalid)?;
        let steps: Vec<Step> = steps.iter().map(|v| serde_json::from_value(v.clone())).collect::<Result<_, _>>().map_err(|_| invalid)?;
        if args.as_object().unwrap().keys().any(|k| !matches!(k.as_str(), "action" | "window" | "steps"))
            || steps.iter().any(|s| s.target().trim().is_empty())
        {
            return Err(invalid.into());
        }
        if steps.iter().any(|s| !matches!(s, Step::Wait { .. }) && s.target().trim().trim_matches(['[', ']']).parse::<usize>().is_ok()) {
            return Err("No input sent. A sequence requires exact control labels. For a numbered row use a single action (click or type) on the last read.".into());
        }
        // Never refresh by ordinal or fall back to listing the person's windows.
        let name = match args.get("window") {
            Some(v) => v.as_str().ok_or("Name the launched window by number or exact title.")?.trim(),
            None => "",
        };
        let mut candidates = self.windows.iter().filter(|w| w.launched && (name.is_empty()
            || name.parse::<usize>().map_or(w.title == name, |n| w.number == n)));
        let window = candidates.next().ok_or("No matching launched window. Launch the project app first.")?.clone();
        if candidates.next().is_some() || window.window_id <= 0 {
            return Err("Choose one launched window by number.".into());
        }
        if !self.grants()?.accessibility {
            return Err(missing_for_model(self.grants()?).unwrap_or_default());
        }
        let mut out = json!({"ok":false,"completed":0,"steps":[],"window":window.title,"app_window":window.number,"observations":0});
        let mut transition = None;
        for (index, step) in steps.iter().enumerate() {
            if let [Step::Click { .. } | Step::Type { .. }, Step::Wait { target }] = &steps[index..] {
                if !stopped() && launched_by(window.pid, &self.groups()) {
                    // Include hidden and untitled windows, which launch can omit.
                    transition = self.owned_windows(window.pid).and_then(|rows| {
                        let before: Vec<_> = rows.iter().filter_map(|row| row["window_id"].as_i64()).collect();
                        before.contains(&window.window_id).then_some(Transition { before, expected: target })
                    });
                }
            }
            // A successful input already read this exact window after dispatch.
            // Only an adjacent wait can consume that observation, never another input.
            let after_input = index > 0 && !matches!(steps[index - 1], Step::Wait { .. });
            match self.sequence_step(&window, step, after_input, transition.as_ref(), &mut out, stopped) {
                Ok(mut receipt) => {
                    let shown = visible_text(out["controls"].as_str().unwrap_or_default());
                    receipt["observed"] = json!(pycompat::text::head(&shown, 240));
                    out["steps"].as_array_mut().unwrap().push(receipt);
                    out["completed"] = json!(index + 1);
                }
                Err(detail) => {
                    out["reason"] = json!("app_use_failed");
                    out["failed_step"] = json!(index + 1);
                    out["detail"] = json!(detail);
                    return Ok(out);
                }
            }
        }
        out["ok"] = json!(true);
        Ok(out)
    }

    fn owned_windows(&mut self, pid: i32) -> Option<Vec<Value>> {
        let result = self.call("list_windows", json!({"pid":pid})).ok()?;
        let rows = result["structuredContent"]["windows"].as_array()?;
        Some(rows.iter().filter(|row| row["pid"] == pid).cloned().collect())
    }

    /// The original disappeared. Only an unambiguous, newly visible window in
    /// that very process can answer the wait. Treat a title as display text,
    /// never identity. Recheck the real owner and read by the fresh driver ID.
    fn observe_replacement(&mut self, old: &Window, change: &Transition<'_>, out: &mut Value, stopped: &dyn Fn() -> bool) -> Option<Value> {
        if stopped() || !launched_by(old.pid, &self.groups()) { return None; }
        let rows = self.owned_windows(old.pid)?;
        let mut fresh = None;
        for row in rows.iter().filter(|w| w["is_on_screen"] == true) {
            let id = row["window_id"].as_i64()?;
            if id == old.window_id { return None; }
            if id <= 0 || row["layer"] != 0 || change.before.contains(&id)
                || self.windows.iter().any(|w| w.pid == old.pid && w.window_id == id) { continue; }
            if fresh.is_some() { return None; }
            fresh = Some(row);
        }
        let row = fresh?;
        let slot = self.windows.iter().position(|w| w.pid == old.pid && w.window_id == old.window_id)?;
        let next = Window {
            number: self.windows.iter().map(|w| w.number).max()? + 1,
            pid: old.pid,
            window_id: row["window_id"].as_i64()?,
            title: row["title"].as_str().unwrap_or_default().into(),
            app: old.app.clone(),
            width: row["bounds"]["width"].as_f64().unwrap_or_default() as i64,
            height: row["bounds"]["height"].as_f64().unwrap_or_default() as i64,
            launched: true,
        };
        if stopped() || !launched_by(old.pid, &self.groups()) { return None; }
        out["observations"] = json!(out["observations"].as_u64().unwrap_or(0) + 1);
        let read = self.read_window(next.clone(), false);
        self.last = None;
        let read = read.ok()?;
        if stopped() || !read["controls"].as_str()?.lines().any(|line| visible_text(line) == change.expected) {
            return None;
        }
        out["replaced_window"] = json!(old.number);
        out["app_window"] = json!(next.number);
        out["window"] = json!(next.title);
        self.windows[slot] = next;
        Some(read)
    }

    fn sequence_step(&mut self, window: &Window, step: &Step, after_input: bool, transition: Option<&Transition<'_>>, out: &mut Value, stopped: &dyn Fn() -> bool) -> Result<Value, String> {
        let mut stale: Option<Control> = None;
        let mut sent = None;
        let mut uncertain = None;
        let mut reads = 0;
        loop {
            if stopped() { return Err("Stopped.".into()); }
            if !launched_by(window.pid, &self.groups()) { return Err("The launched app is no longer available.".into()); }
            if after_input && reads == 0 {
                if let Step::Wait { target } = step {
                    if out["controls"].as_str().is_some_and(|tree| tree.lines().any(|line| visible_text(line) == *target)) {
                        return Ok(json!({"action":"wait","found":target,"after_input":true}));
                    }
                }
            }
            if reads == READS {
                return Err("Target not ready. Inspect the window before continuing.".into());
            }
            reads += 1;
            out["observations"] = json!(out["observations"].as_u64().unwrap_or(0) + 1);
            let after = sent.is_some() || uncertain.is_some();
            out["controls"] = Value::Null;
            out["screenshot"] = Value::Null;
            let mut state = if after { self.read_after_input(window) } else { self.read_window(window.clone(), false) };
            // A successful dispatch can retire the source immediately, or
            // the app may replace it later while we wait for the outcome.
            if let Some(change) = transition {
                if (sent.is_some() || matches!(step, Step::Wait { .. }))
                    && state.as_ref().map_or(true, |r| r["controls"].as_str().unwrap_or("").trim().is_empty())
                {
                    if let Some(recovered) = self.observe_replacement(window, change, out, stopped) {
                        state = Ok(recovered);
                    }
                }
            }
            let read = match state {
                Ok(read) => read,
                Err(e) if reads < READS && e.to_ascii_lowercase().contains("axerrorcannotcomplete") => {
                    std::thread::sleep(SETTLE / 2);
                    continue;
                }
                Err(e) if after => {
                    out["uncertain"] = json!(true);
                    return Err(format!("Input may have been delivered. Inspect the windows before continuing. {e}"));
                }
                Err(e) => return Err(e),
            };
            for key in ["controls", "permissions", "screenshot"] {
                out[key] = read[key].clone();
            }
            if let Some(error) = uncertain { return Err(error); }
            if let Some(receipt) = sent {
                out.as_object_mut().unwrap().remove("sent_step");
                return Ok(receipt);
            }
            let tree = read["controls"].as_str().unwrap_or_default();
            if let Step::Wait { target } = step {
                if tree.lines().any(|line| visible_text(line) == *target) {
                    return Ok(json!({"action":"wait","found":target}));
                }
            } else {
                let (_, rows) = self.last.as_ref().ok_or("No live controls in this window.")?;
                let mut matches = rows.iter().filter(|row| step.matches(row));
                if let Some(control) = matches.next().cloned() {
                    if matches.next().is_some() || tree.ends_with(&format!("… (cut at {TREE_CHARS} characters)")) {
                        return Err("The label cannot be resolved uniquely. Inspect the window.".into());
                    }
                    if stale.as_ref().is_some_and(|old| old.role != control.role || old.label != control.label) {
                        return Err("The control changed. Inspect the window before acting again.".into());
                    }
                    let prefix = format!("- [{}] ", control.index);
                    if tree.lines().any(|line| line.trim_start().starts_with(&prefix) && line.contains("enabled=false")) {
                        if reads < READS { std::thread::sleep(SETTLE / 2); }
                        continue;
                    }
                    let mut input = json!({"pid":window.pid,"element_token":control.token});
                    let tool = if let Step::Type { text, .. } = step {
                        input["text"] = json!(text);
                        "type_text"
                    } else { "click" };
                    if stopped() || !launched_by(window.pid, &self.groups()) { return Err("Stopped before input.".into()); }
                    self.last = None;
                    match self.call(tool, input) {
                        Err(e) if stale.is_none() && e.starts_with("element_token is stale") => {
                            stale = Some(control);
                            continue;
                        }
                        Err(e) => {
                            out["uncertain"] = json!(true);
                            uncertain = Some(format!("Input may have been delivered. Do not retry blindly. {e}"));
                        }
                        Ok(_) => {
                            let place = Self::place(window);
                            let fact = if tool == "click" {
                                earendel_i18n::trf!("Arc ha premuto {} in {}", control.name(), place)
                            } else {
                                format!("{} {}", earendel_i18n::pick("Arc ha scritto in", "Arc typed in"), place)
                            };
                            self.fact(format!("{fact}."));
                            let action = if tool == "click" { "click" } else { "type" };
                            sent = Some(json!({"action":action,"target":step.target(),"refreshed":reads > 1}));
                            out["sent_step"] = json!(out["completed"].as_u64().unwrap_or(0) + 1);
                        }
                    }
                    reads = 0;
                    std::thread::sleep(SETTLE);
                    continue;
                }
            }
            if reads < READS { std::thread::sleep(SETTLE / 2); }
        }
    }
}
