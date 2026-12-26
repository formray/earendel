//! Same-named equivalents of `tests/test_model_preparation.py` and the `prepare_models` parts of
//! `tests/test_heavy_discovery.py`: each Python `patch.object` becomes an override of the
//! [`Prepare`] method it replaces; the fake Ollama servers are loopback servers.

use super::*;
use crate::testing::{respond, respond_chunked, respond_stream_head, FakeServer, TempDir};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

type Report = (String, String, String, Val);
type PullFn = Box<dyn Fn(&str) -> PyResult<()>>;

/// The module with its functions replaceable, as `patch.object` does.
#[derive(Default)]
struct Fake {
    holder: Option<(&'static str, u64)>,
    url: String,
    config: Option<Config>,
    installed: RefCell<VecDeque<PyResult<Models>>>,
    installed_fixed: Option<Models>,
    disk: Option<i128>,
    pull_calls: RefCell<Vec<String>>,
    pull_override: Option<PullFn>,
    warm_calls: RefCell<Vec<String>>,
    warm_errors: RefCell<VecDeque<Option<PyExc>>>,
    warm_native: bool,
    touch_calls: RefCell<Vec<String>>,
    touch_errors: RefCell<VecDeque<Option<PyExc>>>,
    loaded: Option<Vec<Val>>,
    /// What the engine has loaded at each look, before `loaded` (the engine loads a level later).
    loaded_seq: RefCell<VecDeque<Vec<Val>>>,
    sleeps: RefCell<usize>,
    /// The engine's download state per model (`GET /earendel/downloads`).
    download_states: Vec<(String, String)>,
    /// The level the engine keeps for work (`working`); `None`: an engine that does not say (Heavy).
    working_level: Option<&'static str>,
    defer_startup_load: Option<bool>,
    dual: Option<bool>,
    embedded: bool,
    /// The engine says Light yields its room to Heavy (memory plan).
    yields: bool,
    /// The engine chosen is the embedded one (no `EARENDEL_MODEL_ENGINE=ollama`).
    embedded_chosen: bool,
    reports: RefCell<Vec<Report>>,
    states: RefCell<Vec<(String, String)>>,
    metadata: Option<Val>,
    metadata_calls: RefCell<usize>,
    /// The engine's numbers for a level larger than this Mac's budget (`GET /earendel/machine`).
    never: Option<(f64, f64)>,
    /// Looks at the engine during which it says it is loading a model (`GET /earendel/slots`).
    loading_looks: RefCell<usize>,
    /// Looks during which the engine cannot say (its router busy), before `loading_looks`.
    unknown_looks: RefCell<usize>,
    /// What the watcher said while a load or answer was pending (another thread).
    progress: Arc<Mutex<Vec<(String, String)>>>,
    /// Seconds between the watcher's looks; `None`: the default.
    every: Option<f64>,
    lock: Arc<Mutex<bool>>,
    sys: SetupSystem,
    over: Overrides,
}

struct Held(Arc<Mutex<bool>>);
impl Drop for Held {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = false;
    }
}

fn models(pairs: &[(&str, &str)]) -> Models {
    pairs.iter().map(|(k, v)| (Val::Str(k.to_string()), Val::Str(v.to_string()))).collect()
}

impl Fake {
    fn new(url: &str) -> Fake {
        let mut fake = Fake { url: url.into(), ..Default::default() };
        fake.config = Some(fake.cfg());
        fake
    }

    fn cfg(&self) -> Config {
        let mut c = Config::from_env().unwrap();
        c.ollama_url = self.url.clone();
        c
    }
}

impl Prepare for Fake {
    fn memory_holder(&self) -> Option<(&'static str, u64)> { self.holder }

    fn config(&self) -> &Config {
        self.config.as_ref().unwrap()
    }

    fn resident(&self) -> Resident<'_> {
        Resident { cfg: self.cfg(), sys: &self.sys, over: &self.over }
    }

    fn report(&self, phase: &str, message: &str, detail: &str, percent: Val) {
        self.reports.borrow_mut().push((phase.into(), message.into(), detail.into(), percent));
    }

    fn report_download(&self, _model: &str, label: &str, title: &str, done: f64, total: f64, percent: Val) {
        self.report("downloading", &format!("Scarico {}…", named(label, title)), &download_detail(label, done, total), percent);
    }

    fn installed(&self) -> PyResult<Models> {
        if let Some(m) = &self.installed_fixed {
            return Ok(m.clone());
        }
        if let Some(next) = self.installed.borrow_mut().pop_front() {
            return next;
        }
        Native { config: self.cfg(), sys: SetupSystem, over: Overrides::none() }.installed()
    }

    fn disk_free(&self, location: &std::path::Path) -> PyResult<i128> {
        match self.disk {
            Some(d) => Ok(d),
            None => earendel_host::resident_model::io::disk_free(location).map(i128::from),
        }
    }

    fn pull(&self, model: &str) -> PyResult<()> {
        self.pull_calls.borrow_mut().push(model.into());
        match &self.pull_override {
            Some(f) => f(model),
            None => default_pull(self, model),
        }
    }

    fn warm(&self, model: &str) -> PyResult<()> {
        self.warm_calls.borrow_mut().push(model.into());
        if self.warm_native {
            return self.resident().warm(model);
        }
        match self.warm_errors.borrow_mut().pop_front() {
            Some(Some(e)) => Err(e),
            _ => Ok(()),
        }
    }

    fn touch(&self, model: &str) -> PyResult<String> {
        self.touch_calls.borrow_mut().push(model.into());
        if self.warm_native {
            return self.resident().touch(model);
        }
        match self.touch_errors.borrow_mut().pop_front() {
            Some(Some(e)) => Err(e),
            _ => Ok(String::new()),
        }
    }

    fn sleep(&self, _seconds: f64) {
        *self.sleeps.borrow_mut() += 1;
    }

    fn startup_status(&self) -> Option<Val> {
        let mut fields = Vec::new();
        if let Some(level) = self.working_level {
            fields.push(("working", py::s(level)));
        }
        if let Some(defer) = self.defer_startup_load {
            fields.push(("defer_startup_load", Val::Bool(defer)));
        }
        Some(py::dict(fields))
    }

    fn download_row(&self, model: &str) -> Option<Val> {
        let state = self.download_states.iter().find(|(m, _)| m == model)?.1.clone();
        Some(Val::Dict(vec![("name".into(), Val::Str(model.into())), ("state".into(), Val::Str(state))]))
    }

    fn loaded_names(&self) -> PyResult<Vec<Val>> {
        if let Some(next) = self.loaded_seq.borrow_mut().pop_front() {
            return Ok(next);
        }
        match &self.loaded {
            Some(l) => Ok(l.clone()),
            None => Ok(self.resident().loaded_names()?.iter().map(earendel_host::resident_model::io::value_to_val).collect()),
        }
    }

    fn dual_residency(&self) -> PyResult<bool> {
        Ok(self.dual.unwrap_or(false))
    }

    fn embedded_engine(&self) -> PyResult<bool> {
        Ok(self.embedded)
    }

    fn light_yields(&self) -> PyResult<bool> {
        Ok(self.yields)
    }

    fn never_fits(&self, _model: &str) -> Option<(f64, f64)> {
        self.never
    }

    fn engine_loading(&self) -> Option<bool> {
        let mut unknown = self.unknown_looks.borrow_mut();
        if *unknown > 0 {
            *unknown -= 1;
            return None;
        }
        let mut left = self.loading_looks.borrow_mut();
        if *left == 0 {
            return Some(false);
        }
        *left -= 1;
        Some(true)
    }

    fn progress_sink(&self) -> Box<dyn Fn(&str, &str) + Send> {
        let progress = self.progress.clone();
        Box::new(move |message, detail| progress.lock().unwrap().push((message.into(), detail.into())))
    }

    fn watch_every(&self) -> f64 {
        self.every.unwrap_or(15.0)
    }

    fn ollama_chosen(&self) -> bool {
        !self.embedded_chosen
    }

    fn ownership(&self) -> PyResult<Box<dyn std::any::Any>> {
        let mut held = self.lock.lock().unwrap();
        if *held {
            return Err(PyExc::new("RuntimeError", heavy_model::BUSY));
        }
        *held = true;
        Ok(Box::new(Held(self.lock.clone())))
    }

    fn write_state(&self, phase: &str, detail: &str, _percent: Val) -> PyResult<()> {
        self.states.borrow_mut().push((phase.into(), detail.into()));
        Ok(())
    }

