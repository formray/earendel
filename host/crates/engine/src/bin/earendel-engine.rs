//! `earendel-engine`: Earendel's embedded model engine (see the crate docs).
//!
//! - `serve`: the Ollama-compatible API on 127.0.0.1 (from 11434 upward, recorded: earendel-address)
//!   and the supervised llama-server.
//! - `selected`: prints `ollama` or `embedded` (what `mac-setup.sh` starts).
//! - `models`: the pinned models and where each was found, as JSON.
//! - `preset`: the router preset this Mac would get.
//! - `verify`: full SHA-256 check of every file the engine would use.
//! - `version`: the bundled llama.cpp release.

use earendel_engine::catalog::{Catalog, Role};
use earendel_engine::facade::{Facade, FacadeConfig};
use earendel_engine::preset::{preset_ini, router_args, RouterConfig};
use earendel_engine::settings::{self, Settings};
use earendel_engine::slots::SlotCache;
use earendel_engine::store::{verify_file, Resolved, Store};
use earendel_engine::supervisor::{ProcessSpec, Supervisor};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static STOP: AtomicBool = AtomicBool::new(false);

/// How often the engine looks for the app it follows; it stops after two misses in a row, so within
/// about 2 s of Quit, a crash or Force Quit (was 5 s, 5-10 s).
const FOLLOW_EVERY: Duration = Duration::from_secs(1);
/// llama-server's TERM before KILL when the engine stops.
const STOP_GRACE: Duration = Duration::from_secs(3);
/// The whole stop (models, then the API's threads); the process exits after it in any case.
const STOP_LIMIT: Duration = Duration::from_secs(5);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

fn env_port(name: &str, default: u16) -> u16 {
    std::env::var(name).ok().and_then(|p| p.parse().ok()).unwrap_or(default)
}

fn settings_file() -> PathBuf {
    settings::support_dir().join(settings::FILE)
}

fn engine_dir() -> PathBuf {
    settings::support_dir().join("engine")
}

fn catalog(s: &Settings) -> Catalog {
    let mut c = own_catalog(s);
    // «Usa per» (role_files.rs): a level's own GGUF, checked again at each start; one that no longer
    // reads or fits leaves Arc's own model in place, and says so in the log.
    for (role, file) in &s.roles {
        let Some(e) = c.entries.iter_mut().find(|e| e.role == *role && !e.embedding) else { continue };
        let kv = e.kv_cache.clone().unwrap_or_else(|| "f16".into());
        let server = llama_server();
        let measure = |f: &earendel_engine::role_files::RoleFile, kv: &str, c: &[(u32, u32)]| earendel_engine::role_files::measure_with_server(&server, f, kv, c);
        let measured: Option<&earendel_engine::role_files::Measure> = if server.is_file() { Some(&measure) } else { None };
        // With one model or auto the file may take the whole budget; auto then decides by what fits.
        let one = s.memory_mode != earendel_engine::plan::MemoryMode::Two;
        // The budget with this Mac's `memory_reserve_gb`, as every other memory decision.
        let room = (memory_bytes() > 0).then(|| earendel_engine::role_files::room_gb_in(*role, models_budget(s), one));
        // The level's context setting (`ctx` in model-engine.json) bounds its file too.
        match earendel_engine::role_files::check_measured(file, &kv, e.ctx, room, measured) {
            Ok(checked) if memory_bytes() == 0 || earendel_engine::role_files::fits_in(*role, checked.gb, models_budget(s), one) => {
                earendel_engine::role_files::apply(e, file, &checked);
                log(&format!("{} uses {} ({}, {:.1} GB, ctx {})", e.name, file.gguf.display(), checked.architecture, checked.gb, checked.ctx));
            }
            Ok(checked) => log(&format!("{}: {} needs {:.1} GB, more than this Mac allows; Arc's own model stays", e.name, file.gguf.display(), checked.gb)),
            Err(why) => log(&format!("{}: {why}; Arc's own model stays", e.name)),
        }
    }
    c
}

/// Arc's own models with this Mac's settings (context, cache, slots, Light's memory lock), before
/// «Usa per». Heavy's slots are the memory plan's (docs/design/memory-plan.md), at most three.
fn own_catalog(s: &Settings) -> Catalog {
    // The most capable model that fits this Mac takes its level (catalog.rs `for_budget`).
    let mut c = Catalog::pinned().for_budget(models_budget(s));
    for e in &mut c.entries {
        if let Some(ctx) = s.ctx.get(&e.name) {
            e.ctx = *ctx;
        }
        e.kv_cache = s.kv_cache_for(&e.name, e.embedding);
        e.mlock = e.role == Role::Light && s.mlock_light;
        if e.role == Role::Heavy {
            e.slots = 3;
        }
    }
    let plan = earendel_engine::plan::Plan::new(models_budget(s), &c.entries);
    for e in &mut c.entries {
        let chosen = std::env::var("EARENDEL_ENGINE_SLOTS").ok().and_then(|v| earendel_engine::catalog::slots_from(&v, e.role));
        if !e.embedding {
            e.slots = chosen.unwrap_or_else(|| plan.slots_for(e.role).unwrap_or(1));
        }
    }
    c
}

/// GB every model loaded at once may take: the Mac less the reserve (`memory_reserve_gb`).
fn models_budget(s: &Settings) -> f64 {
    earendel_engine::plan::budget_within(memory_bytes(), metal_ceiling(), s.memory_reserve_gb)
}

/// What macOS declares the GPU may hold on this Mac (Metal's `recommendedMaxWorkingSetSize`), read once.
fn metal_ceiling() -> Option<u64> {
    static CEILING: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *CEILING.get_or_init(earendel_engine::metal::recommended_max_working_set_bytes)
}

