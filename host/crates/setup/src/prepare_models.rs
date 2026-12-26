//! Port of `scripts/prepare_models.py`: download the first-launch models and report honest,
//! machine-readable progress.
//!
//! Ollama owns partial blobs and resumes them on the next pull. Only startup warms
//! models; optional Heavy installation never competes with a chat for inference.
//!
//! Every module function a Python test replaces (`pull`, `installed`, `report`,
//! `resident.warm`, `resident.touch`, `resident.loaded_names`, `resident.dual_residency`, `shutil.disk_usage`) is a
//! method of [`Prepare`] with the native behaviour as its default, so a Rust test replaces it the
//! same way (`tests` below mirror `tests/test_model_preparation.py` by name).

use crate::http::{self, PyResult, Request};
use crate::py;
use crate::pyjson;
use earendel_data::pyjson::{py_eq, Val};
use earendel_host::heavy_model::{self, Heavy, Ownership};
use earendel_host::resident_model::io::{HttpRequest, Overrides, PyExc};
use earendel_host::resident_model::{self as resident, Config, Resident, System};
use std::path::PathBuf;

pub const LIGHT: &str = resident::CHAT_MODELS[0];
pub const MEDIUM: &str = resident::CHAT_MODELS[1];
pub const HEAVY: &str = resident::CHAT_MODELS[2];
/// No images model since 2026-12-11 (founder): every chat model reads pictures with its projector.
pub const REQUIRED: [&str; 3] = [LIGHT, MEDIUM, "qwen3-embedding:4b"];

/// `LABELS`
pub fn label(model: &str) -> Option<&'static str> {
    Some(match model {
        LIGHT => "Arc Light",
        MEDIUM => "Arc Medium",
        HEAVY => "Arc Heavy",
        "qwen3-embedding:4b" => "Documenti",
        _ => return None,
    })
}

/// The embedded engine's download order: startup waits for Light, the engine downloads the rest
/// in the background in this order (`earendel-engine serve`).
pub const EMBEDDED_ORDER: [&str; 4] = [LIGHT, HEAVY, "qwen3-embedding:4b", MEDIUM];

/// Bytes done and expected for a whole model from `/api/pull`'s per-layer events (the embedded
/// engine announces every layer's size right after the manifest, so the total is known from the
/// start).
pub fn model_progress(layers: &mut Vec<(String, f64, f64)>, digest: Option<&str>, completed: f64, total: f64) -> (f64, f64) {
    let key = digest.unwrap_or("").to_string();
    match layers.iter_mut().find(|(d, _, _)| *d == key) {
        Some(l) => {
            l.1 = completed;
            l.2 = total;
        }
        None => layers.push((key, completed, total)),
    }
    (layers.iter().map(|l| l.1).sum(), layers.iter().map(|l| l.2).sum())
}

/// "Immagini: 6200 / 6700 MB" (MB = 10^6 bytes, as the sizes above are in GB = 10^9).
pub fn download_detail(label: &str, done: f64, total: f64) -> String {
    format!("{label}: {:.0} / {:.0} MB", (done / 1e6).floor(), (total / 1e6).ceil())
}

/// One `downloading` progress line: the window's usual fields plus `model`, `label`,
/// `done_bytes` and `total_bytes` (whole model, bytes), from which it shows speed and time left.
/// The message names the level with its model, «Scarico Arc Light (Gemma 4 E4B)…» (Giuseppe on
/// 0.6.0-rc.6, 2026-12-07), as the loading line does; `label` alone stays the progress line's name.
pub fn download_line(model: &str, label: &str, title: &str, done: f64, total: f64, percent: Val) -> String {
    let body = py::dict(vec![
        ("phase", py::s("downloading")),
        ("message", py::s(&format!("Scarico {}…", named(label, title)))),
        ("detail", py::s(&download_detail(label, done, total))),
        ("percent", percent),
        ("model", py::s(model)),
        ("label", py::s(label)),
        ("done_bytes", Val::Int((done as i128).into())),
        ("total_bytes", Val::Int((total as i128).into())),
    ]);
    format!("EARENDEL_MODEL {}", py::dumps(&body, false, None))
}

/// Rounded-up sizes of the current weights, plus a separate working-space reserve (Light Gemma 4 E4B
/// Q8_0 and its MTP head; since the founder decision of 2026-12-05 Medium Inkling 2 Mini Q8_0 and Heavy
/// Qwen4 35B-A3B Q8_0 and its MTP head; engine catalog.rs).
pub fn size(model: &str) -> Option<f64> {
    Some(match model {
        LIGHT => 8.2,
        MEDIUM => 27.9,
        "qwen3-embedding:4b" => 2.6,
        HEAVY => 51.1,
        _ => return None,
    })
}

/// Light/Medium default tags are MLX nvfp4 weights. On M1/M2 GPUs Ollama 0.40.x's
/// MLX runner panics or stalls mid-generation, so Earendel installs the GGUF
/// (llama.cpp Metal) weights of the same models under the pinned names.
/// Heavy too (M1.7, 2026-10-18): its MLX build panicked under long job sequences on Ollama
/// 0.40.6; the GGUF build ran the measured hours of Heavy jobs without an engine error
/// (docs/research/m1-7-heavy-engine/README.md).
/// 2026-11-29: all three levels come from Hugging Face through the embedded engine (Light Gemma 4 E4B,
/// Medium Qwen3.8 27B, Heavy Inkling 2 Mini), which still answers to these older source names
/// (catalog.rs `LEGACY_SOURCES`), so they stay as the names the pull asks for.
pub fn source(model: &str) -> Option<&'static str> {
    Some(match model {
        LIGHT => "qwen3.5:9b-q4_K_M",
        MEDIUM => "qwen3.8:27b-q4_K_M",
        HEAVY => "qwen3.6:35b-a3b-mtp-q8_0",
        _ => return None,
    })
}

/// `installed()`: model name → weight format (`details.format`, `None` when absent).
pub type Models = Vec<(Val, Val)>;

fn models_get<'a>(models: &'a Models, model: &str) -> Option<&'a Val> {
    models.iter().rev().find(|(k, _)| py_eq(k, &Val::Str(model.into()))).map(|(_, v)| v)
}

/// `current(model, models)`
pub fn current(model: &str, models: &Models) -> bool {
    match models_get(models, model) {
        None => false,
        Some(format) => source(model).is_none() || py_eq(format, &Val::Str("gguf".into())),
    }
}

/// Why a model did not load, and the one thing to do. The engine's memory plan refuses a model that
/// does not fit beside what the Mac has open («… non entra in memoria …. Non lo carico per non
/// mandare il Mac in swap: …»): its own sentence, then what frees the memory.
pub fn not_loaded(name: &str, reason: &str) -> String {
    let reason = reason.trim().trim_end_matches('.');
    // The engine writes its reasons in the app's language (engine/policy.rs, i18n en.rs).
    if reason.contains("non entra") || reason.contains("does not fit") {
        let fit = reason.split(". Non lo carico").next().unwrap_or(reason);
        let fit = fit.split(". I am not loading it").next().unwrap_or(fit).trim_end_matches('.');
        return format!("{fit}. Chiudi le app che usano più memoria e premi Riprova.");
    }
    format!("{name} non si è caricato: {reason}. Premi Riprova.")
}