    fn download_metadata(&self) -> PyResult<Val> {
        *self.metadata_calls.borrow_mut() += 1;
        self.metadata.clone().ok_or_else(|| PyExc::new("OSError", "no network in tests"))
    }
}

/// A URL nothing listens on: any request through it fails (the tests' `urlopen` mock that must
/// not be called).
fn closed_url() -> String {
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);
    format!("http://127.0.0.1:{port}")
}

fn run_preparation(dual: bool, loaded: &[&str], warm_errors: Vec<Option<PyExc>>, installed: Models) -> Fake {
    run_preparation_touch(dual, loaded, warm_errors, installed, vec![])
}

fn run_preparation_touch(dual: bool, loaded: &[&str], warm_errors: Vec<Option<PyExc>>, installed: Models, touch_errors: Vec<Option<PyExc>>) -> Fake {
    let mut fake = Fake::new(&closed_url());
    *fake.touch_errors.borrow_mut() = touch_errors.into();
    fake.pull_override = Some(Box::new(|_| Ok(())));
    fake.installed_fixed = Some(installed);
    fake.dual = Some(dual);
    fake.loaded = Some(loaded.iter().map(|m| Val::Str(m.to_string())).collect());
    *fake.warm_errors.borrow_mut() = warm_errors.into();
    fake.prepare().unwrap();
    fake
}

#[test]
fn test_installed_models_are_not_pulled_again() {
    let mut fake = Fake::new(&closed_url());
    fake.installed_fixed = Some(REQUIRED.iter().map(|m| (Val::Str(m.to_string()), Val::Str("gguf".into()))).collect());
    fake.pull(MEDIUM).unwrap();
    assert_eq!(fake.reports.borrow()[0].1, "Download già completato: Arc Medium.");
}

#[test]
fn test_download_does_not_start_without_disk_space() {
    let mut fake = Fake::new(&closed_url());
    fake.installed_fixed = Some(vec![]);
    fake.disk = Some(1);
    let error = fake.pull(MEDIUM).unwrap_err();
    assert!(error.message.contains("Spazio insufficiente"), "{}", error.message);
}

/// Since 2026-12-11 (founder) every chat model reads pictures itself with its projector: the images model
/// qwen3-vl:8b is never downloaded (an old install keeps its files untouched).
#[test]
fn test_no_images_model_is_downloaded() {
    let fake = run_preparation(true, &[LIGHT, MEDIUM], vec![], vec![]);
    assert!(!fake.pull_calls.borrow().iter().any(|m| m == "qwen3-vl:8b"), "{:?}", fake.pull_calls.borrow());
    assert_eq!(*fake.pull_calls.borrow(), vec![LIGHT, MEDIUM, "qwen3-embedding:4b"]);
}

#[test]
fn test_dual_readiness_is_verified_and_light_is_loaded_last() {
    let fake = run_preparation(true, &[LIGHT, MEDIUM], vec![], vec![]);
    assert_eq!(*fake.pull_calls.borrow(), REQUIRED.to_vec());
    assert_eq!(*fake.warm_calls.borrow(), vec![MEDIUM, LIGHT]);
    assert_eq!(fake.reports.borrow().last().unwrap().1, "Arc Light e Arc Medium pronti.");
}

#[test]
fn test_evicted_medium_is_never_reported_as_ready() {
    let fake = run_preparation(true, &[LIGHT], vec![], vec![]);
    assert_eq!(fake.reports.borrow().last().unwrap().1, "Arc Light pronto. Arc Medium scaricato.");
}

#[test]
fn test_failed_medium_still_allows_light() {
    let fake = run_preparation(true, &[LIGHT], vec![Some(PyExc::new("TimeoutError", "")), None], vec![]);
    let last = fake.reports.borrow().last().unwrap().clone();
    assert_eq!(last.0, "ready");
    assert!(last.1.contains("Medium scaricato"));
}

#[test]
fn test_small_memory_downloads_both_but_only_warms_light() {
    let fake = run_preparation(false, &[LIGHT], vec![], vec![]);
    assert!(fake.pull_calls.borrow().iter().any(|m| m == MEDIUM));
    assert_eq!(*fake.warm_calls.borrow(), vec![LIGHT]);
}

/// Ollama as startup meets it: /api/generate answers the preload, /api/ps is chunked.
fn fake_ollama(generate: impl Fn(&serde_json::Value) -> (u16, serde_json::Value) + Send + Sync + 'static, loaded: Vec<&'static str>) -> FakeServer {
    FakeServer::start(move |seen, stream| {
        if seen.method == "GET" {
            let models: Vec<_> = loaded.iter().map(|n| serde_json::json!({"name": n, "size": 1})).collect();
            respond_chunked(stream, 200, serde_json::json!({"models": models}).to_string().as_bytes());
        } else {
            let (status, body) = generate(&seen.json());
            respond_chunked(stream, status, body.to_string().as_bytes());
        }
    })
}

#[test]
fn test_every_loaded_model_must_answer_before_it_is_ready() {
    let fake = run_preparation(true, &[LIGHT, MEDIUM], vec![], vec![]);
    assert_eq!(*fake.touch_calls.borrow(), vec![MEDIUM, LIGHT]);
}

#[test]
fn test_medium_that_loads_but_cannot_answer_is_not_ready() {
    let fake = run_preparation_touch(true, &[LIGHT, MEDIUM], vec![], vec![], vec![Some(PyExc::new("RuntimeError", "no answer")), None]);
    let last = fake.reports.borrow().last().unwrap().clone();
    assert_eq!(last.0, "ready");
    assert_eq!(last.1, "Arc Light pronto. Arc Medium scaricato.");
    assert!(last.2.contains("non è pronto"), "{}", last.2);
}

/// Preload (no prompt) answers as Ollama does; the touch prompt gets `answer`.
fn generate_with_answer(
    answer: impl Fn(&serde_json::Value) -> (u16, serde_json::Value) + Send + Sync + 'static,
) -> impl Fn(&serde_json::Value) -> (u16, serde_json::Value) + Send + Sync + 'static {
    move |body| {
        if !earendel_core::py::truthy(&body["prompt"]) {
            return (200, serde_json::json!({"model": body["model"], "done": true, "done_reason": "load"}));
        }
        answer(body)
    }
}

#[test]
fn test_light_that_loads_but_answers_nothing_is_a_failure() {
    // Hermes Agent's rule: a loaded model is not a ready model. The MLX
    // runners of 2026-10-16 loaded fine and then failed every generation (LEARNINGS).
    let server = fake_ollama(generate_with_answer(|body| (200, serde_json::json!({"model": body["model"], "response": "", "done": true}))), vec![LIGHT]);
    let error = prepare_against(&server.url).unwrap_err();
    assert!(error.is("RuntimeError"));
    assert!(error.message.contains("Arc Light") && error.message.contains("non risponde"), "{}", error.message);
}

#[test]
fn test_light_whose_generation_fails_is_a_failure_with_ollamas_reason() {
    let server = fake_ollama(generate_with_answer(|_| (200, serde_json::json!({"error": "cache: offset 7049 exceeds 7048 stored keys"}))), vec![LIGHT]);
    let error = prepare_against(&server.url).unwrap_err();
    assert!(error.message.contains("non risponde") && error.message.contains("7048 stored keys"), "{}", error.message);
}

#[test]
fn test_touch_is_short_deterministic_and_without_reasoning() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s2 = seen.clone();
    let server = fake_ollama(
        generate_with_answer(move |body| {
            s2.lock().unwrap().push(body.clone());
            (200, serde_json::json!({"model": body["model"], "response": "Paris.", "done": true}))
        }),
        vec![LIGHT],
    );
    let events = prepare_against(&server.url).unwrap();
    assert_eq!(events.last().unwrap().0, "ready");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0]["think"], serde_json::json!(false));
    assert_eq!(seen[0]["stream"], serde_json::json!(false));
    assert_eq!(seen[0]["options"]["temperature"], serde_json::json!(0));
    assert!(seen[0]["options"]["num_predict"].as_i64().unwrap() <= 32);
    assert_eq!(seen[0]["keep_alive"], serde_json::json!(-1));
}

fn prepare_against(url: &str) -> PyResult<Vec<Report>> {
    let mut fake = Fake::new(url);
    fake.pull_override = Some(Box::new(|_| Ok(())));
    fake.installed_fixed = Some(vec![]);
    fake.dual = Some(false);
    fake.warm_native = true;
    fake.prepare()?;
    Ok(fake.reports.into_inner())
}

