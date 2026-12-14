//! The developer job's native pieces that the Python bridge once shared: the chat, plan and transport
//! the app's job uses (`NativeChat`, `NativePlan`, `NativeTransport`), the error stash that carries a
//! `JobError` through a `PyFail`, and the preferences file.

use crate::developer_job::{Host, Transport};
use crate::developer_jobs::JobsConfig;
use crate::developer_review_v2 as v2;
use crate::pyshared::{ChatCall, Fut, Generated, PyFail};
use crate::jobs_host::{Callable, JobError, Scope, JR};
use crate::jobs_py::{self as py, s};
use earendel_core::developer_context::pyobj;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

// ---------------------------------------------------------------------------------------------
// Exceptions across the bridge

const STASH_BIT: u64 = 1 << 52;
static NEXT_STASH: AtomicU64 = AtomicU64::new(1);

fn stash_table() -> &'static Mutex<HashMap<u64, JobError>> {
    static T: OnceLock<Mutex<HashMap<u64, JobError>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

/// A [`JobError`] as the [`PyFail`] other ports take; its attributes wait under an id.
pub fn stash(error: JobError) -> PyFail {
    if error.attrs.is_empty() {
        if let PyFail::Raise { .. } = error.fail {
            return error.fail;
        }
    }
    let id = STASH_BIT | NEXT_STASH.fetch_add(1, Ordering::Relaxed);
    let kinds = error.kinds();
    let message = error.message().to_string();
    stash_table().lock().unwrap().insert(id, error);
    PyFail::Callback { kinds, message, id: Some(id) }
}

/// A [`PyFail`] back as the job's error, attributes included.
pub fn attach_attrs(fail: PyFail) -> JobError {
    if let PyFail::Callback { id: Some(id), .. } = &fail {
        if id & STASH_BIT != 0 {
            if let Some(error) = stash_table().lock().unwrap().get(id).cloned() {
                return error;
            }
        }
    }
    JobError { fail, attrs: Box::default() }
}

/// The schema and validator handed to an injected generator: the schema itself and no validator
/// (the Python objects of the removed bridge are gone).
pub fn v2_schema_args(_name: &str, schema: &Value) -> JR<(Value, Value)> {
    Ok((schema.clone(), Value::Null))
}

/// The transport behind `ollama_generate` / `make_brief` defaults: the Python `chat_turn` the
/// bridge passes, or the Rust one.
pub struct NativeChat<'h> {
    pub h: &'h Host<'h>,
    pub scope: Scope,
    pub python: Option<&'h dyn Callable>,
    pub brief_job: Option<&'h crate::developer_job::Job>,
}

impl v2::Chat for NativeChat<'_> {
    fn chat<'a>(&'a self, model: &'a Value, messages: Value, tools: Value, call: ChatCall) -> Fut<'a, Generated> {
        Box::pin(async move {
            if let Some(job) = self.brief_job {
                let phase = if &call.format_schema == crate::developer_brief::check_schema() { "checking_brief" } else { "brief" };
                job.progress_event(self.h, Some(phase), true, vec![]);
                if phase == "checking_brief" {
                    job.phase(self.h, earendel_i18n::tr("Progetto: confronto il piano con la richiesta.")).await.map_err(JobError::into_fail)?;
                }
            }
            let mut args = vec![model.clone(), messages.clone(), tools.clone()];
            let mut kwargs = Map::new();
            if call.timeout_keyword {
                kwargs.insert("timeout".into(), call.timeout.clone());
            } else {
                args.push(call.timeout.clone());
            }
            if let Some(port) = &call.port {
                kwargs.insert("port".into(), port.clone());
            }
            kwargs.insert("format_schema".into(), call.format_schema.clone());
            if let Some(think) = &call.think {
                kwargs.insert("think".into(), think.clone());
            }
            kwargs.insert("num_predict".into(), call.num_predict.clone());
            if let Some(budget) = call.think_budget {
                kwargs.insert("think_budget".into(), pycompat::json::float(budget));
            }
            let reasoning = planning_reasoning(&call);
            if let Some(tokens) = reasoning {
                kwargs.insert("thinking_budget_tokens".into(), json!(tokens));
            }
            let result = match self.python {
                Some(f) => f.call(args, kwargs, self.scope.clone()).await,
                None => native_chat(model, messages, tools, &call, reasoning).await,
            };
            let value = result.map_err(JobError::into_fail)?;
            py::unpack2(value).map_err(JobError::into_fail)
        })
    }
}

