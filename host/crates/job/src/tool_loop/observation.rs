use super::*;
use super::commands::{display_text, WorkspaceReply};

/// Window and web observations omit None, false and numeric zero. Empty text
/// and objects still carry information; empty arrays are omitted only by check_web.
fn omit_observation_field(value: &Value) -> bool {
    value.is_null() || value.as_bool() == Some(false) || value.as_f64() == Some(0.0)
}

/// The native probe sends each color as [hex, percent]. Older adapters could
/// send another iterable, and their unpacking or formatting errors are visible.
fn capture_color(pair: &Value) -> JR<String> {
    let legacy;
    let items = if let Some(items) = pair.as_array() {
        items
    } else {
        legacy = crate::pyshared::pyv::iter(pair).map_err(JobError::from)?;
        &legacy
    };
    let [color, percent] = items.as_slice() else {
        let n = items.len();
        return Err(JobError::value(if n > 2 { "too many values to unpack (expected 2)".to_string() } else { format!("not enough values to unpack (expected 2, got {n})") }));
    };
    let percent = match percent.as_f64() {
        Some(number) => dt::g_format(number),
        None => dt::format_g(percent)?,
    };
    Ok(format!("{} {percent}%", display_text(color)))
}


/// check_web of a loopback address at the open level that no server of the job's background command
/// listens on (rc.4, job e7e91c21: the model could not see its page and ran `open`).
pub const OPEN_WEB_PORT: &str = "check_web opens a http://127.0.0.1:PORT/ or http://localhost:PORT/ address only while your background command (run_command background=true) runs and a server it started listens on that port. Start the server that way, or give check_web the page's project-relative path.";

impl Job {
    /// A job with a page to open: the request names a web app, the contract expects a frontend or HTML,
    /// or the project had an HTML page of its own when the job started (revisione 2026-11-29: a Python
    /// tool that writes report.html beside it could not look at it). Decided from the job's start
    /// (`start_files`), never from the files of the moment: the tool table sits at the head of the
    /// prompt, and a tool that joined it partway through would make the engine read the whole
    /// conversation again (review of 5b919a98: 100K tokens are about 5 minutes on Heavy). A page
    /// written during the job is offered from the next request on.
    pub fn web_job(&self, h: &Host<'_>) -> bool {
        h.workspace.has("check_web")
            && (self.inputs.static_format() == Some("html")
                || (self.inputs.field(Field::Role).as_str() == Some("frontend") && self.inputs.field(Field::Runtime) != "generic")
                || self.inputs.request().is_some_and(earendel_core::developer_intent::requests_web_app)
                || self.with_state(|st| st.tl.tool_focus.contains("check_web") || st.tl.start_files.iter().any(|p| {
                    let p = p.to_ascii_lowercase();
                    p.ends_with(".html") || p.ends_with(".htm")
                })))
    }

    /// The names of the tools offered this turn, for a refusal that lists what can be called.
    pub fn offered_tool_names(&self, h: &Host<'_>) -> Value {
        Value::Array(offered_tools(self, h).as_array().into_iter().flatten().map(|tool| tool["function"]["name"].clone()).collect())
    }