#[test]
fn test_light_evicted_by_another_client_after_loading_is_ready() {
    // 2026-10-24 21:35:17: Light's preload answered 200, then a bench's queued Heavy request
    // (num_ctx 65536) evicted it 50 ms before startup read /api/ps.
    let server = fake_ollama(generate_with_answer(|body| (200, serde_json::json!({"model": body["model"], "response": "paris", "done": true}))), vec![HEAVY]);
    let events = prepare_against(&server.url).unwrap();
    let last = events.last().unwrap();
    assert_eq!(last.0, "ready");
    assert!(last.1.contains("Arc Light pronto"));
    assert!(last.2.contains("Arc Heavy") && last.2.contains("ricaricato"));
}

#[test]
fn test_light_load_error_is_a_failure_with_ollamas_reason() {
    let server = fake_ollama(|_| (500, serde_json::json!({"error": "llama runner process has terminated: exit status 2"})), vec![]);
    let error = prepare_against(&server.url).unwrap_err();
    assert!(error.message.contains("non si è caricato") && error.message.contains("exit status 2"), "{}", error.message);
}

#[test]
fn test_missing_light_model_is_a_failure() {
    let server = fake_ollama(|body| (404, serde_json::json!({"error": format!("model '{}' not found", body["model"].as_str().unwrap_or(""))})), vec![]);
    let error = prepare_against(&server.url).unwrap_err();
    assert!(error.message.contains("non si è caricato") && error.message.contains("not found"), "{}", error.message);
}

#[test]
fn test_unreachable_ollama_is_a_failure() {
    let error = prepare_against(&closed_url()).unwrap_err();
    assert!(error.message.contains("non si è caricato"), "{}", error.message);
}

#[test]
fn test_heavy_download_never_preloads() {
    let mut fake = Fake::new(&closed_url());
    fake.pull_override = Some(Box::new(|_| Ok(())));
    assert_eq!(fake.main(&["heavy".to_string()]), 0);
    assert_eq!(*fake.pull_calls.borrow(), vec![HEAVY]);
    assert!(fake.warm_calls.borrow().is_empty());
}

#[test]
fn test_stream_failure_then_retry_checks_installed_state() {
    let installed = Arc::new(Mutex::new(false));
    let attempt = Arc::new(AtomicUsize::new(0));
    let (i2, a2) = (installed.clone(), attempt.clone());
    let server = FakeServer::start(move |seen, stream| match seen.method.as_str() {
        "GET" => {
            let body = if *i2.lock().unwrap() { serde_json::json!({"models": [{"name": MEDIUM, "details": {"format": "gguf"}}]}) } else { serde_json::json!({"models": []}) };
            respond_stream_head(stream, 200);
            let _ = stream.write_all(body.to_string().as_bytes());
        }
        "DELETE" => respond_stream_head(stream, 200),
        _ => {
            respond_stream_head(stream, 200);
            if seen.path == "/api/copy" {
                return;
            }
            let n = a2.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = stream.write_all(b"{\"status\":\"pulling\",\"total\":100,\"completed\":45}\n");
            if n == 1 {
                let _ = stream.write_all(b"{\"error\":\"connection lost\"}\n");
            } else {
                *i2.lock().unwrap() = true;
                let _ = stream.write_all(b"{\"status\":\"success\"}\n");
            }
        }
    });
    let mut fake = Fake::new(&server.url);
    fake.disk = Some(100_000_000_000);
    let error = fake.pull(MEDIUM).unwrap_err();
    assert!(error.message.contains("connection lost"));
    fake.pull(MEDIUM).unwrap();
    fake.pull(MEDIUM).unwrap();
    assert_eq!(attempt.load(Ordering::SeqCst), 2);
    let requests = server.requests();
    let pulled: Vec<_> = requests.iter().filter(|r| r.path == "/api/pull").map(|r| r.json()["model"].clone()).collect();
    assert_eq!(pulled, vec![serde_json::json!(source(MEDIUM).unwrap()); 2]);
    let copies: Vec<_> = requests.iter().filter(|r| r.path == "/api/copy").map(|r| r.json()).collect();
    assert_eq!(copies, vec![serde_json::json!({"source": source(MEDIUM).unwrap(), "destination": MEDIUM})]);
    let deleted: Vec<_> = requests.iter().filter(|r| r.method == "DELETE").map(|r| r.json()).collect();
    assert_eq!(deleted, vec![serde_json::json!({"model": source(MEDIUM).unwrap()})]);
    let reports = fake.reports.borrow();
    assert!(reports.iter().any(|r| matches!(&r.3, Val::Float(f) if *f == 45.0)));
    assert_eq!(reports.last().unwrap().0, "downloaded");
}

#[test]
fn test_mlx_weights_under_pinned_name_are_replaced_by_gguf() {
    let server = FakeServer::start(|seen, stream| {
        if seen.path == "/api/pull" {
            respond(stream, 200, b"{\"status\":\"success\"}\n");
        } else {
            respond(stream, 200, b"");
        }
    });
    let mut fake = Fake::new(&server.url);
    *fake.installed.borrow_mut() = vec![Ok(models(&[(MEDIUM, "safetensors")])), Ok(models(&[(MEDIUM, "gguf")]))].into();
    fake.disk = Some(100_000_000_000);
    fake.pull(MEDIUM).unwrap();
    let src = source(MEDIUM).unwrap();
    let calls: Vec<_> = server.requests().iter().map(|r| (r.method.clone(), r.path.rsplit('/').next().unwrap().to_string(), r.json())).collect();
    assert_eq!(
        calls,
        vec![
            ("DELETE".into(), "delete".into(), serde_json::json!({"model": MEDIUM})),
            ("POST".into(), "pull".into(), serde_json::json!({"model": src, "stream": true})),
            ("POST".into(), "copy".into(), serde_json::json!({"source": src, "destination": MEDIUM})),
            ("DELETE".into(), "delete".into(), serde_json::json!({"model": src})),
        ]
    );
}

#[test]
fn test_startup_replaces_installed_mlx_heavy_but_never_installs_it() {
    let fake = run_preparation(true, &[LIGHT, MEDIUM], vec![], models(&[(HEAVY, "safetensors")]));
    let mut expected: Vec<&str> = REQUIRED.to_vec();
    expected.push(HEAVY);
    assert_eq!(*fake.pull_calls.borrow(), expected);
    for installed in [vec![], models(&[(HEAVY, "gguf")])] {
        let fake = run_preparation(true, &[LIGHT, MEDIUM], vec![], installed);
        assert!(!fake.pull_calls.borrow().iter().any(|m| m == HEAVY));
    }
    assert_eq!(source(HEAVY), Some("qwen3.6:35b-a3b-mtp-q8_0"));
}

#[test]
fn test_failed_heavy_replacement_does_not_block_startup() {
    let mut fake = Fake::new(&closed_url());
    fake.pull_override = Some(Box::new(|model| {
        if model == HEAVY {
            Err(PyExc::new("RuntimeError", "Download di Arc Heavy non riuscito: connection lost"))
        } else {
            Ok(())
        }
    }));
    fake.installed_fixed = Some(models(&[(HEAVY, "safetensors")]));
    fake.dual = Some(false);
    fake.loaded = Some(vec![Val::Str(LIGHT.into())]);
    fake.prepare().unwrap();
    let reports = fake.reports.borrow();
    assert!(!reports.iter().any(|r| r.0 == "error"));
    assert_eq!(reports.last().unwrap().0, "ready");
    assert!(reports.iter().any(|r| r.1.contains("Arc Heavy non aggiornato")));
}

#[test]
fn test_gguf_under_pinned_name_and_unmapped_models_are_current() {
    assert!(current(MEDIUM, &models(&[(MEDIUM, "gguf")])));
    assert!(!current(MEDIUM, &models(&[(MEDIUM, "safetensors")])));
    assert!(current(HEAVY, &models(&[(HEAVY, "gguf")])));
    assert!(!current(HEAVY, &models(&[(HEAVY, "safetensors")])));
    assert!(!current(LIGHT, &vec![]));
}

// ------------------------------------------------------------- test_heavy_discovery (prepare)

#[test]
fn test_installed_path_is_offline_and_never_pulls_or_warms() {
    let mut fake = Fake::new(&closed_url());
    fake.installed_fixed = Some(models(&[(HEAVY, "gguf")]));
    fake.pull(HEAVY).unwrap();
    assert_eq!(*fake.metadata_calls.borrow(), 0);
    assert!(fake.warm_calls.borrow().is_empty());
    assert_eq!(fake.states.borrow().last().unwrap().0, "installed");
}

