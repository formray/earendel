use super::*;

fn observed_compile_failure(report: &Value) -> bool {
    report["ok"] == false && report["exit_code"] == 1
        && report["timed_out"] != true && report["unobserved"] != true && report["cancelled"] != true
}

impl Job {
    /// A repair can start with a read and an immediate edit. Check the original
    /// bytes before they disappear. The built-in profile only compiles them,
    /// without importing or executing the project. A read never depends on it.
    pub(super) async fn inspect_original_python(&self, h: &Host<'_>, turn: i64, read: &mut Value) {
        let Some(ctx) = self.experience.as_ref() else { return };
        let Some(path) = read["path"].as_str().filter(|p| p.ends_with(".py")) else { return };
        let (Some(content), Some(hash)) = (read["content"].as_str(), read["sha256"].as_str()) else { return };
        if read["truncated"] == true || content.len() > 64 * 1024 || !wd::enabled()
            || h.cancel.is_set() || self.remaining(h).unwrap_or_default() < 60.0
            || text::sha256_hex(content.as_bytes()) != hash
            || !earendel_core::developer_skill_learning::enabled(ctx).unwrap_or(false) {
            return;
        }
        let first = self.with_state(|st| {
            st.tl.start_files.contains(path)
                && st.tl.start_hashes.get(path).is_some_and(|s| s == hash)
                && st.tl.inspected_sources.len() < 3
                // A failed project compile stops at the first error. Check each
                // original independently on read, without guessing which file failed.
                && !st.history.iter().any(|r| r["phase"] == "check" && r["profile"] == "python_check"
                    && (r["path"] == path || (r["path"] == "" && !observed_compile_failure(r))))
                && st.tl.inspected_sources.insert(path.to_owned())
        });
        if !first { return; }
        let check = json!({"profile":"python_check", "path":path});
        let start = monotonic();
        let report = self.check(h, &check, wd::BUDGET_S).await;
        self.spent("diagnostics", start);
        let Ok(report) = report else { return };
        if !observed_compile_failure(&report) || h.cancel.is_set()
            || h.workspace.read_file(&read["path"]).ok().as_ref().and_then(|v| v.as_str()) != Some(content) {
            return;
        }
        let kind = report["stderr"].as_str().unwrap_or_default().lines().rev()
            .find(|l| !l.trim().is_empty()).and_then(|l| l.split_once(':')).map(|(k, _)| k);
        let Some(kind @ ("SyntaxError" | "IndentationError" | "TabError")) = kind else { return };
        self.history_push(json!({"step":turn,"phase":"check","origin":"inspection",
            "profile":"python_check","path":path,"ok":false,"exit_code":1,"stderr":format!("{kind}:")}));
        // A traceback can also contain frames from the compiler wrapper. Return only
        // a checked line number for this file, never the traceback or its absolute path.
        let line = report["stderr"].as_str().unwrap_or_default().lines().rev().find_map(|raw| {
            let frame = raw.strip_prefix("  File \"")?;
            let (source, number) = frame.rsplit_once("\", line ")?;
            let n = number.parse::<usize>().ok()?;
            (std::path::Path::new(source).ends_with(path)
                && n > 0 && n <= content.lines().count()).then_some(n)
        });
        if let Some(n) = line {
            read["python_error_line"] = json!(n);
        }
        read["python_check"] = json!(kind);
        // A compiler error is evidence about syntax only. A wider rewrite
        // can silently break callers even when the new file compiles.
        read["repair_hint"] = json!("Keep the fix local. Preserve logic and existing input and output formats unless a change is requested. Check actual output, including boundary cases.");
    }