/// The Mac's memory (`sysctl -n hw.memsize`); 0 when it cannot be read (then one slot each).
fn memory_bytes() -> u64 {
    std::process::Command::new("/usr/sbin/sysctl").args(["-n", "hw.memsize"]).output().ok()
        .and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

/// `EARENDEL_LLAMA_SERVER`, else `llama.cpp/llama-server` beside this binary (the app bundle).
fn llama_server() -> PathBuf {
    if let Ok(p) = std::env::var("EARENDEL_LLAMA_SERVER") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.parent().map(|d| d.join("llama.cpp/llama-server")).unwrap_or_default()
}

fn resolved(c: &Catalog, store: &Store, bad: &BTreeSet<PathBuf>) -> Vec<Resolved> {
    c.entries
        .iter()
        .filter_map(|e| store.resolve(e).ok())
        .filter(|r| !bad.contains(&r.model) && r.projector.as_ref().is_none_or(|p| !bad.contains(p)))
        .collect()
}

fn log(msg: &str) {
    eprintln!("[earendel-engine] {msg}");
}

/// Verified files, by path: (size, modification time) when the full SHA-256 matched.
fn verified_cache() -> PathBuf {
    engine_dir().join("verified.json")
}

fn file_key(p: &std::path::Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(format!("{}:{}", m.len(), t.as_nanos()))
}

/// Hashes every file once (cached by size and mtime); returns the ones that do not match.
/// `remove_corrupt`: the serving engine removes a mismatching file of its own store; the `verify`
/// subcommand only reports.
fn verify_all(models: &[Resolved], store: &Store, remove_corrupt: bool) -> BTreeSet<PathBuf> {
    let _ = std::fs::create_dir_all(engine_dir());
    verify_all_with(models, store, &verified_cache(), remove_corrupt)
}

/// [`verify_all`] with its cache at `cache_file`. A file in Earendel's own store that does not
/// match is removed, so the model reads as missing and is downloaded again (the facade's repairer,
/// [`after_verify`]); kept, it was dropped from the router but still offered as downloaded, and
/// never fetched again (audit 2026-11-29). One in Ollama's store is Ollama's: it is only left unused.
/// A Hugging Face level (the chat levels and their MTP heads, which have no manifest) is checked
/// against its pinned SHA-256 too; the marker its download wrote once the hash matched stands for
/// the check while the file is no newer than it, as the cache does for the others.
fn verify_all_with(models: &[Resolved], store: &Store, cache_file: &std::path::Path, remove_corrupt: bool) -> BTreeSet<PathBuf> {
    let mut cache: BTreeMap<String, Value> = std::fs::read(cache_file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut bad = BTreeSet::new();
    for r in models {
        let mut files: Vec<(PathBuf, String, earendel_engine::store::Origin)> = vec![];
        if let (Some(h), None) = (&r.entry.hf, &r.entry.file) {
            // A file on the external models folder is never removed here: only left unused (the person's disk).
            let origin = |p: &PathBuf| if store.is_external(p) { earendel_engine::store::Origin::File } else { earendel_engine::store::Origin::Own };
            files.push((r.model.clone(), h.sha256.clone(), origin(&r.model)));
            for part in &r.entry.parts {
                let path = store.hf_present(part).unwrap_or_else(|| part.path(&store.own));
                files.push((path.clone(), part.sha256.clone(), origin(&path)));
            }
            if let (Some(d), Some(p)) = (&r.entry.draft, &r.draft) {
                files.push((p.clone(), d.sha256.clone(), origin(p)));
            }
            files.retain(|(path, hex, _)| !marker_vouches(path, hex));
        } else {
            let Ok((bytes, _)) = store.manifest(&r.entry) else { continue };
            let Ok(layers) = earendel_engine::store::parse_manifest(&bytes) else { continue };
            for l in layers.iter().filter(|l| l.kind() == "model" || l.kind() == "projector") {
                if let Ok((path, origin)) = store.blob(&l.hex, Some(l.size)) {
                    files.push((path, l.hex.clone(), origin));
                }
            }
        }
        for (path, hex, origin) in files {
            let key = path.display().to_string();
            let stamp = file_key(&path);
            if stamp.is_some() && cache.get(&key).and_then(Value::as_str) == stamp.as_deref() {
                continue;
            }
            match verify_file(&path, &hex) {
                Ok(true) => {
                    if let Some(s) = stamp {
                        cache.insert(key, json!(s));
                    }
                }
                Ok(false) => {
                    cache.remove(&key);
                    if remove_corrupt && origin == earendel_engine::store::Origin::Own {
                        match std::fs::remove_file(&path) {
                            Ok(()) => {
                                // A level's marker goes with it: it vouched for bytes no longer there.
                                let _ = std::fs::remove_file(path.with_extension("gguf.sha256"));
                                log(&format!("{} does not match sha256:{hex}: removed, {} is downloaded again", path.display(), r.entry.name));
                            }
                            Err(e) => log(&format!("{} does not match sha256:{hex}: not used (could not remove it: {e})", path.display())),
                        }
                    } else {
                        log(&format!("{} does not match sha256:{hex}: not used", path.display()));
                    }
                    bad.insert(path);
                }
                Err(e) => log(&format!("could not verify {}: {e}", path.display())),
            }
        }
    }
    let _ = std::fs::write(cache_file, serde_json::to_vec_pretty(&cache).unwrap_or_default());
    bad
}

/// The marker a level's download wrote once its SHA-256 matched (`<file>.gguf.sha256`, hash first)
/// still stands for `path`: it names `hex` and the file was not written after it.
fn marker_vouches(path: &std::path::Path, hex: &str) -> bool {
    let marker = path.with_extension("gguf.sha256");
    let names = std::fs::read_to_string(&marker).is_ok_and(|s| s.split_whitespace().next() == Some(hex));
    let modified = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    names && matches!((modified(path), modified(&marker)), (Some(f), Some(m)) if f <= m)
}

/// After the start's check (`found`: the files that did not match): a model whose file was removed
/// is downloaded again now, in this run, its row saying why (`repair`, the facade's
/// [`Facade::repairer`]; audit 2026-11-29 #8: it read as failed and waited for Riprova or the next
/// start). Returns the files to keep out of the router: only those still on disk (Ollama's, or one
/// that could not be removed). A removed path kept there would keep the repaired model, which comes
/// back at the same path, out of the preset until the next start.
fn after_verify(models: &[Resolved], found: &BTreeSet<PathBuf>, repair: &dyn Fn(&str, &str)) -> BTreeSet<PathBuf> {
    for r in models {
        let removed = [Some(&r.model), r.projector.as_ref(), r.draft.as_ref()].into_iter().flatten().any(|p| found.contains(p) && !p.exists());
        if removed {
            repair(&r.entry.name, &earendel_i18n::trf!(
                "il file di {} sul disco non corrispondeva al checksum sha256 fissato: l'ho rimosso e lo scarico di nuovo",
                r.entry.name
            ));
        }
    }
    found.iter().filter(|p| p.exists()).cloned().collect()
}

fn write_preset(path: &std::path::Path, models: &[Resolved]) -> std::io::Result<()> {
    std::fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension("ini.tmp");
    std::fs::write(&tmp, preset_ini(models))?;
    std::fs::rename(&tmp, path)
}

/// The port where another `earendel-engine` already serves for this support folder, if any: the
/// recorded one, answering `/api/version` as the engine does (Ollama gives no "engine").
fn engine_already_serving() -> Option<u16> {
    let port = earendel_address::recorded_in(&settings::support_dir())?;
    let body = earendel_engine::http::call(port, "GET", "/api/version", None, Some(Duration::from_secs(2))).and_then(|r| r.read_all()).ok()?;
    serde_json::from_slice::<Value>(&body).ok()?.get("engine").is_some().then_some(port)
}

// Keep the private router port away from both neighbours and our own public API until launch.
fn reserve_router_port(preferred: u16) -> std::io::Result<std::net::TcpListener> {
    match earendel_address::bind_from(preferred, 1) {
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => std::net::TcpListener::bind(("127.0.0.1", 0)),
        result => result,
    }
}

fn serve() -> i32 {
    // Impostazioni › Generale › Lingua: the engine's notes (cloud, memory, fallback) in the app's language.
    earendel_i18n::install();
    // One engine per Mac: with the default port taken a second one would bind the next port and load
    // the same models again beside the first.
    if let Some(port) = engine_already_serving() {
        log(&format!("earendel-engine already serves on 127.0.0.1:{port}; this one stops. Callers use that one (Application Support/Earendel/{}).", earendel_address::FILE));
        return 2;
    }
    let s = Settings::read(&settings_file());
    let c = catalog(&s);
    let store = Store::default_paths();
    let dir = engine_dir();
    let preset = dir.join("models.ini");
    let preferred = env_port("EARENDEL_ENGINE_ROUTER_PORT", earendel_engine::ROUTER_PORT);
    let reservation = match reserve_router_port(preferred) {
        Ok(port) => port,
        Err(error) => {
            log(&format!("cannot reserve a port for llama-server: {error}"));
            return 1;
        }
    };
    let router_port = reservation.local_addr().expect("bound router socket").port();
    let bad = Arc::new(Mutex::new(BTreeSet::<PathBuf>::new()));
    let program = llama_server();
    if !program.is_file() {
        log(&format!("llama-server not found at {}", program.display()));
        return 1;
    }
    let models = resolved(&c, &store, &bad.lock().unwrap());
    for e in &c.entries {
        match store.resolve(e) {
            Ok(r) => log(&format!("{} ({}): {} from {}", e.name, e.role.as_str(), r.model.display(), r.origin.as_str())),
            Err(why) => log(&format!("{} ({}): {why}", e.name, e.role.as_str())),
        }
    }
    if let Err(e) = write_preset(&preset, &models) {
        log(&format!("cannot write {}: {e}", preset.display()));
        return 1;
    }
    let models_max = s.models_max();
    let margin = s.memory_margin_mib.unwrap_or(2048);
    let keep_default = s.keep_alive_default();

    // The API first: the first free port from EARENDEL_ENGINE_PORT (default 11434) upward, so a Mac
    // where Ollama holds 11434 serves on the next one; only with every port taken does it stop,
    // before starting llama-server.
    let mut cfg = FacadeConfig::new(c.clone(), store.clone(), router_port);
    // A chat's cache saved when needed (another chat takes its slot, an unload, ten idle minutes):
    // 6 GiB at most, prompts of 4096 tokens or more.
    let slot_dir = dir.join("slots");
    cfg.slots = Some(Arc::new(SlotCache::new(slot_dir.clone(), 6 << 30, 4096)));
    let first_port = env_port(earendel_address::PORT_ENV, earendel_address::DEFAULT_PORT);
    cfg.listen_port = first_port;
    cfg.keep_alive_default = keep_default;
    // One budget for every model loaded at the same time (Light and Heavy kept side by side).
    cfg.memory_budget_gb = Some(memory_bytes()).filter(|b| *b > 0).map(|_| models_budget(&s));
    match metal_ceiling() {
        Some(b) => log(&format!("memory ceiling: macOS declares {:.2} GB for the GPU (Metal recommendedMaxWorkingSetSize); the models may take {:.2} GB, that less the router's 2 GiB margin", b as f64 / 1e9, models_budget(&s))),
        None => log(&format!("memory ceiling: Metal's figure could not be read; the models may take {:.2} GB by the fixture share of the Mac's memory", models_budget(&s))),
    }
    // Which costs are estimates (coordinator, 2026-12-11: a model with no measure uses its estimate and says so).
    for e in catalog(&s).entries.iter().chain(earendel_engine::catalog::Catalog::pinned().alternatives.iter()) {
        for (part, c) in [("projector", &e.projector_cost), ("MTP head", &e.head_cost)] {
            if let Some(c) = c.as_ref().filter(|c| !c.measured) {
                log(&format!("memory cost: {}'s {part} counted at {:.2} GB, not measured ({})", e.title(), c.gb, c.source));
            }
        }
    }
    log(&format!("memory plan: {:.1} GB for the models, resident {}", models_budget(&s), earendel_engine::plan::Plan::with_mode(models_budget(&s), &c.entries, s.memory_mode.one_model(models_budget(&s), &c.entries)).resident.iter().map(|r| format!("{} ({} slot{}, {:.1} GB)", r.id, r.slots, if r.slots == 1 { "" } else { "s" }, r.gb)).collect::<Vec<_>>().join(", ")));
    cfg.memory_bytes = Some(memory_bytes()).filter(|b| *b > 0);
    cfg.one_model = s.memory_mode.one_model(models_budget(&s), &c.entries);
    log(&format!("memory mode: {} ({})", s.memory_mode.as_str(), if cfg.one_model { "one model: no Light, the classifier is the loaded level" } else { "two models: Light beside the level" }));
    cfg.settings_file = Some(settings_file());
    // «Usa per» and a file's inspection measured by llama-server itself (role_files.rs).
    let server = llama_server();
    if server.is_file() {
        cfg.measure = Some(Arc::new(move |f: &earendel_engine::role_files::RoleFile, kv: &str, c: &[(u32, u32)]| earendel_engine::role_files::measure_with_server(&server, f, kv, c)));
    }
    // A private preview borrows the installed files. Even on restart with a
    // missing settings file, neither the downloader nor automatic repair owns them.
    let shared_weights = earendel_host::connectors::keychain::preview();
    if shared_weights {
        cfg.read_only_models = true;
        // The preview shell and its helpers use a dedicated port. Never
        // serve on a neighbour while they wait on the occupied one.
        cfg.listen_tries = 1;
    }
    if shared_weights || !s.allow_pull {
        cfg.registry = String::new();
    } else {
        // Progressive start (EAR-132): startup waits only for Light; the rest downloads here in
        // the background, the level the plan keeps for work first, and it is loaded as soon as it is
        // on disk. A model larger than this Mac's budget is not downloaded (plan::download_order).
        let by_role = |r: Role| c.entries.iter().find(|e| e.role == r).map(|e| e.name.clone());
        let (budget, one) = (models_budget(&s), s.memory_mode.one_model(models_budget(&s), &c.entries));
        cfg.background = earendel_engine::plan::download_order(budget, &c.entries, one);
        let working = earendel_engine::plan::Plan::with_mode(budget, &c.entries, one).working_level().unwrap_or(Role::Heavy);
        cfg.warm_after_download = by_role(working).into_iter().collect();
    }
    let status_slot: Arc<Mutex<Option<Arc<Supervisor>>>> = Arc::new(Mutex::new(None));
    let slot = status_slot.clone();
    cfg.status = Some(Arc::new(move || match slot.lock().unwrap().as_ref() {
        Some(sup) => {
            let st = sup.status();
            json!({"state": format!("{:?}", st.state), "pid": st.pid, "restarts": st.restarts, "last_exit": st.last_exit})
        }
        None => Value::Null,
    }));
    // After a pull, a failed verification or a change of Heavy's slots before its load, the preset
    // is rewritten and the router reloads it.
    let slots_now: Arc<Mutex<BTreeMap<String, u32>>> = Arc::new(Mutex::new(BTreeMap::new()));
    // A smaller window chosen before a load (window, ubatch measured there), when the planned one does not fit.
    let window_now: Arc<Mutex<BTreeMap<String, (u32, Option<u32>)>>> = Arc::new(Mutex::new(BTreeMap::new()));
    let on_cpu_now: Arc<Mutex<BTreeMap<String, bool>>> = Arc::new(Mutex::new(BTreeMap::new()));
    // Models whose locked load failed: written without the lock from then on.
    let unlocked: Arc<Mutex<BTreeSet<String>>> = Arc::new(Mutex::new(BTreeSet::new()));
    // The catalog as «Usa per» left it (the facade's `on_catalog`), which the preset follows.
    let live = Arc::new(Mutex::new(c.clone()));
    let (rc, rs, rb, rp, rn, ro, ru, rw) = (live.clone(), store.clone(), bad.clone(), preset.clone(), slots_now.clone(), on_cpu_now.clone(), unlocked.clone(), window_now.clone());
    let refresh: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let mut c = rc.lock().unwrap().clone();
        for e in &mut c.entries {
            if let Some(n) = rn.lock().unwrap().get(&e.router_id()) {
                e.slots = *n;
            }
            if let Some((ctx, ubatch)) = rw.lock().unwrap().get(&e.router_id()) {
                e.ctx = *ctx;
                e.ubatch = *ubatch;
            }
            if let Some(cpu) = ro.lock().unwrap().get(&e.router_id()) {
                e.on_cpu = *cpu;
            }
            if ru.lock().unwrap().contains(&e.router_id()) {
                e.mlock = false;
            }
        }
        let models = resolved(&c, &rs, &rb.lock().unwrap());
        if write_preset(&rp, &models).is_ok() {
            let _ = earendel_engine::http::call(router_port, "GET", "/models?reload=1", None, Some(Duration::from_secs(30))).and_then(|r| r.read_all());
        }
    });
    cfg.on_models_changed = Some(refresh.clone());
    cfg.catalog_base = Some(own_catalog(&s));
    let (lc, lr) = (live.clone(), refresh.clone());
    cfg.on_catalog = Some(Arc::new(move |now: &Catalog| {
        *lc.lock().unwrap() = now.clone();
        lr();
    }));
    cfg.available_memory = Some(Arc::new(earendel_engine::memory::available_gb));
    cfg.macos_available = Some(Arc::new(earendel_engine::memory::macos_available_gb));
    cfg.reclaimable_memory = Some(Arc::new(earendel_engine::memory::reclaimable_gb));
    cfg.pressure = Some(Arc::new(earendel_engine::memory::pressure_level));
    cfg.swap = Some(Arc::new(earendel_engine::memory::swap_gb));
    let (sn, sr) = (slots_now.clone(), refresh.clone());
    cfg.on_slots = Some(Arc::new(move |id: &str, n: u32| {
        sn.lock().unwrap().insert(id.to_string(), n);
        sr();
    }));
    let (wn, wr) = (window_now.clone(), refresh.clone());
    cfg.on_window = Some(Arc::new(move |id: &str, window: Option<(u32, Option<u32>)>| {
        match window {
            Some(w) => wn.lock().unwrap().insert(id.to_string(), w),
            None => wn.lock().unwrap().remove(id),
        };
        wr();
    }));
    let (un, ur) = (unlocked.clone(), refresh.clone());
    cfg.on_mlock_failed = Some(Arc::new(move |id: &str| {
        un.lock().unwrap().insert(id.to_string());
        ur();
    }));
    let (pn, pr) = (on_cpu_now.clone(), refresh.clone());
    cfg.on_placement = Some(Arc::new(move |id: &str, cpu: bool| {
        pn.lock().unwrap().insert(id.to_string(), cpu);
        pr();
    }));
    // The cloud gate: off until the person turns it on; keys in the login Keychain.
    cfg.cloud = match earendel_engine::cloud::Cloud::open(&settings::support_dir()) {
        Ok(c) => Some(Arc::new(c)),
        Err(e) => {
            eprintln!("[earendel-engine] cloud gate unavailable (admin token not made: {e}); cloud names answer locally");
            None
        }
    };
    // Dictation and voice conversation: the servers bundled in `voice/` beside this binary.
    let voice_dir = std::env::var("EARENDEL_VOICE_DIR").ok().filter(|p| !p.is_empty()).map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("voice"))));
    // The voice's weights may not be inside the app (bundle-voice.sh with EARENDEL_VOICE_WEIGHTS=download):
    // they are fetched after the first chat, right after Light, and the voice says how far meanwhile.
    let progress = cfg.downloads.clone();
    let percent: Arc<dyn Fn(&str) -> Option<f64> + Send + Sync> = Arc::new(move |id: &str| progress.get(id).and_then(|p| p.percent()));
    let voice = voice_dir.and_then(|d| earendel_engine::voice::from_manifest_in(&d, dir.join("voice-work"), &dir, &settings::support_dir(), Some(percent)));
    if let Some(v) = &voice {
        cfg.pieces = v.pieces.clone();
        for p in &v.pieces {
            log(&format!("{}: {}", p.title(), match p.located(&settings::support_dir()) {
                Some(at) => format!("used from {}", at.display()),
                None if p.wanted(&settings::support_dir()) => "not on this Mac yet: downloaded in the background after the working model".to_string(),
                None => "not on this Mac: downloaded once the person chooses the voice".to_string(),
            }));
        }
    }
    cfg.voice = voice.map(|v| Arc::new(earendel_engine::voice::Voice::new(v)));
    // Stopped with the models at Quit: an exit that cannot wait for the API's threads drops nothing.
    let voice_at_stop = cfg.voice.clone();
    // The package mirror (not in the app: the notary refuses its unsigned binaries), right after Light:
    // the Python wheels (pandas, pytest in minutes), then npm, then the crates, then the voice.
    let support = settings::support_dir();
    // Node.js for a Mac that has none (a Node job did not start there), right after the wheels; a
    // Mac with its own Node keeps it and fetches nothing. With downloads off it is not listed, and a
    // status left by an earlier start is cleared (the chat then names nodejs.org).
    let node = earendel_engine::mirror::node_for_this_mac(&support, !cfg.background.is_empty(), earendel_engine::mirror::node_on_mac());
    // Rust likewise for a Mac without it (about 205 MB, after the crates): a Rust job then starts
    // wherever Apple's command line tools are installed, which only the person can do.
    let rust = earendel_engine::mirror::rust_for_this_mac(&support, !cfg.background.is_empty(), earendel_engine::mirror::rust_on_mac());
    // Only the fenced terminal levels use it (Piece::wanted): at the open level, the default, nothing
    // of it is queued, shown or fetched; turning Protected or Ask on in Settings starts it.
    let mirror: Vec<earendel_engine::pieces::Piece> = [earendel_engine::mirror::python_piece(), node, earendel_engine::mirror::npm_piece(), earendel_engine::mirror::cargo_piece(), rust].into_iter().flatten().collect();
    for (i, p) in mirror.into_iter().enumerate() {
        let eco = earendel_engine::mirror::ecosystem(&p.id).unwrap_or("");
        if p.verified(&support) {
            log(&format!("{}: in place", p.title()));
            let _ = earendel_engine::mirror::finished(&support, &p);
        } else if p.missing(&support) && p.wanted(&support) {
            log(&format!("{}: not on this Mac yet: downloaded in the background after the working model", p.title()));
            let _ = earendel_engine::mirror::set_status(&support, eco, "queued", 0.0);
        } else if p.missing(&support) {
            // An earlier start's «queued» or «downloading» would read as still coming.
            let _ = earendel_engine::mirror::clear_status(&support, eco);
        }
        cfg.pieces.insert(i, p);
    }
    // Light, then the working model at once; the pieces the person wants after it, never before.
    if !cfg.background.is_empty() {
        let working = cfg.warm_after_download.first().cloned();
        let ids: Vec<String> = cfg.pieces.iter().map(|p| p.id.clone()).collect();
        cfg.background = earendel_engine::downloads::background_order(&cfg.background, working.as_deref(), &ids);
        let shown: Vec<&str> = cfg.background.iter().map(String::as_str).filter(|n| cfg.pieces.iter().find(|p| p.id == *n).is_none_or(|p| p.wanted(&support))).collect();
        log(&format!("downloads in the background, in this order: {}", shown.join(", ")));
    }
    let facade = match Facade::start(cfg) {
        Ok(f) => f,
        Err(e) => {
            log(&format!("cannot serve Ollama's API on 127.0.0.1 from port {first_port}: {e}. Quit a program that holds these ports (lsof -nP -iTCP -sTCP:LISTEN lists them) and start Earendel again."));
            return 2;
        }
    };
    // Where every caller finds the engine (earendel-address): recorded before anything else starts.
    let record_dir = settings::support_dir();
    if let Err(e) = earendel_address::record_in(&record_dir, facade.port()) {
        log(&format!("cannot record the engine's port {} in {}: {e}. Callers could not find the engine; free space or permissions there, then start Earendel again.", facade.port(), record_dir.join(earendel_address::FILE).display()));
        return 2;
    }
    // llama-server runs under `earendel-engine guard`, in the router's process group: an engine killed
    // outright (SIGKILL, an abort) can stop nothing, so the guard stops the group once it is gone.
    let guard = std::env::current_exe().unwrap_or_default();
    let mut spec = ProcessSpec::new(guard, router_port, dir.join("llama-server.log"), dir.join("llama-server.pid"));
    spec.args = vec!["guard".into(), std::process::id().to_string(), "--".into(), program.display().to_string()];
    spec.args.extend(router_args(&RouterConfig { port: router_port, preset: preset.clone(), models_max, memory_margin_mib: margin, slot_save_path: Some(slot_dir) }));
    spec.env = vec![("LLAMA_CACHE".into(), dir.join("cache").display().to_string())];
    // The processes the engine starts are told its port.
    spec.env.push((earendel_address::PORT_ENV.into(), facade.port().to_string()));
    spec.env.extend(earendel_engine::slots::debug_env(&|k| std::env::var(k).ok()));
    // TERM, then KILL after this: llama-server ends within a second when idle (log 2026-11-28); one
    // that does not must not keep tens of GB after Quit (release notes: everything stops in about 10 s).
    spec.stop_timeout = STOP_GRACE;
    drop(reservation);
    let sup = Arc::new(Supervisor::start(spec));
    *status_slot.lock().unwrap() = Some(sup.clone());
    log(&format!("serving Ollama's API on 127.0.0.1:{}, llama.cpp {} router on {router_port}", facade.port(), earendel_engine::LLAMA_CPP_RELEASE));

    // EARENDEL_ENGINE_VERIFY=0 skips the one-time full hash (smoke runs that must not load the disk).
    let verify = std::env::var("EARENDEL_ENGINE_VERIFY").map(|v| v != "0").unwrap_or(true);
    let (vs, vb, vr, repair) = (store.clone(), bad.clone(), refresh.clone(), facade.repairer());
    std::thread::spawn(move || {
        if !verify {
            return;
        }
        let found = verify_all(&models, &vs, !shared_weights);
        let kept_out = after_verify(&models, &found, &*repair);
        if !found.is_empty() {
            vb.lock().unwrap().extend(kept_out);
            vr();
        }
    });

    unsafe {
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGHUP, on_signal as *const () as libc::sighandler_t);
    }
    // Started by the app (mac-setup sets EARENDEL_ENGINE_FOLLOW=Earendel): stop when it is gone.
    let follow = std::env::var("EARENDEL_ENGINE_FOLLOW").ok().filter(|n| !n.is_empty());
    let mut watch = earendel_engine::downloads::AppWatch::new(2);
    let mut since_check = Duration::ZERO;
    while !STOP.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(200));
        since_check += Duration::from_millis(200);
        if let Some(app) = &follow {
            if since_check >= FOLLOW_EVERY {
                since_check = Duration::ZERO;
                if watch.observe(earendel_engine::downloads::app_running(app)) {
                    log(&format!("{app} is no longer running"));
                    break;
                }
            }
        }
    }
    log("stopping");
    *status_slot.lock().unwrap() = None;
    let router = sup.status().pid;
    // llama-server (and the voice servers) first, then the API's threads, within STOP_LIMIT: a
    // thread inside a load or a download never keeps the engine (and the models' memory) alive
    // after the app quit (2026-11-28: 20 s for the threads plus 15 s of grace kept them 25-35 s).
    let models_done = Arc::new(AtomicBool::new(false));
    let done = models_done.clone();
    let models = move || {
        if let Some(v) = &voice_at_stop {
            v.stop_all();
        }
        match Arc::try_unwrap(sup) {
            Ok(sup) => sup.stop(),
            Err(_) => log("supervisor still referenced; it stops at exit"),
        }
        done.store(true, Ordering::SeqCst);
    };
    if !earendel_engine::supervisor::shut_down(models, move || facade.stop(), STOP_LIMIT) {
        log(&format!("the stop did not end within {} s (a load or a download was waiting): exiting anyway", STOP_LIMIT.as_secs()));
    }
    // The router not yet reaped (so its pid is still its own): KILL its whole group, its model
    // servers with it, before exiting.
    if let Some(pid) = router.filter(|_| !models_done.load(Ordering::SeqCst)) {
        unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        log("llama-server killed at exit");
    }
    log("stopped");
    0
}

