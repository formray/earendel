use super::*;

// Only the defaults dispatch uses for a built-in check. Keep the actual call intact
// for the journal and never fold shell arguments, recipes or previous-source checks.
fn repeat_arguments(name: &str, arguments: &Value) -> JR<String> {
    if name == "run_check" && arguments["profile"].as_str().is_some_and(|p| dt::TOOL_PROFILES.contains(&p))
        && (!py::has(arguments, "on") || arguments["on"] == "current") {
        let mut current = arguments.clone();
        current["on"] = s("current");
        if !py::has(arguments, "path") {
            current["path"] = s("");
        }
        return arguments_key(&current);
    }
    arguments_key(arguments)
}

impl Job {
    pub fn live(&self, h: &Host<'_>, kind: &str, t: &str) {
        if kind == "step" {
            self.board().note(t);
        }
        if let Some(sink) = h.live_sink {
            let _ = sink.call_sync(vec![s(kind), s(t)], Map::new());
        }
    }

    pub(super) fn assistant_note(&self, h: &Host<'_>, turn: i64, note: &Value) {
        let Some(body) = note.as_str().filter(|s| !s.trim().is_empty()) else { return };
        if let Some(journal) = self.journal() {
            journal.assistant_note(turn, body);
        }
        self.live(h, "assistant_note", body);
    }

    /// Every check run so far (run_check, the finish's own) passed at its latest run for its profile
    /// and path, at least one ran, and each profile the finish runs ([`Job::mandatory_checks`]) has
    /// such a run: one syntax check of one file is not the project's tests.
    pub fn checks_green(&self, h: &Host<'_>) -> JR<bool> {
        let mut latest: BTreeMap<(String, String), bool> = BTreeMap::new();
        self.with_state(|st| for row in st.history.iter().filter(|row| get(row, "phase").as_str() == Some("check")) {
            latest.insert((py::str_or_empty(get(row, "profile")), py::str_or_empty(get(row, "path"))), py::truthy(get(row, "ok")));
        });
        if latest.is_empty() || !latest.values().all(|ok| *ok) {
            return Ok(false);
        }
        let mandatory = self.mandatory_checks(h)?;
        Ok(mandatory.iter().all(|check| {
            let profile = py::str_or_empty(get(check, "profile"));
            latest.keys().any(|(ran, _)| *ran == profile)
        }))
    }

