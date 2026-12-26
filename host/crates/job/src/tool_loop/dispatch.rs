use super::*;

// The separator before the result metadata can look like part of the text.
// Report what the bytes actually end with, without normalising the file.
pub(super) fn final_newline(bytes: &[u8]) -> &'static str {
    match bytes {
        [.., b'\r', b'\n'] => "CRLF",
        [.., b'\n'] => "LF",
        [.., b'\r'] => "CR",
        _ => "none",
    }
}

// An edit can quote a neighbour only in new, leaving the original just outside
// the replacement. Compare the placed text, including indentation, before writing.
fn duplicated_neighbour<'a>(path: &str, text: &'a str, old: &str, new: &str) -> Option<&'a str> {
    let ext = path.rsplit_once('.')?.1;
    if !matches!(ext, "py" | "js" | "ts" | "rs" | "go" | "java" | "swift" | "c" | "cpp") || new.lines().count() <= old.lines().count() {
        return None;
    }
    let (left, right) = text.split_once(old)?;
    if text[left.len() + old.chars().next()?.len_utf8()..].contains(old) {
        return None; // Leave ambiguous matches to the writer.
    }

    // Only whole adjacent lines, with the separator on either side of the edit.
    let previous = left.ends_with('\n').then(|| left.lines().next_back()).flatten();
    let next = match (old.ends_with('\n'), new.ends_with('\n')) {
        (true, true) => right.lines().next(),
        (false, false) => right.strip_prefix("\r\n").or_else(|| right.strip_prefix('\n')).and_then(|r| r.lines().next()),
        _ => None,
    };
    for (outside, inside, prefix) in [(previous, new.lines().next(), left), (next, new.lines().next_back(), &text[..left.len() + old.len()])] {
        let Some(line) = outside else { continue };
        if inside != Some(line) || old.lines().any(|l| l == line) {
            continue;
        }
        // Restrict this hint to statement-like lines. Skip delimiters, comments,
        // continued arguments and apparent multiline strings or block comments.
        let code = line.trim_start();
        let code = code.strip_suffix(';').unwrap_or(code);
        if !code.starts_with(|c: char| c.is_alphabetic() || c == '_')
            || code.ends_with([',', ':', '\\', '{', '}', '(', '[', '='])
            || !(code.contains('=') || (code.contains('(') && code.ends_with(')')))
            || ["\"\"\"", "'''", "`"].iter().any(|quote| prefix.matches(quote).count() % 2 == 1)
            || prefix.rsplit_once("/*").is_some_and(|(_, rest)| !rest.contains("*/"))
        {
            continue;
        }
        return Some(line);
    }
    None
}

impl Job {
    /// Returns (result, final_job_result_or_None).
    pub async fn call_tool(&self, h: &Host<'_>, name: &str, arguments: &Value, turn: i64) -> JR<(Option<Value>, Option<Value>)> {
        if let Some(refusal) = self.rewrite_during_rework(h, name, arguments, turn) {
            return Ok((Some(refusal), None));
        }
        if let Some(refusal) = self.second_implementation(h, name, arguments, turn) {
            return Ok((Some(refusal), None));
        }
        let out = self.call_tool_as(h, name, arguments, turn, true).await?;
        if name == "write_file" && out.0.as_ref().is_some_and(|r| py::truthy(get(r, "ok"))) {
            let path = py::str_or_empty(get(arguments, "path"));
            self.tl(|t| {
                t.written_files.insert(path);
            });
        }
        Ok(out)
    }

    /// [`Self::call_tool`] for a helper (a builder part, a subagent): a part rewrites the files it was
    /// given, so only Arc's own calls get the rewrite rule.
    pub async fn call_tool_for_helper(&self, h: &Host<'_>, name: &str, arguments: &Value, turn: i64) -> JR<(Option<Value>, Option<Value>)> {
        // The coordinated builder can safely lose only reads and writes in
        // its own copy. Both report-time checks and fallback checks pass here.
        if !matches!(name, "list_files" | "read_file" | "search_files" | "write_file" | "apply_edit") {
            if let Some(journal) = self.journal() {
                journal.before_builder_effect()?;
            }
        }
        self.call_tool_as(h, name, arguments, turn, false).await
    }