/// A level larger than all the memory this Mac gives the models (`need_gb` against `budget_gb`, the
/// engine's own numbers): no app to close and no Riprova helps, a smaller model does.
pub fn too_big(name: &str, need_gb: f64, budget_gb: f64) -> String {
    let gb = |v: f64| format!("{v:.1}").replace('.', ",");
    format!(
        "{name} ha bisogno di {} GB, più dei {} che questo Mac dà ai modelli di Arc: chiudere le app non basta. In Impostazioni › Modelli scegli per {name} un modello più piccolo, poi premi Riprova.",
        gb(need_gb),
        gb(budget_gb)
    )
}

/// The model a level uses, as a person reads it (2026-11-26, founder: a level is always named with
/// its model): the engine's own title (`GET /earendel/downloads`, «Usa per» included), else Arc's.
pub fn default_title(model: &str) -> &'static str {
    match model {
        LIGHT => "Gemma 4 E4B",
        MEDIUM => "Inkling 2 Mini",
        HEAVY => "Qwen4 35B-A3B",
        _ => "",
    }
}

/// «Arc Medium (Gemma 4 26B-A4B)».
pub fn named(label: &str, title: &str) -> String {
    if title.is_empty() {
        label.to_string()
    } else {
        format!("{label} ({title})")
    }
}

/// Looks at the engine (2 s apart) with nothing loading and no level loaded before startup says no
/// level fits now: the engine's reaper tries every 5 s, so two minutes idle is the engine's own
/// answer. While the engine says it is loading a model, startup waits with no limit (founder: a slow
/// model is never cut by a clock, only a dead process is stopped).
pub const LEVEL_IDLE_LOOKS: usize = 60;

/// How long a model has been loading or answering, as the window says it: «40 s», «3 min».
pub fn waited(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds} s")
    } else {
        format!("{} min", seconds / 60)
    }
}

/// What the engine says while setup waits for a load or an answer (`loading`: the router is loading
/// `model`, `Some(false)` it answers but is not loading it, `None` it does not answer).
pub fn watch_detail(since: &str, loading: Option<bool>) -> String {
    match loading {
        Some(true) => format!("Da {since}: il motore lo sta ancora caricando. Aspetto finché il motore lavora, senza limite di tempo."),
        Some(false) => format!("Da {since}: il motore ci sta lavorando. Aspetto la sua risposta, senza limite di tempo."),
        None => format!("Da {since}: il motore non risponde adesso. Aspetto la sua risposta."),
    }
}

/// The engine's `GET /earendel/slots` `loading` list (the embedded engine), or whether it answers
/// at all (`/api/version`, Ollama): `Some(true)` when `model` is among the models loading now.
fn engine_state(url: &str, model: &str) -> Option<bool> {
    let read = |path: &str| http::urlopen(&Request::get(format!("{url}{path}"), 5.0)).and_then(|mut r| r.read_all());
    if let Ok(body) = read("/earendel/slots") {
        if let Ok(data) = pyjson::loads_bytes(&body) {
            if let Some(Val::List(names)) = data.get("loading") {
                return Some(names.iter().any(|n| py_eq(n, &Val::Str(model.into()))));
            }
        }
    }
    read("/api/version").ok().map(|_| false)
}

/// The watcher beside a pending load or answer: every `every` seconds until `done` closes, what the
/// engine says and for how long ([`watch_detail`]) goes to `sink`.
fn watch(url: &str, model: &str, message: &str, every: f64, done: std::sync::mpsc::Receiver<()>, sink: Box<dyn Fn(&str, &str) + Send>) {
    let started = std::time::Instant::now();
    while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = done.recv_timeout(std::time::Duration::from_secs_f64(every)) {
        let since = waited(started.elapsed().as_secs());
        sink(message, &watch_detail(&since, engine_state(url, model)));
    }
}

/// Why no level loaded at all, and the one thing to do.
pub fn no_level(reason: &str) -> String {
    format!(
        "Nessun livello di Arc entra adesso nella memoria libera del Mac: {}. Chiudi le app che usano più memoria e premi Riprova.",
        reason.trim().trim_end_matches('.')
    )
}

/// Name a competing model server when it is the largest external resident process.
pub fn competing_model_memory() -> Option<(&'static str, u64)> {
    let own = std::fs::read_to_string(earendel_address::support_dir().join("engine/llama-server.pid")).ok();
    let group = own.as_deref().and_then(|s| s.lines().next()?.parse().ok());
    let out = std::process::Command::new("/bin/ps").args(["-wwaxo", "pgid=,rss=,comm="]).output().ok()?;
    model_memory_holder(&String::from_utf8_lossy(&out.stdout), group)
}

/// Ignore small processes and the engine’s own group; ps reports resident memory in KiB.
fn model_memory_holder(rows: &str, own_router_group: Option<u32>) -> Option<(&'static str, u64)> {
    rows.lines().filter_map(|line| {
        let (group, rest) = line.trim().split_once(char::is_whitespace)?;
        let (rss, command) = rest.trim_start().split_once(char::is_whitespace)?;
        let group = group.parse::<u32>().ok()?;
        let rss = rss.parse::<u64>().ok()?;
        if Some(group) == own_router_group || rss < 1_000_000 { return None; }
        let path = std::path::Path::new(command.trim());
        let name = if path.components().any(|p| p.as_os_str() == "LM Studio.app") {
            Some("LM Studio")
        } else {
            match path.file_name().and_then(|name| name.to_str()) {
                Some("llama-server") => Some("llama-server"),
                Some("ollama") => Some("Ollama"),
                _ => None,
            }
        };
        Some((rss, name))
    }).max_by_key(|(rss, _)| *rss).and_then(|(rss, name)| {
        name.map(|name| (name, (rss * 1024 + 500_000_000) / 1_000_000_000))
    })
}

/// `report(phase, message, detail, percent)` as the window reads it: one `EARENDEL_MODEL` line.
fn print_report(phase: &str, message: &str, detail: &str, percent: Val) {
    let body = py::dict(vec![("phase", py::s(phase)), ("message", py::s(message)), ("detail", py::s(detail)), ("percent", percent)]);
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "EARENDEL_MODEL {}", py::dumps(&body, false, None));
    let _ = out.flush();
}

fn runtime(message: impl Into<String>) -> PyExc {
    PyExc::new("RuntimeError", message)
}

/// The host modules' I/O through this crate's HTTP client (HTTPS for the registry manifest).
#[derive(Default)]
pub struct SetupSystem;
impl System for SetupSystem {
    fn urlopen(&self, request: &HttpRequest) -> PyResult<Vec<u8>> {
        http::urlopen_bytes(request)
    }
}