    /// `check_web`: the host serves the project's page and drives it in its browser; Arc reads what
    /// a person would have seen (text, controls, console errors, missing files).
    pub async fn check_web(&self, h: &Host<'_>, steps: &Value, path: &Value) -> JR<Value> {
        if !self.web_job(h) {
            // A project page, or the page a server the job started serves (the workspace decides
            // whether that address is the job's own).
            let project_page = path.as_str().is_some_and(|p| {
                earendel_sandbox::web::loopback_port(p).is_some()
                    || earendel_sandbox::web::project_html_path(p).is_some_and(|file|
                        crate::developer_checker::source_paths(h.workspace).contains(&file))
            });
            if !project_page || !h.workspace.has("check_web") {
                return Ok(Reason::NotAWebPage.with_detail("When no page was known when the job started, give the explicit project HTML path once written, or http://127.0.0.1:PORT/ for the page your background command serves. Its default can also be used from the next request."));
            }
        }
        // A model may send the list as JSON text.
        let steps = match steps.as_str() {
            Some(t) => serde_json::from_str::<Value>(t).unwrap_or(Value::Null),
            None => steps.clone(),
        };
        let path = if path.as_str() == Some("") {
            let request = self.inputs.field(Field::Request);
            let Some(path) = crate::static_delivery::entry("html", &crate::developer_checker::source_paths(h.workspace), request.as_str().unwrap_or(""), self.inputs.named_output()) else {
                return Ok(json!({"ok":false,"reason":Reason::AmbiguousStaticFile.as_str()}));
            };
            s(&path)
        } else {
            Value::String(display_text(path).into_owned())
        };
        let started = monotonic();
        let print = crate::static_delivery::print_requested(self.inputs.request().unwrap_or(""));
        let is_wait = |step: &Value| matches!(step["action"].as_str(), Some("wait" | "sleep" | "pause" | "delay" | "idle"));
        let requested = steps.as_array().map(Vec::as_slice).unwrap_or_default();
        let waits = requested.iter().filter(|s| is_wait(s)).count();
        let capped = requested.iter().any(|s| is_wait(s) && s["seconds"].as_f64().is_some_and(|v| v > earendel_sandbox::web::MAX_STEP_SECONDS));
        let mut result = h.workspace.check_web(path.clone(), steps, h.cancel.as_value(), print).await?;
        // The open terminal leases no port: its refusal names the job's own server, never a lease.
        if h.workspace.terminal() == "open" && result["reason"] == "not_a_leased_port" {
            result["reason"] = json!("not_your_server");
            result["detail"] = json!(OPEN_WEB_PORT);
        }
        self.spent("web", started);
        let shot = result["screenshot"].as_str().filter(|p| p.starts_with(earendel_sandbox::web::WEB_CHECK_DIR)).map(str::to_string);
        self.with_state(|st| st.tl.web_shot = shot);
        let report = WorkspaceReply::read(&result);
        self.history_push(Value::from_iter([
            ("phase", s("web")),
            ("ok", report.field("ok").clone()),
            ("reason", report.field("reason").clone()),
            ("console", json!(report.field("console").as_array().map_or(0, Vec::len))),
        ]));
        let mut feedback = Value::from_iter([("ok", json!(report.flag("ok")))]);
        feedback["path"] = path;
        feedback["observations"] = json!(crate::static_delivery::page_facts(&result));
        for key in ["reason", "detail", "status", "title", "controls", "console", "missing", "blocked", "downloads", "screenshot"] {
            let v = report.field(key);
            if !(omit_observation_field(v) || v.as_array().is_some_and(Vec::is_empty)) {
                feedback[key] = v.clone();
            }
        }
        let steps = report.field("steps").as_array().map(Vec::as_slice).unwrap_or_default();
        let mut steps_done = 0;
        for step in steps {
            if WorkspaceReply::read(step).flag("ok") {
                steps_done += 1;
            } else if feedback.get("failed_step").is_none() {
                feedback["failed_step"] = step.clone();
            }
        }
        feedback["steps_done"] = json!(steps_done);
        feedback["text"] = s(text::head(&report.text("text"), 1500));
        // What the page draws, in words: with one model loaded there is no vision model to look at
        // the screenshot (collaudo-unica 2026-11-25: a quarter of the pitch, unnoticed).
        let seen = report.field("seen");
        if seen.as_array().is_some_and(|rows| !rows.is_empty()) {
            feedback["drawing"] = seen.clone();
        }
        // What each step did, as the page showed it: one call tells the model what the page answers to
        // each action (collaudo-app, build 20: six check_web calls typing different values, after the
        // first had passed, because only the final page came back).
        if !steps.is_empty() {
            feedback["page_before"] = s(text::head(&report.text("text_before"), 300));
            if capped || (steps_done == steps.len() && waits > steps.iter().filter(|s| is_wait(s)).count()) {
                feedback["wait_note"] = s("Consecutive waits share 5 s. Use wait_for with visible text and a timeout in seconds for a later state.");
            }
            let after: Vec<Value> = steps.iter().map(|r| {
                let mut row = json!({
                    "step": get(r, "step"), "action": get(r, "action"), "target": get(r, "target"), "text": get(r, "text"),
                    "ok": get(r, "ok"), "page_after": text::head(&WorkspaceReply::read(r).text("page_text"), 300)});
                if let Some(ms) = r["waited_ms"].as_u64() {
                    row["waited_ms"] = json!(ms);
                }
                if let Some(matched) = r["matched"].as_str() {
                    row["matched"] = s(text::head(matched, 520));
                }
                row
            }).collect();
            feedback["after_each_step"] = Value::Array(after);
            // What changed on its own and what did not: the numbers on the page before and after each
            // step (football on build 23: a score rising with no input, a frozen timer).
            let mut before = report.text("text_before");
            let mut changes = Vec::new();
            for r in steps {
                let step = WorkspaceReply::read(r);
                let after = step.text("page_text");
                let line = number_changes(&before, &after);
                if let Some(line) = line.filter(|_| step.flag("ok")) {
                    let action = step.text("action");
                    let how = if action == "wait" { format!("in {} s without input", get(r, "seconds").as_f64().unwrap_or(1.0)) } else { format!("after {action}") };
                    changes.push(json!(format!("step {}: {line} {how}", display_text(get(r, "step")))));
                }
                before = after;
            }
            if !changes.is_empty() {
                feedback["changes"] = Value::Array(changes);
            }
        }
        if report.field("reason").as_str() == Some("invalid_steps") {
            feedback["accepted"] = s(WEB_STEPS_HELP);
        }
        Ok(feedback)
    }

