use super::*;

impl Job {
    /// Spec first: a brief from the request before any code; never blocks on its own failure.
    pub async fn make_brief(&self, h: &Host<'_>) -> JR<Option<Value>> {
        self.progress_event(h, Some("brief"), true, vec![]);
        self.phase(h, earendel_i18n::tr("Progetto: preparo il brief della richiesta.")).await?;
        let generator = BriefGenerator { job: self, h };
        let briefing = monotonic();
        // The brief's reasoning streams to the live view as Arc's turns do: the person sees the model
        // think from the first seconds (founder, 2026-11-30: 1 min 16 s of an empty message).
        self.with_state(|st| st.live_active = h.live_sink.is_some());
        let outcome = async { py::unpack2(self.generation(h, &generator, json!([])).await?) }.await;
        self.with_state(|st| st.live_active = false);
        let (brief, metrics) = match outcome {
            Ok(pair) => pair,
            Err(error) if error.is("ValueError") || error.is("OSError") => {
                if error.message() == "developer_deadline" {
                    return Err(error);
                }
                let reason = py::or(error.message(), &error.type_name()).to_string();
                self.history_push(json!({"phase": "brief", "ok": false, "reason": reason}));
                self.tl(|t| t.brief = Value::Null);
                self.spent("brief", briefing);
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        self.spent("brief", briefing);
        self.tl(|t| t.brief = brief.clone());
        self.history_push(Value::from_iter([("phase", s("brief")), ("ok", json!(true)), ("brief", brief.clone()), ("metrics", metrics)]));
        let blocking = crate::developer_brief::blocking_questions(&brief).map_err(JobError::from)?;
        if !blocking.is_empty() && !self.inputs.clarified() {
            let mut out = self.with_state(|st| Value::from_iter([
                ("ok", json!(false)),
                ("reason", Reason::NeedsClarification.value()),
                ("brief", brief),
                ("history", Value::Array(st.history.clone())),
                ("review_status", s(&st.review_status)),
                ("model_review", st.review_report.clone()),
            ]));
            out = self.with_summary(out);
            return Ok(Some(out));
        }
        let line = crate::developer_brief::understood(&brief, 10).map_err(JobError::from)?;
        if !line.is_empty() {
            self.phase(h, &line).await?;
        }
        Ok(None)
    }




    /// The end-of-job rule (lavori-veloci 2026-11-24): a finish goes back to the model only for a
    /// defect the host observed in the delivered artifact and the model can act on (`actionable`),
    /// once per job, never for a refusal already given, and only within a window as long as the job
    /// took to reach its first finish. Anything else is delivered at once, labelled «non
    /// verificato» with its reason (the live spinning top: three good finishes refused for a target
    /// the contract had guessed, 57 min instead of 10.5). Every decision is in the history.
    pub fn rework_allowed(&self, turn: i64, stage: &str, detail: &str, actionable: bool) -> bool {
        let key = format!("{stage}|{detail}");
        let now = monotonic();
        let (started, first, reworks, seen) = self.with_state(|st| (st.started, st.tl.first_finish_at.unwrap_or(now), st.tl.reworks, st.tl.refused.contains(&key)));
        let window = (first - started).max(REWORK_MIN_WINDOW_S);
        let at_limit = self.with_state(|st| st.tl.limit_reached.is_some());
        let why = if !self.rule(Family::Rework) {
            Some("rule_off")
        } else if at_limit {
            Some("at_limit")
        } else if !actionable {
            Some("not_actionable")
        } else if seen {
            Some("already_refused")
        } else if reworks >= REWORKS_PER_JOB {
            Some("rework_done")
        } else if now - first > window {
            Some("past_window")
        } else {
            None
        };
        let row = |phase: &str| Value::from_iter([("step", json!(turn)), ("phase", s(phase)), ("stage", s(stage)),
                                          ("detail", s(text::head(detail, 300))), ("why", why.map_or(Value::Null, |w| s(w)))]);
        match why {
            Some(_) => {
                self.history_push(row("rework_declined"));
                false
            }
            None => {
                self.tl(|t| {
                    t.reworks += 1;
                    t.refused.insert(key);
                    t.rework_open = true;
                });
                self.history_push(row("rework_requested"));
                true
            }
        }
    }

    /// While a rework is open, or on a file the project already had when this job started (an
    /// iteration on the same project), a whole rewrite of a file of [`EDIT_REQUIRED_LINES`] lines or
    /// more is refused with a pointer to apply_edit (tempi-lavori: 22 jobs, 82 min rewriting a valid file
    /// to change a few lines), unless the person's latest message asks for a rewrite; after
    /// [`SHORT_REWRITE_REFUSALS`] (a file under [`LONG_REWRITE_BYTES`]) or [`LONG_REWRITE_REFUSALS`]
    /// it goes through, and each refusal says how many more it takes. A file the model created in this
    /// job is its own draft and may be rewritten whole (founder decision 2026-11-29: refused only after
    /// it was generated, the rewrite cost minutes for nothing; the rule lets a strong model work). The
    /// embedded engine names a write_file before its content, so the refusal comes then
    /// ([`Self::refuse_rewrite_early`]); this is the same rule after generation, for an engine that
    /// does not.
    pub(super) fn rewrite_during_rework(&self, h: &Host<'_>, name: &str, arguments: &Value, turn: i64) -> Option<Value> {
        if name != "write_file" {
            return None;
        }
        let path = py::str_or_empty(get(arguments, "path"));
        self.rewrite_refusal(h, &path, &py::str_or_empty(get(arguments, "rewrite_reason")), turn)
    }

    /// The rewrite rule for `path` (no content needed: the decision never reads it), counted and recorded
    /// when it refuses.
    fn rewrite_refusal(&self, h: &Host<'_>, path: &str, rewrite_reason: &str, turn: i64) -> Option<Value> {
        if !self.rule(Family::EditRefusals) {
            return None;
        }
        let current = h.workspace.read_file(&s(path)).ok().map(|v| py::str_or_empty(&v))?;
        let lines = current.lines().count();
        let iteration = self.with_state(|st| st.tl.start_files.contains(path));
        let rework = self.with_state(|st| st.tl.rework_open);
        if !iteration && !rework {
            return None;
        }
        // A long existing file is rewritten whole at once only when the person's latest message asks
        // for a rewrite, whatever reason the model gives (football on the final build: an 11,195-token
        // rewrite refused once, then accepted, 10 of 17 minutes; final2: refused after 228 s, then
        // accepted with a rewrite_reason copied from the refusal, 237 s more); otherwise it is refused
        // up to its limit below, and the refusal says how many more tries that takes. The tool's
        // description says so first, so the model need not generate it at all.
        let mut limit = 1;
        if lines >= EDIT_REQUIRED_LINES {
            let request = self.inputs.field(Field::Request);
            if person_asked_rewrite(request.as_str().unwrap_or_default()) {
                self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("rewrite_asked")), ("path", s(path)), ("reason", s(text::head(rewrite_reason, 200)))]));
                return None;
            }
            // The refusal ends: once for a file that takes seconds to rewrite, three times for a long one.
            limit = if current.len() < LONG_REWRITE_BYTES { SHORT_REWRITE_REFUSALS } else { LONG_REWRITE_REFUSALS };
            let refused = self.with_state(|st| st.tl.edit_refusals.get(path).copied().unwrap_or(0));
            if refused >= limit {
                self.history_push(json!({"step": turn, "phase": "rewrite_after_refusals", "path": path, "refused": refused}));
                return None;
            }
        } else if !(iteration && !rework && !current.trim().is_empty() && !self.with_state(|st| st.tl.edit_refused.contains(path))) {
            // A short file: only a stub the project already had is refused, once (Aider pilot: a 9-line
            // stub rewritten whole lost its signature).
            return None;
        }
        self.tl(|t| {
            t.edit_refused.insert(path.to_string());
            *t.edit_refusals.entry(path.to_string()).or_insert(0) += 1;
        });
        self.history_push(json!({"step": turn, "phase": "edit_required", "path": path}));
        let refused = self.with_state(|st| st.tl.edit_refusals.get(path).copied().unwrap_or(1));
        let left = limit.saturating_sub(refused);
        let after = match left {
            0 => "If the whole file really must be rewritten, the next write_file of this file is accepted, at the cost of minutes of generation.".to_string(),
            1 => "A whole rewrite costs minutes of generation; it is accepted after 1 more refusal.".to_string(),
            n => format!("A whole rewrite costs minutes of generation; it is accepted after {n} more refusals."),
        };
        let why = if rework { "the work came back for a specific problem" } else { "the person asked for a change to it" };
        Some(Value::from_iter([
            ("ok", json!(false)),
            ("reason", Reason::EditRequired.value()),
            ("path", s(path)),
            ("detail", Value::String(format!("{path} already exists ({lines} lines) and {why}: change only the lines that must change with apply_edit, for example {{\"path\": \"{path}\", \"old\": \"<the exact lines to change>\", \"new\": \"<their new text>\"}}; several apply_edit calls for several places. {after}"))),
        ]))
    }

    /// Arc's own write_file named by the engine before its content (the `earendel_call` frame): when
    /// the rewrite rule refuses it, the refusal is kept for the turn and true stops the generation
    /// there, so the model does not write a file that would be refused (audit 2026-11-29).
    pub fn refuse_rewrite_early(&self, h: &Host<'_>, name: &str, path: &str) -> bool {
        let Some(turn) = self.with_state(|st| st.tl.own_turn) else { return false };
        // The engine has identified the intended file while generating the tool arguments;
        // a call named without a file (ask_person, finish) is not said before it runs.
        if !path.is_empty() {
            let subject = in_flight_subject(name, &json!({"path": path}));
            self.tl(|t| t.named_call = Some(InFlight { id: 0, name: name.to_string(), subject, started: monotonic(), waiting: false }));
        }
        if name == "write_file" && !path.is_empty() {
            if let Some(refusal) = self.rewrite_refusal(h, path, "", turn) {
                self.tl(|t| {
                    t.preparing = None;
                    t.early_refusal = Some((path.to_string(), refusal));
                });
                return true;
            }
        }
        // A response can contain several calls. The next name supersedes the old
        // hint. On Ollama we may get no other frames until the file is complete.
        let phase = match name {
            "write_file" => Some("preparing_file"),
            "apply_edit" | "notebook_edit" => Some("preparing_edit"),
            _ => None,
        };
        let changed = self.tl(|t| {
            if t.preparing.map(|p| p.0) == phase {
                return false;
            }
            t.preparing = phase.map(|p| (p, monotonic()));
            true
        });
        if changed {
            self.progress_event(h, None, true, vec![]);
        }
        false
    }

    /// What the delivery carries in `acceptance`: «no_changes» and «run_only» as they are, otherwise the
    /// facts (computed again when the source changed after finish, or when finish did not set them).
    fn delivered_facts_before_notice(&self, h: &Host<'_>) -> JR<Value> {
        let verdict = self.with_state(|st| st.tl.checker_verdict.clone());
        let state = self.source_state(h)?;
        if matches!(verdict["state"].as_str(), Some("no_changes" | "run_only" | "facts")) && verdict["source_state"] == json!(state) {
            return Ok(verdict);
        }
        let facts = self.facts();
        let (notes, limit) = self.with_state(|st| (st.tl.delivery_notes.clone(), st.tl.limit_reached.clone()));
        Ok(json!({"state": "facts", "facts": facts, "notes": notes, "source_state": state, "limit": limit}))
    }

    /// The delivery's facts (as computed at finish, or again when a file changed) with, for a change, each file of the kind asked
    /// for that is byte-identical to the one there when the job started (live test 2026-11-30, item 25).
    pub fn delivered_facts(&self, h: &Host<'_>) -> JR<Value> {
        let mut verdict = self.delivered_facts_before_notice(h)?;
        if verdict["state"] == "facts" {
            let notes = self.unchanged_media(h)?.into_iter().map(|p| trf!("{} non è cambiato dall\u{2019}ultima consegna (identico byte per byte)", p));
            if let Some(list) = verdict.get_mut("notes").and_then(Value::as_array_mut) {
                for note in notes {
                    if !list.contains(&s(&note)) {
                        list.push(s(&note));
                    }
                }
            }
        }
        Ok(verdict)
    }

    /// Every project file now, sources and the files listed apart (a picture a command wrote: live test
    /// 2026-11-30, five first finishes refused although the picture was there), with their hashes when
    /// the job started.
    pub(super) fn media_rows(&self, h: &Host<'_>) -> JR<(Value, BTreeMap<String, String>)> {
        let mut rows = py::list(&h.workspace.list_files()?).to_vec();
        rows.extend(py::list(&h.workspace.list_other_files()?).iter().cloned());
        let mut before = self.with_state(|st| st.tl.start_hashes.clone());
        before.extend(self.with_state(|st| st.tl.start_other_hashes.clone()));
        Ok((Value::Array(rows), before))
    }

    /// In a change to a project whose request asks for a file only a program makes (a picture, a sound, a
    /// video, a database, an archive), the files of that kind present when the job started and byte for
    /// byte the same now: the earlier delivery, handed over again unchanged. Facts, no judgement.
    pub fn unchanged_media(&self, h: &Host<'_>) -> JR<Vec<String>> {
        let request = py::str_of(self.inputs.field(Field::Request));
        if !self.inputs.continues() || !earendel_core::developer_intent::asks_for_program_made_file(&request) {
            return Ok(Vec::new());
        }
        let (pictures, data) = MEDIA_EXTENSIONS.split_at(21);
        let media = earendel_core::developer_intent::asks_for_media_file(&request);
        let wanted = |ext: &str| (media && pictures.contains(&ext)) || (earendel_core::developer_intent::asks_for_data_file(&request) && data.contains(&ext));
        let (rows, before) = self.media_rows(h)?;
        Ok(py::list(&rows).iter().filter_map(|row| {
            let path = py::str_of(get(row, "path"));
            let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
            (wanted(ext.as_str()) && before.get(&path) == Some(&py::str_of(get(row, "sha256")))).then_some(path)
        }).collect())
    }


    // Project memory and the person's preferences (M1.16) ------------------
}