/// `ollama_reason(error)`: Ollama's own error text (HTTP errors carry it as JSON), or the
/// exception itself.
pub fn ollama_reason(error: &PyExc) -> String {
    if let Some((_, _, msg, body)) = &error.http {
        if let Ok(v @ Val::Dict(_)) = pyjson::loads_bytes(body) {
            return match v.get("error") {
                Some(e) if e.truthy() => py::str_of(e),
                _ => error.message.clone(),
            };
        }
        // `str(error.reason or error)`: HTTPError.reason is its msg.
        return if msg.is_empty() { error.message.clone() } else { msg.clone() };
    }
    match &error.reason {
        Some(reason) if !reason.message.is_empty() => reason.message.clone(),
        _ => error.message.clone(),
    }
}

/// A Light probe can be routed to the planned actor. Its refusal is only a
/// reason to follow the engine's replacement when that actor lacks memory.
fn memory_actor(error: &PyExc) -> Option<&'static str> {
    if let Some((_, status, _, body)) = &error.http {
        if *status != 503 {
            return None;
        }
        let response = pyjson::loads_bytes(body).ok()?;
        if let Some(detail) = response.get("memory_refusal") {
            let Val::Str(actor) = detail.get("actor")? else { return None };
            return match actor.as_str() {
                "heavy" => Some(HEAVY),
                "medium" => Some(MEDIUM),
                "light" => Some(LIGHT),
                _ => None,
            };
        }
    } else if !error.is("RuntimeError") {
        return None;
    }
    // Older engines only supply text. Require the exact actor and a known
    // shortage message. A corrupt file can also produce a "memory map" error.
    let reason = ollama_reason(error);
    [HEAVY, MEDIUM, LIGHT].into_iter().find(|model| {
        let Some(rest) = reason.trim_start().strip_prefix(label(model).unwrap_or(model)) else { return false };
        rest.starts_with(" aspetta che il Mac liberi memoria")
            || rest.starts_with(" is waiting for the Mac to free memory")
            || rest.starts_with(" non entra in memoria")
            || rest.starts_with(" non entra adesso in memoria")
            || rest.starts_with(" does not fit in memory")
            || (rest.starts_with(" non carica ") && rest.contains("mancano ") && rest.contains(" GB (ne servono "))
            || (rest.starts_with(" does not load ") && rest.contains(" GB short"))
    })
}

/// `value / 1e9` for the metadata sizes.
fn number(v: &Val) -> PyResult<f64> {
    py::as_f64(v).ok_or_else(|| PyExc::new("TypeError", format!("unsupported operand type(s) for /: '{}' and 'float'", earendel_host::resident_model::io::val_type(v))))
}

/// The operands of `100 * completed / total` (then `completed / 1e9`, `total / 1e9`), with the
/// `TypeError` Python raises first for values that are not numbers.
fn progress_numbers(completed: &Val, total: &Val) -> PyResult<(f64, f64)> {
    use earendel_host::resident_model::io::val_type;
    let product = match completed {
        Val::Null | Val::Dict(_) => {
            return Err(PyExc::new("TypeError", format!("unsupported operand type(s) for *: 'int' and '{}'", val_type(completed))))
        }
        Val::Str(_) | Val::List(_) => val_type(completed),
        Val::Float(_) => "float",
        _ => "int",
    };
    match (py::as_f64(completed), py::as_f64(total)) {
        (Some(c), Some(t)) => Ok((c, t)),
        _ => Err(PyExc::new("TypeError", format!("unsupported operand type(s) for /: '{product}' and '{}'", val_type(total)))),
    }
}

/// `min(100, max(0, x))` keeping Python's types: the int bound when it wins or ties.
fn clamp_percent(x: f64) -> Val {
    let y = if x > 0.0 { Val::Float(x) } else { Val::int(0) };
    match y {
        Val::Float(f) if f < 100.0 => Val::Float(f),
        Val::Float(_) => Val::int(100),
        other => other,
    }
}

/// The functions of `prepare_models` (and the resident/heavy functions it calls) a test may
/// replace; defaults are the native behaviour.
pub trait Prepare {
    fn config(&self) -> &Config;

    fn memory_holder(&self) -> Option<(&'static str, u64)> {
        competing_model_memory()
    }

    fn memory_failure(&self, fallback: String) -> String {
        if let Some((name, gb)) = self.memory_holder() {
            format!("{name} usa {gb} GB di memoria: chiudi {name} e premi Riprova.")
        } else {
            fallback
        }
    }

    fn resident(&self) -> Resident<'_>;