    pub(super) fn can_probe_window(&self, h: &Host<'_>) -> bool {
        self.inputs.needs_launch() && h.workspace.has("observe_app") && self.with_state(|st| st.support.is_object())
    }

    pub async fn observe_app(&self, h: &Host<'_>, seconds: &Value, keys: &Value, screen: &Value, screen_after: &Value, turn: i64) -> JR<Value> {
        let running = self.background_running();
        if !self.can_probe_window(h) {
            let mut detail = String::from("observe_app launches build/app with Earendel’s Rust host_support probe. It cannot attach to another window. ");
            if let Some(id) = running {
                detail.push_str(&format!("Read this job’s existing process output with command_status id=\"{id}\". "));
            }
            detail.push_str("Use the project's own checks.");
            if self.a().vision {
                detail.push_str(" To inspect a frame, have the project save its own render under build/ and open it with view_image.");
            }
            let mut refusal = Reason::ObservationUnavailable.with_detail(&detail);
            if let Some(id) = running { refusal["id"] = json!(id); }
            return Ok(refusal);
        }
        if let Some(id) = running {
            return Ok(json!({"ok":false, "reason":Reason::BackgroundRunning.value(), "id":id,
                "detail":format!("observe_app launches a new copy of build/app. Read the current process with command_status id=\"{id}\". Run the probe after that process ends.")}));
        }
        let raw = display_text(seconds);
        let seconds = if text::strip(&raw).is_empty() {
            6.0
        } else {
            match parse_float(&raw) {
                Some(x) => x,
                None => return Ok(Reason::InvalidSeconds.with_detail("seconds is a number, such as \"6\".")),
            }
        };
        let (rebuilt, failure) = self.rebuild_if_stale(h, turn).await?;
        if let Some(failure) = failure {
            return Ok(failure);
        }
        let state = self.source_state(h)?;
        let keys = display_text(keys).replace(' ', "");
        let screen_text = display_text(screen).replace([' ', '#'], "");
        let after_text = display_text(screen_after).replace([' ', '#'], "");
        let observing = monotonic();
        let result = h
            .workspace
            .observe_app(py::float(seconds), Value::String(keys), h.cancel.as_value(), s(&screen_text), s(&after_text))
            .await?;
        self.spent("observe", observing);
        let report = WorkspaceReply::read(&result);
        let frames = report.field("frames").as_array().map(Vec::as_slice).unwrap_or_default();
        self.history_push(Value::from_iter([
            ("phase", s("observe")),
            ("ok", report.field("ok").clone()),
            ("frames", json!(frames.len())),
            ("reason", report.field("reason").clone()),
        ]));
        let written = report.field("working_directory_writes");
        let has_writes = report.flag("working_directory_writes");
        self.tl(|t| t.working_directory_writes = has_writes.then(|| (state.clone(), written.clone())));
        if report.flag("ok") && !frames.is_empty() {
            self.tl(|t| t.observed_state = Some(state));
        }
        let mut feedback = Value::from_iter([("ok", json!(report.flag("ok"))), ("frames_recorded", json!(frames.len()))]);
        if has_writes {
            feedback["working_directory_writes"] = written.clone();
            feedback["detail"] = s(dt::WORKING_DIRECTORY_NOTE);
        }
        for key in ["reason", "exit_code", "timed_out"] {
            let v = report.field(key);
            if !(omit_observation_field(v)) {
                feedback[key] = v.clone();
            }
        }
        let noise = ["Connection invalid", "NSXPCSharedListener", "hiservices-xpcservice", "sandbox_extension_issue"];
        let stderr_text = report.text("stderr");
        let stderr: Vec<&str> = py::splitlines(&stderr_text).into_iter().filter(|line| !noise.iter().any(|w| line.contains(w))).collect();
        let stderr = stderr.join("\n");
        if let Some(rebuilt) = &rebuilt {
            feedback["rebuilt_first"] = s(rebuilt);
        }
        feedback["timeline"] = Value::Array(dt::frame_timeline(frames, 8)?);
        let sizes: Vec<(Value, Value)> = frames
            .iter()
            .filter(|f| get(f, "width").is_number() || get(f, "width").is_boolean())
            .map(|f| (get(f, "width").clone(), get(f, "height").clone()))
            .collect();
        if let Some((width, height)) = sizes.last() {
            feedback["window"] = Value::from_iter([("width", dt::py_round(width)?), ("height", dt::py_round(height)?)]);
        }
        let captures: Vec<&Value> = report.field("captures").as_array().into_iter().flatten().filter(|c| get(c, "colors").is_array()).collect();
        if let Some((first, rest)) = captures.split_first() {
            // Keep the first capture and at most the last two after it.
            let picked = std::iter::once(first).chain(rest[rest.len().saturating_sub(2)..].iter()).copied();
            let mut shown_captures = Vec::new();
            for c in picked {
                let t = c.get("t").cloned().unwrap_or(json!(0));
                let t = dt::py_float(&t)?;
                let colors = c["colors"].as_array().into_iter().flatten().take(8).map(capture_color).collect::<JR<Vec<_>>>()?;
                shown_captures.push(Value::from_iter([
                    ("t", py::float(dt::round1(t))),
                    ("size", Value::String(format!("{}x{}", display_text(get(c, "width")), display_text(get(c, "height"))))),
                    ("colors", s(&colors.join(", "))),
                ]));
            }
            feedback["screen_captures"] = Value::Array(shown_captures);
        }
        let shown: Vec<&str> = screen_text.split(',').filter(|c| !c.is_empty()).collect();
        if !shown.is_empty() && report.flag("ok") {
            let mut phases = vec![format!("from the start: exactly {} flat colors #{}", shown.len(), shown.join(", #"))];
            if py::truthy(screen_after) {
                let Some((at, after)) = after_text.split_once(':') else {
                    return Err(JobError::value("not enough values to unpack (expected 2, got 1)"));
                };
                let later: Vec<&str> = after.split(',').filter(|c| !c.is_empty()).collect();
                phases.push(format!("from second {at}: exactly {} flat colors #{}", later.len(), later.join(", #")));
            }
            let received = if captures.is_empty() { "" } else { "screen_captures shows the colours the app's capture really received. " };
            feedback["known_input"] = Value::String(format!("The host covered the display with {} (equal vertical stripes). The menu bar, the Dock when shown and the app's own window stay above the stripes, and a capture of the screen includes them: {received}Compare the window's answers in the timeline with this, value by value. If they do not match what the request asks the app to report about this screen, the app is wrong: find the cause and fix it before finish.", phases.join("; ")));
        }
        if !text::strip(&stderr).is_empty() {
            feedback["stderr"] = s(&tail(&dt::failure_focus(&stderr), 1500));
        }
        Ok(feedback)
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;
    use earendel_core::developer_context::pyobj::PY;

    #[test]
    fn capture_colors_accept_arrays_and_legacy_pairs_with_the_same_unpack_errors() {
        assert_eq!(capture_color(&json!(["#fac", 12.5])).unwrap(), "#fac 12.5%");
        assert_eq!(capture_color(&json!({(PY):"tuple","items":["#000",true]})).unwrap(), "#000 1%");
        assert_eq!(capture_color(&json!([1])).unwrap_err().message(), "not enough values to unpack (expected 2, got 1)");
        assert_eq!(capture_color(&json!([1, 2, 3])).unwrap_err().message(), "too many values to unpack (expected 2)");
        assert!(capture_color(&Value::Null).unwrap_err().is("TypeError"));
    }

    #[test]
    fn observation_optional_fields_keep_exits_and_empty_containers_distinct() {
        for v in [Value::Null, json!(false), json!(0), json!(-0.0)] {
            assert!(omit_observation_field(&v), "{v}");
        }
        for v in [json!(true), json!(1), json!(-1), json!(""), json!([]), json!({}), json!({(PY):"tuple","items":[]})] {
            assert!(!omit_observation_field(&v), "{v}");
        }
    }
}
