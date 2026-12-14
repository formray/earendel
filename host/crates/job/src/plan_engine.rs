//! The plan engine: `DeveloperJob.run` (scripts/developer_jobs.py). Each round the selected
//! model returns one whole JSON plan (files, edits, checks, finish); the host validates it,
//! applies it through the guarded writer, runs the mandatory checks and, on finish, the static
//! review, packaging and export.

use earendel_sandbox::check_profile::CheckProfile;
use crate::developer_job::{CallableGenerator, Host, Job};
use crate::developer_jobs::{self as dj, Apply};
use crate::jobs_host::{monotonic, JobError, JR};
use crate::jobs_py::{self as py, dict, get, s};
use serde_json::{json, Map, Value};

impl Job {
    fn context_prerequisites_row(&self, row: &mut Map<String, Value>) {
        if let Some(p) = self.with_state(|st| st.host_context_prerequisites.clone()) {
            row.insert("host_context_prerequisites".into(), p);
        }
    }

    fn retained_with(&self, error: &JobError) {
        let detail = error.attr("plan_error").cloned();
        self.with_state(|st| {
            let mut rows: Vec<Value> = st.feedback.iter().filter(|row| py::has(row, "profile")).cloned().collect();
            let mut row = Map::new();
            row.insert("ok".into(), json!(false));
            row.insert("reason".into(), s(error.message()));
            if let Some(detail) = detail {
                row.insert("plan_error".into(), detail);
            }
            rows.push(Value::Object(row));
            st.feedback = rows;
        })
    }

    /// `DeveloperJob.run`.
    pub async fn run_plan(&self, h: &Host<'_>) -> JR<Value> {
        let outcome = self.run_plan_rounds(h).await;
        let outcome = match outcome {
            Ok(value) => Ok(value),
            Err(error) if error.is_cancelled() => {
                self.with_state(|st| {
                    if st.review_status == "pending" {
                        st.review_status = "incomplete".into();
                    }
                });
                h.cancel.set();
                Err(error)
            }
            Err(error) if error.is("TimeoutError") || error.is("OSError") || error.is("ValueError") => {
                let review_incomplete = self.with_state(|st| {
                    let pending = st.review_status == "pending";
                    if pending {
                        st.review_status = "incomplete".into();
                    }
                    pending
                });
                let deadline = self.with_state(|st| st.deadline);
                let reason = if error.message().is_empty() {
                    if monotonic() >= deadline { "developer_deadline".to_string() } else { "local_model_timeout".to_string() }
                } else {
                    error.message().to_string()
                };
                let metrics = error.metrics_or_cause();
                let mut row = Map::new();
                row.insert("phase".into(), s("failure"));
                row.insert("ok".into(), json!(false));
                row.insert("reason".into(), s(&reason));
                row.insert("metrics".into(), metrics.clone());
                self.context_prerequisites_row(&mut row);
                if let Some(detail) = error.attr("plan_error") {
                    row.insert("plan_error".into(), detail.clone());
                }
                if review_incomplete {
                    row.insert("scope".into(), s("model_static_review"));
                }
                self.history_push(Value::Object(row));
                self.with_state(|st| {
                    Ok(dict(vec![
                        ("ok", json!(false)),
                        ("reason", s(&reason)),
                        ("metrics", metrics),
                        ("history", Value::Array(st.history.clone())),
                        ("review_status", s(&st.review_status)),
                        ("model_review", st.review_report.clone()),
                    ]))
                })
            }
            Err(error) => Err(error),
        };
        if !self.with_state(|st| st.migration_ready) {
            self.close_migration(h)?;
        }
        outcome
    }