#[test]
fn test_duplicate_and_low_space_never_start_pull() {
    let mut fake = Fake::new(&closed_url());
    fake.installed_fixed = Some(vec![]);
    fake.metadata = Some(crate::py::dict(vec![("required_free_bytes", Val::int(100)), ("download_bytes", Val::int(95))]));
    let held = fake.ownership().unwrap();
    let error = fake.pull(HEAVY).unwrap_err();
    assert!(error.message.contains("già in corso"));
    drop(held);
    fake.disk = Some(99);
    let error = fake.pull(HEAVY).unwrap_err();
    assert!(error.message.contains("Spazio insufficiente"));
}

#[test]
fn test_success_event_without_inventory_is_failure() {
    let server = FakeServer::start(|_, stream| respond(stream, 200, b"{\"status\":\"success\"}\n"));
    let mut fake = Fake::new(&server.url);
    fake.installed_fixed = Some(vec![]);
    fake.disk = Some(1 << 60);
    fake.metadata = Some(crate::py::dict(vec![("required_free_bytes", Val::int(100)), ("download_bytes", Val::int(95))]));
    let error = fake.pull(HEAVY).unwrap_err();
    assert!(error.message.contains("incompleto"));
    assert_eq!(fake.states.borrow().last().unwrap().0, "error");
}

/// `test_process_interruption_releases_lock_and_retry_reuses_partial`: two real
/// `earendel-setup prepare-models heavy` processes against a loopback Ollama and a local
/// manifest; the first is killed mid-stream, the duplicate is refused, the retry completes.
#[test]
fn test_process_interruption_releases_lock_and_retry_reuses_partial() {
    let Some(binary) = option_env!("CARGO_BIN_EXE_earendel-setup").map(str::to_string).or_else(|| {
        let exe = std::env::current_exe().ok()?;
        let candidate = exe.parent()?.parent()?.join("earendel-setup");
        candidate.is_file().then(|| candidate.to_string_lossy().into_owned())
    }) else {
        eprintln!("earendel-setup binary not built; run `cargo build -p earendel-setup` first");
        return;
    };
    let state = Arc::new(Mutex::new((false, 0usize, 0u32, false)));
    let st = state.clone();
    let server = FakeServer::start(move |seen, stream| {
        if seen.path == "/manifest" {
            respond(stream, 200, b"{\"config\": {\"size\": 5}, \"layers\": [{\"size\": 90}]}");
            return;
        }
        match seen.method.as_str() {
            "GET" => {
                let installed = st.lock().unwrap().0;
                let body = if installed { serde_json::json!({"models": [{"name": HEAVY, "details": {"format": "gguf"}}]}) } else { serde_json::json!({"models": []}) };
                respond_stream_head(stream, 200);
                let _ = stream.write_all(body.to_string().as_bytes());
            }
            "DELETE" => respond_stream_head(stream, 200),
            _ => {
                respond_stream_head(stream, 200);
                if seen.path.ends_with("/api/copy") {
                    st.lock().unwrap().0 = true;
                    return;
                }
                let pulls = {
                    let mut s = st.lock().unwrap();
                    s.1 += 1;
                    s.1
                };
                if pulls == 1 {
                    loop {
                        let partial = {
                            let mut s = st.lock().unwrap();
                            s.2 = (s.2 + 1).min(90);
                            s.2
                        };
                        if stream.write_all(format!("{{\"total\": 100, \"completed\": {partial}}}\n").as_bytes()).is_err() {
                            st.lock().unwrap().3 = true;
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                } else {
                    let partial = st.lock().unwrap().2;
                    let _ = stream.write_all(format!("{{\"total\": 100, \"completed\": {partial}}}\n{{\"status\":\"success\"}}\n").as_bytes());
                }
            }
        }
    });
    let home = TempDir::new("heavy-home");
    let run = || {
        let mut c = std::process::Command::new(&binary);
        c.args(["prepare-models", "heavy"])
            .env("HOME", home.path())
            .env("OLLAMA_URL", &server.url)
            // The fake server is Ollama: the preparation pulls through it only when it is chosen.
            .env("EARENDEL_MODEL_ENGINE", "ollama")
            .env("OLLAMA_MODELS", home.path())
            .env("EARENDEL_HEAVY_MANIFEST_URL", format!("{}/manifest", server.url))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        c
    };
    let mut first = run().spawn().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while state.lock().unwrap().2 == 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(state.lock().unwrap().2 > 0);
    let duplicate = run().output().unwrap();
    assert_ne!(duplicate.status.code(), Some(0));
    assert_eq!(state.lock().unwrap().1, 1);
    // SAFETY: plain kill(2) of our own child.
    unsafe { libc::kill(first.id() as i32, libc::SIGTERM) };
    let _ = first.wait();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !state.lock().unwrap().3 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(state.lock().unwrap().3);
    let retry = run().output().unwrap();
    assert_eq!(retry.status.code(), Some(0), "{}", String::from_utf8_lossy(&retry.stderr));
    assert_eq!(state.lock().unwrap().1, 2);
    assert!(state.lock().unwrap().0);
    let again = run().output().unwrap();
    assert_eq!(again.status.code(), Some(0));
    assert_eq!(state.lock().unwrap().1, 2);
}

/// Progressive start with the embedded engine (EAR-132): startup downloads only Light, loads it
/// (and Heavy if already on disk) and opens the window; the engine downloads the rest in the
/// background. `after` is the inventory after the pulls: names with their format, "pending" for a
/// model the engine lists while it downloads.
fn run_embedded(pull: PullFn, after: &[(&str, &str)], loaded: &[&str]) -> (Fake, PyResult<()>) {
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.pull_override = Some(pull);
    // The pulls are replaced, so startup reads the inventory once, after them.
    *fake.installed.borrow_mut() = vec![Ok(models(after))].into();
    fake.loaded = Some(loaded.iter().map(|m| Val::Str(m.to_string())).collect());
    let result = fake.prepare();
    (fake, result)
}

#[test]
fn test_embedded_engine_first_start_waits_only_for_light() {
    let (fake, result) = run_embedded(Box::new(|_| Ok(())), &[(LIGHT, "gguf"), (HEAVY, "pending"), (MEDIUM, "pending")], &[LIGHT]);
    result.unwrap();
    assert_eq!(*fake.pull_calls.borrow(), vec![LIGHT], "the others download in the engine, in the background");
    assert_eq!(*fake.warm_calls.borrow(), vec![LIGHT]);
    let reports = fake.reports.borrow();
    let last = reports.last().unwrap();
    assert_eq!((last.0.as_str(), last.1.as_str()), ("ready", "Arc Light pronto."));
    assert!(last.2.contains("in background") && last.2.contains("Arc Heavy"), "{last:?}");
}

/// final27i: the engine's memory plan kept Heavy and deferred Light («roles swapped», «qwen3.5-9b
/// preload deferred»); startup stopped at «Arc Light si è caricato ma il motore non lo tiene in
/// memoria» and the chat never started. Heavy resident with Light yielding is ready: Heavy routes and
/// answers, and the screen says why Light is not loaded.
#[test]
fn test_embedded_engine_is_ready_with_heavy_resident_while_light_yields_its_room() {
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.yields = true;
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf"), (HEAVY, "gguf")]))].into();
    fake.loaded = Some(vec![Val::Str(HEAVY.to_string())]);
    fake.prepare().unwrap();
    let reports = fake.reports.borrow();
    let last = reports.last().unwrap();
    assert_eq!((last.0.as_str(), last.1.as_str()), ("ready", "Arc Heavy pronto."), "{last:?}");
    assert!(last.2.contains("Arc Light") && last.2.contains("torna da solo"), "{last:?}");
    drop(reports);
    // Without the engine's word, Light missing is still the failure it was.
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf"), (HEAVY, "gguf")]))].into();
    fake.loaded = Some(vec![Val::Str(HEAVY.to_string())]);
    assert!(fake.prepare().is_err());
}

/// 2026-11-24 («one», Inkling 2 Mini Q8_0): Heavy's preload was deferred and its short answer refused
/// with the engine's reason («Arc Heavy aspetta che il Mac liberi memoria (servono 48,5 GB …)»);
/// the window said only «Arc Heavy non è pronto in questo avvio». The person reads why, and that it
/// loads by itself.
#[test]
fn test_embedded_engine_says_why_heavy_is_not_ready() {
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf"), (HEAVY, "gguf")]))].into();
    let reason = "Arc Heavy aspetta che il Mac liberi memoria (servono 48,5 GB compreso il margine, macOS ne ha liberi 30,0). Non lo carico per non mandare il Mac in swap: si carica da solo appena c'è spazio.";
    *fake.touch_errors.borrow_mut() = vec![Some(PyExc::new("RuntimeError", reason)), None].into();
    fake.loaded = Some(vec![Val::Str(LIGHT.to_string())]);
    fake.prepare().unwrap();
    let reports = fake.reports.borrow();
    let last = reports.last().unwrap();
    assert_eq!((last.0.as_str(), last.1.as_str()), ("ready", "Arc Light pronto."), "{last:?}");
    assert!(last.2.contains("aspetta che il Mac liberi memoria") && last.2.contains("si carica da solo"), "{last:?}");
}

#[test]
fn test_embedded_engine_with_heavy_on_disk_warms_heavy_and_light() {
    let (fake, result) = run_embedded(Box::new(|_| Ok(())), &[(LIGHT, "gguf"), (HEAVY, "gguf")], &[HEAVY, LIGHT]);
    result.unwrap();
    assert_eq!(*fake.warm_calls.borrow(), vec![HEAVY, LIGHT]);
    assert_eq!(fake.reports.borrow().last().unwrap().1, "Arc Heavy e Arc Light pronti.");
}

#[test]
fn only_the_startup_plan_requests_the_memory_check() {
    let server = FakeServer::start(|request, stream| {
        let body = serde_json::json!({
            "working": MEDIUM,
            "defer_startup_load": request.path == "/earendel/downloads?startup=1",
            "models": [{"name": MEDIUM, "title": "Muse"}],
        });
        respond(stream, 200, body.to_string().as_bytes());
    });
    let native = Native { config: Fake::new(&server.url).cfg(), sys: SetupSystem, over: Overrides::none() };
    assert_eq!(native.startup_plan(), (MEDIUM, true));
    assert_eq!(native.title(MEDIUM), "Muse");
    let requests = server.requests();
    assert_eq!(requests.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["/earendel/downloads?startup=1", "/earendel/downloads"]);
}

#[test]
fn deferred_startup_skips_both_probes_for_an_installed_working_level() {
    for level in [HEAVY, MEDIUM, LIGHT] {
        let mut fake = Fake::new(&closed_url());
        fake.embedded = true;
        fake.working_level = Some(level);
        fake.defer_startup_load = Some(true);
        fake.installed_fixed = Some(models(&[(LIGHT, "gguf"), (MEDIUM, "gguf"), (HEAVY, "gguf")]));
        fake.loaded = Some(vec![]);
        fake.prepare().unwrap();
        assert_eq!(*fake.pull_calls.borrow(), vec![LIGHT]);
        assert!(fake.warm_calls.borrow().is_empty() && fake.touch_calls.borrow().is_empty(), "{level}");
        let reports = fake.reports.borrow();
        assert!(!reports.iter().any(|r| r.0 == "loading"));
        let last = reports.last().unwrap();
        assert_eq!((last.0.as_str(), last.1.as_str()), ("ready", "La chat è pronta."));
        assert!(last.2.contains("prima richiesta"), "{last:?}");
    }
}

#[test]
fn deferred_startup_still_checks_light_while_the_working_level_downloads() {
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.working_level = Some(HEAVY);
    fake.defer_startup_load = Some(true);
    fake.installed_fixed = Some(models(&[(LIGHT, "gguf"), (HEAVY, "pending")]));
    fake.loaded = Some(vec![py::s(LIGHT)]);
    fake.prepare().unwrap();
    assert_eq!(*fake.warm_calls.borrow(), vec![LIGHT]);
    assert_eq!(*fake.touch_calls.borrow(), vec![LIGHT]);
    assert_eq!(fake.reports.borrow().last().unwrap().1, "Arc Light pronto.");
}

#[test]
fn test_embedded_engine_failed_light_download_stops_startup_with_its_reason() {
    let pull: PullFn = Box::new(|_| Err(PyExc::new("RuntimeError", "Download di Arc Light non riuscito: nessuna connessione")));
    let (fake, result) = run_embedded(pull, &[], &[]);
    let error = result.unwrap_err();
    assert!(error.message.contains("Arc Light") && error.message.contains("connessione"), "{}", error.message);
    assert!(fake.warm_calls.borrow().is_empty());
}

#[test]
fn test_embedded_engine_light_still_missing_after_download_is_a_failure() {
    let (fake, result) = run_embedded(Box::new(|_| Ok(())), &[(LIGHT, "pending")], &[]);
    let error = result.unwrap_err();
    assert!(error.message.contains("Arc Light"), "{}", error.message);
    assert!(fake.warm_calls.borrow().is_empty());
}

#[test]
fn test_a_model_listed_while_it_downloads_is_pulled_never_deleted() {
    // The engine lists a model still downloading with format "pending": not MLX weights to
    // replace, so no /api/delete (the engine refuses deleting a pinned name).
    let server = FakeServer::start(|seen, stream| {
        if seen.path == "/api/pull" {
            respond(stream, 200, b"{\"status\":\"success\"}\n");
        } else {
            respond(stream, 200, b"");
        }
    });
    let mut fake = Fake::new(&server.url);
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "pending")])), Ok(models(&[(LIGHT, "gguf")]))].into();
    fake.disk = Some(100_000_000_000);
    fake.pull(LIGHT).unwrap();
    assert!(server.requests().iter().all(|r| r.method != "DELETE" || r.json()["model"] != LIGHT), "{:?}", server.requests().iter().map(|r| r.path.clone()).collect::<Vec<_>>());
}