/// The brief and its check answer after a bounded amount of reasoning ([`crate::developer_brief::BRIEF_THINK_TOKENS`]).
fn planning_reasoning(call: &ChatCall) -> Option<u32> {
    let planning = &call.format_schema == crate::developer_brief::brief_schema() || &call.format_schema == crate::developer_brief::check_schema();
    planning.then_some(crate::developer_brief::BRIEF_THINK_TOKENS)
}

async fn native_chat(model: &Value, messages: Value, tools: Value, call: &ChatCall, reasoning: Option<u32>) -> JR<Value> {
    use crate::ollama;
    let port = call.port.as_ref().and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok()).unwrap_or_else(earendel_address::port);
    let turn = ollama::ChatTurn {
        model: py::str_of(model),
        messages,
        tools,
        timeout: py::num(&call.timeout),
        port,
        format_schema: (!call.format_schema.is_null()).then(|| call.format_schema.clone()),
        think: call.think.clone().unwrap_or(json!(false)),
        num_predict: call.num_predict.clone(),
        num_ctx: Value::Null,
        model_sampling: false,
        think_budget: call.think_budget,
        actor_num_ctx: json!(crate::developer_tools::actor_num_ctx()),
        keep_alive: s(ollama::KEEP_ALIVE),
        stream_limit: crate::developer_tools::STREAM_LIMIT_BYTES,
        max_plan_bytes: crate::developer_jobs::MAX_PLAN_BYTES,
        silence_s: None,
        options: Default::default(),
        wire: crate::ollama::Wire::Ollama,
    };
    let mut sink = earendel_core::ollama_stream::NoSink;
    match ollama::chat_turn_with_budget(&turn, &mut sink, std::future::pending::<()>(), reasoning, None, None, None).await {
        Ok((reply, metrics)) => Ok(py::tuple(vec![reply, Value::Object(metrics)])),
        Err(ollama::Raised(raised)) => Err(raised_error(&raised)),
    }
}

fn raised_error(raised: &Value) -> JobError {
    let kind = py::str_of(&raised["kind"]);
    let message = py::list(&raised["args"]).first().map(py::str_of).unwrap_or_default();
    let mut error = JobError::raise(&kind, message);
    if let Some(m) = raised.get("metrics") {
        error = error.with("metrics", m.clone());
    }
    error
}

/// The plan checks `generate_plan` runs on the parsed reply (`plan_schema_for_messages`,
/// `validate_plan`, `validate_review`), keeping the job's own exception.
struct PlanChecks<'a> {
    cfg: &'a JobsConfig,
    messages: Value,
    error: Option<JobError>,
}

impl crate::ollama::PlanHooks for PlanChecks<'_> {
    fn schema(&mut self, profile: &str) -> Result<Value, crate::ollama::Raised> {
        if profile == "review" {
            earendel_core::developer_review::review_schema(crate::developer_jobs::plan_schema())
                .map_err(|e| crate::ollama::Raised(json!({"kind": e.kind, "args": [e.msg]})))
        } else {
            Ok(crate::developer_jobs::plan_schema_for_messages(&self.messages, self.cfg))
        }
    }

    fn finish(&mut self, value: Value, migration_allowed: Option<bool>) -> Result<Value, earendel_core::ollama_stream::HookRaise> {
        let checked = crate::developer_jobs::validate_plan(&value, migration_allowed.unwrap_or(false), self.cfg.max_plan_bytes)
            .and_then(|plan| match migration_allowed {
                // generate_review: the strict plan, then the review-only boundary.
                None => earendel_core::developer_review::validate_review(&plan).map(|_| plan).map_err(JobError::from),
                Some(_) => Ok(plan),
            });
        checked.map_err(|error| {
            let value_error = error.is("ValueError");
            self.error = Some(error);
            earendel_core::ollama_stream::HookRaise { object: Value::Null, value_error, timeout: false, incomplete: false }
        })
    }
}

/// `generate_plan` / `generate_review` over the Rust transport (the production defaults of
/// DeveloperJob's generator and reviewer).
pub struct NativePlan {
    pub assistant_message_id: Option<String>,
    pub review: bool,
    pub cfg: JobsConfig,
    pub port: u16,
}