    /// Add one approved repair guide to the next actor view only. Keeping it
    /// out of the stored transcript avoids replay after revocation or compaction.
    pub(super) fn include_experience(&self, turn: i64, view: &mut Value) {
        let Some(ctx) = self.experience.as_ref() else { return };
        let Some(hint) = self.with_state(|st| {
            earendel_core::developer_skill_learning::experience::matching_check(&st.history, turn - 1)
        }) else { return };
        let Some(guide) = hint.approved(ctx) else { return };
        let budget = self.with_state(|st| {
            let cfg = &st.tl.cfg;
            let squeeze = if st.tl.squeeze > 0.0 { st.tl.squeeze.min(1.0) } else { 1.0 };
            (cfg.view_bytes_for(st.model.as_str().unwrap_or("")) as f64 * squeeze) as usize
        });
        // A batched read may follow the check. Keep its file contents intact
        // and attach the guide to the failed tool in this exchange only.
        let Some(messages) = view.as_array_mut() else { return };
        let Some((index, check)) = messages.iter_mut().enumerate().rev()
            .take_while(|(_, m)| m["role"] == "tool")
            .find(|(_, m)| {
                if !hint.on_read() {
                    return matches!(m["tool_name"].as_str(), Some("run_check" | "finish"));
                }
                m["tool_name"] == "read_file" && m["content"].as_str().and_then(|s| s.lines().last())
                    .and_then(|s| serde_json::from_str::<Value>(s).ok()).is_some_and(|v| v["python_check"].is_string())
            }) else { return };
        let Some(original) = check["content"].as_str() else { return };
        let text = format!("{original}\n[host] experience_guide {} (optional):\n{guide}", hint.name());
        if text.len() > dt::TOOL_RESULT_MAX_BYTES { return; }
        let old = std::mem::replace(&mut check["content"], json!(text));
        if dt::size(view).map_or(true, |n| n > budget) {
            view[index]["content"] = old;
            return;
        }
        // An automatic suggestion does not count as a deliberate read_skill
        // and must not grant the background writer permission to patch it.
        self.history_push(json!({"step":turn,"phase":"experience_guide","name":hint.name(),"profile":hint.profile()}));
        if let Some(journal) = self.journal() {
            journal.experience_guide(turn, hint.name(), hint.profile());
        }
    }


