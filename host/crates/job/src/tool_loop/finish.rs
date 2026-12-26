use super::*;

impl Job {
    pub(super) fn reviewed_matches(&self, h: &Host<'_>, check: &Value) -> JR<bool> {
        let Some(suite) = &self.reviewed_suite else { return Ok(false) };
        let args = json!({"profile":suite.profile,"path":suite.path});
        Ok(self.canonical_check(h, &args)? == self.canonical_check(h, check)?)
    }

    /// Scoped authorization only. No shell, recipe, outside-sandbox fallback or
    /// model-provided argv. A refusal stays final throughout subsequent finishes.
    async fn allow_reviewed(&self, h: &Host<'_>, turn: i64) -> JR<bool> {
        let Some(suite) = &self.reviewed_suite else { return Ok(false) };
        if self.with_state(|st| st.reviewed_denied) { return Ok(false); }
        if !(suite.current)() {
            self.with_state(|st| st.reviewed_denied = true);
            return Ok(false);
        }
        let mut words = vec!["run_check".to_owned(), suite.profile.clone()];
        if !suite.path.is_empty() { words.push(suite.path.clone()); }
        let left = (self.remaining(h)? - 30.0).max(0.0).min(self.tcfg().person_wait_s);
        let chat = self.with_state(|st| st.tl.chat_id.clone());
        let asked = monotonic();
        self.in_flight_waiting(true);
        let yes = crate::command_approval::approved_with(suite.gate, &words, "lavoro", &chat, left, &|| h.cancel.is_set()).await;
        self.in_flight_waiting(false);
        self.pause_clock(monotonic() - asked, "approval");
        if h.cancel.is_set() { return Err(JobError::cancelled()); }
        let allowed = yes && (suite.current)();
        if !allowed {
            self.with_state(|st| st.reviewed_denied = true);
            self.history_push(json!({"step":turn, "phase":"command_denied", "command":words.join(" ")}));
        }
        Ok(allowed)
    }

    /// The sources the delivery notes look at: those this job wrote or changed. A file left as it was
    /// is not part of the delivery (S5 live 2026-12-04, Django: the notes listed hundreds of its files).
    pub(crate) fn changed_sources(&self, h: &Host<'_>) -> JR<Vec<(String, String)>> {
        let start = self.with_state(|st| st.tl.start_hashes.clone());
        let now = tool_policy::file_hashes(&h.workspace.list_files()?);
        Ok(self.source_snapshot(h)?.iter()
            .filter(|(p, _)| start.get(*p).is_none() || start.get(*p) != now.get(*p))
            .map(|(p, t)| (p.clone(), py::str_of(t))).collect())
    }

    /// The project's files this job added or changed (sorted paths, not under build/ or target/, not the
    /// project's ARC.md): what the delivery is about (rc.18 walk 2026-12-10: a window app added beside an
    /// earlier job's page was delivered as that page). Every file when the job's start was not noted.
    pub fn changed_files(&self, h: &Host<'_>) -> JR<Vec<String>> {
        // Use the journal's complete listing. list_files alone misses binary outputs
        // and large files, which the chat then mistakes for an earlier job's assets.
        let now = crate::journal::manifest_of(h.workspace)?;
        Ok(self.with_state(|st| now.into_iter()
            .filter(|(p, hash)| !p.starts_with("build/") && !p.starts_with("target/")
                && !earendel_sandbox::artifacts::is_chat_input(p)
                && st.tl.start_hashes.get(p).or_else(|| st.tl.start_other_hashes.get(p)) != Some(hash))
            .map(|(p, _)| p)
            .collect()))
    }

    /// Of [`Self::changed_files`], those the project did not have when the job started: a file this job
    /// added, not one an earlier job left and this one changed (the chat hands over this job's files and
    /// never the earlier ones, rc.18 b15 walk 2026-12-10).
    pub fn added_files(&self, h: &Host<'_>) -> JR<Vec<String>> {
        Ok(self.additions(&self.changed_files(h)?))
    }

    fn additions(&self, changed: &[String]) -> Vec<String> {
        self.with_state(|st| changed.iter()
            .filter(|p| !st.tl.start_files.contains(*p) && !st.tl.start_other_hashes.contains_key(*p))
            .cloned().collect())
    }

    /// The project's own Python tests, run as they are: each file loaded from its folder with the
    /// project on the import path, as the `python_test` profile does (run_command runs in build/).
    /// (passed, seconds, output tail); `None` when they cannot be run here.
    async fn run_existing_tests(&self, h: &Host<'_>, files: &[String], limit: f64) -> Option<(bool, f64, String)> {
        let mut argv = vec![s("python3"), s("-B"), s("-c"), s(EXISTING_TESTS_CODE)];
        argv.extend(files.iter().map(|f| s(f)));
        let started = monotonic();
        let result = h.workspace.run_command(Value::Array(argv), Some(Value::Null), json!(limit), None).await.ok()?;
        if get(&result, "exit_code").is_null() && !py::truthy(get(&result, "timed_out")) {
            return None;
        }
        let output = format!("{}\n{}", py::str_or_empty(get(&result, "stdout")), py::str_or_empty(get(&result, "stderr")));
        Some((get(&result, "exit_code") == &json!(0), monotonic() - started, text::tail(output.trim(), 1500).to_string()))
    }

    /// Once, before the job changes anything: the project's existing Python tests and whether they
    /// pass (live test final17: a job rewrote main.py, the project's test_main.py then failed on an
    /// ImportError, and the delivery said "verificato"). Only tests that pass now are held to it.
    pub async fn measure_existing_tests(&self, h: &Host<'_>) {
        if self.with_state(|st| st.tl.existing_measured) || (self.inputs.runtime() != Some(Runtime::Python) && !(self.inputs.field(Field::Runtime) == "generic" && self.existing_check_scope())) {
            return;
        }
        self.tl(|t| t.existing_measured = true);
        let files: Vec<String> = match h.workspace.list_files() {
            Ok(list) => py::list(&list).iter().map(|r| py::str_of(if py::is_dict(r) { get(r, "path") } else { r })).filter(|p| is_existing_test(p)).collect(),
            Err(_) => return,
        };
        if files.is_empty() {
            return;
        }
        if let Some((true, seconds, _)) = self.run_existing_tests(h, &files, 300.0).await {
            self.history_push(Value::from_iter([("phase", s("existing_tests")), ("ok", json!(true)), ("files", json!(files)), ("seconds", py::float(dt::round1(seconds)))]));
            self.tl(|t| t.existing_tests = Some((files, seconds)));
        }
    }