/// `earendel-engine guard <engine-pid> -- <program> <args…>`: runs `program` (llama-server) as its
/// child in the guard's own process group (the supervisor makes it lead one) and ends with it. Once
/// the engine is no longer its parent (killed outright, crashed), it stops the whole group: llama-server
/// and the model servers it started, TERM then KILL after [`STOP_GRACE`] (2026-11-29: a router whose
/// engine was SIGKILLed kept tens of GB until the next start). A TERM to the group from the engine's
/// own stop ends the guard at once, as before.
fn guard(args: &[String]) -> i32 {
    let (Some(parent), Some(at)) = (args.first().and_then(|p| p.parse::<i32>().ok()), args.iter().position(|a| a == "--")) else {
        eprintln!("usage: earendel-engine guard <engine-pid> -- <program> [args…]");
        return 2;
    };
    let Some(program) = args.get(at + 1) else { return 2 };
    let mut child = match std::process::Command::new(program).args(&args[at + 2..]).spawn() {
        Ok(c) => c,
        Err(e) => {
            log(&format!("guard: cannot start {program}: {e}"));
            return 1;
        }
    };
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return status.code().unwrap_or(1);
        }
        if unsafe { libc::getppid() } != parent {
            log("the engine is gone: stopping llama-server and its model servers");
            unsafe {
                libc::signal(libc::SIGTERM, libc::SIG_IGN);
                libc::kill(0, libc::SIGTERM);
            }
            let t = std::time::Instant::now();
            while t.elapsed() < STOP_GRACE && !matches!(child.try_wait(), Ok(Some(_))) {
                std::thread::sleep(Duration::from_millis(100));
            }
            // Whatever is left in the group, this guard with it.
            unsafe { libc::kill(0, libc::SIGKILL) };
            return 1;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[path = "earendel-engine/preview.rs"]
mod preview;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // Only the engine server needs the account's login keychain. Keep the
    // app, host, WebKit and the engine's own support directory in the
    // isolated profile. Set HOME once, before starting any engine thread.
    if args.get(1).map(String::as_str) == Some("serve") && earendel_host::connectors::keychain::preview() {
        let home = PathBuf::from(std::env::var_os("HOME").expect("preview home"));
        let support = PathBuf::from(std::env::var_os("EARENDEL_SUPPORT_DIR").expect("preview support"));
        let account = preview::account(&home, &support).expect("engine requires the isolated preview profile");
        std::env::set_var("HOME", account);
        assert_eq!(settings::support_dir(), support);
        assert_eq!(earendel_address::support_dir(), support);
        #[cfg(target_os = "macos")]
        eprintln!("[earendel-engine] preview: default Keychain available = {}",
            security_framework::os::macos::keychain::SecKeychain::default().is_ok());
    }
    let code = match args.get(1).map(String::as_str) {
        Some("guard") => guard(&args[2..]),
        Some("serve") => serve(),
        Some("selected") => {
            println!("{}", settings::choose(&settings_file(), std::env::var("EARENDEL_MODEL_ENGINE").ok().as_deref()).as_str());
            0
        }
        Some("models") => {
            let c = catalog(&Settings::read(&settings_file()));
            let store = Store::default_paths();
            let list: Vec<Value> = c
                .entries
                .iter()
                .map(|e| match store.resolve(e) {
                    Ok(r) => {
                        // Weights plus the KV cache at this context and type: the footprint before
                        // compute buffers, which the router measures when it loads the model.
                        let kv_type = e.kv_cache.clone().unwrap_or_else(|| "f16".into());
                        let kv = earendel_engine::gguf::metadata(&r.model).ok().and_then(|m| earendel_engine::gguf::kv_bytes(&m, e.ctx, &kv_type));
                        json!({"name": e.name, "role": e.role.as_str(), "ctx": e.ctx, "origin": r.origin.as_str(), "model": r.model, "projector": r.projector, "bytes": r.size, "kv_type": kv_type, "kv_bytes": kv})
                    }
                    Err(why) => json!({"name": e.name, "role": e.role.as_str(), "missing": why}),
                })
                .collect();
            println!("{}", serde_json::to_string_pretty(&list).unwrap());
            0
        }
        Some("preset") => {
            let c = catalog(&Settings::read(&settings_file()));
            print!("{}", preset_ini(&resolved(&c, &Store::default_paths(), &BTreeSet::new())));
            0
        }
        Some("verify") => {
            let c = catalog(&Settings::read(&settings_file()));
            let store = Store::default_paths();
            let models = resolved(&c, &store, &BTreeSet::new());
            let _ = std::fs::remove_file(verified_cache());
            let bad = verify_all(&models, &store, false);
            for r in &models {
                println!("{}: {}", r.entry.name, if bad.contains(&r.model) { "MISMATCH" } else { "ok" });
            }
            i32::from(!bad.is_empty())
        }
        // mac-setup.sh before any download: «ok»; «tight <GB Light needs with the margin> <GB macOS has
        // free now> [<GB used> <competing model server>]» when Light fits this Mac but not what is free now; «small <GiB this Mac has>
        // <GiB of the smallest Mac sold that fits>» and exit 1 when Arc Light can never load here
        // (plan::mac_check). Light is the one this Mac would load: the catalog with the person's
        // «Usa per» file and the level the budget picks, as `serve` builds it. Unknown memory: «ok».
        Some("fits") => {
            let s = Settings::read(&settings_file());
            let bytes = memory_bytes();
            let free = match (earendel_engine::memory::available_gb(), earendel_engine::memory::macos_available_gb()) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            let check = earendel_engine::plan::mac_fits_within(bytes, metal_ceiling(), s.memory_reserve_gb, &catalog(&s).entries)
                .filter(|_| bytes > 0)
                .map(|fit| earendel_engine::plan::mac_check(&fit, s.memory_reserve_gb, free));
            match check {
                Some(earendel_engine::plan::MacCheck::Small { smallest_mac_gib }) => {
                    println!("small {} {smallest_mac_gib}", (bytes as f64 / 1_073_741_824.0).round());
                    1
                }
                Some(earendel_engine::plan::MacCheck::Tight { need_gb, available_gb }) => {
                    let holder = earendel_setup::prepare_models::competing_model_memory()
                        .map(|(name, gb)| format!(" {gb} {name}")).unwrap_or_default();
                    println!("tight {need_gb:.1} {available_gb:.1}{holder}");
                    0
                }
                _ => {
                    println!("ok");
                    0
                }
            }
        }
        // The job's missing Node.js, on the person's yes (host developer_runtime/missing_tools.rs):
        // «progress N» lines while it downloads, exit 0 once it is in the toolchain pack.
        Some("fetch-tool") => {
            let stop = std::sync::atomic::AtomicBool::new(false);
            let name = args.get(2).map(String::as_str).unwrap_or("");
            match earendel_engine::mirror::fetch_tool(&settings::support_dir(), name, &mut |p| println!("progress {p}"), &stop) {
                Ok(()) => 0,
                Err(why) => {
                    eprintln!("{why}");
                    1
                }
            }
        }
        Some("version") => {
            println!("llama.cpp {} (commit {}), archive sha256 {}", earendel_engine::LLAMA_CPP_RELEASE, earendel_engine::LLAMA_CPP_COMMIT, earendel_engine::LLAMA_CPP_ARCHIVE_SHA256);
            0
        }
        _ => {
            eprintln!("usage: earendel-engine serve|selected|models|preset|verify|fits|fetch-tool node|version");
            2
        }
    };
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;
    use earendel_engine::catalog::{Entry, Role};
    use earendel_engine::store::sha256_hex;

    #[test]
    fn a_foreign_router_listener_is_left_on_its_port() {
        let other = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let first = other.local_addr().unwrap().port();
        let chosen = reserve_router_port(first).unwrap();
        assert_ne!(chosen.local_addr().unwrap().port(), first);
        assert!(std::net::TcpStream::connect(("127.0.0.1", first)).is_ok());
    }

    /// A model in Earendel's own store whose weights do not match their pinned SHA-256: the file is
    /// removed, so the model no longer resolves and the next pull downloads it again.
    #[test]
    fn a_corrupt_model_in_the_own_store_is_removed_so_it_downloads_again() {
        let dir = std::env::temp_dir().join(format!("earendel-verify-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let blobs = dir.join("own/blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        let good = b"the right weights".to_vec();
        let hex = sha256_hex(&good);
        let corrupt = vec![0u8; good.len()];
        std::fs::write(blobs.join(format!("sha256-{hex}")), &corrupt).unwrap();
        let manifest = serde_json::to_vec(&json!({"schemaVersion": 2, "layers": [
            {"mediaType": "application/vnd.ollama.image.model", "digest": format!("sha256:{hex}"), "size": good.len()}]})).unwrap();
        let digest = sha256_hex(&manifest);
        std::fs::write(blobs.join(format!("sha256-{digest}")), &manifest).unwrap();
        let store = Store::new(dir.join("own"), None);
        let entry = Entry::new("qwen3-embedding:4b", Role::Embedding, "qwen3-embedding", "4b", &digest);
        let r = store.resolve(&entry).expect("resolves before the check: only the size is looked at");
        // The `verify` subcommand only reports.
        assert_eq!(verify_all_with(&[r.clone()], &store, &dir.join("verified.json"), false).len(), 1);
        assert!(blobs.join(format!("sha256-{hex}")).exists());
        let bad = verify_all_with(&[r.clone()], &store, &dir.join("verified.json"), true);
        assert_eq!(bad.len(), 1);
        assert!(!blobs.join(format!("sha256-{hex}")).exists(), "the corrupt file is removed");
        assert!(store.resolve(&entry).is_err(), "the model reads as missing, so it is downloaded again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Audit 2026-11-29 (#8): the start's check skipped every Hugging Face level (Light, Medium,
    /// Heavy and their MTP heads have no manifest), so a level file rewritten since its download
    /// was never compared with its pinned SHA-256. A level file newer than the marker its download
    /// wrote is hashed: a mismatch is removed with its marker, so the level downloads again.
    #[test]
    fn a_hugging_face_level_rewritten_since_its_download_is_checked_and_removed_when_corrupt() {
        let dir = std::env::temp_dir().join(format!("earendel-verify-hf-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let own = dir.join("own");
        let level = |name: &str, role: Role, file: &str, bytes: &[u8]| {
            let mut e = Entry::new(name, role, "r", "t", &"0".repeat(64));
            e.hf = Some(earendel_engine::catalog::HfFile::new("org/level-GGUF", &"1".repeat(40), file, bytes.len() as u64, &sha256_hex(bytes)));
            e
        };
        let good = b"the level's right weights".to_vec();
        let mut bad_bytes = good.clone();
        bad_bytes[0] ^= 1;
        let corrupt = level("qwen3.6:35b-coding", Role::Heavy, "heavy-Q8_0.gguf", &good);
        let fine = level("qwen3.5:9b", Role::Light, "light-Q8_0.gguf", &good);
        let later = std::time::SystemTime::now() + Duration::from_secs(60);
        for (e, bytes) in [(&corrupt, &bad_bytes), (&fine, &good)] {
            let h = e.hf.as_ref().unwrap();
            let path = h.path(&own);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
            std::fs::write(path.with_extension("gguf.sha256"), &h.sha256).unwrap();
            // Written again after its download: newer than its marker.
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
        }
        let store = Store::new(own.clone(), None);
        let models: Vec<Resolved> = [&corrupt, &fine].iter().map(|e| store.resolve(e).expect("size and marker match")).collect();
        let heavy = corrupt.hf.as_ref().unwrap().path(&own);
        // Preview: keep a mismatch out of the router without removing or
        // replacing the person's model or marker. No repair is scheduled.
        let protected = verify_all_with(&models, &store, &dir.join("verified.json"), false);
        assert!(protected.contains(&heavy));
        assert_eq!(after_verify(&models, &protected, &|_, _| panic!("unexpected download")), protected);
        assert_eq!(std::fs::read(&heavy).unwrap(), bad_bytes);
        assert!(heavy.with_extension("gguf.sha256").is_file());
        let bad = verify_all_with(&models, &store, &dir.join("verified.json"), true);
        assert_eq!(bad, [heavy.clone()].into_iter().collect::<BTreeSet<PathBuf>>());
        assert!(!heavy.exists() && !heavy.with_extension("gguf.sha256").exists(), "the corrupt level and its marker are removed");
        assert!(store.resolve(&corrupt).is_err(), "Heavy reads as missing, so it downloads again");
        assert!(store.resolve(&fine).is_ok(), "the level that matched stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Audit 2026-11-29 (#8): after the start's check, a model whose file was removed is downloaded
    /// again at once (its row says why), and only a mismatching file still on disk (Ollama's, or
    /// one that could not be removed) stays out of the router: a removed path kept there would keep
    /// the repaired model out of the preset until the next start.
    #[test]
    fn a_removed_file_is_repaired_and_only_files_still_on_disk_stay_out_of_the_router() {
        let dir = std::env::temp_dir().join(format!("earendel-repair-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let kept = dir.join("ollama-blob");
        std::fs::write(&kept, b"x").unwrap();
        let gone = dir.join("own-blob");
        let resolved = |name: &str, model: &std::path::Path| Resolved {
            entry: Entry::new(name, Role::Embedding, "r", "t", &"0".repeat(64)), model: model.to_path_buf(), model_hex: String::new(),
            projector: None, params: Default::default(), origin: earendel_engine::store::Origin::Own, size: 1, draft: None,
        };
        let models = vec![resolved("removed:1", &gone), resolved("ollamas:1", &kept), resolved("fine:1", &dir.join("fine"))];
        let found: BTreeSet<PathBuf> = [gone.clone(), kept.clone()].into_iter().collect();
        let asked = Mutex::new(vec![]);
        let bad = after_verify(&models, &found, &|name: &str, why: &str| asked.lock().unwrap().push((name.to_string(), why.to_string())));
        let asked = asked.into_inner().unwrap();
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert_eq!(asked[0].0, "removed:1");
        assert!(asked[0].1.contains("removed:1") && asked[0].1.contains("sha256"), "{asked:?}");
        assert_eq!(bad, [kept].into_iter().collect::<BTreeSet<PathBuf>>());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