    /// The tools themselves; `own`: Arc's own call rather than a helper's.
    async fn call_tool_as(&self, h: &Host<'_>, name: &str, arguments: &Value, turn: i64, own: bool) -> JR<(Option<Value>, Option<Value>)> {
        // Check the person's constraint before approvals, background runs or
        // replaying an input. Helpers use this same dispatch and original request.
        if self.violates_python_stdlib(h, name, arguments) {
            return Ok((Some(Reason::PythonStdlibOnly.with_detail(
                "The request requires Python's standard library only. Use built-in modules and unittest for tests without installing packages."
            )), None));
        }
        if name == "find_tools" && own {
            return Ok((Some(discovery::find(self, h, arguments["query"].as_str().unwrap_or(""))), None));
        }
        if dt::is_web_tool(name) {
            return Ok((Some(self.web_tool(h, name, arguments).await?), None));
        }
        if name == crate::connector_tool::NAME {
            return Ok((Some(self.connector_tool(h, arguments, turn).await?), None));
        }
        if name == crate::connector_tool::WRITE_NAME {
            return Ok((Some(self.connector_write(h, arguments, turn).await?), None));
        }
        if name == crate::person_questions::NAME {
            return Ok((Some(self.ask_person(h, arguments, turn).await?), None));
        }
        if name == crate::env_report::NAME {
            return Ok((Some(self.report_environment(arguments, turn)), None));
        }
        if name == crate::app_use::NAME {
            return Ok((Some(self.use_app(h, arguments, turn).await?), None));
        }
        if name == dt::COMMAND_STATUS {
            if let Some(wait) = super::tool_arguments::command_wait(arguments)? {
                return Ok((Some(self.wait_for_command(h, wait).await), None));
            }
            if py::has(arguments, "tail_lines") {
                let id = py::str_of(get(arguments, "id")).trim().parse::<u64>().unwrap_or_default();
                let lines = py::str_of(get(arguments, "tail_lines")).trim().parse::<usize>().unwrap_or_default();
                return Ok((Some(self.command_tail(h, id, lines).await), None));
            }
            if py::has(arguments, "send_line") || py::has(arguments, "close_input") {
                if !own || !self.a().shell || h.workspace.terminal() != "open" || h.cancel.is_set() {
                    return Ok((Some(Reason::InvalidArguments.with_detail("Only the active owner can send input in the open terminal.")), None));
                }
                return Ok((Some(self.command_input(arguments)), None));
            }
        }
        let rows = h.workspace.list_files()?;
        // Each path once, in first-seen order, holding its last row (an index, not a scan: a
        // project of thousands of files made this quadratic, 90 ms a call on 6,823 files).
        let mut paths: Vec<(String, Value)> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for row in py::list(&rows) {
            let path = py::str_of(py::idx(row, "path")?);
            match index.get(&path) {
                Some(&at) => paths[at].1 = row.clone(),
                None => {
                    index.insert(path.clone(), paths.len());
                    paths.push((path, row.clone()));
                }
            }
        }
        let find = |p: &str| index.get(p).map(|&at| paths[at].1.clone());
        // Binary inputs are absent from the source index. Match the exact path in the
        // workspace's separate listing, which skips links and restricted names.
        let find_other = |path: &str| {
            let rows = h.workspace.list_other_files().ok()?;
            rows.as_array()?.iter().find(|row| row["path"].as_str() == Some(path)).cloned()
        };
        let sorted_paths = || {
            let mut v: Vec<String> = paths.iter().map(|(p, _)| p.clone()).collect();
            v.sort();
            json!(listed_paths(v))
        };
        let arg = |k: &str| get(arguments, k).clone();
        let support = self.with_state(|st| st.support.clone());
        // arguments.get('on', 'current'), read only by run_check and run_command (after delete_file).
        let on = if py::has(arguments, "on") { py::str_of(&arg("on")) } else { "current".to_string() };
        let interactive = name == "run_command" && py::flag(&arg("interactive"));
        if interactive && (!own || !py::flag(&arg("background")) || on != "current" || h.workspace.terminal() != "open" || py::has(arguments, "stdin")) {
            return Ok((Some(Reason::InvalidArguments.with_detail("Interactive input requires background=true on the current project in the open terminal, without stdin.")), None));
        }
        match name {
            "list_files" => {
                let files: Vec<Value> = paths
                    .iter()
                    .map(|(p, r)| {
                        let mut item = Value::from_iter([("path", s(p)), ("bytes", get(r, "bytes").clone()), ("sha256", get(r, "sha256").clone())]);
                        if py::truthy(&support) && support["path"].as_str() == Some(p.as_str()) {
                            item["read_only"] = json!(true);
                        }
                        item
                    })
                    .collect();
                let mut listing = if files.len() > LISTED {
                    let mask = listed_mask(&paths.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>());
                    let more = files.len() - LISTED;
                    let shown: Vec<Value> = files.into_iter().zip(mask).filter_map(|(f, keep)| keep.then_some(f)).collect();
                    json!({"ok":true, "files":shown, "more":more, "detail":more_note(more)})
                } else {
                    json!({"ok":true, "files":files})
                };
                if self.single_html() || self.web_job(h) {
                    use earendel_sandbox::offline_html::{managed_paths, DELIVERY_NOTE};
                    let project_paths = managed_paths();
                    listing["managed_dependencies"] = json!({"project_paths":project_paths, "usage":DELIVERY_NOTE});
                }
                return Ok((Some(listing), None));
            }
            crate::search_files::NAME => {
                let (pattern, glob) = (py::str_or_empty(&arg("pattern")), py::str_or_empty(&arg("glob")));
                let mut files = Vec::new();
                for (path, _) in &paths {
                    // Only a glob: no file is read. A file that is not text counts as skipped.
                    let text = if pattern.is_empty() { None } else { h.workspace.read_file(&s(path)).ok().and_then(|c| py::text_of(&c)) };
                    files.push((path.clone(), text));
                }
                return Ok((Some(crate::search_files::search(&files, &pattern, &glob)), None));
            }
            "read_file" => {
                let path = arg("path");
                if let Some(kind) = earendel_media::Kind::of(&py::str_of(&path)) {
                    let shown = py::str_of(&path);
                    let listed = find(&shown).is_some();
                    return Ok((Some(self.read_media(h, &shown, kind, &arg("page"), listed).await?), None));
                }
                let Some(row) = find(&py::str_of(&path)) else {
                    if let Some(read) = self.read_input(&py::str_of(&path), &arg("page")).await {
                        return Ok((Some(read), None));
                    }
                    // A file the project holds that is no source (not text, or larger than one
                    // source): it exists, and commands read it in parts (audit 2026-11-29).
                    let shown = py::str_of(&path);
                    if earendel_sandbox::offline_html::is_library_file(&shown) {
                        return Ok((Some(Reason::NotASource.at_path(&shown, earendel_sandbox::offline_html::DELIVERY_NOTE)), None));
                    }
                    if let Some(other) = find_other(&shown) {
                        if earendel_tables::is_table(&shown) {
                            if !earendel_sandbox::artifacts::is_chat_input(&shown) {
                                return Ok((Some(Reason::NotASource.at_path(&shown, "This table is outside the chat inputs. Ask the person to attach it.")), None));
                            }
                            let table = self.query_table(h, &shown, true, None).await?;
                            return Ok((Some(table), None));
                        }
                        let detail = format!(
                            "{shown} exists ({} bytes) but is not a source read_file shows: it is not UTF-8 text, or larger than {} MiB. Read parts of it with run_command: head -c 2000, sed -n '1,80p', grep -n 'word'.",
                            get(&other, "bytes"),
                            earendel_sandbox::terminal::TOLERANT_MAX_FILE_BYTES >> 20
                        );
                        return Ok((Some(Value::from_iter([("ok", json!(false)), ("reason", Reason::NotASource.value()), ("path", path.clone()), ("detail", s(&detail))])), None));
                    }
                    return Ok((Some(Value::from_iter([("ok", json!(false)), ("reason", Reason::FileMissing.value()), ("files", sorted_paths())])), None));
                };
                let content = h.workspace.read_file(&path)?;
                let t = py::text_of(&content).unwrap_or_default();
                let limit = self.tcfg().read_limit_bytes;
                if py::has(arguments, "from_line") || py::has(arguments, "lines") {
                    let (from, lines) = (py::str_or_empty(&arg("from_line")), py::str_or_empty(&arg("lines")));
                    return Ok((Some(dt::read_lines(&path, get(&row, "sha256"), &t, &from, &lines, limit)), None));
                }
                let mut out = Value::from_iter([("ok", json!(true)), ("path", path.clone()), ("sha256", get(&row, "sha256").clone()), ("content", s(&dt::excerpt(&t, limit)))]);
                let bytes = py::encode(&content)?;
                out["final_newline"] = s(final_newline(&bytes));
                if bytes.len() > limit {
                    out["truncated"] = json!(true);
                    out["note"] = s("The middle of the file is left out: read it with from_line, or find the lines with search_files.");
                }
                return Ok((Some(out), None));
            }
            _ => {}
        }
        if name == "write_file" || name == "apply_edit" {
            let candidate = if py::truthy(&arg("content")) { arg("content") } else if py::truthy(&arg("new")) { arg("new") } else { s("") };
            if dt::elided_marker(&py::str_of(&candidate)) {
                // 2026-10-20 native test: the model copied the history placeholder "[10264 bytes
                // elided]" into a source file. Shortened history is never content.
                return Ok((
                    Some(Value::from_iter([
                        ("ok", json!(false)),
                        ("reason", Reason::PlaceholderContent.value()),
                        ("path", arg("path")),
                        ("detail", s("The text \"[N bytes elided]\" only marks an earlier call that was shortened in your history; it is not file content. Read the file with read_file and write the real, complete content.")),
                    ])),
                    None,
                ));
            }
        }
        if name == "run_command" {
            self.note_finished_background(h);
        }
        match name {
            "write_file" => {
                let (path, content) = (arg("path"), arg("content"));
                let before = find(&py::str_of(&path)).map(|r| get(&r, "sha256").clone()).unwrap_or(Value::Null);
                let after = py::sha_text(&content)?;
                if py::eq(&before, &s(&after)) {
                    return Ok((Some(Value::from_iter([("ok", json!(false)), ("reason", Reason::NoChange.value()), ("path", path), ("detail", s("The file already has exactly this content."))])), None));
                }
                let plan = Value::from_iter([("files", json!([{"path": path.clone(), "content": content.clone()}])), ("checks", json!([])), ("finish", json!(false)), ("summary", s(""))]);
                if let Some(failure) = self.write(h, &plan)? {
                    return Ok((Some(failure), None));
                }
                let bytes = py::encode(&content)?;
                Ok((
                    Some(Value::from_iter([
                        ("ok", json!(true)),
                        ("path", path),
                        ("bytes", json!(bytes.len())),
                        ("final_newline", s(final_newline(&bytes))),
                        ("sha256", s(&after)),
                        ("changed", json!(!py::eq(&before, &s(&after)))),
                    ])),
                    None,
                ))
            }
            "apply_edit" => {
                let path = arg("path");
                let Some(row) = find(&py::str_of(&path)) else {
                    return Ok((Some(Value::from_iter([("ok", json!(false)), ("reason", Reason::EditFileMissing.value()), ("files", sorted_paths())])), None));
                };
                if py::eq(&arg("old"), &arg("new")) {
                    return Ok((Some(Value::from_iter([("ok", json!(false)), ("reason", Reason::NoChange.value()), ("path", path), ("detail", s("old and new are identical: the edit would change nothing."))])), None));
                }
                // The literal match first; past it, the whole lines `old` stands for when they differ only
                // in whitespace, indentation or typographic punctuation, found once (0.5.0 thin harness:
                // Gemma 4 26B sent one unplaceable edit nine times at ~40 s each).
                let (mut old, mut new, mut placed) = (arg("old"), arg("new"), None);
                let current = py::str_of(&h.workspace.read_file(&path)?);
                let wanted = py::str_of(&old);
                if !wanted.is_empty() && !current.contains(&wanted) {
                    match crate::tolerant_edit::locate(&current, &wanted, &py::str_of(&new)) {
                        Ok(hit) => {
                            // Matching may erase the only difference (e.g. trailing whitespace).
                            // This is the same no-op as an identical literal pair above.
                            if hit.old == hit.new {
                                return Ok((Some(json!({
                                    "ok": false, "reason": Reason::NoChange.as_str(), "path": path,
                                    "matched": hit.rule, "line": hit.line,
                                    "detail": "After matching the file's whitespace, old and new are identical. Use the exact text to change whitespace."
                                })), None));
                            }
                            old = s(&hit.old);
                            new = s(&hit.new);
                            placed = Some((hit.rule, hit.line));
                        }
                        Err(crate::tolerant_edit::Miss::Ambiguous(lines)) => {
                            let at: Vec<String> = lines.iter().map(usize::to_string).collect();
                            return Ok((Some(Value::from_iter([
                                ("ok", json!(false)),
                                ("reason", s("edit_source_ambiguous")),
                                ("path", path),
                                ("lines", json!(lines)),
                                ("detail", Value::String(format!("old matches the file at lines {} once whitespace is set aside: add a neighbouring line to old so it names one place.", at.join(", ")))),
                            ])), None));
                        }
                        Err(crate::tolerant_edit::Miss::NotFound) => {}
                    }
                }
                if let Some(line) = duplicated_neighbour(path.as_str().unwrap_or(""), &current, old.as_str().unwrap_or(""), new.as_str().unwrap_or("")) {
                    return Ok((Some(json!({
                        "ok": false, "reason": "edit_duplicate_context", "path": path, "neighbour": line,
                        "detail": "This edit would duplicate the adjacent line shown in neighbour. Nothing was written. Omit it from new, or include it once in old and twice in new if the repetition is intentional."
                    })), None));
                }
                let plan = Value::from_iter([
                    ("files", json!([])),
                    ("edits", json!([{"path": path.clone(), "before_sha256": get(&row, "sha256").clone(), "old": old, "new": new}])),
                    ("checks", json!([])),
                    ("finish", json!(false)),
                    ("summary", s("")),
                ]);
                if let Some(mut failure) = self.write(h, &plan)? {
                    let current = h.workspace.read_file(&path)?;
                    let closest = dt::closest_fragment(&py::str_of(&current), &py::str_of(&arg("old")), 1);
                    let missed = py::dumps_default(&failure)?.contains("missing");
                    if !closest.is_empty() && missed {
                        failure = py::merge(&failure, &Value::from_iter([
                            ("did_you_mean", s(&closest)),
                            ("detail", s("old does not occur in the file. These are the actual lines that look most like it: copy old exactly from them.")),
                        ]));
                    } else if missed {
                        // Nothing looks like old: the file as it is now, numbered, so the next edit quotes it.
                        let text = py::str_of(&current);
                        let total = text.lines().count();
                        let more = if total > EDIT_MISS_LINES { format!(" (lines 1-{EDIT_MISS_LINES} of {total}: read_file with from_line shows the rest)") } else { String::new() };
                        failure = py::merge(&failure, &Value::from_iter([
                            ("current", s(&crate::tolerant_edit::numbered(&text, 1, EDIT_MISS_LINES))),
                            ("detail", Value::String(format!("old does not occur in the file and no lines look like it. The file now{more} is in current, numbered; copy old from it without the numbers."))),
                        ]));
                    }
                    if missed {
                        // Two misses on a file: the model cannot quote it. The whole rewrite is then the
                        // way out and is taken at once (rewrite_during_rework reads edit_refusals).
                        let shown = py::str_of(&path);
                        let misses = self.tl(|t| {
                            let n = t.edit_misses.entry(shown.clone()).or_insert(0);
                            *n += 1;
                            *n
                        });
                        // One miss is enough to take the whole rewrite next: refusing it cost 148 s of
                        // generation on Qwen3.6 35B (i5 on 83bc1000), and the model then deleted the file.
                        self.tl(|t| {
                            t.edit_refusals.insert(shown.clone(), LONG_REWRITE_REFUSALS);
                        });
                        if misses >= 2 {
                            failure = py::merge(&failure, &Value::from_iter([("way_out", Value::String(format!(
                                "{misses} edits of {shown} did not match its text. Do not send the same edit again. Either quote a short old, one to three lines copied exactly from did_you_mean or from read_file, or write the whole corrected file with write_file: it is accepted now."
                            )))]));
                        }
                    }
                    return Ok((Some(failure), None));
                }
                let t = h.workspace.read_file(&path)?;
                let bytes = py::encode(&t)?;
                let mut done = Value::from_iter([("ok", json!(true)), ("path", path), ("bytes", json!(bytes.len())), ("sha256", s(&text::sha256_hex(&bytes)))]);
                done["final_newline"] = s(final_newline(&bytes));
                if let Some((rule, line)) = placed {
                    done["matched"] = s(rule);
                    done["line"] = json!(line);
                }
                Ok((Some(done), None))
            }
            "run_command" if py::has(arguments, "alongside") => {
                if !own || !py::flag(&arg("background")) || on != "current" || h.workspace.terminal() != "open" {
                    return Ok((Some(Reason::InvalidArguments.with_detail("Pairing requires background=true on the current project in the open terminal.")), None));
                }
                let Some(peer) = py::str_of(&arg("alongside")).trim().parse::<u64>().ok().filter(|n| *n > 0) else {
                    return Ok((Some(Reason::InvalidArguments.with_detail("alongside requires a running service's numeric id.")), None));
                };
                let stdin = arg("stdin");
                Ok((Some(self.start_service(h, &py::str_of(&arg("command")), turn, &stdin, Some(peer), interactive).await?), None))
            }
            "run_command" if interactive => {
                Ok((Some(self.start_service(h, &py::str_of(&arg("command")), turn, &Value::Null, None, true).await?), None))
            }
            "run_command" if py::flag(&arg("background")) => {
                let stdin = if py::has(arguments, "stdin") { arg("stdin") } else { Value::Null };
                Ok((Some(self.start_background(h, &py::str_of(&arg("command")), turn, &stdin).await?), None))
            }
            // Beside a command moved after the wait and still running, another command would run on the
            // job's own path until the job's end if it never ended (one background slot; rc.18 walk
            // 2026-12-10: a window held the job twice): the turn comes back at once.
            "run_command" if self.moved_running().is_some() => {
                let id = self.moved_running().unwrap_or(0);
                let wait = self.tcfg().command_wait_s.round() as i64;
                Ok((Some(Value::from_iter([
                    ("ok", json!(false)),
                    ("reason", Reason::BackgroundRunning.value()),
                    ("id", json!(id)),
                    ("detail", Value::String(format!("Command {id}, moved to the background, is still running, and one command at a time runs beside the job: read it with command_status id=\"{id}\", which waits up to {wait} s for its end, or stop it with command_status id=\"{id}\" stop=\"true\" (a window or a program waiting for input does not end by itself), then run this command."))),
                ])), None))
            }
            "run_check" | "run_command" | "try_input_variants" | "check_web"
                if self.background_running().is_some()
                    && !(name == "run_command" && self.a().shell && !dt::runs_app(&py::str_of(&arg("command"))))
                    // The page the background command serves, on its own port (review 2026-11-29).
                    && !(name == "check_web" && earendel_sandbox::web::loopback_port(&py::str_or_empty(&arg("path"))).is_some()) =>
            {
                let id = self.background_running().unwrap_or(0);
                let web = if name == "check_web" && h.workspace.terminal() == "open" { " check_web can open the page it serves: path http://127.0.0.1:PORT/ on the port it listens on." } else if name == "check_web" { " check_web can open the page it serves: path http://127.0.0.1:PORT/ on one of its ports." } else { "" };
                Ok((Some(Value::from_iter([
                    ("ok", json!(false)),
                    ("reason", Reason::BackgroundRunning.value()),
                    ("id", json!(id)),
                    ("detail", Value::String(format!("Background command {id} is still running; only run_command can run beside it: read it with command_status, or stop it with command_status stop=\"true\".{web}"))),
                ])), None))
            }
            dt::COMMAND_STATUS => {
                let stop = py::flag(&arg("stop"));
                Ok((Some(self.command_status(h, &py::str_or_empty(&arg("id")), stop)), None))
            }
            "delete_file" => Ok((Some(self.delete_file(h, &arg("path"), turn)?), None)),
            crate::notebook_edit::NAME => {
                let path = arg("path");
                let shown = py::str_of(&path);
                if !shown.to_lowercase().ends_with(".ipynb") {
                    return Ok((Some(Reason::NotANotebook.with_detail("notebook_edit changes .ipynb files; use apply_edit for other files.")), None));
                }
                if find(&shown).is_none() {
                    return Ok((Some(Value::from_iter([("ok", json!(false)), ("reason", Reason::EditFileMissing.value()), ("files", sorted_paths())])), None));
                }
                let current = py::text_of(&h.workspace.read_file(&path)?).unwrap_or_default();
                let opt = |k: &str| if py::has(arguments, k) { Some(py::str_or_empty(&arg(k))) } else { None };
                let id = earendel_sandbox::exec::uuid4_hex();
                let changed = match crate::notebook_edit::edit(&current, &py::str_or_empty(&arg("cell")), &py::str_or_empty(&arg("mode")), opt("source").as_deref(), opt("cell_type").as_deref(), &id[..8]) {
                    Ok(text) => text,
                    Err((reason, detail)) => return Ok((Some(json!({"ok": false, "reason": reason, "detail": detail})), None)),
                };
                if dt::elided_marker(&changed) {
                    return Ok((Some(Value::from_iter([("ok", json!(false)), ("reason", Reason::PlaceholderContent.value()), ("path", path)])), None));
                }
                let plan = Value::from_iter([("files", json!([{"path": path.clone(), "content": changed.clone()}])), ("checks", json!([])), ("finish", json!(false)), ("summary", s(""))]);
                if let Some(mut failure) = self.write_plan(h, &plan, true)? {
                    if failure["reason"] == "file_too_large" {
                        // Only the strict level's per-file size reaches here; the general words
                        // (split the file, grow it with apply_edit) do not fit a notebook.
                        let detail = format!(
                            "With this change the notebook would pass the {} KiB one file may hold at the strict terminal level: keep the cell smaller, clear large outputs, or split the notebook in two.",
                            self.cfg().ws.max_file_bytes / 1024
                        );
                        py::set(&mut failure, "detail", s(&detail));
                    }
                    return Ok((Some(failure), None));
                }
                let notebook: Value = serde_json::from_str(&changed).unwrap_or(Value::Null);
                let mut out = Value::from_iter([("ok", json!(true)), ("path", path), ("sha256", s(&py::sha_text(&s(&changed))?))]);
                if let Some(m) = crate::notebook_edit::summary(&notebook).as_object() {
                    for (k, v) in m {
                        out[k] = v.clone();
                    }
                }
                Ok((Some(out), None))
            }
            dt::QUERY_TABLE => {
                let path = py::str_or_empty(&arg("path"));
                let listed = find(&path).is_some()
                    || (earendel_sandbox::artifacts::is_chat_input(&path) && find_other(&path).is_some());
                let query = (py::str_or_empty(&arg("sql")), py::str_or_empty(&arg("limit")));
                Ok((Some(self.query_table(h, &path, listed, Some(query)).await?), None))
            }
            dt::VIEW_IMAGE => Ok((Some(self.view_image(h, &py::str_or_empty(&arg("path")), &py::str_or_empty(&arg("question"))).await?), None)),
            "run_check" | "run_command" if !(on == "current" || on == "previous") => {
                Ok((Some(Value::from_iter([("ok", json!(false)), ("reason", Reason::InvalidOn.value()), ("allowed", json!(["current", "previous"]))])), None))
            }
            "run_check" => {
                let check = Value::from_iter([("profile", arg("profile")), ("path", if py::has(arguments, "path") { arg("path") } else { s("") })]);
                // An imported project's recipe steps (build, test) run through the same tool.
                let recipe_step = arg("profile").as_str() == Some(crate::developer_job::RECIPE_PROFILE)
                    && h.workspace.read_recipe()?.is_some_and(|r| r["commands"].get(py::str_of(&check["path"])).is_some());
                if !recipe_step && !arg("profile").as_str().is_some_and(|p| dt::TOOL_PROFILES.contains(&p)) {
                    return Ok((Some(Value::from_iter([("ok", json!(false)), ("reason", Reason::UnsupportedProfile.value()), ("allowed", json!(dt::TOOL_PROFILES))])), None));
                }
                if on == "previous" {
                    let profile = py::str_of(&arg("profile"));
                    if !(profile.ends_with("_test") || profile.ends_with("_check")) {
                        // A build on the old files would leave build/app older than the source.
                        return Ok((Some(json!({"ok": false, "reason": Reason::PreviousOnlyForTestsAndCommands.as_str()})), None));
                    }
                    let shown = self
                        .on_previous(h, turn, || self.run_one_check(h, &check, turn, "previous"), |row| self.check_feedback(h, &check, &row))
                        .await?;
                    return Ok((Some(shown), None));
                }
                self.progress_event(h, Some("check"), true, vec![("checks_started", self.bump("checks_started"))]);
                let origin = if !own { "helper" } else if self.with_state(|st| !st.tl.combined_checks.is_empty()) { "combined" } else { "actor" };
                let row = self.run_one_check(h, &check, turn, origin).await?;
                let what = format!("{} {}", py::str_of(&check["profile"]), py::str_of(&check["path"])).trim().to_string();
                if own {
                    self.note_ran(&what, &what, &row);
                }
                Ok((Some(self.check_feedback(h, &check, &row)?), None))
            }
            "run_command" => {
                let stdin = if py::has(arguments, "stdin") { arg("stdin") } else { Value::Null };
                let command = py::str_of(&arg("command"));
                if on == "previous" {
                    if dt::runs_app(&command) {
                        return Ok((
                            Some(Reason::PreviousOnlyForTestsAndCommands.with_detail("build/app is built from the current files; use run_check rust_test with on=previous to run tests on the old code.")),
                            None,
                        ));
                    }
                    let shown = self.on_previous(h, turn, || self.run_command_with(h, &command, turn, &stdin, false, false), Ok).await?;
                    return Ok((Some(shown), None));
                }
                let shown = self.run_command(h, &command, turn, &stdin, own).await?;
                if py::truthy(get(&shown, "moved_to_background")) {
                    // Still running: what ran is told when it ends (command_status), not now.
                    return Ok((Some(shown), None));
                }
                // The model's own comments are not what ran; a command of comments only is no fact.
                let ran = dt::without_comments(&command);
                if own && !ran.is_empty() {
                    self.note_ran(&ran_key(&ran), &ran, &shown);
                }
                Ok((Some(shown), None))
            }
            "try_input_variants" => {
                let how = if py::has(arguments, "how") { py::str_of(&arg("how")) } else { "file".into() };
                Ok((Some(self.try_input_variants(h, &py::str_of(&arg("command")), &arg("input"), &how, turn).await?), None))
            }
            "check_web" => {
                let steps = if py::has(arguments, "steps") { arg("steps") } else { json!([]) };
                let path = if py::has(arguments, "path") { arg("path") } else { s("") };
                let shown = self.check_web(h, &steps, &path).await?;
                let page = if py::truthy(&path) { py::str_of(&path) } else { py::str_or_empty(get(&shown, "path")) };
                self.note_ran(&format!("check_web {page}"), &format!("check_web {page}").trim().to_string(), &shown);
                Ok((Some(shown), None))
            }
            "observe_app" => {
                let opt = |k: &str| if py::has(arguments, k) { arg(k) } else { s("") };
                Ok((Some(self.observe_app(h, &opt("seconds"), &opt("keys"), &opt("screen"), &opt("screen_after"), turn).await?), None))
            }
            "update_plan" => {
                let (plan, note) = match checked_plan(&arg("steps")) {
                    Ok(checked) => checked,
                    Err(detail) => return Ok((Some(Reason::InvalidPlan.with_detail(detail)), None)),
                };
                // The exchange this turn adds holds the plan (add_exchange runs after the calls).
                let revision = self.tl(|t| {
                    t.plan = plan.clone();
                    t.plan_exchange = t.exchanges.len();
                    t.plan_revision += 1;
                    t.plan_revision
                });
                self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("plan")), ("plan", plan.clone())]));
                self.assistant_note(h, turn, get(arguments, "note"));
                if let Some(sink) = h.live_sink {
                    let _ = sink.call_sync(vec![s("plan"), json!({"revision": revision, "steps": plan})], Map::new());
                }
                let mut result = Value::from_iter([("ok", json!(true)), ("plan", plan)]);
                // «Mark the step you start now as doing» is a nudge (plan reminders); «Only one step
                // can be doing» says what the host changed in the plan, and always stays.
                if let Some(note) = note.filter(|n| !n.starts_with("Mark the step") || self.rule(Family::PlanReminders)) {
                    result["note"] = s(note);
                }
                Ok((Some(result), None))
            }
            "read_skill" => {
                let dir = self.cfg().scripts_dir.join("developer-skills");
                let level = h.workspace.terminal();
                let name = py::str_or_empty(&arg("name"));
                let offered = level != "open" || !dt::FENCED_SKILLS.contains(&name.as_str());
                match earendel_core::developer_skills::read(&dir, &arg("name")).ok().filter(|_| offered) {
                    Some(content) => {
                        let content = dt::skill_for(&name, &content, &level);
                        // Which skills a job read, for its outcome per skill (M1.24, skill_usage).
                        self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("skill_read")), ("name", arg("name"))]));
                        Ok((Some(Value::from_iter([("ok", json!(true)), ("name", arg("name")), ("content", s(&content))])), None))
                    }
                    None => {
                        let names: Vec<Value> = self.skills_at(&level).into_iter().map(|(n, _)| s(&n)).collect();
                        Ok((Some(Value::from_iter([("ok", json!(false)), ("reason", Reason::UnknownSkill.value()), ("skills", Value::Array(names))])), None))
                    }
                }
            }
            "install_package" => {
                // The open terminal installs as the Mac does (founder decision 2026-11-30): the tool is
                // not offered there, and a call to it is answered as any tool that is not.
                if h.workspace.terminal() == "open" {
                    return Ok((Some(Value::from_iter([("ok", json!(false)), ("reason", Reason::UnknownTool.value()), ("tools", self.offered_tool_names(h))])), None));
                }
                let ecosystem = if py::has(arguments, "ecosystem") { arg("ecosystem") } else { s("") };
                Ok((Some(h.workspace.install_package(&arg("name"), &ecosystem)?), None))
            }
            "delegate" => {
                // Boxed: the subagent runs its tools through this method again.
                let run: Fut<'_, JR<Value>> = Box::pin(crate::developer_subagent::delegate(self, h, arguments, turn));
                Ok((Some(run.await?), None))
            }
            _ => {
                // The person wrote while this turn was generating (a page written in one turn: the
                // message came at second 25 of 67 and the delivery said «non l'ho applicato»): the
                // model reads it and applies it before it delivers, twice at most and only while a
                // turn is left; after that the delivery names what was not applied.
                let pending = self.tl(|t| !t.corrections.is_empty());
                if pending && turn < self.with_state(|st| st.tl.max_turns) && self.tl(|t| { t.finish_deferred += 1; t.finish_deferred }) <= 2 {
                    let said = self.tl(|t| std::mem::take(&mut t.corrections)).join("» «");
                    self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("finish_deferred")), ("chars", json!(said.chars().count()))]));
                    return Ok((Some(Value::from_iter([
                        ("ok", json!(false)),
                        ("reason", Reason::PersonWrote.value()),
                        ("detail", Value::String(format!("Not delivered yet. While you were working the person wrote in the chat: «{said}». These are the person's own words: apply them to the files now (where they differ from the request, they win), then call finish again."))),
                    ])), None));
                }
                // The final checks need the sandbox: a command still running in the background stops.
                self.stop_background(h);
                let memory = if py::has(arguments, "memory") { arg("memory") } else { Value::Null };
                let summary = self.with_web_sources(&arg("summary"));
                // What Arc did not run and why: a fact of the delivery, the latest finish's only.
                // How the person uses it beyond the command (a service's routes, a library's call): the same.
                let said = |key: &str| text::strip(&py::str_or_empty(&arg(key))).to_string();
                let (not_run, how_to_use) = (said("not_run"), said("how_to_use"));
                let note = (!not_run.is_empty()).then(|| trf!("Cosa Arc non ha eseguito: {}", text::head(&not_run, 300)));
                let usage = (!how_to_use.is_empty()).then(|| trf!("Come si usa: {}", text::head(&how_to_use, 300)));
                self.tl(|t| {
                    for old in [std::mem::replace(&mut t.not_run_note, note.clone()), std::mem::replace(&mut t.how_to_use_note, usage.clone())].into_iter().flatten() {
                        t.delivery_notes.retain(|n| *n != old);
                    }
                });
                for note in [note, usage].into_iter().flatten() {
                    self.delivery_note(note);
                }
                self.tl(|t| {
                    t.memory_note = memory;
                    t.finish_summary = summary.clone();
                });
                // The reserve kept for the limit pass exists so that a finish in flight can complete
                // (audit 2026-11-29: a finish in the last minutes failed its own deadline check and the
                // limit pass ran every check again, «stopped at the time limit»). The model's own
                // finish runs to the real deadline; the reserve comes back if the work goes on.
                let reserve = self.with_state(|st| std::mem::take(&mut st.reserve_s));
                let outcome = self.finish(h, &summary, turn).await;
                if !matches!(&outcome, Ok((_, Some(_)))) {
                    self.with_state(|st| st.reserve_s = reserve);
                }
                outcome
            }
        }
    }
}

#[cfg(test)]
#[path = "dispatch_edit_tests.rs"]
mod dispatch_edit_tests;