    pub fn check_feedback(&self, h: &Host<'_>, check: &Value, result: &Value) -> JR<Value> {
        let root = self.root_prefix(h)?;
        let clean = |v: &Value| py::str_or_empty(v).replace(&root, "");
        let ok = match get(result, "ok") {
            Value::Bool(ok) => *ok,
            legacy => py::truthy(legacy),
        };
        let mut feedback = Value::from_iter([
            ("profile", py::idx(check, "profile")?.clone()),
            ("path", py::idx(check, "path")?.clone()),
            ("ok", json!(ok)),
            ("exit_code", get(result, "exit_code").clone()),
            ("timed_out", json!(py::truthy(get(result, "timed_out")))),
        ]);
        let profile = py::str_of(get(check, "profile"));
        if py::truthy(get(result, "timed_out")) && !matches!(CheckProfile::from_name(&profile), Some(CheckProfile::CheckWeb | CheckProfile::CheckStaticFile | CheckProfile::SqliteMigrate)) {
            // Why it was stopped: idle (the sandbox's reason, copied below) or the job's remaining time,
            // which check() stamps as limit_s.
            if let Some(had) = get(result, "limit_s").as_f64().filter(|_| get(result, "reason").as_str() != Some(earendel_sandbox::exec::IDLE_STOPPED)) {
                feedback["limit_s"] = json!(had.round() as i64);
            }
        }
        if let Some(path) = result["local_executable"].as_str() {
            feedback["local_executable"] = s(path);
            feedback["detail"] = s("The executable is available at this path in the project. Its size exceeds the download budget. Finish can deliver the Cargo sources.");
        }
        if py::truthy(get(result, "host_note")) {
            feedback["host_note"] = get(result, "host_note").clone();
        }
        if py::truthy(get(result, "reason")) {
            feedback["reason"] = get(result, "reason").clone();
            if feedback["reason"] == earendel_sandbox::WorkspaceError::CommandPathOutsideProject.code() {
                feedback["detail"] = s(dt::PROJECT_PATH_NOTE);
            }
            if get(result, "reason").as_str().is_some_and(|r| ["no_test_summary", "no_tests_executed", "tests_failed_despite_exit_0"].contains(&r)) {
                feedback["detail"] = s(dj::TEST_EVIDENCE_NOTE);
            }
            if get(result, "reason").as_str() == Some("cargo_disabled_untrusted_build_scripts") && h.workspace.terminal() == "open" {
                // At the open level cargo builds the project as it is: this reason means no cargo.
                feedback["detail"] = s("cargo is not installed on this Mac: install Rust (rustup), or write one main.rs and use run_check rust_build and rust_test.");
            } else if get(result, "reason").as_str() == Some("cargo_disabled_untrusted_build_scripts") {
                // A refusal that names a way that works (coordinator, 2026-11-25).
                feedback["detail"] = s("Cargo runs here for a package with a Cargo.toml whose [dependencies] and [dev-dependencies] are plain versions of crates: from crates.io where the terminal reaches the registries, else from the offline mirror (read the skill offline-packages for the list). Refused: path, git or registry dependencies, [build-dependencies], the package's own build.rs or build key, proc-macro, links, a .cargo folder, a workspace, patch or replace. Remove those, or write one main.rs and use run_check rust_build and rust_test.");
            }
        }
        let missing_crate = pycompat::pyre!(r"no matching package named `([^`]+)` found").search(&py::str_or_empty(get(result, "stderr"))).and_then(|m| m.group(1).map(str::to_string));
        if let Some(name) = missing_crate.as_ref().filter(|_| h.workspace.terminal() == "open") {
            feedback["detail"] = Value::String(format!("{name} was not found on crates.io under that name and version. Fix the name, use another crate, or the standard library."));
        } else if let Some(name) = missing_crate {
            feedback["detail"] = Value::String(format!("{name} was not found: not on crates.io under that name and version where the terminal reaches the registries, and not among the offline libraries otherwise (the skill offline-packages lists them). Fix the name, use another crate, or the standard library."));
        }
        if py::truthy(get(result, "working_directory_writes")) {
            feedback["working_directory_writes"] = get(result, "working_directory_writes").clone();
            feedback["detail"] = s(dt::WORKING_DIRECTORY_NOTE);
        }
        let mut cap = self.tcfg().output_excerpt_bytes;
        let profile = py::str_of(py::idx(check, "profile")?);
        if (profile.starts_with("rust_") || profile.starts_with("cargo_")) && !ok {
            // The errors before the warnings: a link error sat after 10 KB of warnings and the model
            // tried seven pipelines blind (collaudo-app, build 23, progetto-35866f4c7b5f).
            let stderr = clean(get(result, "stderr"));
            let mut first: Vec<String> = Vec::new();
            for line in stderr.lines() {
                let l = line.trim_start();
                if (l.starts_with("error") || l.starts_with("ld:") || l.contains("Undefined symbols") || l.contains("undefined reference") || l.starts_with("= note: ld:"))
                    && !first.iter().any(|f| f == l) && first.len() < 30 {
                    first.push(text::head(l, 300).to_string());
                }
            }
            if !first.is_empty() {
                feedback["error_lines"] = json!(first);
            }
            let merged = py::merge(check, result);
            let summary = dj::rust_error_summary(&[merged], h.workspace.root()?.as_deref(), 4096)?;
            if py::truthy(&summary["errors"]) {
                feedback["compiler_errors"] = summary["errors"].clone();
                feedback["omitted_error_count"] = summary["omitted_error_count"].clone();
                cap = 1024;
            }
        }
        for stream in ["stdout", "stderr"] {
            if py::truthy(get(result, stream)) {
                let t = clean(get(result, stream));
                // A failed check: passing lines out, the part that names the error, at the excerpt's size
                // (audit 2026-11-29: a fixed 6 KiB head and tail, under what a passing check showed).
                let shown = if ok || py::has(&feedback, "compiler_errors") {
                    dt::excerpt(&t, cap)
                } else {
                    dt::error_excerpt(&dt::without_passing(&t), cap.max(dt::FAILURE_FOCUS_BYTES))
                };
                feedback[stream] = s(&shown);
            }
        }
        if profile == CheckProfile::RustBuild.as_str() && ok {
            // Run 2: an empty result could not tell "no warnings" from "output not shown".
            let stderr = py::str_or_empty(get(result, "stderr"));
            let warnings = pycompat::pyre!(r"^warning(\[\w+\])?: (?!\d+ warnings? emitted)", pycompat::re::M).finditer(&stderr).len();
            feedback["built"] = s(dt::RUST_BUILD_NOTE);
            if warnings > 0 {
                feedback["warnings"] = json!(warnings);
            } else if text::strip(&stderr).is_empty() {
                feedback["compiler_output"] = s("none: no errors and no warnings");
            }
        } else if ok && !py::truthy(get(result, "stdout")) && !py::truthy(get(result, "stderr")) {
            feedback["output"] = s("none");
        }
        // Said in words (live test 2026-11-30, item 7: a python_check that passed with «output: none» was
        // followed by py_compile of the same file, to see whether it compiled).
        if ok && !py::truthy(get(result, "timed_out")) {
            feedback["passed"] = s("yes: this check passed. When the program also ran as the person will run it, call finish.");
        }
        let out = py::str_or_empty(get(result, "stdout"));
        if !ok
            && profile == CheckProfile::RustTest.as_str()
            && pycompat::pyre!(r"running \d+ tests?").is_search(&out)
            && !out.contains("test result:")
        {
            feedback["detail"] = s("The test process ended before the test summary: a test or the code it calls exited the process (std::process::exit, abort, a panic outside a test).");
        }
        Ok(feedback)
    }