    /// At finish: the existing tests that passed at the start must still pass; otherwise the reason
    /// goes back to Arc and the job is not verified.
    async fn existing_tests_problem(&self, h: &Host<'_>, turn: i64) -> JR<Option<Value>> {
        let Some((files, seconds)) = self.with_state(|st| st.tl.existing_tests.clone()) else { return Ok(None) };
        let still: Vec<String> = files.into_iter().filter(|f| h.workspace.read_file(&s(f)).is_ok()).collect();
        let outcome = self.run_existing_tests(h, &still, existing_tests_limit(seconds)).await;
        let (passed, output) = match outcome {
            Some((ok, _, output)) => (ok && still.len() == self.with_state(|st| st.tl.existing_tests.as_ref().map_or(0, |e| e.0.len())), output),
            None => (false, "the existing tests could not be run".to_string()),
        };
        let head = text::head(&output, 300).to_string();
        self.tl(|t| t.existing_tests_outcome = Some((passed, head)));
        if passed {
            return Ok(None);
        }
        self.history_push(json!({"step": turn, "phase": "existing_tests", "ok": false, "output": output}));
        Ok(Some(Value::from_iter([
            ("ok", json!(false)),
            ("verified", json!(false)),
            ("stage", s("existing_tests")),
            ("output", s(&output)),
            ("note", s("Tests the project already had passed before this job and fail now (or one was removed). Restore what they use (functions, names, files) unless the request asked to remove it, then finish.")),
        ])))
    }