    async fn run_plan_rounds(&self, h: &Host<'_>) -> JR<Value> {
        self.prepare_support(h, false)?;
        let cfg = self.cfg();
        let migration_allowed = !self.with_state(|st| st.migration_binding.is_null());
        for step in 1..=cfg.max_rounds {
            self.remaining(h)?;
            self.close_migration(h)?;
            self.progress_event(h, Some("generation"), true, vec![("round", json!(step))]);
            self.phase(h, if step == 1 { earendel_i18n::tr("Progetto: genero le modifiche.") } else { earendel_i18n::tr("Progetto: correggo e verifico.") }).await?;
            let generated = async {
                let messages = self.context(h)?;
                let value = self.generation(h, &CallableGenerator(h.generator), messages).await?;
                let (plan, metrics) = py::unpack2(value)?;
                dj::validate_plan(&plan, migration_allowed, cfg.max_plan_bytes)?;
                Ok::<_, JobError>((plan, metrics))
            }
            .await;
            let (plan, metrics) = match generated {
                Ok(pair) => pair,
                Err(error) if error.is("ValueError") => {
                    if error.message() == "project_context_too_large" || error.message() == "host_support_changed" || error.message() == "source_limit" {
                        return Err(error);
                    }
                    self.retained_with(&error);
                    let mut row = Map::new();
                    row.insert("step".into(), json!(step));
                    row.insert("phase".into(), s("plan"));
                    row.insert("ok".into(), json!(false));
                    row.insert("reason".into(), s(error.message()));
                    if let Some(detail) = error.attr("plan_error") {
                        row.insert("plan_error".into(), detail.clone());
                    }
                    row.insert("metrics".into(), error.metrics());
                    self.context_prerequisites_row(&mut row);
                    self.history_push(Value::Object(row));
                    continue;
                }
                Err(error) => return Err(error),
            };
            let mut row = Map::new();
            row.insert("step".into(), json!(step));
            row.insert("phase".into(), s("generation"));
            row.insert("metrics".into(), metrics);
            self.context_prerequisites_row(&mut row);
            self.history_push(Value::Object(row));
            let prepared = async {
                let failed_checks = self.with_state(|st| st.feedback.iter().any(|row| py::has(row, "profile") && !py::truthy(get(row, "ok"))));
                let report = self.current_review(h)?;
                let unfinished_review_repair = !py::truthy(get(&plan, "finish")) && !report.is_null() && !py::truthy(py::idx(&report, "finish")?);
                let exhausted_review_repair = self.review_repair_required(h)?;
                let before_binding = self.verification_binding(h)?;
                let readonly = self.with_state(|st| st.source_readonly);
                let any_source = |job: &Job| -> JR<bool> {
                    Ok(job.source_snapshot(h)?.values().any(|t| !pycompat::text::strip(&py::str_of(t)).is_empty()))
                };
                let require = !readonly && (failed_checks || unfinished_review_repair || exhausted_review_repair) && any_source(self)?;
                let support = self.with_state(|st| st.support.clone());
                dj::apply_plan_changes(
                    h.workspace,
                    &plan,
                    &Apply { support: &support, require_source_change: require, migration_allowed, source_readonly: readonly, tool_loop: false },
                    &cfg,
                )?;
                // Model prose and immutable prepared support are not an
                // application. Keep prior real feedback if creation is absent;
                // never run missing-source checks to manufacture evidence.
                if !any_source(self)? {
                    return Err(JobError::value("source_creation_required"));
                }
                // Applying validated files/edits first observes effective
                // bytes, including identical files and no-op edits. A new
                // canonical check remains useful work on unchanged source.
                let mut checks: Vec<Value> = py::list(get(&plan, "checks")).iter().filter(|c| get(c, "profile").as_str() != Some(CheckProfile::SqliteMigrate.as_str())).cloned().collect();
                checks.extend(self.mandatory_checks(h)?);
                let binding = self.verification_binding(h)?;
                let mut identities = std::collections::BTreeSet::new();
                for check in &checks {
                    identities.insert(self.canonical_check(h, check)?);
                }
                if let Some(current) = binding.as_ref().filter(|b| Some(*b) == before_binding.as_ref()) {
                    if !py::truthy(get(&plan, "finish")) && !identities.is_empty() {
                        let done = self.with_state(|st| st.completed_check_batches.get(current).cloned().unwrap_or_default());
                        if identities.is_subset(&done) {
                            return Err(JobError::value("unfinished_verification_no_progress"));
                        }
                    }
                }
                Ok::<_, JobError>((checks, binding))
            }
            .await;
            let (checks, binding) = match prepared {
                Ok(pair) => pair,
                Err(error) if error.is("OSError") || error.is("ValueError") => {
                    self.retained_with(&error);
                    let mut row = Map::new();
                    row.insert("step".into(), json!(step));
                    row.insert("phase".into(), s("source"));
                    row.insert("ok".into(), json!(false));
                    row.insert("reason".into(), s(error.message()));
                    if let Some(detail) = error.attr("plan_error") {
                        row.insert("plan_error".into(), detail.clone());
                    }
                    self.history_push(Value::Object(row));
                    continue;
                }
                Err(error) => return Err(error),
            };
            self.with_state(|st| st.feedback = Vec::new());
            self.current_review(h)?; // A changed path/byte/request/SDK invalidates the previous report.
            self.progress_event(h, Some("check"), true, vec![]);
            self.phase(h, earendel_i18n::tr("Progetto: eseguo build e test.")).await?;
            // Run SQL once, last, against the final source snapshot. Caller
            // checks cannot select a different SQL file or data identity.
            if py::list(get(&plan, "checks")).iter().any(|c| get(c, "profile").as_str() == Some(CheckProfile::SqliteMigrate.as_str())) && !migration_allowed {
                return Err(JobError::value("copied_data_selection_required"));
            }
            let mut checked = std::collections::BTreeSet::new();
            for check in &checks {
                let identity = self.canonical_check(h, check)?;
                if checked.contains(&identity) {
                    continue;
                }
                checked.insert(identity);
                let remaining = self.remaining(h)?;
                self.progress_event(h, None, true, vec![("checks_started", self.bump("checks_started"))]);
                let result = self.check(h, check, remaining).await?;
                let result = dj::guard_test_result(get(check, "profile"), &result);
                let key = if py::truthy(get(&result, "ok")) { "checks_passed" } else { "checks_failed" };
                self.progress_event(h, None, true, vec![("checks_completed", self.bump("checks_completed")), (key, self.bump(key))]);
                let mut row = Map::new();
                row.insert("profile".into(), get(check, "profile").clone());
                row.insert("path".into(), get(check, "path").clone());
                if let Some(m) = py::plain_dict(&result) {
                    for (k, v) in m {
                        row.insert(k.clone(), v.clone());
                    }
                }
                let feedback_row = Value::Object(row.clone());
                let mut history_row = Map::new();
                history_row.insert("step".into(), json!(step));
                history_row.insert("phase".into(), s("check"));
                for (k, v) in row {
                    history_row.insert(k, v);
                }
                self.with_state(|st| {
                    st.feedback.push(feedback_row);
                    st.history.push(Value::Object(history_row));
                });
                if h.cancel.is_set() || py::truthy(get(&result, "cancelled")) {
                    return Err(JobError::cancelled());
                }
            }
            if let Some(binding) = &binding {
                let all_ok = self.with_state(|st| st.feedback.iter().all(|row| {
                    py::truthy(get(row, "ok")) && !py::truthy(get(row, "timed_out")) && !py::truthy(get(row, "cancelled"))
                }));
                if !checked.is_empty() && self.remaining(h)? > 0.0 && all_ok && Some(binding.clone()) == self.verification_binding(h)? {
                    self.with_state(|st| st.completed_check_batches.entry(binding.clone()).or_default().extend(checked.iter().cloned()));
                }
            }
            let all_ok = self.with_state(|st| st.feedback.iter().all(|x| py::truthy(get(x, "ok"))));
            if py::truthy(get(&plan, "finish")) && !checks.is_empty() && all_ok {
                let mut reconsideration = Value::Null;
                if self.review_no_progress(h)? {
                    let summary = get(&plan, "summary").clone();
                    reconsideration = self.reconsideration(&summary);
                    // The actor may disagree with a mistaken critic. Preserve
                    // that response without forcing arbitrary edits or treating
                    // either model's prose as verified behavioral acceptance.
                    let identity = self.with_state(|st| st.review_attempt.as_ref().map(|a| s(&a.identity)).unwrap_or(Value::Null));
                    self.history_push(dict(vec![
                        ("step", json!(step)),
                        ("phase", s("review_progress")),
                        ("scope", s("model_static_review")),
                        ("ok", json!(false)),
                        ("reason", s("review_no_progress")),
                        ("review_input_sha256", identity),
                        ("actor_summary", summary.clone()),
                        ("actor_summary_sha256", s(&py::sha_text(&summary)?)),
                        ("reconsideration_requested", json!(!reconsideration.is_null())),
                    ]));
                    if reconsideration.is_null() {
                        return self.with_state(|st| {
                            Ok(dict(vec![
                                ("ok", json!(false)),
                                ("reason", s("review_no_progress")),
                                ("history", Value::Array(st.history.clone())),
                                ("review_status", s(&st.review_status)),
                                ("model_review", st.review_report.clone()),
                            ]))
                        });
                    }
                }
                if !self.review(h, json!(step), get(&plan, "summary").clone(), reconsideration).await? {
                    continue;
                }
                self.remaining(h)?;
                let package_facts = self.package_for_delivery(h)?
                    .map(|note| json!({"state": "facts", "facts": self.facts(), "notes": [note]}));
                self.progress_event(h, Some("export"), true, vec![]);
                self.phase(h, earendel_i18n::tr("Progetto: verifico gli artefatti.")).await?;
                self.remaining(h)?;
                if self.current_review(h)?.is_null() {
                    return Err(JobError::value("review_source_changed"));
                }
                let payload = h.workspace.export_zip()?;
                self.remaining(h)?;
                if self.current_review(h)?.is_null() {
                    return Err(JobError::value("review_source_changed"));
                }
                let bytes = py::bytes_of(&payload).ok_or_else(|| JobError::raise("TypeError", "export_zip must return bytes"))?;
                return self.with_state(|st| {
                    st.migration_ready = !st.migration_binding.is_null();
                    let mut delivery = dict(vec![
                        ("ok", json!(true)),
                        ("payload", payload),
                        ("name", s(earendel_i18n::project_archive())),
                        ("sha256", s(&py::sha256_hex(&bytes))),
                        ("bytes", json!(bytes.len())),
                        ("history", Value::Array(st.history.clone())),
                        ("model_review", st.review_report.clone()),
                        ("host_support", st.support.clone()),
                        ("launch_observed", json!(false)),
                        ("desktop_saved", json!(false)),
                    ]);
                    if let Some(facts) = package_facts {
                        delivery["acceptance"] = facts;
                    }
                    Ok(delivery)
                });
            }
        }
        self.with_state(|st| {
            Ok(dict(vec![
                ("ok", json!(false)),
                ("reason", s("correction_limit")),
                ("history", Value::Array(st.history.clone())),
                ("review_status", s(&st.review_status)),
                ("model_review", st.review_report.clone()),
            ]))
        })
    }
}