impl Callable for NativePlan {
    fn identity(&self) -> u64 {
        self as *const NativePlan as u64
    }
    fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, _scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let model = args.first().cloned().unwrap_or(Value::Null);
            let messages = args.get(1).cloned().unwrap_or(Value::Null);
            let call = crate::ollama::PlanCall {
                assistant_message_id: self.assistant_message_id.clone(),
                model: py::str_of(&model),
                messages: messages.clone(),
                timeout: kwargs.get("timeout").and_then(py::num),
                port: self.port,
                model_default_thinking: json!(false),
                response_profile: s(if self.review { "review" } else { "implement" }),
                response_schema: Value::Null,
                validator: "none".into(),
                structured_presence_penalty: Value::Null,
                structured_thinking: Value::Null,
                max_plan_bytes: self.cfg.max_plan_bytes,
            };
            let mut checks = PlanChecks { cfg: &self.cfg, messages, error: None };
            let mut sink = earendel_core::ollama_stream::NoSink;
            match crate::ollama::generate_plan(&call, &mut checks, &mut sink, std::future::pending::<()>()).await {
                Ok((plan, metrics)) => Ok(py::tuple(vec![plan, Value::Object(metrics)])),
                Err(crate::ollama::Raised(raised)) if raised["kind"] == "object" => {
                    let mut error = checks.error.take().unwrap_or_else(|| JobError::value("local_model_invalid"));
                    if let Some(m) = raised.get("metrics") {
                        error = error.with("metrics", m.clone());
                    }
                    Err(error)
                }
                Err(crate::ollama::Raised(raised)) => Err(raised_error(&raised)),
            }
        })
    }
    fn call_sync(&self, _args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        Err(JobError::raise("TypeError", "generate_plan is a coroutine function"))
    }
}

/// The Rust model transport (production defaults; the bridge passes Python ones).
pub struct NativeTransport;

impl Transport for NativeTransport {
    fn thinking_supported<'a>(&'a self, model: &'a Value) -> Fut<'a, JR<bool>> {
        Box::pin(async move {
            static CACHE: OnceLock<Mutex<Map<String, Value>>> = OnceLock::new();
            let cache = CACHE.get_or_init(Default::default);
            let known = cache.lock().unwrap().clone();
            let model = py::str_of(model);
            match crate::ollama::thinking_supported(&model, earendel_address::port(), &known).await {
                Ok(t) => {
                    if t.cache {
                        cache.lock().unwrap().insert(model, json!(t.value));
                    }
                    Ok(t.value)
                }
                Err(_) => Ok(true),
            }
        })
    }