    pub async fn finish(&self, h: &Host<'_>, summary: &Value, turn: i64) -> JR<(Option<Value>, Option<Value>)> {
        // Collaudo-f72833bb e5: eight refusals for a long summary, each after 17-27 s of generation.
        // The host cuts it: the summary is the model's own words for the person, not a check.
        let chars = pyobj::py_str(summary).map(|t| t.units().len()).unwrap_or(0);
        if chars > dt::SUMMARY_MAX_CHARS {
            let cut = cut_summary(&py::str_of(summary), dt::SUMMARY_MAX_CHARS);
            self.history_push(json!({"step": turn, "phase": "summary_cut", "chars": chars}));
            self.tl(|t| t.finish_summary = s(&cut));
        }
        // A run-only request reports what ran: it needs no source of its own.
        if self.run_only() {
            self.tl(|t| {
                t.finish_attempts += 1;
                t.first_finish_at.get_or_insert_with(monotonic);
                t.rework_open = false;
            });
            return self.run_only_report(h, turn).await;
        }
        // A request that keeps every source unchanged: a command that changed one is named, once,
        // with what to do; if it stays changed the job ends without a delivery (review 2026-11-29).
        let changed = self.readonly_changes(h)?;
        if !changed.is_empty() {
            let detail = format!(
                "The request keeps every source unchanged, byte for byte, and a command changed: {}. Put each back as it was (for example run_command git checkout -- <file> in a git project, or undo what the command did; remove a file it added), then call finish again.",
                changed.join(", ")
            );
            if self.rework_allowed(turn, "source_preservation", &changed.join(","), true) {
                return Ok((Some(json!({"ok": false, "reason": Reason::SourcePreservationRequired.as_str(), "files": changed, "detail": detail})), None));
            }
        }
        if !self.source_snapshot(h)?.values().any(|t| !text::strip(&py::str_of(t)).is_empty()) {
            // e5: four of these with no word on what to do. Bounded: then the job ends with the reason
            // the chat explains (developer_runtime `failure_text`: no source was written).
            let refusals = self.tl(|t| {
                t.source_refusals += 1;
                t.source_refusals
            });
            if refusals >= SOURCE_REFUSALS {
                self.history_push(json!({"step": turn, "phase": "source", "ok": false, "reason": Reason::SourceCreationRequired.as_str()}));
                return Ok((None, Some(self.stop_result(Reason::CorrectionLimit.as_str()))));
            }
            return Ok((Some(Value::from_iter([
                ("ok", json!(false)),
                ("reason", Reason::SourceCreationRequired.value()),
                ("detail", Value::String(format!("No project file has any content yet, so there is nothing to deliver. Write the program's files with write_file first, then call finish. After {} such finish calls the job ends without a delivery.", SOURCE_REFUSALS))),
            ])), None));
        }
        // A picture, a sound or a video is the delivery (live test 2026-11-30, item 8 «redo»): finish
        // asks that one was made, new or changed during the job and not empty; once, with what to do.
        let request = py::str_of(self.inputs.field(Field::Request));
        if earendel_core::developer_intent::asks_for_program_made_file(&request) {
            let (rows, before) = self.media_rows(h)?;
            // The kind asked for counts: a chart is not done by a .db, nor a database by a picture.
            let (pictures, data) = MEDIA_EXTENSIONS.split_at(21);
            let media = earendel_core::developer_intent::asks_for_media_file(&request);
            let wanted = |ext: &str| (media && pictures.contains(&ext)) || (earendel_core::developer_intent::asks_for_data_file(&request) && data.contains(&ext));
            let made = py::list(&rows).iter().any(|row| {
                let path = py::str_of(get(row, "path"));
                let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
                wanted(ext.as_str())
                    && get(row, "bytes").as_f64().unwrap_or(0.0) > 0.0
                    && before.get(&path) != Some(&py::str_of(get(row, "sha256")))
            });
            if !made && self.rework_allowed(turn, "media_file", "", true) {
                return Ok((Some(Reason::MediaFileRequired.with_detail("The file the person asked for (a picture, a sound, a video, a database, an archive…) was not made in the project folder during this job. Run the script with run_command so it writes the file, then call finish naming it.")), None));
            }
            // A fact, said once (live test 2026-11-30, item 25: the changed QR code was delivered as before).
            let unchanged = self.unchanged_media(h)?;
            if !unchanged.is_empty() && self.with_state(|st| !st.tl.unchanged_told && st.tl.limit_reached.is_none()) {
                self.tl(|t| t.unchanged_told = true);
                self.history_push(json!({"step": turn, "phase": "media_unchanged", "files": unchanged}));
                return Ok((Some(Value::from_iter([
                    ("ok", json!(false)),
                    ("reason", Reason::MediaUnchanged.value()),
                    ("detail", Value::String(format!("{} byte for byte the same as delivered before this job. If the change asks for it to change, run the script again so it writes it; then call finish. If it stays as it is, the delivery says so.",
                        unchanged.iter().map(|p| format!("{p} is")).collect::<Vec<_>>().join(", ")))),
                ])), None));
            }
        }
        self.tl(|t| {
            t.finish_attempts += 1;
            t.first_finish_at.get_or_insert_with(monotonic);
            t.rework_open = false;
        });
        // Live 2026-11-29 (J1): a page naming `earendel:three/…` was black when its file was opened in
        // an ordinary browser. Before the checks, so they and the delivery see the page as delivered;
        // never where the request keeps every source unchanged. A failure leaves the page as it was.
        if !self.with_state(|st| st.source_readonly) {
            match h.workspace.bring_libraries() {
                Ok(written) if written.as_array().is_some_and(|w| !w.is_empty()) => {
                    self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("libraries")), ("written", written)]));
                }
                Ok(_) => {}
                Err(error) => {
                    self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("libraries")), ("ok", json!(false)), ("reason", s(error.message()))]));
                }
            }
        }
        self.progress_event(h, Some("check"), true, vec![]);
        self.phase(h, earendel_i18n::tr("Progetto: eseguo build e test.")).await?;
        self.with_state(|st| st.feedback = Vec::new());
        let mut seen = BTreeSet::new();
        let mut checks = self.mandatory_checks(h)?;
        let mut reviewed = None;
        if let Some(suite) = &self.reviewed_suite {
            if !self.with_state(|st| st.source_readonly)
                && matches!(suite.profile.as_str(), "python_test" | "node_test" | "cargo_test")
                && matches!(suite.path.as_str(), "" | "test" | "tests" | "spec" | "__tests__" | "Cargo.toml")
            {
                let state = self.source_state(h)?;
                if self.with_state(|st| st.tl.start_state.as_ref().is_some_and(|s| *s != state)) {
                    let args = json!({"profile":suite.profile,"path":suite.path});
                    reviewed = Some(self.canonical_check(h, &args)?);
                    checks.push(args);
                }
            }
        }
        for check in checks {
            let identity = self.canonical_check(h, &check)?;
            if !seen.insert(identity.clone()) { continue; }
            if reviewed.as_ref() == Some(&identity) {
                let state = self.source_state(h)?;
                if let Some(row) = self.with_state(|st| st.reviewed_run.as_ref().filter(|(s,_)| *s == state).map(|(_,r)| r.clone())) {
                    self.with_state(|st| st.feedback.push(row));
                    continue;
                }
                if !self.allow_reviewed(h, turn).await? {
                    // A matching mandatory check remains visible as unexecuted. Never
                    // report success or ask the model to work around the person's refusal.
                    let mut row = check.clone();
                    row["ok"] = json!(false);
                    row["reason"] = json!(crate::command_approval::DENIED);
                    row["detail"] = json!(earendel_i18n::pick("Controllo non autorizzato, non eseguito.", "Check not authorized, skipped."));
                    self.with_state(|st| st.feedback.push(row));
                    continue;
                }
            }
            self.progress_event(h, None, true, vec![("checks_started", self.bump("checks_started"))]);
            let row = self.run_one_check(h, &check, turn, "finish").await?;
            self.with_state(|st| st.feedback.push(row));
        }
        let feedback = self.with_state(|st| st.feedback.clone());
        if let Some(notice) = self.page_notice(&feedback) {
            return Ok((Some(notice), None));
        }
        let failing: Vec<&Value> = feedback.iter().filter(|row| !py::truthy(get(row, "ok"))).collect();
        if !failing.is_empty() && failing.iter().all(|row| dt::host_problem(get(row, "reason"))) {
            // The model cannot fix the Mac (2026-10-20: 43 finish calls on an old Node): stop clearly.
            let reason = py::idx(failing[0], "reason")?.clone();
            self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("failure")), ("ok", json!(false)), ("reason", Reason::HostPrerequisite.value()), ("detail", reason.clone())]));
            return self.with_state(|st| {
                Ok((
                    None,
                    Some(Value::from_iter([
                        ("ok", json!(false)),
                        ("reason", Reason::HostPrerequisite.value()),
                        ("detail", reason),
                        ("history", Value::Array(st.history.clone())),
                        ("review_status", s(&st.review_status)),
                        ("model_review", st.review_report.clone()),
                    ])),
                ))
            });
        }
        if !feedback.iter().all(|row| py::truthy(get(row, "ok"))) {
            let failed: Vec<&Value> = feedback.iter().filter(|row| !py::truthy(get(row, "ok"))).collect();
            let detail = failed.iter().map(|row| format!("{} {}: {}", py::str_or_empty(get(row, "profile")), py::str_or_empty(get(row, "path")),
                text::head(&[py::str_or_empty(get(row, "reason")), py::str_or_empty(get(row, "stderr")), py::str_or_empty(get(row, "stdout"))]
                    .iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(" "), 200))).collect::<Vec<_>>().join("; ");
            // A missing optional check does not apply. A missing file explicitly requested is actionable.
            let target = self.named_file_delivery(h)?;
            let missing_target = target.as_deref().filter(|p| failed.iter().any(|row|
                row["path"] == *p && matches!(row["reason"].as_str(), Some("missing_static_file" | "file_missing" | "missing_file" | "no_page"))));
            let actionable = missing_target.is_some() || failed.iter().any(|row| row["reason"] != crate::command_approval::DENIED && !NOT_APPLICABLE.contains(&py::str_or_empty(get(row, "reason")).as_str()));
            if self.rework_allowed(turn, "mandatory_checks", &detail, actionable) {
                let mut checks = Vec::new();
                for row in &feedback {
                    if row["reason"] == crate::command_approval::DENIED { continue; }
                    checks.push(self.check_feedback(h, row, row)?);
                }
                let note = missing_target.map_or_else(|| s(REWORK_NOTE), |path|
                    s(&format!("Write the requested file {path}, then call finish.")));
                return Ok((Some(Value::from_iter([("ok", json!(false)), ("verified", json!(false)), ("stage", s("mandatory_checks")), ("checks", Value::Array(checks)),
                                          ("note", note)])), None));
            }
            self.tl(|t| t.declined_failure = Some(format!("mandatory_checks: {detail}")));
        }
        if let Some(problem) = self.existing_tests_problem(h, turn).await? {
            let detail = text::head(&problem.to_string(), 400).to_string();
            if self.rework_allowed(turn, "existing_tests", &detail, true) {
                return Ok((Some(problem), None));
            }
            self.tl(|t| t.declined_failure = Some(format!("existing_tests: {detail}")));
        }
        // Qwen sometimes writes a comment in Chinese (rc1 trial row 37: "# Se il nuovo nome è uguale
        // al vecchio,跳过"): the person's language is the request's.
        let request = py::str_of(self.inputs.field(Field::Request));
        // Gates that guess a form or an intention never refuse finish (coordinator's rule, 2026-11-25:
        // a refusal must rest on an observed fact the model can fix). What they found is a note for the
        // person. Tonight's journals: ascii_words then data_helper refused 4 correct jobs back to back
        // (10ce4e3e55b4 seq 81/105, c729e596cd57 47/52, 8c326c24a51c 49/54, 2303bd6c684b 71/94), 334 s.
        let sources = self.changed_sources(h)?;
        let foreign = foreign_script_files(&sources, &request);
        if !foreign.is_empty() {
            self.history_push(json!({"step": turn, "phase": "foreign_script", "ok": false, "files": foreign, "noted": true}));
            self.delivery_note(trf!("{} contiene testo in cinese, giapponese o coreano che la richiesta non ha", foreign.join(", ")));
        }
        let ascii = ascii_word_files(&sources);
        if !ascii.is_empty() {
            self.history_push(json!({"step": turn, "phase": "ascii_words", "ok": false, "files": ascii, "noted": true}));
            self.delivery_note(trf!("{} riconosce le parole con sole lettere ASCII: se legge testo di persone, le lettere accentate («città») possono essere tagliate", ascii.join(", ")));
        }
        // The data helper (rc1 trial rows 34-35): "5,5" was dropped by a hand-written float(), and
        // the unused leggi_dati.py was delivered anyway.
        let helper = self.with_state(|st| st.tl.data_helper.clone());
        if let Some(name) = helper.as_str().map(str::to_string) {
            let sources: Vec<(String, String)> = self.source_snapshot(h)?.iter().map(|(p, t)| (p.clone(), py::str_of(t))).collect();
            let blocks = self.with_state(|st| st.tl.helper_blocks);
            // collaudo-02b1e52a n2: the unused helper was left with a note about it. The host's own file
            // is removed when the program does not use it, and never noted.
            match helper_verdict(&name, &sources, blocks) {
                HelperVerdict::Keep => {}
                HelperVerdict::Remove | HelperVerdict::Block => {
                    if self.remove_data_helper(h, &name) {
                        self.tl(|t| t.data_helper = json!(false));
                    }
                }
            }
        }
        let observed = self.with_state(|st| st.tl.observed_state.clone());
        if self.can_probe_window(h) && observed.as_deref() != Some(self.source_state(h)?.as_str()) {
            // Not seeing the window is not an observed defect: said to the person, not refused.
            self.history_push(json!({"step": turn, "phase": "observe_required", "ok": false, "noted": true}));
            self.delivery_note(tr("non ho visto aprirsi la finestra dell\u{2019}app su questo codice").to_string());
        }
        // Data the observed app saved into its working directory is lost for every later run.
        let written = self.with_state(|st| st.tl.working_directory_writes.clone());
        if let Some((_, names)) = written.filter(|(state, _)| self.source_state(h).is_ok_and(|now| &now == state)) {
            // Observed, but not an error: the person reads it (data saved where the app starts is lost elsewhere).
            self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("working_directory")), ("ok", json!(false)), ("working_directory_writes", names.clone()), ("noted", json!(true))]));
            let listed: Vec<String> = py::list(&names).iter().map(py::str_of).collect();
            self.delivery_note(trf!("l\u{2019}app ha scritto {} nella cartella da cui parte: avviata da un\u{2019}altra cartella non li ritrova", listed.join(", ")));
            self.tl(|t| t.working_directory_writes = None);
        }
        // The person's own file (M1.13): the program ran on it, and runs on it once more here.
        // Only a run on it that failed with an error refuses finish, and once; not having run on it, no
        // output or a changed output is a note.
        if let Some(gate) = self.real_input_gate(h)? {
            let files: Vec<String> = py::list(&gate["files"]).iter().map(|f| py::str_of(f).rsplit('/').next().unwrap_or("").to_string()).collect();
            self.history_push(json!({"step": turn, "phase": "real_input_required", "ok": false, "noted": true}));
            self.delivery_note(trf!("non ho eseguito il programma sul tuo file ({})", files.join(", ")));
        } else if let Some(refusal) = self.real_input_check(h, turn).await?.filter(py::truthy) {
            let failed = refusal["stage"] == "real_input" && refusal["reason"] != "no_output";
            let detail = text::head(&format!("{} {}", py::str_or_empty(&refusal["reason"]), py::str_or_empty(&refusal["stderr"])), 300).to_string();
            if failed && self.rework_allowed(turn, "real_input", &detail, true) {
                return Ok((Some(refusal), None));
            }
            if failed {
                self.tl(|t| t.declined_failure = Some(format!("real_input: {detail}")));
                self.delivery_note(trf!("sul tuo file il programma si è fermato con un errore: {}", text::head(&py::str_or_empty(&refusal["stderr"]), 200)));
            } else if refusal["stage"] == "output_changed" {
                self.delivery_note(tr("sul tuo file il risultato è cambiato rispetto a prima del lavoro: alcune righe di prima non ci sono più").to_string());
            } else {
                self.delivery_note(tr("sul tuo file il programma non ha stampato niente").to_string());
            }
        }
        // A job that changed nothing delivers no program of its own: an answer about the project
        // is not held to a program's checks (live test final17: a correct answer without changes
        // was refused as not_matched, and the model then rewrote main.py to print it).
        let now_state = self.source_state(h)?;
        // At a limit the delivery is always the facts of what ran (the chat prints facts only for that
        // state, developer_runtime/owned.rs), even on files the job did not change.
        let at_limit = self.with_state(|st| st.tl.limit_reached.is_some());
        // A read-only check and a data migration change no source by design: their delivery is the
        // facts of what ran, never «no change, so not done» (review 2026-11-29).
        let by_design = self.with_state(|st| st.source_readonly || !st.migration_binding.is_null());
        let unchanged = !at_limit && !by_design && self.with_state(|st| st.tl.start_state.as_deref() == Some(now_state.as_str()));
        if unchanged {
            self.history_push(json!({"step": turn, "phase": "unchanged", "ok": true}));
            // Never verified, and said first: if the request asked for a change, it was not made.
            // What ran is a fact here too (a job stopped at its limit on unchanged files still says it).
            let facts = self.facts();
            let limit = self.with_state(|st| st.tl.limit_reached.clone());
            let notes = self.with_state(|st| st.tl.delivery_notes.clone());
            self.tl(|t| t.checker_verdict = json!({"state": "no_changes", "reason": Reason::NoChanges.as_str(), "detail": "", "checks": 0, "ran": 0, "source_state": now_state, "limit": limit, "facts": facts, "notes": notes}));
        }
        // Founder decision 2026-11-25: the host no longer judges whether the work is right (no contract
        // written up front, no expected values, no model judge, no review, no verdict label). The person
        // decides in the chat. What the host observed (compile, the project's tests, the page) and what
        // the model itself ran are delivered as facts, at once.
        if !unchanged {
            let facts = self.facts();
            let state = self.source_state(h)?;
            let notes = self.with_state(|st| st.tl.delivery_notes.clone());
            let limit = self.with_state(|st| st.tl.limit_reached.clone());
            self.tl(|t| t.checker_verdict = json!({"state": "facts", "facts": facts, "notes": notes, "source_state": state, "limit": limit}));
        }
        self.deliver(h, turn).await
    }

    /// The facts a delivery lists: the host's finish checks (compile, tests, the page), the project's
    /// earlier tests, then the model's own last run per file or command. Never a verdict.
    pub fn facts(&self) -> Vec<Value> {
        self.with_state(|st| {
            // First the model and how much it thought, as the engine ran it (2026-11-29).
            let mut out: Vec<Value> = st.tl.reasoning.iter().map(|r| json!({"what": "reasoning", "by": "engine", "model": r["model"], "level": r["level"], "tokens": r["tokens"]})).collect();
            out.extend(st.feedback.iter().map(|row| {
                let what = format!("{} {}", py::str_or_empty(get(row, "profile")), py::str_or_empty(get(row, "path"))).trim().to_string();
                ran_entry(&what, row, "host")
            }));
            if let Some((passed, output)) = &st.tl.existing_tests_outcome {
                out.push(json!({"what": "existing_tests", "by": "host", "ok": passed, "exit_code": Value::Null, "excerpt": text::head(output, 200)}));
            }
            out.extend(st.tl.ran.iter().cloned());
            out
        })
    }

    /// A note for the person in the delivery (each once).
    pub fn delivery_note(&self, note: String) {
        self.tl(|t| {
            if !t.delivery_notes.contains(&note) {
                t.delivery_notes.push(note);
            }
        });
    }

    /// Records the model's own run as the latest for its key (a script file, a page, a profile).
    pub fn note_ran(&self, key: &str, what: &str, feedback: &Value) {
        let mut entry = ran_entry(what, feedback, "model");
        py::set(&mut entry, "key", s(key));
        self.tl(|t| {
            t.ran.retain(|r| r["key"] != json!(key));
            t.ran.push(entry);
            if t.ran.len() > RAN_KEPT {
                t.ran.remove(0);
            }
        });
    }

    /// A run-only request's end: what ran is the model's report, delivered without a change check or a
    /// review, because nothing was to change (live final27, 2026-11-02: finish's ASCII-words check on
    /// the existing main.py sent a «run the tests» routine to edit it). A file a command changed is said.
    pub(super) async fn run_only_report(&self, h: &Host<'_>, turn: i64) -> JR<(Option<Value>, Option<Value>)> {
        let now_state = self.source_state(h)?;
        let changed = self.with_state(|st| st.tl.start_state.as_deref() != Some(now_state.as_str()));
        self.history_push(json!({"step": turn, "phase": "run_only", "ok": true, "changed": changed}));
        let detail = if changed { "a command changed files of the project" } else { "" };
        self.tl(|t| t.checker_verdict = json!({"state": "run_only", "reason": Reason::RunOnly.as_str(), "detail": detail, "checks": 0, "ran": 0, "changed": changed, "source_state": now_state}));
        self.deliver(h, turn).await
    }

    // A named standalone deliverable uses its own snapshot in chat. The project still lives in
    // the workspace for later edits. Imported and read-only jobs retain their project contract.
    pub(crate) fn standalone_target(&self) -> Option<String> {
        if self.run_only() || earendel_core::developer_contract::requests_project_archive(self.inputs.as_value())
            || self.with_state(|st| st.source_readonly || !st.migration_binding.is_null()) {
            return None;
        }
        self.inputs.named_output().map(str::to_owned).or_else(|| {
            earendel_core::developer_intent::named_source_handoff(self.inputs.request()?)
        })
    }

    fn named_file_delivery(&self, h: &Host<'_>) -> JR<Option<String>> {
        let Some(target) = self.standalone_target() else { return Ok(None) };
        Ok(h.workspace.read_recipe()?.is_none().then_some(target))
    }

    /// Package a window app when the checked executable fits in the download. Otherwise
    /// return the local path from this finish's build so the delivery can explain its contents.
    pub(crate) fn package_for_delivery(&self, h: &Host<'_>) -> JR<Option<String>> {
        let local = self.with_state(|st| st.feedback.iter().rev()
            .find(|row| row["profile"] == "cargo_build")
            .and_then(|row| row["local_executable"].as_str())
            .map(str::to_owned));
        if let Some(path) = local {
            return Ok(Some(trf!("Lo ZIP contiene il progetto Cargo. L’eseguibile supera lo spazio disponibile nello ZIP e si trova in {} nella cartella locale del progetto.", path)));
        }
        if self.inputs.runtime() == Some(Runtime::Rust) && self.inputs.needs_launch() {
            h.workspace.package_app()?;
        }
        Ok(None)
    }

    pub async fn deliver(&self, h: &Host<'_>, turn: i64) -> JR<(Option<Value>, Option<Value>)> {
        self.remaining(h)?;
        // Never delivered as done: sources a read-only request kept are changed, or a migration that
        // did not run on the final sources (it would then be promoted unverified).
        let changed = self.readonly_changes(h)?;
        if !changed.is_empty() {
            self.history_push(json!({"step": turn, "phase": "source", "ok": false, "reason": Reason::SourcePreservationRequired.as_str(), "files": changed}));
            return Ok((None, Some(self.stop_result(Reason::SourcePreservationRequired.as_str()))));
        }
        let migrating = !self.with_state(|st| st.migration_binding.is_null());
        if migrating {
            // This finish's own check ran (feedback is reset at each finish), and the stage it left ran
            // the migration.sql there is now.
            let checked = self.with_state(|st| st.feedback.iter().any(|row| get(row, "profile").as_str() == Some(CheckProfile::SqliteMigrate.as_str()) && py::truthy(get(row, "ok"))));
            let staged = checked && self.migration_sql_current(h)?;
            if !staged {
                self.history_push(json!({"step": turn, "phase": "migration", "ok": false, "reason": Reason::MigrationNotVerified.as_str()}));
                return Ok((None, Some(self.stop_result(Reason::MigrationNotVerified.as_str()))));
            }
        }
        let package_note = self.package_for_delivery(h)?;
        if self.desktop_window() && !migrating && !self.with_state(|st| st.source_readonly) {
            let start = self.with_state(|st| st.tl.start_hashes.clone());
            let files: Vec<_> = tool_policy::file_hashes(&h.workspace.list_files()?).into_iter()
                .filter(|(p, hash)| p.ends_with(".swift") && start.get(p) != Some(hash))
                .collect();
            if !files.is_empty() {
                let built = h.workspace.package_swift_app(files).await?;
                self.remaining(h)?;
                self.history_push(json!({"step":turn,"phase":"package_swift_app","ok":built}));
            }
        }
        self.progress_event(h, Some("export"), true, vec![]);
        self.phase(h, earendel_i18n::tr("Progetto: verifico gli artefatti.")).await?;
        let target = self.named_file_delivery(h)?;
        let mut project_archive = None;
        let (payload, bytes, name, files) = if let Some(path) = target.as_deref() {
            if !py::list(&h.workspace.list_files()?).iter().any(|row| row["path"] == path) {
                let mut missing = self.stop_result("missing_static_file");
                missing["declared_output"] = s(path);
                return Ok((None, Some(missing)));
            }
            let source = py::encode(&h.workspace.read_file(&s(path))?)?;
            let bytes = earendel_sandbox::offline_html::package(path, source, earendel_sandbox::MAX_ARCHIVE_BYTES)
                .map_err(|error| JobError::raise("WorkspaceError", error.code()))?;
            (crate::jobs_py::bytes_value(&bytes), bytes, path.rsplit('/').next().unwrap_or(path), vec![path.to_owned()])
        } else {
            let declared = if earendel_core::developer_contract::requests_project_archive(self.inputs.as_value()) {
                self.journal().and_then(|j| self.with_state(|st| j.declared_archive(st.tl.finish_summary.as_str().unwrap_or(""))))
            } else {
                None
            };
            let payload = if let Some((name, digest)) = declared {
                let (payload, matched) = h.workspace.export_declared_archive(&name, &digest)?;
                if matched { project_archive = Some(name); }
                payload
            } else {
                h.workspace.export_zip()?
            };
            let bytes = py::bytes_of(&payload).ok_or_else(|| JobError::raise("TypeError", "export_zip must return bytes"))?;
            let files = zip_names(&bytes);
            (payload, bytes, project_archive.as_deref().unwrap_or(earendel_i18n::project_archive()), files)
        };
        self.save_memory(h, turn)?;
        if migrating {
            // The promotion (commit_migration, after the upload) checks migration.sql again.
            self.with_state(|st| st.migration_ready = true);
        }
        let mut final_ = self.with_state(|st| Value::from_iter([
            ("ok", json!(true)),
            ("payload", payload),
            ("name", s(name)),
            ("sha256", s(&text::sha256_hex(&bytes))),
            ("bytes", json!(bytes.len())),
            ("history", Value::Array(st.history.clone())),
            ("model_review", st.review_report.clone()),
            ("host_support", st.support.clone()),
            ("launch_observed", json!(false)),
            ("desktop_saved", json!(false)),
            // The files actually present in this download.
            ("delivered_files", json!(files)),
            ("declared_output", s(target.as_deref().unwrap_or(""))),
        ]));
        if let Some(name) = project_archive {
            final_["project_archive"] = json!(name);
        }
        // What this job made or changed, which the delivery card is about (rc.18 walk 2026-12-10).
        if self.with_state(|st| st.tl.start_state.is_some()) {
            let changed = self.changed_files(h)?;
            let updated_outputs = self.with_state(|st| changed.iter()
                .filter(|p| st.tl.start_other_hashes.contains_key(*p)).collect::<Vec<_>>());
            if !updated_outputs.is_empty() {
                final_["updated_outputs"] = json!(updated_outputs);
            }
            final_["added_files"] = json!(self.additions(&changed));
            final_["changed_files"] = json!(changed);
        }
        // The job's own mode, which the chat's text follows: a run-only contract on an empty project
        // made files (run_only()).
        final_["run_only"] = json!(self.run_only());
        // The windows use_app saw, for the card beside the delivery (facts, never a verdict).
        final_["app_screenshots"] = json!(self.app_screenshots());
        if let Some(page) = self.web_screenshot() {
            final_["web_screenshot"] = json!(page);
        }
        let mut acceptance = self.delivered_facts(h)?;
        if let Some(note) = package_note {
            let mut notes = py::list(&acceptance["notes"]).to_vec();
            notes.push(s(&note));
            acceptance["notes"] = Value::Array(notes);
        }
        self.unread_corrections(&mut acceptance);
        final_["acceptance"] = acceptance;
        self.with_state(|st| {
            // What Arc says it changed (rc1 row 34: the chat never said what the error was).
            if py::truthy(&st.tl.finish_summary) {
                final_["finish_summary"] = st.tl.finish_summary.clone();
            }
            // No verdict: `verified` stays in the shape the loop reads, always false (nobody judged it).
            Ok((Some(json!({"ok": true, "verified": false})), Some(final_)))
        })
    }

    /// The request only runs or checks the project and reports (developer_intent::run_only_requested):
    /// no file tool, no brief or acceptance contract, no change checks or review at finish.
    /// An empty project normally has nothing to run (collaudo-f72833bb).
    /// A successful interaction with an existing window is the exception.
    /// A launch, a refused action or a creation contract cannot opt into this.
    pub fn run_only(&self) -> bool {
        self.with_state(|st| {
            self.inputs.run_only() && !st.tl.run_only_lifted && (
                st.tl.start_state.is_none() || !st.tl.start_files.is_empty()
                || st.history.iter().any(|r| r["phase"] == "use_app" && r["ok"] == true
                    && matches!(r["action"].as_str(), Some("read" | "click" | "type" | "sequence")))
            )
        })
    }

    /// A Python or Node command-line program: verified by running it, not by tests it wrote
    /// itself. The Claude Code comparison (2026-10-23) saw 80 turns lost fighting self-written
    /// tests.
    pub fn script_only(&self) -> bool {
        let role = self.inputs.optional(Field::Role).map_or(Some("development"), Value::as_str);
        (matches!(self.inputs.runtime(), Some(Runtime::Python | Runtime::Node))
            || (self.inputs.field(Field::Runtime) == "generic"
                && earendel_core::developer_intent::requests_cli(self.inputs.request().unwrap_or_default()))
            || self.inputs.field(Field::Runtime).as_str().and_then(earendel_core::developer_intent::interpreted_cli).is_some())
            && self.inputs.as_value()[Field::StaticFormat.name()].is_null()
            && role == Some("development")
            && !self.inputs.needs_launch()
            && self.with_state(|st| st.migration_binding.is_null())
    }

    /// A command-line job whose request asks for tests: its test check stays at finish and it is not
    /// told to skip tests (audit 2026-11-29). Tests the project already had are run again at finish by
    /// their own check ([`is_existing_test`], existing_tests_problem), not by this.
    pub fn tests_wanted(&self) -> bool {
        asks_for_tests(self.inputs.request().unwrap_or_default())
    }

    /// A Stop (final2, 2026-11-25: a stopped job was neither built nor checked). The host's own checks
    /// run once on what was written so far, with no rework and no model, and their facts are returned
    /// (`stopped: true`; `written: false` when there is no source). `h` carries a cancel nobody set:
    /// the job's own is set by the Stop.
    pub async fn facts_at_stop(&self, h: &Host<'_>) -> JR<Value> {
        let written = self.source_snapshot(h)?.values().any(|t| !text::strip(&py::str_of(t)).is_empty());
        let run_only = self.run_only();
        let mut summary = json!({"state": "facts", "facts": [], "notes": [], "stopped": true, "written": written});
        if run_only {
            summary["run_only"] = json!(true);
        } else if written {
            self.with_state(|st| st.feedback = Vec::new());
            let mut seen = BTreeSet::new();
            for check in self.mandatory_checks(h)? {
                if !seen.insert(self.canonical_check(h, &check)?) {
                    continue;
                }
                let row = self.run_one_check(h, &check, 0, "stop").await?;
                self.with_state(|st| st.feedback.push(row));
            }
            summary["source_state"] = json!(self.source_state(h)?);
        }
        summary["facts"] = json!(self.facts());
        summary["notes"] = json!(self.with_state(|st| st.tl.delivery_notes.clone()));
        self.unread_corrections(&mut summary);
        Ok(summary)
    }

    /// The turns ran out: the host asks for the final verification once on the current source
    /// (checks, observation, acceptance, review) instead of discarding it. M1.11: two programs
    /// that were correct by hand were thrown away at the limit; SWE-agent submits on its cost
    /// limit.
    /// The limit pass's own checks did not end in time: the files go out with the facts gathered so
    /// far and a note, after a grace of [`LIMIT_GRACE_S`] for the export.
    async fn deliver_unchecked(&self, h: &Host<'_>, turn: i64) -> JR<Value> {
        self.with_state(|st| {
            st.reserve_s = 0.0;
            st.deadline = st.deadline.max(monotonic() + LIMIT_GRACE_S);
        });
        self.delivery_note(earendel_i18n::pick(
            "i controlli finali dell\u{2019}host non sono finiti in tempo: qui sotto c\u{2019}è quello che è stato eseguito prima",
            "the host's final checks did not finish in time: below is what ran before",
        ).to_string());
        let facts = self.facts();
        let state = self.source_state(h)?;
        let (notes, limit) = self.with_state(|st| (st.tl.delivery_notes.clone(), st.tl.limit_reached.clone()));
        self.history_push(json!({"step": turn, "phase": "limit_finish", "ok": true, "stage": "checks_unfinished"}));
        self.tl(|t| t.checker_verdict = json!({"state": "facts", "facts": facts, "notes": notes, "source_state": state, "limit": limit}));
        let (_, final_) = self.deliver(h, turn).await?;
        final_.ok_or_else(|| JobError::value("delivery_failed"))
    }

    /// Collaudo-02b1e52a n1 (2026-11-26): a script right from minute 4 ended «failed» at the turn limit
    /// because the final checks sent it back for rework. At a limit nothing is sent back (founder rule
    /// 2026-11-25: the host delivers the facts, the person decides): the files go out with what ran and a
    /// note that the job stopped at the limit. `limit`: «turn_limit», «time_limit», «no_progress»,
    /// «no_tool_calls» (replies without a tool call), «model_failed» (the same engine error three times)
    /// or «error» (an error ended the turns), audit 2026-11-29.
    pub async fn finish_at_limit(&self, h: &Host<'_>, turn: i64, limit: &str) -> JR<Option<Value>> {
        if !self.source_snapshot(h)?.values().any(|t| !text::strip(&py::str_of(t)).is_empty()) {
            return Ok(None);
        }
        // The final checks need the workspace, as at the model's own finish (which stops them before a finish
        // that can still be refused): a command the job still runs in the background ends first (rc.20 game
        // job, 2026-12-13: every check answered workspace_busy, the command was killed only after them, and
        // nothing was delivered).
        self.stop_background(h);
        self.tl(|t| t.limit_reached = Some(limit.to_string()));
        // Arc did not call finish: the answer still says what was made, from what the host knows (live
        // 2026-11-30, E1: a quiet delivery had no «What I did» at all).
        let mut host_made = false;
        if !self.with_state(|st| py::truthy(&st.tl.finish_summary)) {
            let made = self.made_sentence();
            if !made.is_empty() {
                self.tl(|t| t.finish_summary = s(&made));
                host_made = true;
            }
        }
        let (result, final_) = match self.finish(h, &s("The turns ran out; the host verifies the current source."), turn).await {
            Ok(pair) => pair,
            Err(error) if error.is("ValueError") || error.is("TimeoutError") => {
                if error.is("TimeoutError") && !h.cancel.is_set() {
                    // The final pass ran out of time itself (a hung test, a long build): what ran so far
                    // is delivered, in a short grace, never «failed» with the files in the folder.
                    return Ok(Some(self.deliver_unchecked(h, turn).await?));
                }
                (Some(Value::from_iter([("reason", s(error.message()))])), None)
            }
            Err(error) => return Err(error),
        };
        let ok = final_.as_ref().is_some_and(|f| py::truthy(get(f, "ok")));
        let mut row = json!({"step": turn, "phase": "limit_finish", "ok": ok});
        if let Some(result) = result.filter(py::truthy) {
            let stage = if py::truthy(get(&result, "stage")) { get(&result, "stage").clone() } else { get(&result, "reason").clone() };
            row["stage"] = stage;
        }
        self.history_push(row);
        // Nothing delivered and the job goes on: the sentence would miss what comes next.
        if host_made && final_.is_none() {
            self.tl(|t| t.finish_summary = Value::Null);
        }
        // The answer says the host's sentence as what was made, not as Arc's own account.
        let mut final_ = final_;
        if let Some(acceptance) = final_.as_mut().filter(|_| host_made).and_then(|f| f.get_mut("acceptance")).filter(|a| a.is_object()) {
            py::set(acceptance, "summary_by_host", json!(true));
        }
        Ok(final_)
    }

    /// The files Arc wrote and the checks that ran, in one sentence ("" when there is neither): what a
    /// delivery says Arc did when Arc did not say it in finish.
    fn made_sentence(&self) -> String {
        self.with_state(|st| {
            let mut written: Vec<String> = Vec::new();
            for row in &st.history {
                let wrote = row["phase"] == "tool" && row["ok"] == json!(true)
                    && matches!(row["tool"].as_str(), Some("write_file" | "apply_edit" | crate::notebook_edit::NAME));
                if let Some(path) = row["path"].as_str().filter(|p| wrote && !p.is_empty()) {
                    if !written.iter().any(|w| w == path) {
                        written.push(path.to_string());
                    }
                }
            }
            // Each check at its last run.
            let mut last: Vec<(String, bool)> = Vec::new();
            for row in st.history.iter().filter(|r| r["phase"] == "check") {
                let profile = py::str_or_empty(get(row, "profile"));
                if profile.is_empty() {
                    continue;
                }
                let ok = py::truthy(get(row, "ok"));
                match last.iter_mut().find(|(p, _)| *p == profile) {
                    Some(entry) => entry.1 = ok,
                    None => last.push((profile, ok)),
                }
            }
            let names = |ok: bool| last.iter().filter(|(_, o)| *o == ok).map(|(p, _)| p.clone()).collect::<Vec<_>>().join(", ");
            let mut parts = Vec::new();
            if !written.is_empty() {
                parts.push(trf!("Ho scritto {}.", written.join(", ")));
            }
            let (passed, failed) = (names(true), names(false));
            if !passed.is_empty() {
                parts.push(trf!("Controlli passati: {}.", passed));
            }
            if !failed.is_empty() {
                parts.push(trf!("Controlli non passati: {}.", failed));
            }
            parts.join(" ")
        })
    }

    // Loop ---------------------------------------------------------------

    pub fn summary_fields(&self) -> Vec<(&'static str, Value)> {
        self.with_state(|st| {
            let turns = st.history.iter().filter(|row| get(row, "phase").as_str() == Some("turn")).count();
            vec![
                ("actor", s("tool_loop")),
                ("turns", json!(turns)),
                ("finish_attempts", json!(st.tl.finish_attempts)),
                ("reasoning", st.tl.reasoning.clone().unwrap_or(Value::Null)),
                ("tool_counts", Value::Object(st.tl.tool_counts.clone())),
                (
                    "phase_seconds",
                    Value::Object(st.tl.phase_seconds.iter().map(|(k, v)| (k.clone(), py::float(dt::round1(*v)))).collect()),
                ),
            ]
        })
    }
}