#[test]
fn test_download_progress_is_for_the_whole_model_in_mb() {
    let mut layers = Vec::new();
    let mb = 1_000_000.0;
    // Announced first: weights 5000 MB, projector 1200 MB.
    model_progress(&mut layers, Some("sha256:a"), 0.0, 5000.0 * mb);
    model_progress(&mut layers, Some("sha256:b"), 0.0, 1200.0 * mb);
    let (done, total) = model_progress(&mut layers, Some("sha256:a"), 1000.0 * mb, 5000.0 * mb);
    assert_eq!((done, total), (1000.0 * mb, 6200.0 * mb));
    model_progress(&mut layers, Some("sha256:a"), 5000.0 * mb, 5000.0 * mb);
    let (done, total) = model_progress(&mut layers, Some("sha256:b"), 600.0 * mb, 1200.0 * mb);
    assert_eq!((done, total), (5600.0 * mb, 6200.0 * mb));
    assert_eq!(download_detail("Immagini", done, total), "Immagini: 5600 / 6200 MB");
}

#[test]
fn test_download_line_carries_model_and_bytes_for_speed_and_time_left() {
    // The setup window derives speed and time left from done_bytes between two lines.
    let line = download_line(LIGHT, "Arc Light", "Gemma 4 E4B", 3_200_000_000.0, 6_550_000_000.0, Val::Float(48.9));
    assert_eq!(
        line,
        r#"EARENDEL_MODEL {"phase": "downloading", "message": "Scarico Arc Light (Gemma 4 E4B)…", "detail": "Arc Light: 3200 / 6550 MB", "percent": 48.9, "model": "qwen3.5:9b", "label": "Arc Light", "done_bytes": 3200000000, "total_bytes": 6550000000}"#
    );
}

/// Live 2026-11-02: the Ollama app pulled about 6.5 GB for a preparation that should have used the
/// embedded engine. Whatever answers on the model port, only `EARENDEL_MODEL_ENGINE=ollama` lets
/// startup or «Installa Arc Heavy» pull through Ollama; the embedded choice with no embedded
/// engine answering is a failure that pulls nothing.
#[test]
fn test_embedded_choice_never_pulls_through_ollama() {
    for args in [["startup"], ["heavy"]] {
        let mut fake = Fake::new(&closed_url());
        fake.embedded_chosen = true;
        fake.embedded = false;
        fake.pull_override = Some(Box::new(|_| Ok(())));
        fake.installed_fixed = Some(vec![]);
        fake.loaded = Some(vec![]);
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        assert_eq!(fake.main(&args), 1, "{args:?}");
        assert!(fake.pull_calls.borrow().is_empty(), "{args:?}: {:?}", fake.pull_calls.borrow());
        let reports = fake.reports.borrow();
        let last = reports.last().unwrap();
        assert_eq!(last.0, "error");
        assert!(last.2.contains("motore integrato"), "{last:?}");
    }
}