    /// `heavy_model` with its module globals.
    fn heavy(&self) -> Heavy<'_> {
        Heavy {
            resident: self.resident(),
            model: heavy_model::MODEL.to_string(),
            // `EARENDEL_HEAVY_MANIFEST_URL` points an offline check at a local manifest.
            manifest_url: std::env::var("EARENDEL_HEAVY_MANIFEST_URL").unwrap_or_else(|_| heavy_model::MANIFEST_URL.to_string()),
            reserve_bytes: heavy_model::RESERVE_BYTES,
        }
    }

    /// `report(phase, message, detail="", percent=None)`
    fn report(&self, phase: &str, message: &str, detail: &str, percent: Val) {
        print_report(phase, message, detail, percent);
    }

    /// Installed model names mapped to their weight format (gguf, safetensors).
    fn installed(&self) -> PyResult<Models> {
        let mut response = http::urlopen(&Request::get(format!("{}/api/tags", self.config().ollama_url), 10.0))?;
        let data = pyjson::loads_bytes(&response.read_all()?)?;
        let models = match &data {
            Val::Dict(_) => data.get("models").cloned().unwrap_or(Val::List(vec![])),
            other => return Err(PyExc::new("AttributeError", format!("'{}' object has no attribute 'get'", earendel_host::resident_model::io::val_type(other)))),
        };
        let items: Vec<Val> = match &models {
            Val::List(items) => items.clone(),
            Val::Dict(pairs) => pairs.iter().map(|(k, _)| Val::Str(k.clone())).collect(),
            Val::Str(text) => text.chars().map(|c| Val::Str(c.to_string())).collect(),
            other => return Err(PyExc::new("TypeError", format!("'{}' object is not iterable", earendel_host::resident_model::io::val_type(other)))),
        };
        let mut out: Models = Vec::new();
        for item in items {
            let Val::Dict(_) = item else {
                return Err(PyExc::new("AttributeError", format!("'{}' object has no attribute 'get'", earendel_host::resident_model::io::val_type(&item))));
            };
            let name = item.get("name").cloned().unwrap_or(Val::Null);
            let details = item.get("details").filter(|d| d.truthy()).cloned().unwrap_or(Val::Dict(vec![]));
            let format = match &details {
                Val::Dict(_) => details.get("format").cloned().unwrap_or(Val::Null),
                other => return Err(PyExc::new("AttributeError", format!("'{}' object has no attribute 'get'", earendel_host::resident_model::io::val_type(other)))),
            };
            if matches!(name, Val::List(_) | Val::Dict(_)) {
                return Err(PyExc::new("TypeError", format!("unhashable type: '{}'", earendel_host::resident_model::io::val_type(&name))));
            }
            match out.iter_mut().find(|(k, _)| py_eq(k, &name)) {
                Some(slot) => slot.1 = format,
                None => out.push((name, format)),
            }
        }
        Ok(out)
    }

    /// `shutil.disk_usage(location).free`
    fn disk_free(&self, location: &std::path::Path) -> PyResult<i128> {
        earendel_host::resident_model::io::disk_free(location).map(i128::from)
    }

    fn monotonic(&self) -> f64 {
        earendel_host::resident_model::io::monotonic()
    }

    fn sleep(&self, seconds: f64) {
        std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
    }

    /// Only the startup request asks the engine to sample reclaimable memory.
    fn startup_status(&self) -> Option<Val> {
        http::urlopen(&Request::get(format!("{}/earendel/downloads?startup=1", self.config().ollama_url), 5.0))
            .and_then(|mut r| r.read_all())
            .and_then(|b| pyjson::loads_bytes(&b))
            .ok()
    }

    /// Read the planned level and its startup decision from the same engine snapshot.
    /// Older engines default to probing the level, or Heavy if they do not name one.
    fn startup_plan(&self) -> (&'static str, bool) {
        let Some(data) = self.startup_status() else { return (HEAVY, false) };
        let working = match data.get("working") {
            Some(Val::Str(name)) => [LIGHT, MEDIUM, HEAVY].into_iter().find(|&level| level == name.as_str()),
            _ => None,
        };
        let defer = matches!(data.get("defer_startup_load"), Some(Val::Bool(true)));
        (working.unwrap_or(HEAVY), working.is_some() && defer)
    }

    /// `model`'s row of the engine's `GET /earendel/downloads`, when it answers.
    fn download_row(&self, model: &str) -> Option<Val> {
        let data = http::urlopen(&Request::get(format!("{}/earendel/downloads", self.config().ollama_url), 5.0))
            .and_then(|mut r| r.read_all())
            .and_then(|b| pyjson::loads_bytes(&b))
            .ok()?;
        let rows = data.get("models").cloned()?;
        let Val::List(rows) = &rows else { return None };
        rows.iter().find(|row| row.get("name").is_some_and(|n| py_eq(n, &Val::Str(model.into())))).cloned()
    }

    /// [`default_title`], or the engine's title for `model` when it gives one.
    fn title(&self, model: &str) -> String {
        let title = self.download_row(model).and_then(|r| r.get("title").cloned());
        match &title {
            Some(Val::Str(t)) if !t.trim().is_empty() => t.trim().to_string(),
            _ => default_title(model).to_string(),
        }
    }

    /// «Carico Arc Heavy (Qwen4 35B-A3B) in memoria…»: a level is named with the model it holds, as its
    /// «pronto» line is (Giuseppe on 0.6.0-rc.5, 2026-12-07: «Carico Arc Heavy in memoria…» named the slot alone).
    fn loading_line(&self, model: &str) -> String {
        format!("Carico {} in memoria…", named(label(model).unwrap_or(model), &self.title(model)))
    }

    /// The engine does not download `model` on this Mac: larger than its budget («skipped»).
    fn skipped(&self, model: &str) -> bool {
        self.download_row(model).and_then(|r| r.get("state").cloned()).is_some_and(|s| py_eq(&s, &Val::Str("skipped".into())))
    }

    /// Light was refused because the level the engine plans does not fit now (2026-11-26 00:43):
    /// the engine loads the largest level that fits in its place. The first level loaded that
    /// answers, largest first, waited for as long as the engine says it is loading one; `Err` with
    /// `reason` once the engine has had nothing loading and no level loaded for [`LEVEL_IDLE_LOOKS`].
    fn wait_for_level(&self, reason: &str) -> PyResult<&'static str> {
        self.report(
            "loading",
            "Carico il livello più grande che entra adesso nella memoria libera…",
            &format!("{}.", reason.trim().trim_end_matches('.')),
            Val::Null,
        );
        let mut idle = 0;
        loop {
            let loaded = self.loaded_names()?;
            for model in [HEAVY, MEDIUM, LIGHT] {
                if !loaded.iter().any(|u| py_eq(u, &Val::Str(model.into()))) {
                    continue;
                }
                match self.watched(model, || self.touch(model)) {
                    Ok(_) => return Ok(model),
                    Err(error) if matches!(memory_actor(&error), Some(HEAVY | MEDIUM)) => {}
                    Err(error) if error.is("Exception") => return Err(self.probe_not_loaded(model, &error)),
                    Err(error) => return Err(error),
                }
            }
            // Unknown (the engine did not answer the look, or it is Ollama) is neither: only
            // "nothing loading" counts.
            match self.engine_loading() {
                Some(true) => idle = 0,
                Some(false) => idle += 1,
                None => {}
            }
            if idle > LEVEL_IDLE_LOOKS {
                return Err(runtime(self.memory_failure(no_level(reason))));
            }
            self.sleep(2.0);
        }
    }

    /// Whether the engine is loading any model now (`GET /earendel/slots`, `loading`, from the
    /// engine's memory); `None` when it does not say (no answer, or an engine without that list).
    fn engine_loading(&self) -> Option<bool> {
        let data = http::urlopen(&Request::get(format!("{}/earendel/slots", self.config().ollama_url), 5.0))
            .and_then(|mut r| r.read_all())
            .and_then(|b| pyjson::loads_bytes(&b))
            .ok()?;
        match data.get("loading") {
            Some(Val::List(names)) => Some(!names.is_empty()),
            _ => None,
        }
    }

    /// Where the watcher's lines go (from its own thread): the window's `loading` line.
    fn progress_sink(&self) -> Box<dyn Fn(&str, &str) + Send> {
        Box::new(|message, detail| print_report("loading", message, detail, Val::Null))
    }

    /// Seconds between the watcher's looks at the engine.
    fn watch_every(&self) -> f64 {
        15.0
    }

    /// `work` (a load or an answer of `model`) with the watcher beside it: no clock ends it, the
    /// window hears what the engine says ([`watch`]).
    fn watched<T>(&self, model: &str, work: impl FnOnce() -> T) -> T {
        let (url, every, sink) = (self.config().ollama_url.clone(), self.watch_every(), self.progress_sink());
        let message = self.loading_line(model);
        let (done, wait) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|scope| {
            scope.spawn(move || watch(&url, model, &message, every, wait, sink));
            let outcome = work();
            drop(done);
            outcome
        })
    }

    /// `model` loaded and answering one short known question, followed through the engine
    /// ([`Prepare::watched`]). A request that failed without the engine's own error (a connection
    /// closed by an engine that died) with the engine no longer answering names it, with its log.
    fn ready(&self, model: &str) -> PyResult<()> {
        let outcome = self.watched(model, || self.warm(model).and_then(|()| self.touch(model).map(|_| ())));
        match outcome {
            // Not the engine's own error (an HTTP answer, or RuntimeError for what it wrote): the
            // connection itself failed.
            Err(error) if error.is("Exception") && !error.is("RuntimeError") && error.http.is_none() && engine_state(&self.config().ollama_url, model).is_none() => Err(runtime(format!(
                "il motore dei modelli si è fermato mentre caricava {} (il registro è in Application Support/Earendel/engine.log)",
                label(model).unwrap_or(model)
            ))),
            other => other,
        }
    }

    /// `Path.home()`
    fn home(&self) -> PathBuf {
        earendel_host::resident_model::io::home()
    }

    fn ollama(&self, path: &str, body: &Val, method: &str) -> PyResult<()> {
        let req = Request {
            url: format!("{}{path}", self.config().ollama_url),
            method: Some(method.into()),
            data: Some(py::dumps(body, true, None).into_bytes()),
            headers: vec![("Content-Type".into(), "application/json".into())],
            timeout: Some(120.0),
        };
        let mut response = http::urlopen(&req)?;
        response.read_all()?;
        Ok(())
    }

    fn warm(&self, model: &str) -> PyResult<()> {
        self.resident().warm(model)
    }

    /// `resident.touch(model)`: one short known answer, or the reason there is none.
    fn touch(&self, model: &str) -> PyResult<String> {
        self.resident().touch(model)
    }

    fn loaded_names(&self) -> PyResult<Vec<Val>> {
        Ok(self.resident().loaded_names()?.iter().map(earendel_host::resident_model::io::value_to_val).collect())
    }

    fn dual_residency(&self) -> PyResult<bool> {
        self.resident().dual_residency()
    }

    /// The models are served by Earendel's embedded engine (llama.cpp), not Ollama: its
    /// `/api/version` names the engine. Unreachable or unreadable is "not embedded": the Ollama
    /// path then reports why, as before.
    fn embedded_engine(&self) -> PyResult<bool> {
        let data = http::urlopen(&Request::get(format!("{}/api/version", self.config().ollama_url), 10.0))
            .and_then(|mut r| r.read_all())
            .and_then(|b| pyjson::loads_bytes(&b));
        match data {
            Ok(d) => Ok(matches!(&d, Val::Dict(_)) && d.get("engine").is_some_and(|e| e.truthy())),
            Err(error) if error.is("Exception") => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// The embedded engine's memory plan has Light yield its room to Heavy (`GET /earendel/slots`,
    /// `light_yields`): Heavy routes and answers until both fit. Unreachable or unreadable is no.
    fn light_yields(&self) -> PyResult<bool> {
        let data = http::urlopen(&Request::get(format!("{}/earendel/slots", self.config().ollama_url), 10.0))
            .and_then(|mut r| r.read_all())
            .and_then(|b| pyjson::loads_bytes(&b));
        match data {
            Ok(d) => Ok(matches!(&d, Val::Dict(_)) && d.get("light_yields").is_some_and(|y| y.truthy())),
            Err(error) if error.is("Exception") => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// GB `model`'s level needs and the GB this Mac gives all models, when the first is larger
    /// (`GET /earendel/machine`: its `roles` and `budget_gb`); `None` when it fits or nobody says.
    fn never_fits(&self, model: &str) -> Option<(f64, f64)> {
        let role = match model {
            LIGHT => "light",
            MEDIUM => "medium",
            HEAVY => "heavy",
            _ => return None,
        };
        let data = http::urlopen(&Request::get(format!("{}/earendel/machine", self.config().ollama_url), 10.0))
            .and_then(|mut r| r.read_all())
            .and_then(|b| pyjson::loads_bytes(&b))
            .ok()?;
        let number = |v: Option<&Val>| v.and_then(py::as_f64);
        let budget = number(data.get("budget_gb"))?;
        let Some(Val::List(rows)) = data.get("roles") else { return None };
        let need = rows.iter().find(|r| r.get("role").is_some_and(|v| py_eq(v, &Val::Str(role.into())))).and_then(|r| number(r.get("gb")))?;
        (need > budget + 1e-9).then_some((need, budget))
    }

    /// Name the model that received the probe. Memory refusals keep their
    /// existing handling, as do older engines without this field.
    fn probe_not_loaded(&self, requested: &str, error: &PyExc) -> PyExc {
        let reason = ollama_reason(error);
        if let Some((_, 400 | 404 | 500, _, body)) = &error.http {
            if let Ok(data) = pyjson::loads_bytes(body) {
                if let Some(Val::Str(name)) = data.get("probe_model") {
                    return runtime(not_loaded(name, &reason));
                }
            }
        }
        if requested == LIGHT { self.light_not_loaded(&reason) }
        else { runtime(not_loaded(label(requested).unwrap_or(requested), &reason)) }
    }

    /// Why Light did not load, and the one thing to do: [`too_big`] when the engine's numbers say it
    /// can never fit this Mac, else [`not_loaded`].
    fn light_not_loaded(&self, reason: &str) -> PyExc {
        let light = label(LIGHT).unwrap_or(LIGHT);
        runtime(match self.never_fits(LIGHT) {
            Some((need, budget)) => too_big(light, need, budget),
            None if reason.contains("memoria") || reason.contains("memory") => self.memory_failure(not_loaded(light, reason)),
            None => not_loaded(light, reason),
        })
    }

    /// Ollama is the engine only when `EARENDEL_MODEL_ENGINE` says `ollama` (mac-setup.sh passes
    /// `earendel-engine selected`, whose rule is `settings::choose`); anything else is the embedded
    /// engine, whatever answers on the model port.
    fn ollama_chosen(&self) -> bool {
        std::env::var("EARENDEL_MODEL_ENGINE").is_ok_and(|v| v.trim() == "ollama")
    }

    /// Embedded startup checks Light on disk first. Once the planned model is installed,
    /// the engine can leave memory free until the first request.
    fn prepare_embedded(&self) -> PyResult<()> {
        // Progressive start (EAR-132): only Light must have finished downloading.
        self.pull(LIGHT)?;
        let models = self.installed()?;
        let present = |m: &str| current(m, &models);
        if !present(LIGHT) {
            return Err(runtime("Arc Light non è disponibile dopo il download. Premi Riprova."));
        }
        let (working, defer) = self.startup_plan();
        if defer && present(working) {
            // In one-model mode even a Light probe can load the planned model.
            self.report("ready", "La chat è pronta.", "Per lasciare libera la memoria, caricherò il modello alla prima richiesta.", Val::int(100));
            return Ok(());
        }
        if working != HEAVY {
            return self.prepare_level(working, &models);
        }
        let order: Vec<&str> = [HEAVY, LIGHT].into_iter().filter(|m| present(m)).collect();
        let mut heavy_error: Option<String> = None;
        let mut light_error = None;
        for model in &order {
            self.report("loading", &self.loading_line(model), "Lo carico e controllo che risponda a una domanda breve.", Val::Null);
            let outcome = self.ready(model);
            match outcome {
                Ok(()) => {}
                Err(error) if error.is("Exception") && *model == HEAVY => heavy_error = Some(ollama_reason(&error)),
                Err(error) if error.is("Exception") => light_error = Some(error),
                Err(error) => return Err(error),
            }
        }
        if let Some(error) = &light_error {
            let reason = ollama_reason(error);
            if memory_actor(error) != Some(working) {
                return Err(self.probe_not_loaded(LIGHT, error));
            }
            // The engine loads the largest level that fits in place of the planned one: startup
            // waits for it, never ends without a chat while some level fits.
            let level = self.wait_for_level(heavy_error.as_deref().unwrap_or(&reason))?;
            if level != HEAVY {
                let standing = named(label(level).unwrap_or(level), &self.title(level));
                let planned = named(label(HEAVY).unwrap_or(HEAVY), &self.title(HEAVY));
                let short = label(HEAVY).unwrap_or(HEAVY);
                self.report(
                    "ready",
                    &format!("{standing} pronto."),
                    &format!("{planned} non entra adesso nella memoria libera del Mac: rispondo con {standing}, il livello più grande che entra. {short} prende il suo posto da solo appena c'è spazio."),
                    Val::int(100),
                );
                return Ok(());
            }
        }
        let loaded = self.loaded_names()?;
        let has = |m: &str| loaded.iter().any(|u| py_eq(u, &Val::Str(m.into())));
        if !has(LIGHT) {
            // The engine's memory plan: with the Mac's memory short for both, Heavy stays and Light
            // yields its room (final27i: this step stopped the start although Heavy answered).
            if has(HEAVY) && self.light_yields()? {
                self.report(
                    "ready",
                    "Arc Heavy pronto.",
                    "La memoria del Mac adesso non basta per Arc Heavy e Arc Light insieme: Arc Heavy instrada e risponde, Arc Light torna da solo appena c'è spazio.",
                    Val::int(100),
                );
                return Ok(());
            }
            return Err(runtime("Arc Light si è caricato ma il motore non lo tiene in memoria. Premi Riprova."));
        }
        if present(HEAVY) && heavy_error.is_none() && has(HEAVY) {
            self.report("ready", "Arc Heavy e Arc Light pronti.", "Entrambi sono caricati in memoria con contesto da 262144 token.", Val::int(100));
        } else {
            // The engine's own reason, when it gave one (2026-11-24: «non è pronto» alone told the
            // person neither why nor that Heavy loads by itself once memory frees).
            let detail = match (present(HEAVY), heavy_error.as_deref().map(str::trim).filter(|r| !r.is_empty())) {
                (true, Some(reason)) => format!("Arc Heavy non è pronto in questo avvio: {}. Intanto rispondo con Arc Light.", reason.trim_end_matches('.')),
                (true, None) => "Arc Heavy non è pronto in questo avvio: rispondo con Arc Light.".to_string(),
                // 2026-11-26: on a Mac whose memory Heavy does not fit (32, 48 GB) the engine does not
                // download it; «risponderà appena pronto» was a promise nothing kept.
                (false, _) if self.skipped(HEAVY) => format!(
                    "{} non entra nella memoria di questo Mac e non lo scarico: rispondo con {}.",
                    named(label(HEAVY).unwrap_or(HEAVY), &self.title(HEAVY)),
                    named(label(LIGHT).unwrap_or(LIGHT), &self.title(LIGHT))
                ),
                (false, _) => "Gli altri modelli si scaricano in background: Arc Heavy risponderà appena pronto, intanto rispondo con Arc Light.".to_string(),
            };
            self.report("ready", "Arc Light pronto.", &detail, Val::int(100));
        }
        Ok(())
    }

    /// [`Prepare::prepare_embedded`] when the engine keeps `working` (Medium on 64 GB, Light on smaller
    /// Macs), not Heavy: that level and Light are warmed, never Heavy (the person's pick), and the window
    /// names the level and its model.
    fn prepare_level(&self, working: &'static str, models: &Models) -> PyResult<()> {
        let present = |m: &str| current(m, models);
        let named_of = |m: &'static str| named(label(m).unwrap_or(m), &self.title(m));
        let short = |m: &'static str| label(m).unwrap_or(m);
        let mut order: Vec<&'static str> = vec![working];
        if working != LIGHT {
            order.push(LIGHT);
        }
        order.retain(|m| present(m));
        let mut level_error: Option<String> = None;
        let mut light_error = None;
        for model in &order {
            self.report("loading", &self.loading_line(model), "Lo carico e controllo che risponda a una domanda breve.", Val::Null);
            match self.ready(model) {
                Ok(()) => {}
                Err(error) if error.is("Exception") && *model != LIGHT => level_error = Some(ollama_reason(&error)),
                Err(error) if error.is("Exception") => light_error = Some(error),
                Err(error) => return Err(error),
            }
        }
        if let Some(error) = &light_error {
            let reason = ollama_reason(error);
            if working == LIGHT || memory_actor(error) != Some(working) {
                return Err(self.probe_not_loaded(LIGHT, error));
            }
            let level = self.wait_for_level(level_error.as_deref().unwrap_or(&reason))?;
            if level != working {
                let standing = named_of(level);
                self.report(
                    "ready",
                    &format!("{standing} pronto."),
                    &format!("{} non entra adesso nella memoria libera del Mac: rispondo con {standing}, il livello più grande che entra. {} prende il suo posto da solo appena c'è spazio.", named_of(working), short(working)),
                    Val::int(100),
                );
                return Ok(());
            }
        }
        let loaded = self.loaded_names()?;
        let has = |m: &str| loaded.iter().any(|u| py_eq(u, &Val::Str(m.into())));
        if has(working) {
            let detail = if working == MEDIUM && !self.skipped(HEAVY) {
                format!("Rispondo con {}, il livello che entra nella memoria di questo Mac. {} è per i Mac con più memoria: lo uso quando lo scegli.", named_of(working), named_of(HEAVY))
            } else {
                format!("Rispondo con {}, il livello che entra nella memoria di questo Mac.", named_of(working))
            };
            self.report("ready", &format!("{} pronto.", named_of(working)), &detail, Val::int(100));
            return Ok(());
        }
        if !has(LIGHT) {
            return Err(runtime("Arc Light si è caricato ma il motore non lo tiene in memoria. Premi Riprova."));
        }
        let light = named_of(LIGHT);
        let detail = match (present(working), level_error.as_deref().map(str::trim).filter(|r| !r.is_empty())) {
            (true, Some(reason)) => format!("{} non è pronto in questo avvio: {}. Intanto rispondo con {light}.", named_of(working), reason.trim_end_matches('.')),
            (true, None) => format!("{} non entra adesso nella memoria libera del Mac: rispondo con {light}, il livello più grande che entra. {} prende il suo posto da solo appena c'è spazio.", named_of(working), short(working)),
            (false, _) => format!("{} si scarica in background: intanto rispondo con {light}, poi {} prende il suo posto da solo.", named_of(working), short(working)),
        };
        self.report("ready", &format!("{light} pronto."), &detail, Val::int(100));
        Ok(())
    }

    /// `heavy_model.ownership()`: the guard holds the lock until dropped.
    fn ownership(&self) -> PyResult<Box<dyn std::any::Any>> {
        let held: Ownership = self.heavy().ownership()?;
        Ok(Box::new(held))
    }

    /// A `downloading` line with the whole model's bytes ([`download_line`]).
    fn report_download(&self, model: &str, label: &str, title: &str, done: f64, total: f64, percent: Val) {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{}", download_line(model, label, title, done, total, percent));
        let _ = out.flush();
    }

    fn write_state(&self, phase: &str, detail: &str, percent: Val) -> PyResult<()> {
        let percent = earendel_host::resident_model::io::val_to_value(&percent);
        self.heavy().write_state(&phase.into(), &"".into(), &detail.into(), &percent)
    }

    fn download_metadata(&self) -> PyResult<Val> {
        Ok(earendel_host::resident_model::io::value_to_val(&self.heavy().download_metadata()?))
    }

    fn disk_location(&self) -> PyResult<PathBuf> {
        self.heavy().disk_location()
    }

    fn pull(&self, model: &str) -> PyResult<()> {
        default_pull(self, model)
    }

    /// `_pull(model)`
    fn pull_inner(&self, model: &str) -> PyResult<()> {
        let label = label(model).ok_or_else(|| PyExc::new("KeyError", py::repr_str(model)))?;
        let models = self.installed()?;
        if current(model, &models) {
            if model == HEAVY {
                self.write_state("installed", "", Val::Null)?;
            }
            self.report("downloaded", &format!("Download già completato: {label}."), "", Val::Null);
            return Ok(());
        }
        // Re-evaluate each model, including after a failed or interrupted installation.
        let mut needed: f64 = ((size(model).unwrap_or(0.0) + 5.0) * 1_000_000_000.0).trunc();
        let mut needed_int: Val = Val::Int((needed as i128).into());
        let mut location = self.home();
        if model == HEAVY {
            let metadata = self.download_metadata()?;
            let required = metadata.get("required_free_bytes").cloned().ok_or_else(|| PyExc::new("KeyError", "'required_free_bytes'"))?;
            let download = metadata.get("download_bytes").cloned().ok_or_else(|| PyExc::new("KeyError", "'download_bytes'"))?;
            needed = number(&required)?;
            needed_int = required;
            location = self.disk_location()?;
            self.report(
                "checking",
                "Dimensione verificata dal catalogo Ollama.",
                &format!(
                    "Download: {} GB; margine Earendel: 5 GB. Spazio libero richiesto: {} GB. I file già presenti vengono riutilizzati.",
                    py::fixed(number(&download)? / 1e9, 2),
                    py::fixed(needed / 1e9, 2)
                ),
                Val::Null,
            );
        }
        let free = self.disk_free(&location)?;
        let short = match &needed_int {
            Val::Int(n) => num_bigint::BigInt::from(free) < *n,
            _ => (free as f64) < needed,
        };
        if short {
            return Err(runtime(format!(
                "Spazio insufficiente per {label}: servono circa {} GB liberi, sul disco ne restano {}. Libera spazio e premi Riprova: i dati già scaricati vengono riutilizzati.",
                py::fixed(needed / 1e9, 0),
                py::fixed((free as f64 / 1e9).floor(), 0)
            )));
        }
        if model == HEAVY {
            self.write_state("downloading", "", Val::Null)?;
        }
        let source = source(model).unwrap_or(model);
        // The embedded engine lists a model still downloading as "pending": nothing to replace.
        let pending = models_get(&models, model).is_some_and(|f| py_eq(f, &Val::Str("pending".into())));
        if models_get(&models, model).is_some() && !pending {
            // Earendel-pinned name with incompatible MLX weights: replace, never keep both.
            self.report(
                "downloading",
                &format!("Sostituisco {label} con la versione compatibile…"),
                "I pesi MLX precedenti non sono affidabili su questo Mac.",
                Val::Null,
            );
            self.ollama("/api/delete", &py::dict(vec![("model", py::s(model))]), "DELETE")?;
        }
        // The model's title once per download: it is an HTTP call to the engine, not one per progress line.
        let title = self.title(model);
        self.report(
            "downloading",
            &format!("Scarico {}…", named(label, &title)),
            "La prima preparazione richiede Internet. Il tempo dipende dalla connessione.",
            Val::Null,
        );
        let req = Request {
            url: format!("{}/api/pull", self.config().ollama_url),
            method: None,
            data: Some(py::dumps(&py::dict(vec![("model", py::s(source)), ("stream", Val::Bool(true))]), true, None).into_bytes()),
            headers: vec![("Content-Type".into(), "application/json".into())],
            timeout: Some(120.0),
        };
        let mut success = false;
        let mut last = 0.0f64;
        let mut layers: Vec<(String, f64, f64)> = Vec::new();
        let mut response = http::urlopen(&req)?;
        loop {
            let line = response.readline()?;
            if line.is_empty() {
                break;
            }
            let event = pyjson::loads_bytes(&line)?;
            let Val::Dict(_) = event else {
                return Err(PyExc::new("AttributeError", format!("'{}' object has no attribute 'get'", earendel_host::resident_model::io::val_type(&event))));
            };
            if let Some(error) = event.get("error").filter(|e| e.truthy()) {
                return Err(runtime(format!("Download di {label} non riuscito: {}", py::str_of(error))));
            }
            if event.get("status").is_some_and(|s| py_eq(s, &Val::Str("success".into()))) {
                success = true;
            }
            let total = event.get("total").cloned().unwrap_or(Val::int(0));
            let completed = event.get("completed").cloned().unwrap_or(Val::int(0));
            let now = self.monotonic();
            if now - last >= 0.5 || success {
                let mut bytes = None;
                let (percent, detail) = if total.truthy() {
                    let (c, t) = progress_numbers(&completed, &total)?;
                    let digest = event.get("digest").and_then(|d| if let Val::Str(s) = d { Some(s.as_str()) } else { None });
                    let (done, all) = model_progress(&mut layers, digest, c, t);
                    bytes = Some((done, all));
                    (clamp_percent(100.0 * done / all), download_detail(label, done, all))
                } else if layers.is_empty() {
                    // The engine's first answer (`pulling manifest`): no size yet, nothing to verify.
                    (Val::Null, "Chiedo al registro l’elenco dei file…".to_string())
                } else {
                    (Val::Null, "Verifica e installazione dei file scaricati…".to_string())
                };
                if model == HEAVY {
                    self.write_state("downloading", &detail, percent.clone())?;
                }
                match bytes {
                    Some((done, all)) => self.report_download(model, label, &title, done, all, percent),
                    None => self.report("downloading", &format!("Scarico {}…", named(label, &title)), &detail, percent),
                }
                last = now;
            }
        }
        drop(response);
        if success && source != model {
            // Same blobs under the pinned name; the source tag is only an alias.
            self.ollama("/api/copy", &py::dict(vec![("source", py::s(source)), ("destination", py::s(model))]), "POST")?;
            self.ollama("/api/delete", &py::dict(vec![("model", py::s(source))]), "DELETE")?;
        }
        if !success || !current(model, &self.installed()?) {
            return Err(runtime(format!("Download di {label} incompleto. Premi Riprova per riprenderlo.")));
        }
        if model == HEAVY {
            self.write_state("installed", "", Val::Null)?;
        }
        self.report("downloaded", &format!("Download completato: {label}."), "", Val::Null);
        Ok(())
    }

    fn prepare(&self) -> PyResult<()> {
        if self.embedded_engine()? {
            return self.prepare_embedded();
        }
        for model in REQUIRED {
            self.pull(model)?;
        }
        self.replace_installed_heavy()?;
        let dual = self.dual_residency()?;
        let mut medium_error = false;
        // Light is last: if Ollama only has one usable slot, the default chat wins.
        let order: &[&str] = if dual { &[MEDIUM, LIGHT] } else { &[LIGHT] };
        for model in order {
            self.report(
                "loading",
                &self.loading_line(model),
                "I download sono terminati. Lo carico e controllo che risponda a una domanda breve.",
                Val::Null,
            );
            if let Err(error) = self.watched(model, || self.warm(model)) {
                if !error.is("Exception") {
                    return Err(error);
                }
                if *model == LIGHT {
                    return Err(runtime(format!("Arc Light non si è caricato: {}. Controlla Ollama e premi Riprova.", ollama_reason(&error))));
                }
                medium_error = true;
                continue;
            }
            // Loaded is not ready: one short known answer proves it generates (Hermes's rule).
            if let Err(error) = self.watched(model, || self.touch(model)) {
                if !error.is("Exception") {
                    return Err(error);
                }
                if *model == LIGHT {
                    return Err(runtime(format!(
                        "Arc Light si è caricato ma non risponde: {}. Controlla Ollama e premi Riprova.",
                        ollama_reason(&error)
                    )));
                }
                medium_error = true;
            }
        }
        // A preload answered by Ollama means the weights load on this Mac. Another Ollama client
        // (a bench, another app) may evict them a moment later; Ollama reloads Light on the first
        // reply, so that is ready, said as it is, not a failed startup (2026-10-24 21:35).
        let loaded = match self.loaded_names() {
            Ok(names) => names,
            Err(error) if error.is("Exception") => {
                return Err(runtime(format!(
                    "Ollama non risponde dopo aver caricato Arc Light: {}. Controlla Ollama e premi Riprova.",
                    ollama_reason(&error)
                )))
            }
            Err(error) => return Err(error),
        };
        let mut unique: Vec<Val> = Vec::new();
        for name in loaded {
            if matches!(name, Val::List(_) | Val::Dict(_)) {
                return Err(PyExc::new("TypeError", format!("unhashable type: '{}'", earendel_host::resident_model::io::val_type(&name))));
            }
            if !unique.iter().any(|u| py_eq(u, &name)) {
                unique.push(name);
            }
        }
        let has = |m: &str| unique.iter().any(|u| py_eq(u, &Val::Str(m.into())));
        if !has(LIGHT) {
            let mut names: Vec<String> = Vec::new();
            for name in &unique {
                match name {
                    Val::Str(t) => names.push(t.clone()),
                    other => {
                        return Err(PyExc::new(
                            "TypeError",
                            format!("'<' not supported between instances of '{}' and 'str'", earendel_host::resident_model::io::val_type(other)),
                        ))
                    }
                }
            }
            names.sort();
            let others: Vec<String> = names.iter().map(|n| label(n).map(str::to_string).unwrap_or_else(|| n.clone())).collect();
            let holder = if others.is_empty() {
                "poi Ollama lo ha tolto dalla memoria".to_string()
            } else {
                format!("ora Ollama tiene in memoria {} per un'altra richiesta", others.join(", "))
            };
            self.report(
                "ready",
                "Arc Light pronto. Arc Medium scaricato.",
                &format!("Light si è caricato correttamente, {holder}. Verrà ricaricato alla prima risposta: qualche secondo in più."),
                Val::int(100),
            );
        } else if dual && !medium_error && has(MEDIUM) {
            self.report("ready", "Arc Light e Arc Medium pronti.", "Entrambi sono scaricati e caricati in memoria.", Val::int(100));
        } else {
            self.report(
                "ready",
                "Arc Light pronto. Arc Medium scaricato.",
                if medium_error {
                    "Medium non è pronto in questo avvio. Verrà caricato quando lo scegli."
                } else {
                    "La memoria disponibile consente di tenere pronto Light. Medium verrà caricato quando lo scegli."
                },
                Val::int(100),
            );
        }
        Ok(())
    }

    /// Heavy is optional, but an installed build with the wrong weights is replaced at startup,
    /// as Light and Medium are. A failure never blocks startup: Light and Medium stay usable and
    /// "Scarica Arc Heavy" retries.
    fn replace_installed_heavy(&self) -> PyResult<()> {
        let outcome = (|| -> PyResult<()> {
            let models = self.installed()?;
            if models_get(&models, HEAVY).is_none() || current(HEAVY, &models) {
                return Ok(());
            }
            self.pull(HEAVY)
        })();
        match outcome {
            Ok(()) => Ok(()),
            Err(error) if error.is("Exception") => {
                self.report(
                    "checking",
                    "Arc Heavy non aggiornato in questo avvio.",
                    &format!("{} Light e Medium restano utilizzabili; riprova da Scarica Arc Heavy.", error.message),
                    Val::Null,
                );
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn main(&self, args: &[String]) -> i32 {
        let outcome = (|| -> PyResult<()> {
            // Pulls go through Ollama only when Ollama is the chosen engine, never because it is
            // the program answering on the model port (live 2026-11-02: the Ollama app pulled 6.5 GB).
            if !self.ollama_chosen() && !self.embedded_engine()? {
                return Err(runtime("Il motore integrato non risponde. Il registro è in Application Support/Earendel/engine.log. Premi Riprova."));
            }
            if args == ["heavy"] {
                self.pull(HEAVY)?;
                self.report("installed", "Arc Heavy scaricato.", "Aggiorno il menu dei modelli. Non lo carico in memoria.", Val::Null);
            } else if args == ["startup"] {
                self.prepare()?;
            } else {
                return Err(runtime("Uso: prepare_models.py startup|heavy"));
            }
            Ok(())
        })();
        match outcome {
            Ok(()) => 0,
            Err(error) if error.is("Exception") => {
                self.report("error", "Preparazione dei modelli interrotta.", &error.message, Val::Null);
                1
            }
            Err(error) => py::exit_with(&error),
        }
    }
}

/// `pull(model)`: Heavy under the cross-process ownership lock, its state file kept current.
pub fn default_pull<P: Prepare + ?Sized>(p: &P, model: &str) -> PyResult<()> {
    if model == HEAVY {
        let _held = p.ownership()?;
        p.write_state("checking", "", Val::Null)?;
        return match p.pull_inner(model) {
            Ok(()) => Ok(()),
            Err(error) if error.is("Exception") => {
                p.write_state("error", &error.message, Val::Null)?;
                Err(error)
            }
            Err(error) => Err(error),
        };
    }
    p.pull_inner(model)
}

/// The native module.
pub struct Native {
    pub config: Config,
    pub sys: SetupSystem,
    pub over: Overrides,
}

impl Native {
    pub fn from_env() -> PyResult<Native> {
        Ok(Native { config: Config::from_env()?, sys: SetupSystem, over: Overrides::none() })
    }
}

impl Prepare for Native {
    fn config(&self) -> &Config {
        &self.config
    }

    fn resident(&self) -> Resident<'_> {
        Resident { cfg: self.config.clone(), sys: &self.sys, over: &self.over }
    }
}

/// `python3 prepare_models.py startup|heavy`.
pub fn cli(args: &[String]) -> i32 {
    match Native::from_env() {
        Ok(native) => native.main(args),
        Err(error) => py::exit_with(&error),
    }
}

#[cfg(test)]
mod tests;