    pub fn source_state(&self, h: &Host<'_>) -> JR<String> {
        let files = h.workspace.list_files()?;
        let mut rows = Vec::new();
        for row in py::list(&files) {
            rows.push((py::str_of(py::idx(row, "path")?), py::idx(row, "sha256")?.clone()));
        }
        rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| py::str_of(&a.1).cmp(&py::str_of(&b.1))));
        let value = Value::Array(rows.into_iter().map(|(p, h)| json!([p, h])).collect());
        Ok(text::sha256_hex(py::dumps_default(&value)?.as_bytes()))
    }

    /// The build parts of one turn (two or more `delegate` calls with kind build, before any
    /// finish), run together up to `parallel` at a time; the turn then uses their results in order.
    pub(super) async fn build_parts_together(&self, h: &Host<'_>, calls: &[Value], max_calls: usize, turn: i64) -> HashMap<usize, JR<(Value, Option<Value>)>> {
        let mut parts = Vec::new();
        let runs = calls_that_run(calls, max_calls);
        for (index, call) in calls.iter().enumerate().filter(|(i, _)| runs[*i]) {
            let function = get(call, "function");
            let name = get(function, "name").as_str().unwrap_or("");
            if name == "finish" {
                break;
            }
            if name != "delegate" || !self.a().delegate {
                continue;
            }
            let raw = if py::has(function, "arguments") { get(function, "arguments").clone() } else { json!({}) };
            if let Ok(arguments) = self.tool_arguments(name, &raw) {
                if get(&arguments, "kind").as_str() == Some("build") {
                    parts.push((index, arguments));
                }
            }
        }
        if parts.len() < 2 {
            return HashMap::new();
        }
        let cap = self.with_state(|st| st.tl.parallel.max(1));
        // Shown while the parts run (the job's line changes again only once no subagent works). The
        // state is read first: its lock held across board() deadlocked (with_one_slot test).
        let memory_limited = self.with_state(|st| st.tl.memory_limited);
        if let Some(line) = queued_note(parts.len(), cap, memory_limited) {
            self.board().note(line);
        }
        let futures: Vec<Fut<'_, JR<(Value, Option<Value>)>>> =
            parts.iter().map(|(_, arguments)| self.guarded_call(h, "delegate", arguments, turn)).map(|f| Box::pin(f) as Fut<'_, _>).collect();
        let started = monotonic();
        let timed = crate::developer_builder::run_bounded_timed(futures, cap).await;
        let ran: Vec<f64> = timed.iter().map(|(_, seconds)| *seconds).collect();
        if let Some(waited) = crate::developer_builder::waiting_seconds(monotonic() - started, &ran, cap) {
            self.extend_deadline(waited);
        }
        let results = timed.into_iter().map(|(result, _)| result);
        parts.into_iter().map(|(index, _)| index).zip(results).collect()
    }

    /// Loop breaker (2026-10-20): 13 of 15 unfinished runs repeated one call, or toggled two
    /// edits, for dozens of turns. A call identical to an earlier one on the same source cannot
    /// give new information, so it is not run; an edit that restores an earlier source is named.
    /// Counts the call and, every [`PLAN_REMINDER_CALLS`] calls without a plan update, adds the plan
    /// to its result ([`plan_reminder`]).
    pub fn remind_plan(&self, name: &str, result: &mut Value) {
        if !self.rule(Family::PlanReminders) {
            return;
        }
        let reminder = self.tl(|t| {
            if name == "update_plan" {
                t.calls_since_plan = 0;
                return None;
            }
            t.calls_since_plan += 1;
            let reminder = plan_reminder(&t.plan, t.calls_since_plan);
            if reminder.is_some() {
                t.calls_since_plan = 0;
            }
            reminder
        });
        if let (Some(reminder), true) = (reminder, py::is_dict(result)) {
            py::set(result, "plan_reminder", s(&reminder));
        }
    }

    pub async fn guarded_call(&self, h: &Host<'_>, name: &str, arguments: &Value, turn: i64) -> JR<(Value, Option<Value>)> {
        let expanded;
        let (name, arguments) = if name == "use_tool" {
            let target = arguments["name"].as_str().unwrap_or("");
            if !discovery::gateway_allows(self, h, target) {
                return Ok((Reason::UnknownTool.with_detail("Use find_tools to see the tools available in this job."), None));
            }
            expanded = match self.tool_arguments(target, &arguments["arguments"]) {
                Ok(valid) => valid,
                Err(error) if error.is("ValueError") => return Ok((self.argument_refusal(target, &error), None)),
                Err(error) => return Err(error),
            };
            (target, &expanded)
        } else {
            (name, arguments)
        };
        // A public reply is neither a project action nor a reason to block on the
        // workspace. Its chat receipt and cadence are independent of file fingerprints.
        if name == dt::USER_MESSAGE {
            return Ok((self.send_update(arguments, monotonic()), None));
        }
        let mut outcome = self.guarded_call_inner(h, name, arguments, turn).await;
        if let Ok((result, _)) = &mut outcome {
            self.remind_plan(name, result);
        }
        outcome
    }

    async fn guarded_call_inner(&self, h: &Host<'_>, name: &str, arguments: &Value, turn: i64) -> JR<(Value, Option<Value>)> {
        let Some(journal) = self.journal() else {
            self.board().step(name, arguments, None);
            return self.guarded_call_unjournaled(h, name, arguments, turn, None).await;
        };
        // The action journal (journal.rs): the intent is durable before the tool runs; the files
        // it changed, the checks it ran and its result right after. The call itself is unchanged.
        let effect = crate::journal::effect(name);
        let manifest = || if effect == "none" { None } else { crate::journal::manifest_of(h.workspace).ok() };
        let before = manifest();
        let rows = self.with_state(|st| st.history.len());
        let call = journal.intent(turn, name, arguments);
        self.board().step(name, arguments, Some(journal.last_seq()));
        // The live row's id: helpers' journals number their calls the same way.
        let step_id = format!("{}:{}", journal.job_id(), call.call_id);
        let outcome = self.guarded_call_unjournaled(h, name, arguments, turn, Some(&step_id)).await;
        let after = manifest();
        let added: Vec<Value> = self.with_state(|st| st.history.iter().skip(rows).cloned().collect());
        for row in &added {
            journal.check(Some(&call.call_id), row);
        }
        let shown = match &outcome {
            Ok((result, _)) => result.clone(),
            Err(error) => Value::from_iter([("ok", json!(false)), ("reason", Value::String(format!("error:{}", error.type_name())))]),
        };
        // Files change while a background command runs (audit 2026-11-29): a write's changes are its
        // own path's, never a file that program changed during the call.
        let (before, after) = match (effect, self.background_running()) {
            ("files", Some(_)) => {
                let path = py::str_of(get(arguments, "path"));
                let only = |m: Option<crate::journal::Manifest>| m.map(|m| m.into_iter().filter(|(p, _)| *p == path).collect::<crate::journal::Manifest>());
                (only(before), only(after))
            }
            _ => (before, after),
        };
        let changes = journal.result(&call, &shown, before.as_ref(), after.as_ref());
        // The call's step in the chat gets its diff, from the journal's copies before and after.
        if let (Some(sink), false) = (h.live_sink, changes.is_empty()) {
            let files = journal.call_diff(&changes, STEP_DIFF_BYTES);
            let _ = sink.call_sync(vec![s("diff"), json!({"call_id": step_id, "files": files})], Map::new());
        }
        outcome
    }

    /// A run that failed with the same output as an earlier failed run of the same call, apart from
    /// its numbers, after the files changed: the note names that turn and, when the output shows a
    /// wait, what did not come ([`waited_note`]). Collaudo 2026-11-25: `node_test` failed three times
    /// in 150 s with one output while the model edited the test file each time.
    fn note_same_failure(&self, name: &str, key: &(String, String), result: &Value, turn: i64) -> Option<String> {
        if name != "run_check" && name != "run_command" {
            return None;
        }
        if py::truthy(get(result, "ok")) {
            self.tl(|t| t.failures_seen.remove(key));
            return None;
        }
        let output = format!("{}\n{}", py::str_or_empty(get(result, "stdout")), py::str_or_empty(get(result, "stderr")));
        let signature = failure_signature(&output);
        if signature.is_empty() {
            return None;
        }
        let earlier = self.tl(|t| {
            let entry = t.failures_seen.entry(key.clone()).or_insert((signature.clone(), turn));
            if entry.0 != signature {
                *entry = (signature.clone(), turn);
            }
            entry.1
        });
        if earlier >= turn {
            return None;
        }
        let waited = waited_note(&output).map(|w| format!(" {w}")).unwrap_or_default();
        Some(format!("Same failure as your run in turn {earlier}: the output is identical apart from its numbers, so the changes since then did not reach the cause.{waited}"))
    }

    fn check_background(&self) -> String {
        let running = if self.background_running().is_some() { "+" } else { "" };
        self.with_state(|st| format!("{}{running}", st.tl.background_ids))
    }

    fn check_context(files: &str, outside: u64, background: &str) -> String {
        format!("{files}:{outside}:{background}")
    }

    /// Use the actual cache key, after dispatch and argument normalization. A prior check on
    /// the same files can become stale when an external command or background process ran.
    pub(super) fn advise_restored_check(&self, cycle: &mut progress::EditCycle, files: &str, turn: i64) {
        let background = self.check_background();
        if background.ends_with('+') || !self.rule(Family::HostNotes) {
            return;
        }
        let cached = self.tl(|state| {
            let context = Self::check_context(files, state.outside_changes, &background);
            state.calls_seen.iter()
                .filter(|((name, _), (seen, prior, _))| {
                    matches!(name.as_str(), "run_command" | "run_check" | "check_web")
                        && seen == &context && *prior < turn
                })
                .map(|(key, (_, prior, _))| (*prior, key))
                .max()
                .map(|(prior, key)| (prior, key.clone(), context))
        });
        if let Some((prior, key, context)) = cached {
            let name = key.0.clone();
            if cycle.first_advice(context, key) {
                self.history_push(json!({"step":turn, "phase":"restored_check_advice", "tool":name, "of_turn":prior}));
                self.host_note(&format!("You restored a project version you already checked. The result of {name} from turn {prior} is cached for these files. Use that result, check a different behavior, or finish with the facts."));
            }
        }
    }

    async fn guarded_call_unjournaled(&self, h: &Host<'_>, name: &str, arguments: &Value, turn: i64, call_id: Option<&str>) -> JR<(Value, Option<Value>)> {
        if self.run_only() && (crate::journal::effect(name) == "files" || name == "delegate") {
            // Audit 2026-11-29: the word lists that read a request as run-only are a hint, not a gate.
            // The first write is refused with the reason; the model that sends one again is believed,
            // the job works as a project from then on, and the delivery says files were changed.
            if self.tl(|t| t.run_only_refused) {
                self.tl(|t| t.run_only_lifted = true);
                self.history_push(json!({"step": turn, "phase": "run_only_lifted", "tool": name}));
                self.delivery_note(earendel_i18n::pick(
                    "la richiesta sembrava solo da eseguire o controllare, ma Arc ha cambiato dei file del progetto: sono elencati qui",
                    "the request read as only running or checking the project, but Arc changed files of it: they are listed here",
                ).to_string());
            } else {
                self.tl(|t| t.run_only_refused = true);
                self.history_push(json!({"step": turn, "phase": "run_only", "tool": name, "ok": false}));
                return Ok((Reason::RunOnly.with_detail(dt::RUN_ONLY_REFUSAL), None));
            }
        }
        if self.with_state(|st| st.source_readonly) && (crate::journal::effect(name) == "files" || name == "delegate") {
            self.history_push(json!({"step": turn, "phase": "source_readonly", "tool": name, "ok": false}));
            return Ok((Reason::SourcePreservationRequired.with_detail(SOURCE_READONLY_REFUSAL), None));
        }
        let click = name == crate::app_use::NAME && arguments["action"] == "click" && arguments.get("steps").is_none();
        let session = click.then(|| self.with_state(|st| st.tl.apps.clone())).flatten();
        let raw = (name.to_string(), repeat_arguments(name, arguments)?);
        let button = session.as_ref().and_then(|apps| {
            let mut session = apps.lock().ok()?;
            session.dispatched_button = None;
            session.button_identity(arguments["window"].as_str().unwrap_or(""), arguments["target"].as_str()?)
        });
        let mut key = button.map_or_else(|| raw.clone(), |id| (name.to_string(), id));
        let state = self.source_state(h)?;
        // A background command that started, stopped or ended changes what a call meets, like a
        // command that succeeded: the check refused beside it runs once it is over.
        // (Two separate locks: `st()` is not reentrant.)
        let background_before = self.check_background();
        let outside_before = self.with_state(|st| st.tl.outside_changes);
        let state_met = Self::check_context(&state, outside_before, &background_before);
        // Preserve the literal guard after uncertain input, even if a new
        // button has appeared at that index since the lost acknowledgement.
        if click && self.with_state(|st| st.tl.calls_seen.get(&raw).is_some_and(|(ctx, _, _)| ctx == &state_met)) {
            key = raw.clone();
        }
        let seen = self.with_state(|st| st.tl.calls_seen.get(&key).cloned());
        // command_status answers with what was printed since the last read: the same call is a new
        // question every time, never a repeat.
        // The connected hosts and their permissions may also change without a file edit.
        if name != "finish" && name != dt::COMMAND_STATUS && name != "find_tools" && self.rule(Family::StopRules) {
            if let Some((seen_state, seen_turn, short)) = &seen {
                if *seen_state == state_met {
                    self.history_push(json!({"step": turn, "phase": "repeat", "tool": name, "of_turn": seen_turn}));
                    if name == "update_plan" {
                        // e5: 39 identical plans answered `repeated_call`, which reads as an error to fix
                        // by calling again. The plan is simply unchanged.
                        return Ok((Value::from_iter([
                            ("ok", json!(true)),
                            ("unchanged", json!(true)),
                            ("detail", Value::String(format!("The plan is already this since turn {seen_turn}. Do the step marked doing now with its own tool; update the plan only when a step's status changes."))),
                        ]), None));
                    }
                    let earlier = self.with_state(|st| st.tl.earlier_results.get(&key).cloned());
                    // An edit or a write that succeeded and is sent again (i4 on 83bc1000: the same
                    // applied edit eight times): the answer says it is done, not that it «would give
                    // the same result».
                    if matches!(name, "apply_edit" | "write_file") && short.contains("\"ok\": true") {
                        let path = py::str_or_empty(get(arguments, "path"));
                        let mut done = Value::from_iter([
                            ("ok", json!(false)),
                            ("reason", Reason::RepeatedCall.value()),
                            ("detail", Value::String(format!("Already done in turn {seen_turn}: {path} contains this change now. Do not send it again. Go on to the next step: run the program to see the change, or finish."))),
                        ]);
                        if let Some(receipt) = earlier.filter(|e| py::has(e, "final_newline")) {
                            done["earlier"] = receipt;
                        }
                        return Ok((done, None));
                    }
                    // A read sent again (audit 2026-11-29): the view shortens earlier results and the
                    // host says «read files again», so the content comes back, marked unchanged; the
                    // turn still counts as one that changed nothing.
                    // A recording too: its transcript is kept after the first read (read_media's cache),
                    // so reading it again costs nothing.
                    if matches!(name, "read_file" | "list_files" | "read_skill") || name == crate::search_files::NAME {
                        if let (Some(mut again), _) = self.call_tool(h, name, arguments, turn).await? {
                            if py::truthy(get(&again, "ok")) {
                                py::set(&mut again, "unchanged", json!(true));
                                py::set(&mut again, "detail", Value::String(format!("Same as your call in turn {seen_turn}: nothing changed since. Here it is again; go on with the next step.")));
                                return Ok((again, None));
                            }
                        }
                    }
                    // Collaudo 2026-11-25: the refusal carried only {ok, exit_code}; two of its three
                    // refusals in the server job came after 44-51 s of generation each.
                    let shown = earlier.as_ref().is_some_and(|e| py::has(e, "stdout") || py::has(e, "stderr"));
                    let where_ = if shown { ", its output is in `earlier`" } else { "" };
                    let mut refusal = Value::from_iter([
                        ("ok", json!(false)),
                        ("reason", Reason::RepeatedCall.value()),
                        ("detail", Value::String(format!("Identical to your call in turn {seen_turn}, and nothing changed since (no file, no command that succeeded): it would give the same result ({short}){where_}. Change the code or do something different."))),
                    ]);
                    if let Some(earlier) = earlier.filter(|e| shown || py::has(e, "final_newline")) {
                        refusal["earlier"] = earlier;
                    }
                    if name == "apply_edit" {
                        let path = py::str_or_empty(get(arguments, "path"));
                        // The same edit sent again after it missed is a second miss (i4: one miss, then
                        // the same call three times).
                        if self.with_state(|st| st.tl.edit_misses.get(&path).copied().unwrap_or(0)) >= 1 {
                            self.tl(|t| {
                                *t.edit_misses.entry(path.clone()).or_insert(0) += 1;
                                t.edit_refusals.insert(path.clone(), LONG_REWRITE_REFUSALS);
                            });
                            refusal["way_out"] = Value::String(format!(
                                "This edit of {path} did not match its text and still does not. Quote a short old, one to three lines copied exactly from read_file, or write the whole corrected file with write_file: it is accepted now."
                            ));
                        }
                    }
                    return Ok((refusal, None));
                }
            }
        }
        self.tl(|t| {
            t.states_seen.entry(state.clone()).or_insert(turn);
            let count = t.tool_counts.get(name).and_then(Value::as_i64).unwrap_or(0);
            t.tool_counts.insert(name.into(), json!(count + 1));
        });
        let changes = ["write_file", "apply_edit", "notebook_edit", "delete_file"].contains(&name);
        let before_change = if changes { Some(self.source_snapshot(h)?) } else { None };
        let started = monotonic();
        let in_flight = self.begin_in_flight(name, arguments);
        let called = self.call_tool(h, name, arguments, turn).await;
        drop(in_flight);
        let (result, final_) = called?;
        let mut result = match result {
            Some(result) => result,
            None => {
                let f = final_.clone().unwrap_or(Value::Null);
                Value::from_iter([("ok", json!(false)), ("reason", get(&f, "reason").clone()), ("detail", get(&f, "detail").clone())])
            }
        };
        if let Some(sink) = h.live_sink {
            let mut row = dt::step_row(name, arguments, &result, monotonic() - started);
            if let Some(call_id) = call_id {
                py::set(&mut row, "call_id", s(call_id));
            }
            let _ = sink.call_sync(vec![s("call"), row], Map::new());
        }
        if let Some(apps) = session {
            let sent = apps.lock().ok().and_then(|mut s| s.dispatched_button.take());
            if let Some(button) = sent {
                key.1 = button;
            } else {
                key = raw.clone();
            }
        }
        let after = self.source_state(h)?;
        if name == "read_file" && result["ok"] == true && after == state {
            self.inspect_original_python(h, turn, &mut result).await;
        }
        // The loop already captured these bytes. A no-op needs the same end-of-file
        // evidence as a successful write, without another read or a diagnostic run.
        if after == state && matches!(name, "write_file" | "apply_edit") && result["reason"] == Reason::NoChange.as_str() {
            if let Some(content) = before_change.as_ref().and_then(|files| files.get(arguments["path"].as_str()?)) {
                let bytes = py::encode(content)?;
                result["bytes"] = json!(bytes.len());
                result["final_newline"] = s(super::dispatch::final_newline(&bytes));
            }
        }
        if changes && after != state {
            self.tl(|t| t.previous_sources = before_change);
        }
        let mut short_map = Map::new();
        for k in ["ok", "reason", "exit_code"] {
            if py::has(&result, k) {
                short_map.insert(k.into(), result[k].clone());
            }
        }
        let short = py::dumps_default(&Value::Object(short_map))?;
        if let Some(note) = self.note_same_failure(name, &key, &result, turn).filter(|_| self.rule(Family::HostNotes)) {
            result = py::merge(&result, &json!({"same_failure": note}));
        }
        if matches!(name, "run_check" | "run_command") && !py::truthy(get(&result, "ok")) {
            let output = format!("{}\n{}", py::str_or_empty(get(&result, "stdout")), py::str_or_empty(get(&result, "stderr")));
            if let Some(note) = (h.workspace.terminal() != "open").then(|| listen_note(&output)).flatten() {
                result = py::merge(&result, &json!({"sandbox": note}));
            }
            if let Some(note) = still_open_note(&output, py::truthy(get(&result, "timed_out")), get(&result, "reason").as_str()) {
                result = py::merge(&result, &json!({"still_open": note}));
            }
        }
        // Preserve the receipt for a repeated full write or no-op. No source text is cached.
        let mut earlier = earlier_of(&result);
        if (name == "write_file" || result["reason"] == Reason::NoChange.as_str()) && py::has(&result, "final_newline") {
            earlier["bytes"] = result["bytes"].clone();
            earlier["final_newline"] = result["final_newline"].clone();
        }
        let changed_outside = matches!(name, "run_command" | "install_package") && py::truthy(get(&result, "ok"));
        let background_now = self.check_background();
        // Not kept as «seen», so the same call runs when it comes again: a refusal that asks for the
        // call again or that only a count ends (the model's second word stands), a poll, and a command
        // that failed beside a background command (a server still starting answers the next try).
        let invited = get(&result, "reason").as_str().is_some_and(|r| RETRY_INVITED.contains(&r));
        let beside = name == "run_command" && !py::truthy(get(&result, "ok")) && get(&result, "reason").is_null() && self.background_running().is_some();
        // A run stopped at its time limit may be tried once more (an incremental build goes on from
        // where it stopped); a second stop is kept, so a real hang is not run forever.
        let timed_out = py::truthy(get(&result, "timed_out")) && self.tl(|t| t.timed_out_retried.insert(key.clone()));
        // A run moved to the background is still running: the same command may be run again later.
        let moved = py::truthy(get(&result, "moved_to_background"));
        // A check cannot vouch for a source version or process state that appeared
        // while it was running. The next explicit request must actually run.
        let unstable_check = name == "run_check" && (state != after || background_before != background_now);
        // A live window can change with no project write. This exemption
        // is for reads only. Never replay a click or input on that basis.
        let window_read = name == crate::app_use::NAME && arguments["action"] == "read";
        let forget = name == dt::COMMAND_STATUS || window_read || invited || beside || timed_out || moved || unstable_check;
        self.tl(|t| {
            if changed_outside {
                t.outside_changes += 1;
            }
            if forget {
                t.calls_seen.remove(&key);
                t.earlier_results.remove(&key);
            } else {
                t.earlier_results.insert(key.clone(), earlier);
                let receipt = (Self::check_context(&after, t.outside_changes, &background_now), turn, short);
                if click && result["ok"] != true && key != raw {
                    t.calls_seen.insert(raw, receipt.clone());
                }
                t.calls_seen.insert(key, receipt);
            }
        });
        if name == "run_check" {
            if py::truthy(get(&result, "ok")) {
                self.tl(|t| t.failing_checks = 0);
            } else {
                let failing = self.tl(|t| {
                    t.failing_checks += 1;
                    t.failing_checks
                });
                if failing % 3 == 0 && self.rule(Family::HostNotes) {
                    result = py::merge(&result, &Value::from_iter([(
                        "reflect",
                        Value::String(format!("Checks have now failed {failing} times in a row. Stop editing for one turn: list 3 to 5 different possible causes of this failure, check the likeliest by reading the code or running the program on a small input, then change one thing. If a test itself may be wrong, compare it with the request, not with your code.")),
                    )]));
                }
            }
        }
        if (name == "write_file" || name == "apply_edit") && py::truthy(get(&result, "ok")) && !h.cancel.is_set() {
            if let Some(found) = self.write_diagnostics(h, &py::str_of(get(arguments, "path"))).await? {
                result = py::merge(&result, &Value::from_iter([("diagnostics", found)]));
            }
        }
        if (name == "write_file" || name == "apply_edit") && py::truthy(get(&result, "ok")) && after != state && self.script_only() && !h.cancel.is_set() {
            if let Some(rerun) = self.run_after_edit(h).await? {
                result = py::merge(&result, &Value::from_iter([("program_after_edit", rerun)]));
            }
        }
        if after != state {
            let earlier = self.with_state(|st| st.tl.states_seen.get(&after).copied());
            if let Some(earlier) = earlier.filter(|e| *e < turn && self.rule(Family::HostNotes)) {
                result = py::merge(&result, &Value::from_iter([(
                    "note",
                    Value::String(format!("The project files are now exactly as they were in turn {earlier}: this change undoes your later changes. Decide what the real cause of the failure is before editing again.")),
                )]));
            }
            self.tl(|t| {
                t.states_seen.entry(after.clone()).or_insert(turn);
            });
        }
        Ok((result, final_))
    }
}