/// First start, 2026-11-03: the engine's first answer to a pull is `pulling manifest`, with no size.
/// The setup window said «Verifica e installazione dei file scaricati…» before a byte had arrived.
/// Before the sizes it says the registry is being asked; verifying is said only at the end.
#[test]
fn test_the_start_of_a_download_is_never_called_verifying() {
    let server = FakeServer::start(|seen, stream| {
        if seen.path == "/api/pull" {
            respond_stream_head(stream, 200);
            for line in [
                r#"{"status":"pulling manifest"}"#,
                r#"{"status":"pulling 0123456789ab","digest":"sha256:a","total":100,"completed":0}"#,
                r#"{"status":"verifying sha256 digest"}"#,
                r#"{"status":"success"}"#,
            ] {
                let _ = stream.write_all(format!("{line}\n").as_bytes());
                std::thread::sleep(std::time::Duration::from_millis(600));
            }
        } else {
            respond(stream, 200, b"");
        }
    });
    let mut fake = Fake::new(&server.url);
    *fake.installed.borrow_mut() = vec![Ok(models(&[])), Ok(models(&[(LIGHT, "gguf")]))].into();
    fake.disk = Some(100_000_000_000);
    fake.pull(LIGHT).unwrap();
    let details: Vec<String> = fake.reports.borrow().iter().filter(|r| r.0 == "downloading").map(|r| r.2.clone()).collect();
    let verifying = "Verifica e installazione dei file scaricati…";
    let first_bytes = details.iter().position(|d| d.starts_with("Arc Light:")).expect("a line with bytes");
    assert!(details[..first_bytes].iter().all(|d| d != verifying), "{details:?}");
    assert!(details.contains(&"Chiedo al registro l’elenco dei file…".to_string()), "{details:?}");
    assert!(details[first_bytes..].contains(&verifying.to_string()), "verifying at the end: {details:?}");
}

/// A disk too small says how much is needed and how much is left, so the person knows what to free.
#[test]
fn test_a_disk_too_small_says_what_is_left() {
    let mut fake = Fake::new(&closed_url());
    fake.installed_fixed = Some(vec![]);
    fake.disk = Some(4_200_000_000);
    let error = fake.pull(LIGHT).unwrap_err();
    assert_eq!(
        error.message,
        "Spazio insufficiente per Arc Light: servono circa 13 GB liberi, sul disco ne restano 4. Libera spazio e premi Riprova: i dati già scaricati vengono riutilizzati."
    );
}

/// Arc Light on disk but the memory the open apps leave is not enough: the engine refuses the load
/// («… Non lo carico per non mandare il Mac in swap: si carica da solo appena c'è spazio.»). The
/// window said that and «Premi Riprova» at once; it says the one thing to do.
#[test]
fn test_light_that_does_not_fit_says_what_to_do_once() {
    let refusal = "Arc Light non entra in memoria con quello che il Mac ha aperto adesso (servono 9,4 GB compreso il margine, macOS ne ha liberi 5,1). Non lo carico per non mandare il Mac in swap: si carica da solo appena c'è spazio.";
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf")]))].into();
    let body = serde_json::json!({"error": refusal}).to_string().into_bytes();
    *fake.warm_errors.borrow_mut() = vec![Some(PyExc::http_error("http://127.0.0.1:11434/api/generate", 503, "Service Unavailable", body))].into();
    fake.loaded = Some(vec![]);
    let error = fake.prepare().unwrap_err();
    assert_eq!(
        error.message,
        "Arc Light non entra in memoria con quello che il Mac ha aperto adesso (servono 9,4 GB compreso il margine, macOS ne ha liberi 5,1). Chiudi le app che usano più memoria e premi Riprova."
    );
}

/// The same refusal in the English app: the engine writes its reasons in the app's language, and
/// the setup said «Premi Riprova» after the whole engine sentence, «I am not loading it…» included.
#[test]
fn test_light_that_does_not_fit_now_in_english_says_what_to_do_once() {
    let refusal = "Arc Light does not fit in memory with what the Mac has open now (it needs 9.4 GB including the margin, macOS has 5.1 free). I am not loading it so the Mac does not swap: it loads by itself as soon as there is room.";
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf")]))].into();
    let body = serde_json::json!({"error": refusal}).to_string().into_bytes();
    *fake.warm_errors.borrow_mut() = vec![Some(PyExc::http_error("http://127.0.0.1:11434/api/generate", 503, "Service Unavailable", body))].into();
    fake.loaded = Some(vec![]);
    let error = fake.prepare().unwrap_err();
    assert_eq!(
        error.message,
        "Arc Light does not fit in memory with what the Mac has open now (it needs 9.4 GB including the margin, macOS has 5.1 free). Chiudi le app che usano più memoria e premi Riprova."
    );
}

/// A Light larger than everything this Mac gives the models (a custom file, or the person's own
/// reserve): closing apps and Riprova never help, and the window said they would. The engine's own
/// numbers (`GET /earendel/machine`: the level's GB against the budget) decide it, not its sentence.
#[test]
fn test_light_larger_than_this_macs_budget_names_the_way_out() {
    let refusal = "Arc Light non entra adesso in memoria accanto ai modelli che restano caricati (servono 14,2 GB, ne restano 9,2 dei 9,2 per i modelli). Non lo carico per non mandare il Mac in swap: si carica da solo appena c'è spazio.";
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.never = Some((14.2, 9.18));
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf")]))].into();
    *fake.warm_errors.borrow_mut() = vec![Some(PyExc::new("RuntimeError", refusal))].into();
    fake.loaded = Some(vec![]);
    let error = fake.prepare().unwrap_err();
    assert_eq!(
        error.message,
        "Arc Light ha bisogno di 14,2 GB, più dei 9,2 che questo Mac dà ai modelli di Arc: chiudere le app non basta. In Impostazioni › Modelli scegli per Arc Light un modello più piccolo, poi premi Riprova."
    );
    assert!(!error.message.contains("Chiudi le app"));
}

/// 2026-11-26 00:43 (~/Library/Logs/Earendel/Setup/20261126-004353-9b52e7f4): Heavy (Qwen3.6 35B-A3B
/// Q8) needed 45.2 GB with the margin and macOS had 44.7; Light's short answer was refused with
/// Heavy's numbers and the setup stopped with exit 1, no chat, though Medium and Light fit. The engine
/// now loads the largest level that fits in Heavy's place: startup waits for it and says which one
/// and why, each named with its model.
fn run_heavy_short(loaded_seq: Vec<Vec<&str>>, light_reason: &str) -> (Fake, PyResult<()>) {
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf"), (HEAVY, "gguf"), (MEDIUM, "gguf")]))].into();
    let heavy = "Arc Heavy is waiting for the Mac to free memory (it needs 45.2 GB including the margin, macOS has 44.7 free). I am not loading it so the Mac does not swap: it loads by itself as soon as there is room.";
    *fake.touch_errors.borrow_mut() = vec![Some(PyExc::new("RuntimeError", heavy)), Some(PyExc::new("RuntimeError", light_reason))].into();
    *fake.loaded_seq.borrow_mut() = loaded_seq.into_iter().map(|l| l.into_iter().map(|m| Val::Str(m.into())).collect()).collect();
    fake.loaded = Some(vec![]);
    let result = fake.prepare();
    (fake, result)
}

const HEAVY_WAITS: &str = "Arc Heavy is waiting for the Mac to free memory (it needs 45.2 GB including the margin, macOS has 44.7 free). I am not loading it so the Mac does not swap: it loads by itself as soon as there is room.";

#[test]
fn setup_probe_refusal_uses_the_actual_actor_and_checks_the_resident() {
    let shortage = "Arc Heavy non carica Qwen4 35B-A3B: mancano 6,1 GB (ne servono 43,9 liberi, ne restano 37,8).";
    for (working, actor, reason, expected) in [
        (HEAVY, "heavy", shortage, true),
        (MEDIUM, "medium", "Arc Medium does not load a model: it is 2 GB short.", true),
        (HEAVY, "light", HEAVY_WAITS, false),
        (MEDIUM, "heavy", HEAVY_WAITS, false),
    ] {
        let mut fake = Fake::new(&closed_url());
        fake.embedded = true;
        fake.working_level = Some(working);
        fake.pull_override = Some(Box::new(|_| Ok(())));
        *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf"), (working, "gguf")]))].into();
        let refused = || {
            let body = serde_json::json!({"error":reason,"memory_refusal":{"actor":actor}}).to_string().into_bytes();
            PyExc::http_error("http://127.0.0.1:11434/api/generate", 503, "Service Unavailable", body)
        };
        *fake.touch_errors.borrow_mut() = vec![Some(refused()), Some(refused())].into();
        fake.loaded = Some(vec![Val::Str(LIGHT.into())]);
        let result = fake.prepare();
        assert_eq!(result.is_ok(), expected, "{actor}: {result:?}");
        assert_eq!(*fake.sleeps.borrow(), 0, "an already resident actor needs no delay");
        if expected {
            assert_eq!(&*fake.touch_calls.borrow(), &[working, LIGHT, LIGHT]);
            assert_eq!(fake.reports.borrow().last().unwrap().0, "ready");
        } else {
            assert_eq!(&*fake.touch_calls.borrow(), &[working, LIGHT]);
        }
    }
}