    fn engine_answers<'a>(&'a self, limit: f64) -> Fut<'a, JR<bool>> {
        Box::pin(async move {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
            let deadline = crate::jobs_host::monotonic() + limit;
            while crate::jobs_host::monotonic() < deadline {
                let attempt = async {
                    let stream = tokio::net::TcpStream::connect(("127.0.0.1", earendel_address::port())).await.ok()?;
                    let mut stream = tokio::io::BufReader::new(stream);
                    stream.get_mut().write_all(b"GET /api/version HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").await.ok()?;
                    let mut line = Vec::new();
                    stream.read_until(b'\n', &mut line).await.ok()?;
                    Some(line.windows(5).any(|w| w == b" 200 "))
                };
                if let Ok(Some(true)) = tokio::time::timeout(std::time::Duration::from_secs(4), attempt).await {
                    return Ok(true);
                }
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            Ok(false)
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Preferences file (developer_memory.read_preferences / write_preferences)

// Local and cloud jobs in the host can share the same account preferences file.
static PREFERENCES: Mutex<()> = Mutex::new(());

/// Keep a job's derived preferences even if persisting them fails.
pub(crate) fn update_preferences(path: &str, derive: impl FnOnce(&Value) -> Value) -> (Value, JR<()>) {
    let _guard = PREFERENCES.lock().unwrap_or_else(|e| e.into_inner());
    let stored = read_preferences(path);
    let next = derive(&stored);
    let written = if py::truthy(&next) && !py::eq(&next, &stored) { write_preferences(path, &next) } else { Ok(()) };
    (next, written)
}

/// {} when missing, a link, too large or damaged.
pub fn read_preferences(path: &str) -> Value {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let max = earendel_core::developer_memory::MAX_PREFERENCES_BYTES;
    let Ok(file) = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path) else {
        return json!({});
    };
    let Ok(meta) = file.metadata() else { return json!({}) };
    if !meta.file_type().is_file() || meta.len() as usize > max {
        return json!({});
    }
    let mut data = Vec::new();
    if file.take(max as u64 + 1).read_to_end(&mut data).is_err() {
        return json!({});
    }
    let Ok(value) = pyobj::loads_bytes(&data, &pyobj::Loads::default()) else { return json!({}) };
    let Some(map) = py::plain_dict(&value) else { return json!({}) };
    let mut out = Map::new();
    for key in ["language", "numbers", "dates"] {
        if let Some(v) = map.get(key).filter(|v| v.as_str().is_some_and(|t| !pycompat::text::strip(t).is_empty())) {
            if let Ok(line) = earendel_core::developer_memory::one_line(v, 60) {
                out.insert(key.into(), s(&line));
            }
        }
    }
    Value::Object(out)
}

/// Atomic private write; an existing link at the path is refused (OSError), never followed.
pub fn write_preferences(path: &str, value: &Value) -> JR<()> {
    use std::io::Write;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let payload = py::dumps(value, &pycompat::json::Dumps::new().ascii(false).sorted(true))?;
    if payload.len() > earendel_core::developer_memory::MAX_PREFERENCES_BYTES {
        return Err(JobError::value("preferences_too_large"));
    }
    match std::fs::symlink_metadata(path) {
        Ok(info) if !info.file_type().is_file() || info.nlink() != 1 => return Err(JobError::raise("OSError", "unsafe_preferences_path")),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(JobError::raise("OSError", e.to_string())),
    }
    let temporary = format!("{path}.{}.tmp", std::process::id());
    let outcome = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(payload.as_bytes())?;
        drop(file);
        std::fs::rename(&temporary, path)
    })();
    let _ = std::fs::remove_file(&temporary);
    outcome.map_err(|e| JobError::raise("OSError", e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_preferences_updates_derive_from_the_last_committed_values() {
        let directory = std::env::temp_dir().join(format!("earendel-preferences-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("preferences.json");
        let path = file.to_str().unwrap();
        std::thread::scope(|threads| {
            let (loaded, first_loaded) = std::sync::mpsc::channel();
            let (resume, next_write) = std::sync::mpsc::channel();
            let first = threads.spawn(move || update_preferences(path, |stored| {
                assert_eq!(stored, &json!({}));
                loaded.send(()).unwrap();
                next_write.recv().unwrap();
                json!({"language": "English"})
            }).1.unwrap());
            first_loaded.recv().unwrap();
            // The first update has read the file and must still own the transaction until rename.
            assert!(matches!(PREFERENCES.try_lock(), Err(std::sync::TryLockError::WouldBlock)));
            let second = threads.spawn(|| update_preferences(path, |stored| {
                assert_eq!(stored["language"], "English");
                let mut next = stored.clone();
                next["dates"] = json!("ISO");
                next
            }).1.unwrap());
            resume.send(()).unwrap();
            first.join().unwrap();
            second.join().unwrap();
        });
        assert_eq!(read_preferences(path), json!({"language": "English", "dates": "ISO"}));
        std::fs::remove_dir_all(directory).unwrap();
    }

    /// tests/test_developer_memory.py (same name): a preferences path that is a link is neither
    /// read nor written through (the target stays as it was), and a damaged file reads as {}.
    #[test]
    fn test_a_link_or_a_damaged_file_is_never_used() {
        let directory = std::env::temp_dir().join(format!("earendel-preferences-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("preferences.json");
        let path_text = path.to_str().unwrap();
        // control: a plain file with the same content is read, so {} below means "refused"
        std::fs::write(&path, r#"{"language": "English"}"#).unwrap();
        assert_eq!(read_preferences(path_text), json!({"language": "English"}));
        std::fs::remove_file(&path).unwrap();

        let outside = directory.join("outside.json");
        std::fs::write(&outside, r#"{"language": "English"}"#).unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        assert_eq!(read_preferences(path_text), json!({}));
        let derived = json!({"language": "Italian"});
        let (preferences, refused) = update_preferences(path_text, |_| derived.clone());
        assert_eq!(preferences, derived);
        assert!(refused.as_ref().is_err_and(|e| e.is("OSError")), "{:?}", refused.map_err(|e| e.kinds()));
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), r#"{"language": "English"}"#);
        assert!(std::fs::symlink_metadata(&path).unwrap().file_type().is_symlink());
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(read_preferences(path_text), json!({}));
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
