use super::*;

impl Job {
    /// A continued turn reads the project's ARC.md, then the host records the person's reply in
    /// it, whatever this job's outcome. A new project never sees a note left in the same folder.
    pub fn load_memory(&self, h: &Host<'_>) -> JR<()> {
        if !h.workspace.has("read_memory") || !self.inputs.continues() {
            return Ok(());
        }
        let memory = h.workspace.read_memory()?;
        self.tl(|t| t.memory_text = memory.clone());
        let request = self.inputs.optional(Field::Request).cloned().unwrap_or_else(|| s(""));
        let reply = earendel_core::developer_memory::follow_up(&request).map_err(JobError::value)?;
        if let Some(reply) = reply {
            let written = earendel_core::developer_memory::with_correction(&memory, &s(&reply), &today())
                .map_err(JobError::value)
                .and_then(|text_value| h.workspace.write_memory(&text_value));
            match written {
                Ok(()) => self.history_push(json!({"phase": "memory", "ok": true, "wrote": "correction"})),
                Err(error) if error.is("OSError") || error.is("ValueError") => {
                    self.history_push(Value::from_iter([("phase", s("memory")), ("ok", json!(false)), ("reason", s(error.message()))]))
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// At delivery the host writes the facts it has: Arc's finish summary, the last run on the
    /// person's file and its first output lines, the review verdict, Arc's optional note, earlier
    /// corrections. A fact this turn did not produce (no file run, no note) keeps its value from
    /// the earlier turn.
    /// The one file the person is told to open: the page of a page delivery, else the file a previous
    /// delivery of this project named (its ARC.md). None for a program run from the Terminal.
    pub fn delivered_entry(&self, h: &Host<'_>) -> Option<String> {
        if let Some(page) = self.requested_page(h) {
            return Some(page);
        }
        let paths = crate::developer_checker::source_paths(h.workspace);
        let memory = h.workspace.read_memory().ok()?;
        let open = earendel_core::developer_memory::parse(&memory).ok()?.get("open").and_then(Value::as_str).map(str::to_string)?;
        if !paths.iter().any(|p| *p == open) {
            return None;
        }
        (!self.left_earlier_entry(h, &open)).then_some(open)
    }

    /// An earlier job's file to open that this job is not about: the request makes a program of its own
    /// and the job changed other files, not this one (rc.18 walk 2026-12-10: a window app asked for after a
    /// clock page kept ARC.md naming the page, and its delivery said «another version: the one to open is
    /// index.html»). A change request that wrote a new program beside the page (collaudo-app, build 23) is
    /// still about the page.
    fn left_earlier_entry(&self, h: &Host<'_>, entry: &str) -> bool {
        let request = self.inputs.field(Field::Request);
        if !earendel_core::developer_intent::makes_new_program(request.as_str().unwrap_or("")) || !self.with_state(|st| st.tl.start_state.is_some()) {
            return false;
        }
        // Asked as the job writes its first file too: a new program beside the page.
        let changed = self.changed_files(h).unwrap_or_default();
        !changed.iter().any(|c| c == entry)
    }

    /// The page this job's request delivers (a page request's entry), never an earlier job's.
    fn requested_page(&self, h: &Host<'_>) -> Option<String> {
        let format = self.inputs.static_format()?;
        let paths = crate::developer_checker::source_paths(h.workspace);
        let request = self.inputs.field(Field::Request);
        crate::static_delivery::entry(format, &paths, request.as_str().unwrap_or(""), self.inputs.named_output())
    }

    /// A second implementation of the same request in another technology (collaudo-app, build 23: the
    /// football job delivered index.html and a tkinter main.py, and the follow-up changed the one the
    /// person does not open): a new program source beside the delivered page is written, and the
    /// delivery names both so the person knows which one to open. It was refused once (0.5.0 thin
    /// harness): the refusal came after the whole file was generated, and the page it defended was often
    /// the host's guess from the request's words (live 2026-11-26: a pandas chart script refused beside
    /// a guessed page). Never a refusal now; always `None`.
    pub(super) fn second_implementation(&self, h: &Host<'_>, name: &str, arguments: &Value, turn: i64) -> Option<Value> {
        if name != "write_file" {
            return None;
        }
        let path = py::str_or_empty(get(arguments, "path"));
        const OTHER: [&str; 9] = [".py", ".rs", ".swift", ".java", ".go", ".rb", ".c", ".cpp", ".kt"];
        let lower = path.to_lowercase();
        if path.contains('/') || !OTHER.iter().any(|x| lower.ends_with(x)) || h.workspace.read_file(&s(&path)).is_ok() {
            return None;
        }
        let entry = self.delivered_entry(h).filter(|e| e.to_lowercase().ends_with(".html") || e.to_lowercase().ends_with(".htm"))?;
        if self.with_state(|st| st.tl.second_refused.insert(path.clone())) {
            self.history_push(json!({"step": turn, "phase": "second_implementation", "path": path, "entry": entry, "noted": true}));
            self.delivery_note(trf!("il progetto contiene anche {}, un\u{2019}altra versione: quella da aprire è {}", path, entry));
        }
        None
    }

    pub fn save_memory(&self, h: &Host<'_>, turn: i64) -> JR<()> {
        if !h.workspace.has("write_memory") {
            return Ok(());
        }
        let outcome = (|| -> JR<()> {
            let existing = Value::Object(earendel_core::developer_memory::parse(&h.workspace.read_memory()?).map_err(JobError::value)?);
            let previous = if self.inputs.continues() { existing.clone() } else { json!({}) };
            let open = self.delivered_entry(h).map(|p| s(&p)).unwrap_or(Value::Null);
            let (note, summary, run, output, review) = self.with_state(|st| {
                let run = st.tl.input_run.as_ref().map(|r| s(&dt::shown(py::list(get(r, "argv"))))).unwrap_or(Value::Null);
                (st.tl.memory_note.clone(), st.tl.finish_summary.clone(), run, st.tl.input_output.clone(), get(&st.review_report, "summary").clone())
            });
            // An earlier job's file to open is not carried past a job that is not about it.
            let carried_open = get(&previous, "open").as_str().is_none_or(|o| !self.left_earlier_entry(h, o));
            let mut fields = Map::new();
            for (key, value) in [("open", open), ("note", note), ("summary", summary), ("run", run), ("output", output), ("review", review)] {
                let carry = key != "open" || carried_open;
                let value = if py::truthy(&value) || !carry { value } else { get(&previous, key).clone() };
                fields.insert(key.into(), value);
            }
            // The person's own notes stay, whatever the job (ARC.md is in view since 0.6.0-rc.12).
            fields.insert("notes".into(), get(&existing, "notes").clone());
            let corrections = if py::has(&previous, "corrections") { py::list(&previous["corrections"]).to_vec() } else { Vec::new() };
            let rendered = earendel_core::developer_memory::render(&Value::Object(fields), &corrections).map_err(JobError::value)?;
            h.workspace.write_memory(&rendered)?;
            self.history_push(json!({"step": turn, "phase": "memory", "ok": true, "wrote": "delivery"}));
            Ok(())
        })();
        match outcome {
            Ok(()) => Ok(()),
            Err(error) if error.is("OSError") || error.is("ValueError") => {
                self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("memory")), ("ok", json!(false)), ("reason", s(error.message()))]));
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// The person's language and formats, derived by the host from the request and kept per
    /// account.
    pub fn load_preferences(&self) -> JR<()> {
        let path = self.with_state(|st| st.tl.preferences_path.clone());
        if !py::truthy(&path) {
            return Ok(());
        }
        let path = py::str_of(&path);
        let request = self.inputs.optional(Field::Request).cloned().unwrap_or_else(|| s(""));
        let language = crate::developer_brief::request_language(&request).map(s).unwrap_or(Value::Null);
        let (preferences, written) = crate::jobs_bridge::update_preferences(&path, |stored| {
            earendel_core::developer_memory::derive_preferences(&language, stored)
        });
        self.tl(|t| t.preferences = preferences);
        if let Err(error) = written {
            if error.is("OSError") || error.is("ValueError") {
                self.history_push(Value::from_iter([("phase", s("preferences")), ("ok", json!(false)), ("reason", s(error.message()))]));
            } else {
                return Err(error);
            }
        }
        Ok(())
    }

    pub(crate) fn remove_data_helper(&self, h: &Host<'_>, name: &str) -> bool {
        match self.journal() {
            Some(journal) => journal.remove_data_helper(name),
            None => h.workspace.delete_file(&s(name)).is_ok(),
        }
    }

    /// A Python or Node project that reads the person's files starts with leggi_dati.py or .js
    /// (native tests 2026-10-20..23: data programs broke on real headers, date formats or
    /// separators).
    pub fn seed_data_helper(&self, h: &Host<'_>) -> JR<()> {
        let name = match self.inputs.runtime() {
            Some(Runtime::Python) => "leggi_dati.py",
            Some(Runtime::Node) => "leggi_dati.js",
            _ => return Ok(()),
        };
        let request = self.inputs.optional(Field::Request).map(py::str_of).unwrap_or_default();
        if self.with_state(|st| st.tl.inputs.is_empty()) && !dt::file_words(&request) {
            return Ok(());
        }
        let rows = h.workspace.list_files()?;
        // Even a file with the helper's name can be the person's existing source.
        if !py::list(&rows).is_empty() {
            return Ok(());
        }
        let source = self.cfg().scripts_dir.join("developer-support").join(name);
        let written = std::fs::read_to_string(&source)
            .map_err(|e| JobError::raise("OSError", e.to_string()))
            .and_then(|t| match self.journal() {
                Some(journal) => journal.seed_data_helper(name, &t).map_err(|e| JobError::raise("OSError", e.to_string())),
                None => h.workspace.write_file(&s(name), &s(&t)),
            });
        match written {
            Ok(()) => self.tl(|t| t.data_helper = s(name)),
            Err(error) if error.is("OSError") || error.is("ValueError") => self.tl(|t| t.data_helper = json!(false)),
            Err(error) => return Err(error),
        }
        Ok(())
    }
}