#[test]
fn setup_probe_template_error_names_the_model_that_answered_for_light() {
    for working in [HEAVY, MEDIUM] {
        let mut fake = Fake::new(&closed_url());
        fake.embedded = true;
        fake.working_level = Some(working);
        fake.pull_override = Some(Box::new(|_| Ok(())));
        *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf"), (working, "gguf")]))].into();
        let actual = named(label(working).unwrap(), "Muse Glimmer 1.5 30B");
        let reason = "Unsupported reasoning_effort: none";
        let body = serde_json::json!({"error":reason,"probe_model":actual}).to_string().into_bytes();
        let failed = PyExc::http_error("http://127.0.0.1:11434/api/generate", 500, "Internal Server Error", body);
        *fake.touch_errors.borrow_mut() = vec![None, Some(failed)].into();
        let error = fake.prepare().unwrap_err();
        assert_eq!(error.message, not_loaded(&actual, reason));
        assert_eq!(&*fake.touch_calls.borrow(), &[working, LIGHT]);
        assert_eq!(*fake.sleeps.borrow(), 0);
    }
}

#[test]
fn setup_probe_refusal_recognizes_legacy_shortage_but_not_a_broken_model() {
    let shortage = "Arc Heavy non carica Qwen4 35B-A3B: mancano 6,1 GB (ne servono 43,9 liberi, ne restano 37,8).";
    let (fake, result) = run_heavy_short(vec![vec![], vec![LIGHT]], shortage);
    result.unwrap();
    assert_eq!(*fake.sleeps.borrow(), 1);
    for reason in ["Arc Heavy invalid model file: memory mapping failed", "Arc Light does not load Gemma: it is 1 GB short."] {
        let (fake, result) = run_heavy_short(vec![vec![LIGHT]], reason);
        assert!(result.is_err(), "{reason}");
        assert_eq!(*fake.sleeps.borrow(), 0);
    }
}

#[test]
fn setup_probe_refusal_does_not_hide_a_broken_resident() {
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf"), (HEAVY, "gguf")]))].into();
    *fake.touch_errors.borrow_mut() = [HEAVY_WAITS, HEAVY_WAITS, "invalid model file"]
        .into_iter().map(|message| Some(PyExc::new("RuntimeError", message))).collect();
    fake.loaded = Some(vec![Val::Str(LIGHT.into())]);
    let error = fake.prepare().unwrap_err();
    assert!(error.message.contains("invalid model file"), "{}", error.message);
    assert_eq!(*fake.sleeps.borrow(), 0);
}

#[test]
fn test_embedded_engine_starts_on_medium_when_heavy_does_not_fit_now() {
    let (fake, result) = run_heavy_short(vec![vec![], vec![], vec![MEDIUM], vec![MEDIUM]], HEAVY_WAITS);
    result.unwrap();
    assert!(fake.touch_calls.borrow().contains(&MEDIUM.to_string()), "the level that stands in answers first: {:?}", fake.touch_calls.borrow());
    assert_eq!(*fake.sleeps.borrow(), 2, "it waited for the engine, briefly");
    let reports = fake.reports.borrow();
    let last = reports.last().unwrap();
    assert_eq!((last.0.as_str(), last.1.as_str()), ("ready", "Arc Medium (Inkling 2 Mini) pronto."), "{last:?}");
    assert!(last.2.contains("Arc Heavy (Qwen4 35B-A3B) non entra adesso") && last.2.contains("prende il suo posto da solo"), "{last:?}");
    assert!(reports.iter().any(|r| r.0 == "loading" && r.1.contains("livello più grande")), "the wait is said: {reports:?}");
}

/// 2026-12-07, Giuseppe on 0.6.0-rc.5: the step said «Carico Arc Heavy in memoria…». A level is
/// always named with its model, as its «pronto» line is.
#[test]
fn test_the_loading_line_names_the_model_a_level_holds() {
    let (fake, _) = run_heavy_short(vec![vec![], vec![], vec![MEDIUM], vec![MEDIUM]], HEAVY_WAITS);
    let reports = fake.reports.borrow();
    let loading: Vec<&str> = reports.iter().filter(|r| r.0 == "loading").map(|r| r.1.as_str()).collect();
    assert!(loading.contains(&"Carico Arc Heavy (Qwen4 35B-A3B) in memoria…"), "{loading:?}");
    assert!(loading.contains(&"Carico Arc Light (Gemma 4 E4B) in memoria…"), "{loading:?}");
    assert!(!loading.iter().any(|l| l.contains("Arc Heavy in memoria") || l.contains("Arc Light in memoria")), "{loading:?}");
}

#[test]
fn test_embedded_engine_starts_on_light_when_only_light_fits() {
    let (fake, result) = run_heavy_short(vec![vec![], vec![LIGHT], vec![LIGHT]], HEAVY_WAITS);
    result.unwrap();
    let reports = fake.reports.borrow();
    let last = reports.last().unwrap();
    assert_eq!((last.0.as_str(), last.1.as_str()), ("ready", "Arc Light (Gemma 4 E4B) pronto."), "{last:?}");
    assert!(last.2.contains("Arc Heavy (Qwen4 35B-A3B) non entra adesso") && last.2.contains("rispondo con Arc Light (Gemma 4 E4B)"), "{last:?}");
    assert!(reports.iter().any(|r| r.0 == "loading" && r.2.contains("45.2 GB")), "the engine's numbers are said while it waits: {reports:?}");
}

#[test]
fn test_embedded_engine_with_no_level_that_fits_says_so_and_what_to_do() {
    let (fake, result) = run_heavy_short(vec![], HEAVY_WAITS);
    let error = result.unwrap_err();
    assert!(error.message.starts_with("Nessun livello di Arc entra adesso nella memoria libera del Mac") && error.message.contains("45.2 GB") && error.message.contains("premi Riprova"), "{}", error.message);
    assert!(*fake.sleeps.borrow() >= 60, "it waited for the engine before giving up: {}", fake.sleeps.borrow());
}

#[test]
fn test_embedded_engine_light_failing_for_another_reason_stops_at_once() {
    let (fake, result) = run_heavy_short(vec![vec![LIGHT]], "llama-server could not load qwen3.5-9b: invalid model file");
    let error = result.unwrap_err();
    assert!(error.message.contains("Arc Light non si è caricato") && error.message.contains("invalid model file"), "{}", error.message);
    assert_eq!(*fake.sleeps.borrow(), 0);
}

/// A 32 or 48 GB Mac: Heavy (42.1 GB) is larger than the budget and the engine does not download it.
/// The first start said «Arc Heavy risponderà appena pronto»; it says Heavy is not for this Mac.
#[test]
fn test_embedded_engine_first_start_on_a_mac_too_small_for_heavy_does_not_promise_it() {
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.pull_override = Some(Box::new(|_| Ok(())));
    fake.download_states = vec![(HEAVY.into(), "skipped".into())];
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf"), (HEAVY, "pending")]))].into();
    fake.loaded = Some(vec![Val::Str(LIGHT.into())]);
    fake.prepare().unwrap();
    let reports = fake.reports.borrow();
    let last = reports.last().unwrap();
    assert_eq!(last.2, "Arc Heavy (Qwen4 35B-A3B) non entra nella memoria di questo Mac e non lo scarico: rispondo con Arc Light (Gemma 4 E4B).", "{last:?}");
}

/// Founder, 2026-11-26 15:40: on a 64 GB Mac the app works on Medium (Gemma 4 26B-A4B Q8_0), Heavy is for
/// Macs with more memory or the person's pick. The engine says which level it keeps (`working`); the
/// setup warms that one, never Heavy by name, and names it with its model.
fn run_working(working: &'static str, after: &[(&str, &str)], loaded: &[&str]) -> (Fake, PyResult<()>) {
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.working_level = Some(working);
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(after))].into();
    fake.loaded = Some(loaded.iter().map(|m| Val::Str(m.to_string())).collect());
    let result = fake.prepare();
    (fake, result)
}