    pub fn stray_note(&self, h: &Host<'_>) -> JR<Option<String>> {
        if !h.workspace.has("remove_stray_outputs") {
            return Ok(None);
        }
        let removed = h.workspace.remove_stray_outputs()?;
        if !py::truthy(&removed) {
            return Ok(None);
        }
        self.history_push(Value::from_iter([("phase", s("stray_outputs_removed")), ("paths", removed.clone())]));
        let names: Vec<String> = py::items(&removed).cloned().unwrap_or_default().iter().map(py::str_of).collect();
        Ok(Some(format!(
            "The host removed {}: tests and programs may write only under build/ at the project root (for example build/test-data/).",
            names.join(", ")
        )))
    }

    pub async fn run_one_check(&self, h: &Host<'_>, check: &Value, turn: i64, origin: &str) -> JR<Value> {
        // A helper can be working in a disposable copy. Its evidence belongs to the
        // helper even if a matching path happens to exist in the parent project.
        let project_check = !matches!(origin, "previous" | "helper");
        // A whole-project compile is also a precise recheck when the project
        // contains a single Python source. Keep its actual scope in the receipt.
        let single_source = || {
            let files = h.workspace.list_files().ok()?;
            let mut sources = files.as_array()?.iter().filter(|f| f["path"].as_str().is_some_and(|p| p.ends_with(".py")));
            let file = sources.next()?;
            let pair = (file["path"].as_str()?.to_owned(), file["sha256"].as_str()?.to_owned());
            sources.next().is_none().then_some(pair)
        };
        let target = if self.experience.is_some() && check["profile"] == "python_check"
            && check["path"] == "" && project_check {
            single_source()
        } else { None };
        // A later finish can reuse this exact check only against the same source bytes.
        let reviewed_state = if origin != "previous" && self.reviewed_suite.as_ref().is_some_and(|s| check["profile"] == s.profile)
            && self.reviewed_matches(h, check)? {
            if self.with_state(|st| st.reviewed_denied) {
                return Ok(json!({"profile":check["profile"], "path":check["path"], "ok":false,
                    "reason":crate::command_approval::DENIED, "detail":earendel_i18n::tr(crate::command_approval::DENIED_DETAIL)}));
            }
            if project_check { Some(self.source_state(h)?) } else { None }
        } else { None };
        let checking = monotonic();
        let raw = async {
            let remaining = self.remaining(h)?;
            self.check(h, check, remaining).await
        }
        .await;
        self.spent("checks", checking);
        let mut result = dj::guard_test_result(get(check, "profile"), &raw?);
        if let Some(note) = self.stray_note(h)? {
            result = py::merge(&result, &json!({"host_note": note}));
        }
        let row = py::merge(&Value::from_iter([("profile", get(check, "profile").clone()), ("path", get(check, "path").clone())]), &result);
        // cargo_build writes build/app too: a Cargo package is not rebuilt before every run of it.
        if matches!(get(check, "profile").as_str().and_then(CheckProfile::from_name), Some(CheckProfile::RustBuild | CheckProfile::CargoBuild)) && py::truthy(get(&result, "ok")) && project_check {
            let state = if result["local_executable"].is_string() { None } else { Some(self.source_state(h)?) };
            self.tl(|t| t.app_state = state);
        }
        let phase = if origin == "helper" { "helper_check" } else { "check" };
        let mut history_row = json!({"step": turn, "phase": phase, "origin": origin});
        if let Some((path, _)) = target.filter(|before| row["ok"] == true && single_source().as_ref() == Some(before)) {
            history_row["checked_source"] = s(&path);
        }
        for (k, v) in py::plain_dict(&row).expect("dict") {
            if k != "artifacts" {
                history_row[k] = v.clone();
            }
        }
        if let Some(digest) = reviewed_state {
            self.with_state(|st| st.reviewed_run = Some((digest, row.clone())));
        }
        self.history_push(history_row);
        let key = if py::truthy(get(&result, "ok")) { "checks_passed" } else { "checks_failed" };
        self.progress_event(h, None, true, vec![("checks_completed", self.bump("checks_completed")), (key, self.bump(key))]);
        if h.cancel.is_set() || py::truthy(get(&result, "cancelled")) {
            return Err(JobError::cancelled());
        }
        Ok(row)
    }
}