#[test]
fn test_64_gb_first_start_answers_on_light_while_medium_downloads() {
    let (fake, result) = run_working(MEDIUM, &[(LIGHT, "gguf"), (MEDIUM, "pending"), (HEAVY, "pending")], &[LIGHT]);
    result.unwrap();
    assert_eq!(*fake.warm_calls.borrow(), vec![LIGHT]);
    let last = fake.reports.borrow().last().cloned().unwrap();
    assert_eq!((last.1.as_str(), last.2.as_str()), ("Arc Light (Gemma 4 E4B) pronto.",
        "Arc Medium (Inkling 2 Mini) si scarica in background: intanto rispondo con Arc Light (Gemma 4 E4B), poi Arc Medium prende il suo posto da solo."), "{last:?}");
}

#[test]
fn test_64_gb_start_with_every_level_on_disk_keeps_medium_and_never_warms_heavy() {
    let (fake, result) = run_working(MEDIUM, &[(LIGHT, "gguf"), (MEDIUM, "gguf"), (HEAVY, "gguf")], &[MEDIUM]);
    result.unwrap();
    assert_eq!(*fake.warm_calls.borrow(), vec![MEDIUM, LIGHT], "Heavy is the person's pick, not warmed");
    let last = fake.reports.borrow().last().cloned().unwrap();
    assert_eq!((last.1.as_str(), last.2.as_str()), ("Arc Medium (Inkling 2 Mini) pronto.",
        "Rispondo con Arc Medium (Inkling 2 Mini), il livello che entra nella memoria di questo Mac. Arc Heavy (Qwen4 35B-A3B) è per i Mac con più memoria: lo uso quando lo scegli."), "{last:?}");
}

#[test]
fn test_a_mac_whose_level_is_light_says_so_with_its_model() {
    let (fake, result) = run_working(LIGHT, &[(LIGHT, "gguf")], &[LIGHT]);
    result.unwrap();
    assert_eq!(*fake.warm_calls.borrow(), vec![LIGHT]);
    let last = fake.reports.borrow().last().cloned().unwrap();
    assert_eq!((last.1.as_str(), last.2.as_str()), ("Arc Light (Gemma 4 E4B) pronto.", "Rispondo con Arc Light (Gemma 4 E4B), il livello che entra nella memoria di questo Mac."), "{last:?}");
}

#[test]
fn test_medium_not_ready_this_time_says_why_and_who_answers() {
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.working_level = Some(MEDIUM);
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf"), (MEDIUM, "gguf")]))].into();
    *fake.touch_errors.borrow_mut() = vec![Some(PyExc::new("RuntimeError", "llama-server could not load qwen3.8-27b: bad file")), None].into();
    fake.loaded = Some(vec![Val::Str(LIGHT.into())]);
    fake.prepare().unwrap();
    let last = fake.reports.borrow().last().cloned().unwrap();
    assert_eq!(last.2, "Arc Medium (Inkling 2 Mini) non è pronto in questo avvio: llama-server could not load qwen3.8-27b: bad file. Intanto rispondo con Arc Light (Gemma 4 E4B).", "{last:?}");
}


/// Founder decision: setup never gives up on a model that is still loading or answering. The level
/// the engine loads in place of the planned one is waited for as long as the engine says it is
/// loading one (here 300 looks, ten minutes at a look every 2 s: the old clock gave up at 180 s).
#[test]
fn test_a_level_the_engine_is_still_loading_is_waited_for_without_a_clock() {
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf"), (HEAVY, "gguf"), (MEDIUM, "gguf")]))].into();
    *fake.touch_errors.borrow_mut() = vec![Some(PyExc::new("RuntimeError", HEAVY_WAITS)), Some(PyExc::new("RuntimeError", HEAVY_WAITS))].into();
    let mut seq: Vec<Vec<Val>> = (0..300).map(|_| vec![]).collect();
    seq.push(vec![Val::Str(MEDIUM.into())]);
    seq.push(vec![Val::Str(MEDIUM.into())]);
    *fake.loaded_seq.borrow_mut() = seq.into();
    *fake.loading_looks.borrow_mut() = 300;
    fake.loaded = Some(vec![]);
    fake.prepare().unwrap();
    assert!(*fake.sleeps.borrow() >= 300, "it waited while the engine loaded: {}", fake.sleeps.borrow());
    let reports = fake.reports.borrow();
    assert_eq!(reports.last().unwrap().1, "Arc Medium (Inkling 2 Mini) pronto.", "{:?}", reports.last());
}

/// While warm or touch waits for the engine, the window hears how long it has been and what the
/// engine says (it is loading the model), never a deadline.
#[test]
fn test_a_slow_load_is_followed_through_the_engine() {
    let engine = FakeServer::start(|seen, stream| {
        if seen.path == "/earendel/slots" {
            respond(stream, 200, serde_json::json!({"loading": [LIGHT]}).to_string().as_bytes());
        } else if seen.path == "/api/generate" {
            std::thread::sleep(std::time::Duration::from_millis(600));
            respond(stream, 200, br#"{"response": "Paris"}"#);
        } else {
            respond(stream, 404, b"{}");
        }
    });
    let mut fake = Fake::new(&engine.url);
    fake.warm_native = true;
    fake.every = Some(0.1);
    fake.ready(LIGHT).unwrap();
    let progress = fake.progress.lock().unwrap().clone();
    assert!(!progress.is_empty(), "nothing was said while it waited");
    let (message, detail) = &progress[0];
    assert_eq!(message, "Carico Arc Light (Gemma 4 E4B) in memoria…");
    assert!(detail.starts_with("Da ") && detail.ends_with(": il motore lo sta ancora caricando. Aspetto finché il motore lavora, senza limite di tempo."), "{detail}");
}

/// An engine that dies while it loads closes the connection: setup says so at once, with where its
/// log is, instead of a socket error.
#[test]
fn test_an_engine_that_dies_while_loading_is_named() {
    let engine = FakeServer::start(|_seen, stream| {
        let _ = stream.shutdown(std::net::Shutdown::Both);
    });
    let mut fake = Fake::new(&engine.url);
    fake.warm_native = true;
    let error = fake.ready(LIGHT).unwrap_err();
    assert_eq!(error.message, "il motore dei modelli si è fermato mentre caricava Arc Light (il registro è in Application Support/Earendel/engine.log)");
}

/// A router that does not answer while it maps a model says neither "loading" nor "nothing
/// loading": those looks never count toward giving up.
#[test]
fn test_looks_the_engine_cannot_answer_are_not_idle() {
    let mut fake = Fake::new(&closed_url());
    fake.embedded = true;
    fake.pull_override = Some(Box::new(|_| Ok(())));
    *fake.installed.borrow_mut() = vec![Ok(models(&[(LIGHT, "gguf"), (HEAVY, "gguf"), (MEDIUM, "gguf")]))].into();
    *fake.touch_errors.borrow_mut() = vec![Some(PyExc::new("RuntimeError", HEAVY_WAITS)), Some(PyExc::new("RuntimeError", HEAVY_WAITS))].into();
    let mut seq: Vec<Vec<Val>> = (0..200).map(|_| vec![]).collect();
    seq.push(vec![Val::Str(MEDIUM.into())]);
    seq.push(vec![Val::Str(MEDIUM.into())]);
    *fake.loaded_seq.borrow_mut() = seq.into();
    *fake.unknown_looks.borrow_mut() = 200;
    fake.loaded = Some(vec![]);
    fake.prepare().unwrap();
    assert_eq!(fake.reports.borrow().last().unwrap().1, "Arc Medium (Inkling 2 Mini) pronto.");
}

#[test]
fn identifies_the_foreign_model_server_with_the_most_resident_memory() {
    let rows = "20 48000000 /Applications/Earendel.app/Contents/Resources/llama-server\n22 37000000 /Applications/LM Studio.app/Contents/Frameworks/llama-server\n23 10000000 /opt/bin/llama-server";
    assert_eq!(model_memory_holder(rows, Some(20)), Some(("LM Studio", 38)));
    assert_eq!(model_memory_holder("23 17000000 /opt/bin/llama-server", None), Some(("llama-server", 17)));
    assert_eq!(model_memory_holder("23 1234 /opt/bin/llama-server", None), None);
    assert_eq!(model_memory_holder("23 2000000 /opt/bin/llama-server\n25 40000000 /Applications/Other.app/Contents/MacOS/Other", None), None,
               "a smaller server should not be blamed when another application holds most memory");
}

#[test]
fn a_startup_blocked_by_another_loaded_model_names_it_and_the_action() {
    let mut fake = Fake::new(&closed_url());
    fake.holder = Some(("LM Studio", 38));
    assert_eq!(fake.light_not_loaded("Arc Light non entra in memoria").message,
               "LM Studio usa 38 GB di memoria: chiudi LM Studio e premi Riprova.");
    assert!(fake.light_not_loaded("bad file").message.contains("bad file"));
}
