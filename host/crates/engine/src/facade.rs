//! Ollama's HTTP API on 127.0.0.1 at the engine's port (earendel-address), served from llama-server's router.
//!
//! Every caller (the Rust host, Open WebUI and its image filter, the
//! setup) keeps using Ollama's endpoints. Names are the catalog's (or an alias made with
//! `/api/copy`); the router knows each model by [`Entry::router_id`]. Ollama's keep-alive is kept
//! here: each request sets its model's deadline (`keep_alive`, default 5 minutes; negative means
//! forever, 0 means unload after this request) and a reaper unloads models whose deadline passed
//! while no request uses them. The memory plan ([`crate::plan`]) decides what else unloads: a
//! resident model never makes room for another, a model outside the set loads only when it fits
//! beside them or by an explicit preload; `--models-memory-margin` on the router is a last guard.

use earendel_i18n::{pick, tr, trf};
use crate::catalog::{Catalog, Entry, Role};
use crate::downloads::{Downloads, State};
use crate::http::{self, Request, Response};
use crate::slots::{self, SlotCache};
use crate::store::{Resolved, Store};
use crate::translate::{self, Mode, Stream};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// The Ollama API level this facade answers like (the Ollama the founder runs, 0.40.13).
pub const OLLAMA_API_VERSION: &str = "0.40.13";

pub type StatusFn = Arc<dyn Fn() -> Value + Send + Sync>;

pub struct FacadeConfig {
    pub catalog: Catalog,
    pub store: Store,
    pub router_port: u16,
    /// How long a request waits for a router that refuses connections (starting, or restarted
    /// by the supervisor after a crash) before it fails.
    pub router_wait: Duration,
    /// The first port tried for the API (0: any free one).
    pub listen_port: u16,
    /// How many ports from `listen_port` upward are tried when it is taken (earendel-address).
    pub listen_tries: u16,
    /// For requests that set no `keep_alive`; `None` keeps the model loaded until evicted.
    pub keep_alive_default: Option<Duration>,
    pub reaper_interval: Duration,
    /// Where `/api/pull` downloads from; empty turns downloads off.
    pub registry: String,
    /// An isolated preview shares its models with the release.
    pub read_only_models: bool,
    /// How long a load waits while the router lists nothing loading (it accepted the load and
    /// never started it). A model the router is loading is waited for however long it takes.
    pub load_timeout: Duration,
    /// The supervisor's state, for `GET /earendel/engine`.
    pub status: Option<StatusFn>,
    /// Called after a pull added a model (the router's preset is rewritten and reloaded).
    pub on_models_changed: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Chats' slots saved after each answer and restored for their next question (`slots`).
    pub slots: Option<Arc<SlotCache>>,
    /// Each model's download state, shared with startup's `/api/pull`.
    pub downloads: Arc<Downloads>,
    /// Models downloaded in the background, in this order, when missing (needs `registry`).
    pub background: Vec<String>,
    /// Large pieces the first chat does not need (the voice's weights, [`crate::pieces`]), named in
    /// `background` by their id and fetched into `pieces_support` like the levels.
    pub pieces: Vec<crate::pieces::Piece>,
    pub pieces_support: std::path::PathBuf,
    /// Loaded (kept) as soon as their background download ends: Heavy.
    pub warm_after_download: Vec<String>,
    /// Wait after a failed background download before trying it again.
    pub retry_after: Duration,
    /// First wait before a streamed `/api/pull` (the setup's) tries again after the network failed
    /// mid-download; the next ones are 3, 6 and 12 times longer ([`pull_retry_wait`]).
    pub pull_retry: Duration,
    /// How long the model's server may send nothing once it has sent a piece of an answer ([`SILENCE_BETWEEN`]);
    /// before the first piece it may stay silent for a model load too (`load_timeout` + this). Past it
    /// the server is stuck, never slow: the request is stopped ([`http::Silence`]), whoever bounds it.
    /// A slot that llama-server reports decoding counts as a piece ([`slot_work`]: only a decoded count that moved).
    pub silence_between: Duration,
    /// How long a streamed answer may send nothing before the relay looks whether llama-server still
    /// works on it ([`HEARTBEAT`]; tests shorten it).
    pub heartbeat: Duration,
    /// The cloud gate (`cloud/<provider>/<model>` names); `None` answers every such name locally.
    pub cloud: Option<Arc<crate::cloud::Cloud>>,
    /// GB all loaded models may take together ([`crate::catalog::models_budget_gb`]); `None` leaves
    /// it to the router, whose own check counts Metal's working set (53 of 64 GiB), not the
    /// memory macOS, Docker and the apps need.
    pub memory_budget_gb: Option<f64>,
    /// The Mac's memory in bytes (`hw.memsize`), for Impostazioni › Fornitori › Arc's «Questo Mac».
    pub memory_bytes: Option<u64>,
    /// One model in memory ([`crate::plan::MemoryMode`], resolved at start): no Light resident, the
    /// classifier's requests go to the loaded level, «Usa per» measures without Light.
    pub one_model: bool,
    /// model-engine.json, where «Usa per» saves a level's file (role_files.rs).
    pub settings_file: Option<std::path::PathBuf>,
    /// The levels before model-engine.json's `roles` were applied: what «Torna al modello di Arc»
    /// puts back without a restart. `None`: `catalog`.
    pub catalog_base: Option<Catalog>,
    /// Called after «Usa per» changed a level, with the catalog as it is now: the preset is
    /// rewritten from it and the router reloads it.
    pub on_catalog: Option<Arc<dyn Fn(&Catalog) + Send + Sync>>,
    /// llama-server's own measure of a file for «Usa per» and the inspection of a file on this Mac
    /// ([`crate::role_files::measure_with_server`]); `None` estimates from the file's shape.
    pub measure: Option<Arc<dyn Fn(&crate::role_files::RoleFile, &str, &[(u32, u32)]) -> Result<Vec<crate::role_files::Measured>, String> + Send + Sync>>,
    /// Where the catalog's files come from (Hugging Face; a fake in tests).
    pub offers_base: String,
    /// GB macOS has available now ([`crate::memory::available_gb`]): Heavy's slots are chosen from
    /// it before each load ([`crate::catalog::heavy_slots_available`]). `None` keeps the catalog's.
    pub available_memory: Option<Arc<dyn Fn() -> Option<f64> + Send + Sync>>,
    /// macOS's own estimate of what is available ([`crate::memory::macos_available_gb`]): an explicit
    /// entry (a preload, a chat that names Medium) counts it too while swap is steady; `None` never looks.
    pub macos_available: Option<Arc<dyn Fn() -> Option<f64> + Send + Sync>>,
    /// GB macOS can give back without swap: free, file-backed and purgeable pages
    /// ([`crate::memory::reclaimable_gb`]). Heavy's slots fit in it too: inactive app memory and
    /// another project's wired VM are not free (collaudo-app build 8, 2026-11-24).
    pub reclaimable_memory: Option<Arc<dyn Fn() -> Option<f64> + Send + Sync>>,
    /// Swap (used, total) in GB ([`crate::memory::swap_gb`]) for «Questo Mac»; `None` never looks.
    pub swap: Option<Arc<dyn Fn() -> Option<(f64, f64)> + Send + Sync>>,
    /// Called before a load whose slots change (router id, slots): the preset is rewritten and the
    /// router reloads it.
    pub on_slots: Option<Arc<dyn Fn(&str, u32) + Send + Sync>>,
    /// Called before a load whose window changes (router id, the smaller window and the ubatch measured
    /// there, or `None` back to the catalog's): the preset is rewritten and the router reloads it
    /// ([`crate::policy::Policy::window`]).
    pub on_window: Option<Arc<dyn Fn(&str, Option<(u32, Option<u32>)>) + Send + Sync>>,
    /// Called before the documents model loads when it goes on the GPU (false) or back on the CPU
    /// (true): the preset is rewritten and the router reloads it.
    pub on_placement: Option<Arc<dyn Fn(&str, bool) + Send + Sync>>,
    /// The documents model is unloaded this long after its last request, whatever its keep_alive:
    /// long enough for the next question about the same document (each one embeds the question)
    /// to find it loaded. It runs on the CPU, so it takes no GPU room while it waits.
    pub embedding_idle: Duration,
    /// Dictation and voice conversation (`/v1/audio/*`); `None` when the app ships no voice.
    pub voice: Option<Arc<crate::voice::Voice>>,
    /// macOS's memory pressure (`kern.memorystatus_vm_pressure_level`: 1 normal, 2 warn, 4
    /// critical); `None` never looks.
    pub pressure: Option<Arc<dyn Fn() -> Option<u32> + Send + Sync>>,
    /// GB free on the models' disk; `None` reads it with `statvfs` (the tests set it).
    pub disk_free_gb: Option<Arc<dyn Fn() -> Option<f64> + Send + Sync>>,
    /// A developer job opened without its host (`owner`) that made no model request for this long
    /// counts as gone (a host that never closed it).
    pub job_hold_max: Duration,
    /// A job opened with its host (`owner`) counts as gone once that host has not declared its jobs
    /// for this long (`POST /earendel/jobs/declare`, sent every minute): it crashed and nothing
    /// restarted it. However long a job runs, a host alive keeps its hold.
    pub job_declare_max: Duration,
    /// Pressure in this long after a model's load is the load's own and does not count; so is swap growth after the
    /// engine's own load or unload ([`crate::policy::swap_growth`], coordinator's decision 2026-12-11).
    pub pressure_settle: Duration,
    /// Pressure below "warn" this long lifts the one-slot cap held pressure set: Heavy may load with
    /// its slots again.
    pub pressure_recover: Duration,
    /// Before a model whose server refused a connection is reloaded, the request is sent again after this.
    pub gone_retry: Duration,
    /// How long the engine waits for llama-server to answer a short command (load, unload, slots).
    pub command_timeout: Duration,
    /// How long pressure at "warn" or worse must last before an idle Heavy with more than one slot
    /// is unloaded to come back with one.
    pub pressure_hold: Duration,
    /// Called when a model whose weights are locked in memory (`mlock`) failed to load: the preset
    /// is rewritten without the lock and the load is tried once more.
    pub on_mlock_failed: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    /// Swap growing by more than [`SWAP_GROWTH_GB`] within this window keeps a waiting resident out.
    pub swap_window: Duration,
    /// Light, once it yielded its room to Heavy ([`heavy_first`]), comes back only after this long
    /// and only when it fits beside Heavy: one swap of roles per change of memory.
    pub light_return_after: Duration,
    /// Room outside the engine must have held this long before a load counts on it
    /// ([`crate::policy::Settle`]).
    pub room_window: Duration,
    /// The same while the person's level waits for memory with no chat level loaded
    /// ([`crate::policy::WAITING_WINDOW`]).
    pub waiting_window: Duration,
    /// Readings wait this long after the engine's own memory changed ([`crate::policy::ENGINE_SETTLE`]).
    pub engine_settle: Duration,
    /// After a load sent models away, how long [`window_after_unload`] reads macOS again until the planned
    /// window fits (macOS shows the freed memory a moment after the process exits).
    pub fresh_reading_wait: Duration,
}

/// Swap growth within [`FacadeConfig::swap_window`] that means the Mac is short of memory now.
pub use crate::policy::SWAP_GROWTH_GB;

impl FacadeConfig {
    pub fn new(catalog: Catalog, store: Store, router_port: u16) -> FacadeConfig {
        FacadeConfig {
            catalog,
            store,
            router_port,
            router_wait: Duration::from_secs(90),
            listen_port: earendel_address::DEFAULT_PORT,
            listen_tries: earendel_address::SCAN,
            keep_alive_default: Some(Duration::from_secs(300)),
            reaper_interval: Duration::from_secs(5),
            registry: crate::REGISTRY.into(),
            read_only_models: false,
            load_timeout: Duration::from_secs(900),
            status: None,
            on_models_changed: None,
            slots: None,
            downloads: Downloads::new(),
            background: Vec::new(),
            pieces: Vec::new(),
            pieces_support: crate::settings::support_dir(),
            warm_after_download: Vec::new(),
            retry_after: Duration::from_secs(60),
            pull_retry: Duration::from_secs(5),
            silence_between: SILENCE_BETWEEN,
            heartbeat: HEARTBEAT,
            cloud: None,
            memory_budget_gb: None,
            memory_bytes: None,
            one_model: false,
            settings_file: None,
            catalog_base: None,
            on_catalog: None,
            measure: None,
            offers_base: crate::offer_downloads::HUGGING_FACE.to_string(),
            available_memory: None,
            macos_available: None,
            reclaimable_memory: None,
            swap: None,
            on_slots: None,
            on_window: None,
            on_placement: None,
            // Two minutes: it is loaded for a document and stays out of the chat models' way.
            // Ten minutes: two minutes reloaded it cold for a follow-up question (final22).
            embedding_idle: Duration::from_secs(600),
            voice: None,
            pressure: None,
            disk_free_gb: None,
            job_hold_max: JOB_HOLD_MAX,
            job_declare_max: JOB_DECLARE_MAX,
            pressure_hold: Duration::from_secs(30),
            command_timeout: Duration::from_secs(30),
            pressure_settle: Duration::from_secs(60),
            pressure_recover: Duration::from_secs(600),
            gone_retry: Duration::from_secs(1),
            on_mlock_failed: None,
            swap_window: Duration::from_secs(60),
            light_return_after: Duration::from_secs(300),
            room_window: crate::policy::ROOM_WINDOW,
            waiting_window: crate::policy::WAITING_WINDOW,
            engine_settle: crate::policy::ENGINE_SETTLE,
            fresh_reading_wait: Duration::from_secs(3),
        }
    }
}

/// When a model may be unloaded: `None` never.
#[derive(Debug, Clone, Default)]
struct Keep {
    deadline: Option<Instant>,
    forever: bool,
    inflight: u32,
    /// The last request's start: the idlest model makes room first.
    last_used: Option<Instant>,
}

struct AppliedModel {
    turn: String,
    identity: Value,
    reported: Option<crate::cloud::ReportedModel>,
}

struct Inner {
    cfg: FacadeConfig,
    /// The catalog as it is now: `cfg.catalog`, with the levels «Usa per» changed since the start
    /// ([`use_for`]); `cfg.catalog` stays as the engine started.
    catalog: RwLock<Arc<Catalog>>,
    /// The levels as they were before «Usa per» (`cfg.catalog_base`, or `cfg.catalog`), for
    /// «Torna al modello di Arc».
    base: Catalog,
    /// Levels «Usa per» changed while a job or a turn was running on them: applied by the reaper
    /// as soon as that level is free ([`apply_pending`]).
    pending_roles: Mutex<Vec<Entry>>,
    /// Downloaded models «Rimuovi» deletes once no level uses them any more ([`apply_pending`]).
    pending_removals: Mutex<Vec<std::path::PathBuf>>,
    /// The catalog's downloads (offer_downloads.rs).
    offer_downloads: Arc<crate::offer_downloads::OfferDownloads>,
    /// When each model was last reloaded because its server had died (see [`revive`]).
    reloads: Mutex<HashMap<String, Vec<Instant>>>,
    /// One reload at a time; when each model's last reload ended.
    revived: Mutex<HashMap<String, Instant>>,
    /// Embedding requests are decided and reach llama-server one at a time (see [`embed`]); when a
    /// request last gave up waiting for swap to settle.
    embedding: Mutex<Option<Instant>>,
    keep: Mutex<HashMap<String, Keep>>,
    /// The chat level the person chose last ([`choose`]): kept loaded until they choose another.
    chosen_level: Mutex<Option<String>>,
    /// A kept model whose reload failed is not tried again before this.
    rewarm_after: Mutex<HashMap<String, Instant>>,
    /// A manual release stops speculative loads for this engine session until
    /// an actual model request is admitted. Elapsed time is never user intent.
    idle_released: AtomicBool,
    /// Slots each model (router id) has now: the catalog's, or fewer chosen at its last load.
    slots_now: Mutex<HashMap<String, u32>>,
    /// The smaller window (and its GB at one slot) each model's preset says now, chosen at its last load
    /// ([`apply_window`]); none: the catalog's.
    window_now: Mutex<HashMap<String, (u32, f64)>>,
    /// The note of a load at a smaller window not yet given with an answer of that model.
    window_untold: Mutex<HashMap<String, String>>,
    /// Whether a CPU model (the documents model) runs on the CPU now (true) or was put on the GPU.
    on_cpu_now: Mutex<HashMap<String, bool>>,
    /// One decision about memory at a time: requests arriving together each unloaded the same
    /// model (2026-11-01: "Heavy unloaded to make room" nineteen times for one document).
    room: Mutex<()>,
    /// Models this engine unloaded in the last seconds, which the router may still list as loaded.
    unloaded_at: Mutex<HashMap<String, Instant>>,
    /// Whether each model with a picture projector was loaded with it: one loaded while its projector was not on
    /// disk yet (an install from before 2026-12-11) is loaded again before a picture reaches it.
    loaded_with_projector: Mutex<HashMap<String, bool>>,
    /// Since when macOS's memory pressure has been at "warn" or worse.
    pressure_since: Mutex<Option<Instant>>,
    /// Held pressure brought Heavy down to one slot, until the pressure has been normal for
    /// [`FacadeConfig::pressure_recover`] or Light is kept out for a job.
    pressure_capped: AtomicBool,
    /// Heavy, busy when held pressure called for one slot: it unloads the moment its running requests
    /// end, and new ones wait for that ([`step_down_when_idle`]).
    step_down: Mutex<Option<(String, Instant)>>,
    /// «one»: a level that stood in for another chat level with more than one slot; the reaper sends
    /// it away once idle, and it comes back with one slot ([`stand_in_leaves`]).
    stand_in: Mutex<Option<String>>,
    /// Since when the pressure has been below "warn".
    calm_since: Mutex<Option<Instant>>,
    /// When a model last started or finished loading.
    last_load: Mutex<Option<Instant>>,
    /// When the engine's own memory last changed: a model load started or ended, or a model unloaded. The swap
    /// guard's window starts there ([`crate::policy::swap_growth`]).
    own_change: Mutex<Option<Instant>>,
    /// When [`widen_when_steady`] last unloaded each model to load it again at a larger window: once per steady
    /// swap window.
    widened_at: Mutex<HashMap<String, Instant>>,
    /// The router ids [`load_once`] is waiting for now, with how many waits each: what
    /// `GET /earendel/slots` names as `loading`, from memory (never a look at the router).
    loads_now: Mutex<HashMap<String, usize>>,
    /// The router ids the router itself listed `loading` at its last answered look (the reaper's
    /// every tick, any `/models` look), and when: a load the router started on its own (a `/v1/`
    /// request for a model not loaded) is named too.
    router_loading: Mutex<Option<(Instant, Vec<String>)>>,
    local_job_calls: Arc<crate::local_job_calls::Queue>,
    /// Developer jobs open now (`POST /earendel/job/open`).
    jobs: Mutex<Vec<JobOpen>>,
    /// Light is kept out while the jobs run ([`job_open`]): not reloaded, not counted beside Heavy.
    light_held: AtomicBool,
    /// When Light, busy or refused when a job opened, is sent away again ([`held_light_leaves`]).
    light_leave_retry: Mutex<Option<Instant>>,
    meta: Mutex<HashMap<std::path::PathBuf, Option<Map<String, Value>>>>,
    /// The answering model and optional reasoning level, keyed by the assistant message ID.
    applied: Mutex<std::collections::VecDeque<AppliedModel>>,
    /// Models that load without `mlock` since a load with it failed.
    mlock_dropped: Mutex<std::collections::HashSet<String>>,
    /// Swap used (GB) as the reaper read it, within [`FacadeConfig::swap_window`].
    swap_seen: Mutex<std::collections::VecDeque<(Instant, f64)>>,
    /// The memory decisions that depend on time: Light yielding to Heavy, residents waiting
    /// ([`crate::policy`]).
    policy: Mutex<crate::policy::Policy>,
    /// The readings of the last [`FacadeConfig::room_window`], sampled by the reaper.
    settle: Mutex<crate::policy::Settle>,
    /// The attached document read before its question ([`prewarm_local`]).
    warming: crate::prewarm::Warming,
    /// Levels downloading because the person chose them ([`request_download`]): one thread each.
    chosen: Mutex<std::collections::HashSet<String>>,
    /// Models downloaded again because their file failed its checksum ([`repair`]), until back.
    repairs: Mutex<std::collections::HashSet<String>>,
    /// The long prompt being read now, for the status line under the message (`/earendel/reading`).
    reading: crate::prewarm::Reading,
    /// The chat answers in progress, by message id (`/earendel/reading`'s `working`).
    working: crate::prewarm::Working,
    /// What [`watch_external`] last saw of the external models folder: `None` before its first look,
    /// then whether a folder is set and, if so, whether it is there.
    external_seen: Mutex<Option<Option<bool>>>,
    /// The external folder's files are being checked on their own thread.
    external_checking: Arc<AtomicBool>,
    /// Whether the chosen models folder (`models_dir`) was unplugged at the reaper's last look.
    own_seen: Mutex<Option<bool>>,
}

pub struct Facade {
    port: u16,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    downloads: Arc<Downloads>,
    inner: Arc<Inner>,
}

impl Facade {
    pub fn start(cfg: FacadeConfig) -> std::io::Result<Facade> {
        // Another program on the default port (Ollama, most often): the next free one upward.
        let listener = match cfg.listen_port {
            0 => TcpListener::bind(("127.0.0.1", 0))?,
            first => earendel_address::bind_from(first, cfg.listen_tries)?,
        };
        let port = listener.local_addr()?.port();
        let interval = cfg.reaper_interval;
        let light_return_after = cfg.light_return_after;
        let one_model = cfg.one_model;
        let (room_window, engine_settle) = (cfg.room_window, cfg.engine_settle);
        // The slot cache knows how many slots each chat model has (`parallel` in the preset).
        if let Some(cache) = &cfg.slots {
            for e in &cfg.catalog.entries {
                cache.set_slots(&e.router_id(), e.slots.max(1) as usize);
                cache.set_load(&e.router_id(), &slots::load_of(e));
            }
        }
        let inner = Arc::new(Inner {
            catalog: RwLock::new(Arc::new(cfg.catalog.clone())),
            base: cfg.catalog_base.clone().unwrap_or_else(|| cfg.catalog.clone()),
            pending_roles: Mutex::new(Vec::new()),
            pending_removals: Mutex::new(Vec::new()),
            offer_downloads: Arc::new(crate::offer_downloads::OfferDownloads::default()),
            cfg,
            reloads: Mutex::new(HashMap::new()),
            revived: Mutex::new(HashMap::new()),
            embedding: Mutex::new(None),
            keep: Mutex::new(HashMap::new()),
            chosen_level: Mutex::new(None),
            rewarm_after: Mutex::new(HashMap::new()),
            idle_released: AtomicBool::new(false),
            slots_now: Mutex::new(HashMap::new()),
            window_now: Mutex::new(HashMap::new()),
            window_untold: Mutex::new(HashMap::new()),
            on_cpu_now: Mutex::new(HashMap::new()),
            room: Mutex::new(()),
            unloaded_at: Mutex::new(HashMap::new()),
            loaded_with_projector: Mutex::new(HashMap::new()),
            pressure_since: Mutex::new(None),
            pressure_capped: AtomicBool::new(false),
            step_down: Mutex::new(None),
            stand_in: Mutex::new(None),
            calm_since: Mutex::new(None),
            last_load: Mutex::new(None),
            own_change: Mutex::new(None),
            widened_at: Mutex::new(HashMap::new()),
            loads_now: Mutex::new(HashMap::new()),
            router_loading: Mutex::new(None),
            local_job_calls: Default::default(),
            jobs: Mutex::new(Vec::new()),
            light_held: AtomicBool::new(false),
            light_leave_retry: Mutex::new(None),
            meta: Mutex::new(HashMap::new()),
            applied: Mutex::new(std::collections::VecDeque::new()),
            mlock_dropped: Mutex::new(std::collections::HashSet::new()),
            swap_seen: Mutex::new(std::collections::VecDeque::new()),
            policy: Mutex::new(crate::policy::Policy::with_mode(light_return_after, one_model)),
            settle: Mutex::new(crate::policy::Settle::new(room_window, engine_settle)),
            warming: Default::default(),
            chosen: Default::default(),
            repairs: Default::default(),
            reading: Default::default(),
            working: Default::default(),
            external_seen: Mutex::new(None),
            own_seen: Mutex::new(None),
            external_checking: Default::default(),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let handler_inner = inner.clone();
        let handler: http::Handler = Arc::new(move |req| handle(&handler_inner, req));
        let s = stop.clone();
        let server = std::thread::Builder::new().name("ollama facade".into()).spawn(move || http::serve(listener, handler, s))?;
        let s = stop.clone();
        let reaper_inner = inner.clone();
        let reaper = std::thread::Builder::new().name("keep-alive reaper".into()).spawn(move || {
            while !s.load(Ordering::SeqCst) {
                std::thread::sleep(interval);
                reap(&reaper_inner);
                swap_growth(&reaper_inner);
                if let Some(models) = models_at_a_glance(&reaper_inner) {
                    settled_reading(&reaper_inner, &models);
                }
                relieve_pressure(&reaper_inner);
                stand_in_leaves(&reaper_inner);
                held_light_leaves(&reaper_inner);
                apply_pending(&reaper_inner);
                watch_external(&reaper_inner);
                widen_when_steady(&reaper_inner);
                rewarm(&reaper_inner);
                if let Some(v) = &reaper_inner.cfg.voice {
                    v.reap();
                }
                if let Some(c) = &reaper_inner.cfg.slots {
                    for line in c.save_idle(reaper_inner.cfg.router_port) {
                        eprintln!("[earendel-engine] {line}");
                    }
                }
            }
        })?;
        if !inner.cfg.background.is_empty() && !inner.cfg.registry.is_empty() {
            let s = stop.clone();
            let bg_inner = inner.clone();
            // Not joined at shutdown: it may be waiting on the network; pausing stops it at its
            // next chunk and the process exit does the rest, the partial file kept.
            std::thread::Builder::new().name("background downloads".into()).spawn(move || background(&bg_inner, &s))?;
        }
        let downloads = inner.cfg.downloads.clone();
        Ok(Facade { port, stop, threads: vec![server, reaper], downloads, inner })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// `(name, why)`: a catalog model whose file failed its checksum and was removed is downloaded
    /// again now, in this run, its `/earendel/downloads` row saying `why` while it downloads
    /// ([`repair`]). For the start's check, which runs on its own thread.
    pub fn repairer(&self) -> Arc<dyn Fn(&str, &str) + Send + Sync> {
        let inner = self.inner.clone();
        Arc::new(move |name: &str, why: &str| repair(&inner, name, why))
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if self.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        // The running background download stops at its next chunk; its partial file stays for
        // the next start, which resumes it with Range.
        self.downloads.set_paused(true);
        let _ = std::net::TcpStream::connect(("127.0.0.1", self.port));
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Facade {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Ollama's `keep_alive`: seconds as a number, or a duration string (`5m`, `1h30m`, `-1`).
/// `Some(None)` is forever, `Some(Some(0))` unload now, `None` the default.
pub fn keep_alive(v: &Value) -> Option<Option<Duration>> {
    let secs: f64 = match v {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => {
            let s = s.trim();
            if let Ok(n) = s.parse::<f64>() {
                n
            } else {
                let (neg, body) = s.strip_prefix('-').map(|b| (true, b)).unwrap_or((false, s));
                let mut total = 0.0;
                let mut num = String::new();
                for c in body.chars() {
                    match c {
                        '0'..='9' | '.' => num.push(c),
                        'h' | 'm' | 's' => {
                            let n: f64 = num.parse().ok().filter(|n: &f64| n.is_finite())?;
                            num.clear();
                            total += n * match c {
                                'h' => 3600.0,
                                'm' => 60.0,
                                _ => 1.0,
                            };
                        }
                        _ => return None,
                    }
                }
                if !num.is_empty() {
                    return None;
                }
                if neg {
                    -total
                } else {
                    total
                }
            }
        }
        _ => return None,
    };
    if secs.is_nan() {
        return None;
    }
    // Negative means forever; so does anything beyond ten years (no overflow on Instant).
    Some(if secs < 0.0 || secs > MAX_KEEP_S { None } else { Duration::try_from_secs_f64(secs).ok() })
}

const MAX_KEEP_S: f64 = 10.0 * 365.0 * 86_400.0;

/// [`router_call`] without reading the response: the caller watches the request first.
fn router_send(inner: &Inner, method: &str, target: &str, body: Option<&[u8]>) -> std::io::Result<http::Sent> {
    let until = Instant::now() + inner.cfg.router_wait;
    loop {
        match http::send(inner.cfg.router_port, method, target, body, None) {
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused && Instant::now() < until => std::thread::sleep(Duration::from_millis(250)),
            other => return other,
        }
    }
}

/// One request to the router; "connection refused" (not listening yet) is retried until
/// `router_wait` has passed.
fn router_call(inner: &Inner, method: &str, target: &str, body: Option<&[u8]>, timeout: Option<Duration>) -> std::io::Result<http::Upstream> {
    let until = Instant::now() + inner.cfg.router_wait;
    loop {
        match http::call(inner.cfg.router_port, method, target, body, timeout) {
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused && Instant::now() < until => std::thread::sleep(Duration::from_millis(250)),
            other => return other,
        }
    }
}

fn router_get(inner: &Inner, path: &str) -> Result<Value, String> {
    let r = router_call(inner, "GET", path, None, Some(Duration::from_secs(10))).map_err(|e| format!("llama-server: {e}"))?;
    let status = r.status;
    let body = r.read_all().map_err(|e| e.to_string())?;
    if status != 200 {
        return Err(format!("llama-server {path}: HTTP {status}"));
    }
    serde_json::from_slice(&body).map_err(|e| e.to_string())
}

fn router_post(inner: &Inner, path: &str, body: &Value) -> Result<(u16, Vec<u8>), String> {
    router_post_within(inner, path, body, inner.cfg.command_timeout)
}

fn router_post_within(inner: &Inner, path: &str, body: &Value, timeout: Duration) -> Result<(u16, Vec<u8>), String> {
    let r = router_call(inner, "POST", path, Some(body.to_string().as_bytes()), Some(timeout)).map_err(|e| format!("llama-server: {e}"))?;
    let status = r.status;
    Ok((status, r.read_all().map_err(|e| e.to_string())?))
}

/// The router's model ids with their status (`loaded`, `loading`, `unloaded`, …).
fn router_models(inner: &Inner) -> Result<Vec<(String, String)>, String> {
    let models = models_in(&router_get(inner, "/models")?);
    remember_router(inner, &models);
    Ok(models)
}

/// Keeps what the router listed `loading` at this look ([`Inner::router_loading`]).
fn remember_router(inner: &Inner, models: &[(String, String)]) {
    let loading = models.iter().filter(|(_, s)| s == "loading").map(|(id, _)| id.clone()).collect();
    *inner.router_loading.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), loading));
}

fn models_in(v: &Value) -> Vec<(String, String)> {
    v["data"]
        .as_array()
        .map(|d| {
            d.iter()
                .filter_map(|m| {
                    let status = match &m["status"] {
                        Value::Object(s) => s.get("value").and_then(Value::as_str).unwrap_or("").to_string(),
                        Value::String(s) => s.clone(),
                        _ => String::new(),
                    };
                    Some((m["id"].as_str()?.to_string(), status))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The catalog names of the models whose router ids are being loaded now.
fn loading_in(entries: &[Entry], loading: &[String]) -> Vec<String> {
    entries.iter().filter(|e| loading.contains(&e.router_id())).map(|e| e.name.clone()).collect()
}

/// `id` among [`Inner::loads_now`] while one [`load_once`] waits for it, whatever way it ends.
struct LoadingNow<'a> {
    inner: &'a Inner,
    id: String,
}

impl<'a> LoadingNow<'a> {
    fn start(inner: &'a Inner, id: &str) -> LoadingNow<'a> {
        *inner.loads_now.lock().unwrap_or_else(|e| e.into_inner()).entry(id.to_string()).or_insert(0) += 1;
        LoadingNow { inner, id: id.to_string() }
    }
}

impl Drop for LoadingNow<'_> {
    fn drop(&mut self) {
        let mut loads = self.inner.loads_now.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = loads.get_mut(&self.id) {
            *n -= 1;
            if *n == 0 {
                loads.remove(&self.id);
            }
        }
    }
}

/// The router ids being loaded now, from memory only: the loads [`load_once`] waits for, and what
/// the router listed `loading` at its last look, while that look is recent (a router too busy to
/// answer the next looks is still at the load it was at).
fn loading_now(inner: &Inner) -> Vec<String> {
    let mut ids: Vec<String> = inner.loads_now.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
    if let Some((at, listed)) = inner.router_loading.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if at.elapsed() < LOAD_POLLS_MISSED {
            ids.extend(listed.iter().filter(|id| !ids.contains(id)).cloned().collect::<Vec<_>>());
        }
    }
    ids
}

/// `id` leaves memory with its chats' slots saved first, so a later question restores them
/// ([`router_unload`]).
fn unload(inner: &Inner, id: &str) -> Result<(), String> {
    if let Some(c) = &inner.cfg.slots {
        // Its chats are saved now, so a later question restores them.
        for line in c.save_all(inner.cfg.router_port, id) {
            eprintln!("[earendel-engine] {line}");
        }
        c.forget(id);
    }
    router_unload(inner, id)
}

/// Asks the router to unload `id`. Ok once it left memory: the router said so (2xx), or it refused
/// a model it no longer lists in memory (nothing was left to unload). Only then is `id` counted out
/// at once ([`loaded_now`]); a refusal is written to engine.log, `id` still counts as loaded, and
/// the Err says what the router answered (audit 2026-11-29 #12: every answer was taken as success
/// and the model counted gone for 30 s, so another could load beside it).
fn router_unload(inner: &Inner, id: &str) -> Result<(), String> {
    let why = match router_post(inner, "/models/unload", &json!({"model": id})) {
        Ok((status, _)) if (200..300).contains(&status) => None,
        Ok((status, body)) => Some(format!("llama-server answered HTTP {status}: {}", String::from_utf8_lossy(&body).chars().take(200).collect::<String>().trim())),
        Err(e) => Some(e),
    };
    let gone = if why.is_none() { exited(inner, id); true } else { router_models(inner).is_ok_and(|m| !m.iter().any(|(m, s)| m == id && in_memory(s))) };
    if gone {
        inner.unloaded_at.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), Instant::now());
        own_change(inner);
        return Ok(());
    }
    let why = why.unwrap_or_default();
    eprintln!("[earendel-engine] {id} not unloaded: {why}; it still counts as loaded");
    Err(why)
}

/// After an unload the router accepted: waits until its server has exited, so a load sent next is not refused
/// (bug060 A3). llama-server answers the unload at once and keeps listing the model `loaded` until its child
/// exits (server-models.cpp `unload`), and an explicit load meanwhile fails with «model limit reached, try
/// again later» (a Qwen4 → Inkling switch, 2026-12-09). The router kills a server that has not exited after the
/// preset's `stop-timeout`; the wait ends at twice that, then goes on as before and says so.
fn exited(inner: &Inner, id: &str) {
    let running = |s: &str| s == "loaded" || s == "loading" || s == "sleeping";
    let started = Instant::now();
    let limit = Duration::from_secs(crate::preset::STOP_TIMEOUT_S * 2);
    while started.elapsed() < limit {
        match router_models(inner) {
            Ok(models) if !models.iter().any(|(m, s)| m == id && running(s)) => return,
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    eprintln!("[earendel-engine] {id}: the router still lists it {:.0} s after its unload", started.elapsed().as_secs_f64());
}

/// A refused unload of a model whose keep had ended ([`reap`], [`leave`]) is tried again this long
/// after (ten reaper ticks), not at every tick.
fn unload_retry(inner: &Inner) -> Duration {
    inner.cfg.reaper_interval * 10
}

/// `id`'s unload was refused after its keep was removed: it gets a deadline again, so the reaper
/// tries once more ([`unload_retry`]); a request that came meanwhile keeps its own entry.
fn retry_unload_later(inner: &Inner, id: &str) {
    let mut keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
    keep.entry(id.to_string()).or_insert_with(|| Keep { deadline: Instant::now().checked_add(unload_retry(inner)), ..Keep::default() });
}

fn reap(inner: &Inner) {
    let now = Instant::now();
    let due: Vec<String> = {
        let mut keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
        let due: Vec<String> = keep.iter().filter(|(_, k)| !k.forever && k.inflight == 0 && k.deadline.is_some_and(|d| d <= now)).map(|(id, _)| id.clone()).collect();
        for id in &due {
            keep.remove(id);
        }
        due
    };
    for id in due {
        if unload(inner, &id).is_err() {
            retry_unload_later(inner, &id);
        }
    }
}

/// GB the catalog model with router id `id` takes ([`crate::catalog::memory_gb`]).
fn catalog_now(inner: &Inner) -> Arc<Catalog> {
    inner.catalog.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// GB `id` takes as its preset says now: at the smaller window of its last load ([`apply_window`]) when
/// it has one. For a model loaded or loading; a load still to come is judged at its planned window
/// ([`planned_memory_of`]).
fn memory_of(inner: &Inner, id: &str) -> Option<f64> {
    let window = inner.window_now.lock().unwrap_or_else(|e| e.into_inner()).get(id).map(|w| w.1);
    catalog_now(inner).entries.iter().find(|e| e.router_id() == id).map(|e| match window {
        _ if runs_on_cpu(inner, e) => 0.0,
        // One slot at a smaller window: the per-slot cost is measured at the planned one only.
        Some(gb) => gb,
        None => crate::catalog::entry_memory_gb(e, slots_of(inner, e)),
    })
}

/// GB `e` takes at its planned window, whatever window its last load had.
fn planned_memory_of(inner: &Inner, e: &Entry) -> f64 {
    if runs_on_cpu(inner, e) { 0.0 } else { crate::catalog::entry_memory_gb(e, slots_of(inner, e)) }
}

/// The window `e` is served at now: the smaller one of its last load, else the catalog's.
fn ctx_now(inner: &Inner, e: &Entry) -> u32 {
    inner.window_now.lock().unwrap_or_else(|e| e.into_inner()).get(&e.router_id()).map_or(e.ctx, |w| w.0)
}

/// The window `e` is served at, or for a model not loaded the one its next load would get now: the
/// policy's decision tried on a copy, nothing loads or changes. A job reads it (`/api/show`) at its start,
/// before its first turn loads the model, and sizes its view and turns from it.
fn ctx_served(inner: &Inner, e: &Entry) -> u32 {
    if plan(inner).is_none() {
        return ctx_now(inner, e);
    }
    let id = e.router_id();
    let models = router_models(inner).unwrap_or_default();
    if loaded_now(inner, &models, &id) {
        return ctx_now(inner, e);
    }
    let v = view(inner, &models);
    let mut trial = inner.policy.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match trial.admit(&v, &id, false, false, Instant::now()) {
        crate::policy::Decision::Use { id: by, .. } if by == id => trial.window(&id).map_or(e.ctx, |w| w.ctx),
        _ => ctx_now(inner, e),
    }
}

/// Settings › Models, «adesso» (founder, 2026-12-11: the system tells the person the most it can work at on
/// this Mac, and now): the window catalog model `e` would work at if the person chose it now, at most
/// `max_ctx` (its row's «massimo su questo Mac»), by the policy's own decision tried on a copy (the level's
/// model in the view replaced by `e`); nothing loads or changes. `None` when it would not load now at any
/// measured window, or when the memory cannot be read.
fn window_if_chosen(inner: &Inner, v: &crate::policy::View, e: &Entry, max_ctx: u32, max_gb: f64) -> Option<u32> {
    let id = e.router_id();
    let level = catalog_now(inner).entries.iter().find(|l| l.role == e.role).cloned();
    let same = level.as_ref().is_some_and(|l| l.title() == e.title() && l.file.is_none());
    if same && v.model(&id).is_some_and(|m| m.loaded) {
        return Some(level.as_ref().map_or(max_ctx, |l| ctx_now(inner, l)));
    }
    let mut v = v.clone();
    let windows: Vec<(u32, f64)> = e.costs.iter().filter(|(ctx, _, _)| *ctx < max_ctx && *ctx >= crate::catalog::JOB_MIN_CTX).map(|(ctx, gb, _)| (*ctx, *gb)).collect();
    // Another model of the same level is loaded under the same router id (Qwen4 35B-A3B and Qwen3.6 35B-A3B MTP are
    // both `qwen3.6:35b-coding`): choosing this one sends it away, so the trial keeps it, under an id of its own, as a
    // loaded model that may leave (rc.20 gate: «adesso non entra» of a smaller Heavy choice beside a loaded Qwen4).
    if let Some(now) = v.models.iter().find(|m| m.id == id && m.loaded).cloned() {
        v.models.push(crate::policy::Model { id: format!("{id}#loaded-now"), ..now });
    }
    match v.models.iter_mut().find(|m| m.id == id) {
        Some(m) => {
            m.name = e.title();
            m.ctx = max_ctx;
            m.gb = max_gb;
            m.windows = windows;
            m.loaded = false;
            m.busy = false;
        }
        None => return None,
    }
    let mut trial = inner.policy.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match trial.admit_level(&v, &id, true, true, false, Instant::now()) {
        crate::policy::Decision::Use { id: by, .. } if by == id => Some(trial.window(&id).map_or(max_ctx, |w| w.ctx)),
        _ => None,
    }
}

/// The smaller measured windows `e` may load at (policy `Model::windows`): its catalog costs below its
/// planned window, never for a person's own file («Usa per»), whose costs are not the catalog's.
fn windows_of(e: &Entry) -> Vec<(u32, f64)> {
    if e.file.is_some() {
        return Vec::new();
    }
    e.costs.iter().filter(|(ctx, _, _)| *ctx < e.ctx && *ctx >= crate::catalog::JOB_MIN_CTX).map(|(ctx, gb, _)| (*ctx, *gb)).collect()
}

/// Before `id` loads, after the policy decided it ([`crate::policy::Policy::window`]): its preset takes
/// the window of that decision, the smaller one or back to the planned one, and a smaller one leaves its
/// note for the next answer. Never called for a loaded model: a window never changes under a job.
fn apply_window(inner: &Inner, id: &str) {
    let chosen = inner.policy.lock().unwrap_or_else(|e| e.into_inner()).window(id).cloned();
    let cat = catalog_now(inner);
    let Some(e) = cat.entries.iter().find(|e| e.router_id() == id) else { return };
    let before = inner.window_now.lock().unwrap_or_else(|e| e.into_inner()).get(id).copied();
    let after = chosen.as_ref().map(|w| (w.ctx, w.gb));
    match &chosen {
        Some(w) => {
            eprintln!("[earendel-engine] {id}: loads at a window of {} instead of {} ({:.1} GB free, {:.1} needed at {})", w.ctx, w.planned_ctx, w.free_gb, w.planned_need_gb, w.planned_ctx);
            inner.window_untold.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), w.note());
        }
        None => {
            let mut untold = inner.window_untold.lock().unwrap_or_else(|e| e.into_inner());
            match before {
                // Back at its planned window after a smaller one: the next answer says so.
                Some((ctx, _)) if ctx < e.ctx => {
                    let gb = crate::catalog::entry_memory_gb(e, slots_of(inner, e));
                    let back = crate::policy::Window { role: e.role, name: e.title(), ctx: e.ctx, gb, planned_ctx: e.ctx, planned_need_gb: 0.0, free_gb: 0.0, guard: false };
                    eprintln!("[earendel-engine] {id}: loads at its planned window of {} again (was {ctx})", e.ctx);
                    untold.insert(id.to_string(), back.note());
                }
                _ => {
                    untold.remove(id);
                }
            }
        }
    }
    if before.map(|w| w.0) == after.map(|w| w.0) {
        return;
    }
    {
        let mut now = inner.window_now.lock().unwrap_or_else(|e| e.into_inner());
        match after {
            Some(w) => now.insert(id.to_string(), w),
            None => now.remove(id),
        };
    }
    let window = after.map(|(ctx, _)| (ctx, e.costs.iter().find(|(c, _, _)| *c == ctx).map_or(e.ubatch, |(_, _, u)| *u)));
    if let Some(set) = &inner.cfg.on_window {
        set(id, window);
    }
}

/// The note of a load at a smaller window, once, for the first answer `id` gives after it.
fn take_window_note(inner: &Inner, id: &str) -> Option<String> {
    inner.window_untold.lock().unwrap_or_else(|e| e.into_inner()).remove(id)
}

/// The slots `e` has now.
fn slots_of(inner: &Inner, e: &Entry) -> u32 {
    inner.slots_now.lock().unwrap_or_else(|e| e.into_inner()).get(&e.router_id()).copied().unwrap_or(e.slots.max(1))
}

/// Before Heavy loads: its slots from the memory macOS has available now, beside the models
/// already loaded and the kept ones still to load (2026-10-31: a fixed reserve cannot know Docker's
/// VM or the apps). A loaded Heavy keeps its slots until it loads again.
fn choose_slots(inner: &Inner, id: &str) {
    if inner.cfg.available_memory.is_none() {
        return;
    }
    let cat = catalog_now(inner);
    let Some(e) = cat.entries.iter().find(|e| e.router_id() == id && e.role == Role::Heavy) else { return };
    let Ok(models) = router_models(inner) else { return };
    if models.iter().any(|(m, s)| m == id && in_memory(s)) {
        return;
    }
    let settled = settled_reading(inner, &models);
    let Some((n, read_now, available, pending)) = planned_slots(inner, e, &models, Some(settled)) else { return };
    loading(inner);
    let before = slots_of(inner, e);
    // Every load says what it read, also when the slots stay (final20: no line to tell why two).
    eprintln!("[earendel-engine] {id}: {n} slots for this load ({read_now:.1} GB read, {available:.1} GB within the budget, {pending:.1} GB for kept models still to load)");
    if n == before {
        return;
    }
    if let Some(set) = &inner.cfg.on_slots {
        set(id, n);
    }
    inner.slots_now.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), n);
    if let Some(c) = &inner.cfg.slots {
        c.set_slots(id, n as usize);
    }
}

/// The slots Heavy (`e`) would load with now, and what they come from: GB read, GB within the
/// budget, GB for kept models still to load. None when the memory cannot be read. `settled`, the
/// reading of the window ([`settled_reading`]): its strict figure when lower, and one slot while swap
/// grows ([`crate::policy::heavy_slots`]); without it, the reading of now.
fn planned_slots(inner: &Inner, e: &Entry, models: &[(String, String)], settled: Option<crate::policy::Reading>) -> Option<(u32, f64, f64, f64)> {
    let id = &e.router_id();
    // The same figure as every other decision: the loaded models' weights are not free.
    let read_now = available_now(inner)?;
    let read_now = settled.and_then(|r| r.strict_gb).map_or(read_now, |s| read_now.min(s));
    // What macOS can give back without swap, beside the loaded models' weights: the slots fit in it too.
    let read_now = match inner.cfg.reclaimable_memory.as_ref().and_then(|read| read()) {
        Some(r) => read_now.min(crate::memory::beside_loaded_weights(r, loaded_weights_gb(inner))),
        None => read_now,
    };
    let growth = settled.map_or_else(|| swap_growth(inner), |r| r.swap_growth_gb);
    // The fixed budget is a ceiling too: what it leaves beside the models already loaded.
    let loaded_now: f64 = models.iter().filter(|(m, s)| m != id && in_memory(s)).filter_map(|(m, _)| memory_of(inner, m)).sum();
    let available = match inner.cfg.memory_budget_gb {
        Some(budget) => read_now.min(budget - loaded_now + crate::catalog::AVAILABLE_MARGIN_GB),
        None => read_now,
    };
    // Kept models not loaded yet, and Light whether or not a request kept it yet: it always stays
    // beside Heavy (2026-11-01: Heavy loaded first took Light's room, then Light unloaded it).
    let held = inner.light_held.load(Ordering::SeqCst) || light_yields(inner);
    let pending: f64 = {
        let keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
        let loaded = |m: &str| models.iter().any(|(l, s)| l == m && in_memory(s));
        inner
            .cfg
            .catalog
            .entries
            .iter()
            .map(|e| e.router_id())
            .filter(|m| m != id && !loaded(m))
            .filter(|m| keep.get(m).is_some_and(|k| k.forever) || catalog_now(inner).entries.iter().any(|e| e.router_id() == *m && e.role == Role::Light))
            .filter(|m| !(held && is_light(inner, m)))
            .filter_map(|m| catalog_now(inner).entries.iter().find(|e| e.router_id() == m).map(|e| planned_memory_of(inner, e)))
            .sum()
    };
    let cap = if inner.pressure_capped.load(Ordering::SeqCst) { 1 } else { e.slots.max(1) };
    Some((crate::policy::heavy_slots_for(|n| crate::catalog::entry_memory_gb(e, n), cap, available, pending, growth), read_now, available, pending))
}

fn in_memory(status: &str) -> bool {
    status == "loaded" || status == "loading"
}

/// Whether `need` GB fit: in the memory macOS has available now plus what unloading would free,
/// less [`crate::catalog::AVAILABLE_MARGIN_GB`], when it can be read (Docker's VM and the apps
/// counted as they are); else beside the loaded models within the fixed budget. `None`: no rule.
fn fits(inner: &Inner, available: Option<f64>, need: f64, used: f64, freed: f64) -> Option<bool> {
    // Both rules when both are known: macOS's reading over-counted on 2026-11-01 (documents + Light +
    // Heavy at two slots stayed loaded and swapped 9 GB), so the fixed budget is always a ceiling.
    // A model no larger than what leaves for it never needs more memory than was in use (final27p:
    // Medium, 26.6 GB, in the idle Heavy's 29.0 with a strict reading of 1.5 GB was refused).
    let by_reading = available.map(|a| need + crate::catalog::AVAILABLE_MARGIN_GB <= a + freed || need <= freed);
    let by_budget = inner.cfg.memory_budget_gb.map(|budget| used - freed + need <= budget);
    match (by_reading, by_budget) {
        (Some(a), Some(b)) => Some(a && b),
        (a, b) => a.or(b),
    }
}

/// What macOS has available now, less the weights of the models loaded (file-backed, in use): the
/// figure counts file pages as reclaimable ([`crate::memory::reclaimable_gb_in`]).
fn available_now(inner: &Inner) -> Option<f64> {
    let read = inner.cfg.available_memory.as_ref().and_then(|read| read())?;
    Some(crate::memory::beside_loaded_weights(read, loaded_weights_gb(inner)))
}

/// GB of the weight files (model and projector) of the models loaded now. One short look at the
/// router, never a wait for one that is starting (voice requests read the memory too).
fn loaded_weights_gb(inner: &Inner) -> f64 {
    let Some(models) = models_at_a_glance(inner) else { return 0.0 };
    catalog_now(inner)
        .entries
        .iter()
        .filter(|e| models.iter().any(|(m, s)| *m == e.router_id() && in_memory(s)))
        .filter_map(|e| inner.cfg.store.resolve(e).ok())
        .map(|r| r.size as f64 / 1e9)
        .sum()
}

/// Reads swap now and returns how much it grew within [`FacadeConfig::swap_window`] when that is more
/// than [`SWAP_GROWTH_GB`]: the Mac is paging out now, whatever the reading says. The window starts when
/// the engine's own memory last changed, and a load running now counts nothing ([`crate::policy::swap_growth`]:
/// rc.20 gate, Qwen4 loaded again with its projector at 64K on the swap its own first load pushed out).
fn swap_growth(inner: &Inner) -> Option<f64> {
    let used = inner.cfg.swap.as_ref().and_then(|read| read())?.0;
    let own = *inner.own_change.lock().unwrap_or_else(|e| e.into_inner());
    let loading_now = inner.loads_now.lock().unwrap_or_else(|e| e.into_inner()).values().any(|n| *n > 0);
    let mut seen = inner.swap_seen.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    seen.push_back((now, used));
    while seen.front().is_some_and(|(t, _)| now.duration_since(*t) > inner.cfg.swap_window) {
        seen.pop_front();
    }
    crate::policy::swap_growth(seen.make_contiguous(), own, inner.cfg.pressure_settle, loading_now)
}

/// The engine's own memory changes now (a load starts or ends, a model unloads): the swap guard's window
/// starts again.
fn own_change(inner: &Inner) {
    let now = Instant::now();
    *inner.own_change.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
    // Swap as it is at the change is where the new window starts: growth after it is measured from here.
    if let Some((used, _)) = inner.cfg.swap.as_ref().and_then(|read| read()) {
        inner.swap_seen.lock().unwrap_or_else(|e| e.into_inner()).push_back((now, used));
    }
}

/// Whether `e` runs on the CPU now: a CPU model unless [`place_documents_model`] put it on the GPU.
fn runs_on_cpu(inner: &Inner, e: &Entry) -> bool {
    e.on_cpu && inner.on_cpu_now.lock().unwrap_or_else(|e| e.into_inner()).get(&e.router_id()).copied().unwrap_or(true)
}

/// Before the documents model loads: on the GPU when its room fits beside the models already loaded
/// without unloading any, else on the CPU. final25: on the CPU an attached document of 17 thousand
/// tokens took 3 minutes to index, and the answer went out with the whole document meanwhile.
fn place_documents_model(inner: &Inner, e: &Entry) {
    let Some(set) = &inner.cfg.on_placement else { return };
    if !e.on_cpu {
        return;
    }
    let id = e.router_id();
    let Ok(models) = router_models(inner) else { return };
    if models.iter().any(|(m, s)| *m == id && in_memory(s)) {
        return;
    }
    let used: f64 = models.iter().filter(|(m, s)| *m != id && in_memory(s)).filter_map(|(m, _)| memory_of(inner, m)).sum();
    let need = crate::catalog::entry_memory_gb(e, 1);
    // The rule its load is judged by ([`crate::policy::fit`]), on the same view, with nothing leaving:
    // macOS's own figure counts while swap is steady, the strict one while it grows, the budget is the
    // ceiling. 0.5.0 beside Qwen4: judged by the strict figure alone («0.0 GB read, 58.4 by macOS») it
    // went on the CPU and a 199 KB document took about 7 minutes to index.
    let v = view(inner, &models);
    let ruled = v.budget_gb.is_some() || v.reading.room().is_some();
    let gpu = ruled && crate::policy::fit(&v, &id, need, false, |_: &crate::policy::Model| false).ok;
    if runs_on_cpu(inner, e) == !gpu {
        return;
    }
    if gpu {
        eprintln!("[earendel-engine] {id} on the GPU for this load ({need:.1} GB fit beside {used:.1} GB loaded)");
    } else {
        eprintln!("[earendel-engine] {id} on the CPU for this load (no room on the GPU beside {used:.1} GB loaded)");
    }
    set(&id, !gpu);
    inner.on_cpu_now.lock().unwrap_or_else(|e| e.into_inner()).insert(id, !gpu);
}

/// A model starts or finishes loading now (see [`FacadeConfig::pressure_settle`]).
fn loading(inner: &Inner) {
    *inner.last_load.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    own_change(inner);
}

/// The memory plan for the catalog as it is now; `None` without a fixed budget.
/// The models' budget every memory decision uses: the engine's (with `memory_reserve_gb`), else the
/// default for this Mac's memory; `None` when neither is known.
fn models_budget(inner: &Inner) -> Option<f64> {
    inner.cfg.memory_budget_gb.or_else(|| inner.cfg.memory_bytes.map(crate::catalog::models_budget_gb))
}

fn plan(inner: &Inner) -> Option<crate::plan::Plan> {
    inner.cfg.memory_budget_gb.map(|budget| crate::plan::Plan::with_mode(budget, &catalog_now(inner).entries, inner.cfg.one_model))
}

/// What the memory policy decides from ([`crate::policy::View`]): the catalog's models on disk as the
/// router lists them (`models`; one this engine unloaded in the last seconds counts as gone), Heavy
/// not loaded at the slots it would load with now, and what macOS reads. Never called with
/// `inner.keep` locked.
fn view(inner: &Inner, models: &[(String, String)]) -> crate::policy::View {
    let plan = plan(inner);
    let cat = catalog_now(inner);
    let loaded = |id: &str| loaded_now(inner, models, id);
    let reading = settled_reading(inner, models);
    let gb: Vec<f64> = cat
        .entries
        .iter()
        .map(|e| match e.role {
            Role::Heavy if !loaded(&e.router_id()) => planned_slots(inner, e, models, Some(reading)).map_or_else(|| planned_memory_of(inner, e), |(n, ..)| crate::catalog::entry_memory_gb(e, n)),
            // A model not loaded is judged at its planned window: the policy chooses a smaller one.
            _ if !loaded(&e.router_id()) => planned_memory_of(inner, e),
            _ => memory_of(inner, &e.router_id()).unwrap_or(0.0),
        })
        .collect();
    let keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
    let models = cat
        .entries
        .iter()
        .zip(gb)
        .filter_map(|(e, gb)| {
            let r = inner.cfg.store.resolve(e).ok()?;
            let id = e.router_id();
            let k = keep.get(&id);
            Some(crate::policy::Model {
                name: e.title(),
                ctx: e.ctx,
                windows: windows_of(e),
                loaded: loaded(&id),
                busy: k.is_some_and(|k| k.inflight > 0),
                resident: plan.as_ref().is_some_and(|p| p.is_resident(&id)),
                kept: k.is_some_and(|k| k.forever),
                projector: r.projector.is_some(),
                last_used: k.and_then(|k| k.last_used),
                role: e.role,
                gb,
                cpu_gb: if runs_on_cpu(inner, e) { crate::catalog::entry_memory_gb(e, 1) } else { 0.0 },
                id,
            })
        })
        .collect();
    // One model in memory: an open job holds Light out too (its level is the job's; a chat on Light
    // then goes to it instead of sending it away mid-job), with nothing unloaded for it.
    let job_open = inner.cfg.one_model && open_jobs(inner) > 0;
    crate::policy::View { budget_gb: inner.cfg.memory_budget_gb, models, reading, light_held: inner.light_held.load(Ordering::SeqCst) || job_open }
}

/// Whether `id` is in memory for the policy: listed by the router, and not unloaded by this engine in
/// the last seconds (the router may still list it).
fn loaded_now(inner: &Inner, models: &[(String, String)], id: &str) -> bool {
    let recent = inner.unloaded_at.lock().unwrap_or_else(|e| e.into_inner()).get(id).is_some_and(|t| t.elapsed() < Duration::from_secs(30));
    models.iter().any(|(m, s)| m == id && in_memory(s)) && !recent
}

/// The router's models from one short look, never a wait for a router that is starting.
fn models_at_a_glance(inner: &Inner) -> Option<Vec<(String, String)>> {
    let models = models_in(&models_at_a_glance_raw(inner)?);
    remember_router(inner, &models);
    Some(models)
}

/// [`models_at_a_glance`] as the router answered it.
fn models_at_a_glance_raw(inner: &Inner) -> Option<Value> {
    http::call(inner.cfg.router_port, "GET", "/models", None, Some(Duration::from_secs(2))).ok().filter(|r| r.status == 200).and_then(|r| r.read_all().ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok())
}

/// What macOS reads now, recorded with the GB the engine's own models hold, and the lowest of the
/// window ([`crate::policy::Settle`]): room that appears for a moment outside the engine (an app
/// restarting, final27s) does not count, the engine's own loads and unloads count at once. The reaper
/// samples it every tick.
fn settled_reading(inner: &Inner, models: &[(String, String)]) -> crate::policy::Reading {
    if inner.cfg.memory_budget_gb.is_none() && inner.cfg.available_memory.is_none() {
        return crate::policy::Reading::default();
    }
    let engine_gb: f64 = catalog_now(inner).entries.iter().map(|e| e.router_id()).filter(|id| loaded_now(inner, models, id)).filter_map(|id| memory_of(inner, &id)).sum();
    let now = crate::policy::Reading { strict_gb: available_now(inner), macos_gb: inner.cfg.macos_available.as_ref().and_then(|read| read()), swap_growth_gb: swap_growth(inner) };
    let within = if level_waits(inner, models) { inner.cfg.waiting_window } else { inner.cfg.room_window };
    inner.settle.lock().unwrap_or_else(|e| e.into_inner()).reading_within(Instant::now(), now, engine_gb, within)
}

/// No chat level is loaded and one kept to stay resident is not ([`keep_forever`]: a preload deferred
/// for memory): nothing answers the person until it loads ([`crate::policy::WAITING_WINDOW`]).
fn level_waits(inner: &Inner, models: &[(String, String)]) -> bool {
    let cat = catalog_now(inner);
    let chat: Vec<String> = cat.entries.iter().filter(|e| e.role.chat()).map(|e| e.router_id()).collect();
    if chat.iter().any(|id| loaded_now(inner, models, id)) {
        return false;
    }
    let keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
    chat.iter().any(|id| keep.get(id).is_some_and(|k| k.forever))
}

/// A call of the host's own (`options.earendel_internal`: the classifier, a warm-up), not the
/// person's chat: it never chooses a level.
pub fn internal_call(body: &Value) -> bool {
    body["options"]["earendel_internal"] == json!(true)
}

/// A live routing decision must come from the selected chat actor. Idle primers
/// do not carry this flag and keep the existing background admission policy.
pub(crate) fn selected_router(body: &Value) -> bool {
    internal_call(body) && body["options"]["earendel_selected_router"] == true
}

/// One model in memory: `by`, a chat level not loaded, takes the place of the chat levels in `leave`.
/// They unload, then `by` loads at once, and engine.log says how long each part took (the person
/// waits for both). False when this is not a switch of levels: the request loads `by` as usual. Err
/// when a level did not leave ([`send_away`]): `by` is not loaded beside it.
fn level_switch(inner: &Inner, v: &crate::policy::View, by: &str, leave: &[String]) -> Result<bool, String> {
    let chat = |id: &str| v.model(id).is_some_and(|m| m.role.chat());
    if !chat(by) || v.model(by).is_some_and(|m| m.loaded) || !leave.iter().any(|m| chat(m)) {
        return Ok(false);
    }
    let started = Instant::now();
    send_away(inner, v, by, leave)?;
    window_after_unload(inner, by, leave);
    let unloaded = started.elapsed().as_secs_f64();
    choose_slots(inner, by);
    let loading_from = Instant::now();
    let outcome = load(inner, by);
    let loaded = loading_from.elapsed().as_secs_f64();
    let from = leave.iter().filter(|m| chat(m)).cloned().collect::<Vec<_>>().join(", ");
    match outcome {
        Ok(()) => {
            eprintln!("[earendel-engine] level switch {from} -> {by}: unloaded in {unloaded:.1} s, loaded in {loaded:.1} s, {:.1} s in all", started.elapsed().as_secs_f64());
            Ok(true)
        }
        Err(err) => {
            eprintln!("[earendel-engine] level switch {from} -> {by}: unloaded in {unloaded:.1} s, load failed after {loaded:.1} s ({err}); the request loads it");
            Ok(false)
        }
    }
}

/// Whether Light has yielded its room to Heavy ([`crate::policy`]): its requests go to Heavy.
fn light_yields(inner: &Inner) -> bool {
    inner.policy.lock().unwrap_or_else(|e| e.into_inner()).light_yields()
}

/// The policy's engine.log lines.
fn policy_log(inner: &Inner) {
    for line in inner.policy.lock().unwrap_or_else(|e| e.into_inner()).take_log() {
        eprintln!("[earendel-engine] {line}");
    }
}

/// Unloads the idle models a decision sends away so `id` loads; a resident leaves only for the
/// person's choice or, Light, for Heavy. Err when one did not leave (the router refused its unload,
/// audit 2026-11-29 #12): `id` must not load beside it, and the sentence says what happened and what
/// to do; the model still counts as loaded for the next decision.
fn send_away(inner: &Inner, v: &crate::policy::View, id: &str, unload_ids: &[String]) -> Result<(), String> {
    for m in unload_ids {
        let how = if v.model(m).is_some_and(|x| x.resident) { "unloaded explicitly" } else { "unloaded" };
        let gb = v.model(m).map_or(0.0, |x| x.gb);
        eprintln!("[earendel-engine] {m} {how} to make room for {id} ({gb:.1} GB; {} GB read)", v.reading.strict_gb.map_or("?".into(), |a| format!("{a:.1}")));
        if let Err(why) = unload(inner, m) {
            return Err(trf!("{} non si carica: {} non ha lasciato la memoria ({}). Riprova tra poco; se succede ancora, riavvia Earendel.", label_of(inner, id), label_of(inner, m), why));
        }
    }
    Ok(())
}

/// Option A (Giuseppe, 2026-12-09, bug 060): once the models `left` left for `id`, the window is chosen
/// again from a fresh reading of macOS ([`crate::policy::Policy::rewindow`]), so a level loads at its planned
/// window whenever that fits then. Not the settled reading: it keeps the lowest of the last two minutes, taken
/// while they still held their memory (rc.18 gate: Inkling at 128K from «0.0 GB read» with Qwen4 still loaded).
/// macOS is read again for [`FacadeConfig::fresh_reading_wait`] while the planned window does not fit: memory
/// a model left shows in macOS's reading only some time after the router says it is unloaded (rc.18 gate 2:
/// «24.1 by macOS» 0.3 s after Qwen4's 41.4 GB left, and Inkling then ran at 256K).
fn window_after_unload(inner: &Inner, id: &str, left: &[String]) {
    if left.is_empty() || (inner.cfg.memory_budget_gb.is_none() && inner.cfg.available_memory.is_none()) {
        return;
    }
    let start = Instant::now();
    let deadline = start + inner.cfg.fresh_reading_wait;
    let v = loop {
        let Ok(models) = router_models(inner) else { return };
        if loaded_now(inner, &models, id) {
            return;
        }
        let mut v = view(inner, &models);
        v.reading = crate::policy::Reading { strict_gb: available_now(inner), macos_gb: inner.cfg.macos_available.as_ref().and_then(|read| read()), swap_growth_gb: swap_growth(inner) };
        let mut trial = inner.policy.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // Only the planned window ends the wait: a smaller one, or none, may be the reading not caught up yet.
        if trial.rewindow(&v, id, left, start.elapsed().as_secs_f64()) == crate::policy::Rewindow::Planned || Instant::now() >= deadline {
            break v;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    inner.policy.lock().unwrap_or_else(|e| e.into_inner()).rewindow(&v, id, left, start.elapsed().as_secs_f64());
    policy_log(inner);
    apply_window(inner, id);
}

/// What the person calls the catalog model with router id `id` (its level), else the id.
fn label_of(inner: &Inner, id: &str) -> String {
    catalog_now(inner).entries.iter().find(|e| e.router_id() == id).map(|e| e.role.label().to_string()).unwrap_or_else(|| id.to_string())
}

/// A request is about to load `id` (the router loads it with the request): engine.log says so with
/// what it read, so every load leaves a line (final27t: a swap increase could be told apart from the
/// engine only by the router's child processes).
fn says_it_loads(v: &crate::policy::View, id: &str) {
    let Some(m) = v.model(id).filter(|m| !m.loaded) else { return };
    let read = |r: Option<f64>| r.map_or("?".to_string(), |g| format!("{g:.1}"));
    let gb = if m.cpu_gb > 0.0 { format!("{:.1} GB on the CPU", m.cpu_gb) } else { format!("{:.1} GB", m.gb) };
    eprintln!("[earendel-engine] {id} loads for a request ({gb}; {} GB read, {} by macOS)", read(v.reading.strict_gb), read(v.reading.macos_gb));
}

/// `id` stays kept forever, so [`rewarm`] loads it once it fits.
fn keep_forever(inner: &Inner, id: &str) {
    let mut keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
    let k = keep.entry(id.to_string()).or_default();
    k.forever = true;
    k.deadline = None;
}

/// Before `id` is used by a caller that did not ask [`crate::policy::Policy::admit`]: the idle models
/// the policy sends away so it fits ([`crate::policy::Policy::room_for`]), none when it cannot fit.
/// Err when one of them did not leave ([`send_away`], audit 2026-11-29 #12): `id` must not load
/// beside it, so the caller refuses its request (or skips its load) with the sentence.
fn make_room(inner: &Inner, id: &str, explicit: bool) -> Result<(), String> {
    if inner.cfg.memory_budget_gb.is_none() && inner.cfg.available_memory.is_none() {
        return Ok(());
    }
    let Ok(models) = router_models(inner) else { return Ok(()) };
    if models.iter().any(|(m, s)| m == id && in_memory(s)) {
        return Ok(());
    }
    if inner.light_held.load(Ordering::SeqCst) && is_light(inner, id) {
        eprintln!("[earendel-engine] {id} loaded on request during a job (a chat message)");
    }
    let v = view(inner, &models);
    let leave = inner.policy.lock().unwrap_or_else(|e| e.into_inner()).room_for(&v, id, explicit);
    send_away(inner, &v, id, &leave)
}

/// macOS's memory pressure held at "warn" or worse for [`FacadeConfig::pressure_hold`]: an idle
/// Heavy with more than one slot is unloaded, and [`rewarm`] brings it back with one, which it keeps
/// for the session (final20: the helpers filled Heavy's cache after its load, Docker and the apps
/// grew, swap reached 39.9 GB; the load-time decision never looked again). A busy Heavy steps down
/// the moment its running requests end, and new requests wait for that (final27v: a job kept it busy,
/// and «memory pressure held 695 s» came 11 minutes late).
fn relieve_pressure(inner: &Inner) {
    let Some(read) = &inner.cfg.pressure else { return };
    step_down_when_idle(inner);
    let high = read().is_some_and(|level| level >= 2);
    let mut since = inner.pressure_since.lock().unwrap_or_else(|e| e.into_inner());
    // A load raises the pressure while it maps the model (final22, twice at start: Heavy loaded with
    // two slots, "memory pressure held 30 s", unloaded and loaded again with one).
    let settling = inner.last_load.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < inner.cfg.pressure_settle);
    {
        let mut calm = inner.calm_since.lock().unwrap_or_else(|e| e.into_inner());
        if high {
            *calm = None;
        } else if calm.get_or_insert_with(Instant::now).elapsed() >= inner.cfg.pressure_recover && inner.pressure_capped.load(Ordering::SeqCst) {
            // final25: the cap held for the whole session, and Heavy never had two slots again.
            eprintln!("[earendel-engine] memory pressure normal for {:.0} s: Heavy may take its slots again", inner.cfg.pressure_recover.as_secs_f64());
            inner.pressure_capped.store(false, Ordering::SeqCst);
            *calm = None;
            drop(calm);
            reload_with_room(inner, "the pressure is normal");
        }
    }
    if !high || settling {
        *since = None;
        return;
    }
    let started = *since.get_or_insert_with(Instant::now);
    if started.elapsed() < inner.cfg.pressure_hold {
        return;
    }
    let Ok(models) = router_models(inner) else { return };
    for e in catalog_now(inner).entries.iter().filter(|e| e.role == Role::Heavy && slots_of(inner, e) > 1) {
        let id = e.router_id();
        let idle = inner.keep.lock().unwrap_or_else(|e| e.into_inner()).get(&id).is_none_or(|k| k.inflight == 0);
        if !models.iter().any(|(m, s)| *m == id && in_memory(s)) {
            continue;
        }
        if idle {
            eprintln!("[earendel-engine] memory pressure held {:.0} s: {id} unloaded, back with one slot", started.elapsed().as_secs_f64());
            // Refused: the pressure still holds, and the next tick tries again.
            if unload(inner, &id).is_ok() {
                inner.pressure_capped.store(true, Ordering::SeqCst);
                *since = None;
            }
        } else {
            let mut step = inner.step_down.lock().unwrap_or_else(|e| e.into_inner());
            if step.is_none() {
                eprintln!("[earendel-engine] memory pressure held {:.0} s: {id} goes to one slot once its running requests end; new ones wait for it", started.elapsed().as_secs_f64());
                inner.pressure_capped.store(true, Ordering::SeqCst);
                *step = Some((id, Instant::now()));
            }
        }
    }
}

/// «one»: the level that stood in for another ([`Inner::stand_in`]) is not the level in use, so once its
/// requests end it leaves and comes back with one slot; it never keeps its slots beside the level it
/// keeps out (the trottola, 2026-11-24: Qwen3.6 35B with 3 slots, 32.6 GB, for a job on Qwen3.8 27B).
fn stand_in_leaves(inner: &Inner) {
    let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
    let Some(id) = inner.stand_in.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    if inner.keep.lock().unwrap_or_else(|e| e.into_inner()).get(&id).is_some_and(|k| k.inflight > 0) {
        return;
    }
    *inner.stand_in.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let Some(models) = models_at_a_glance(inner) else { return };
    if !loaded_now(inner, &models, &id) {
        return;
    }
    eprintln!("[earendel-engine] {id} unloaded: it stood in for another level and is not the level in use; it comes back with one slot");
    match unload(inner, &id) {
        Ok(()) => inner.pressure_capped.store(true, Ordering::SeqCst),
        // Still loaded: it leaves at a later tick.
        Err(_) => *inner.stand_in.lock().unwrap_or_else(|e| e.into_inner()) = Some(id),
    }
}

/// Light a job could not send away when it opened ([`job_open`]): busy then, it leaves once its
/// requests end; refused by the router (audit 2026-11-29 #12), it is tried again every
/// [`unload_retry`] until it leaves. A job that ended, or a Light no longer loaded, ends it.
fn held_light_leaves(inner: &Inner) {
    // Its lock is never held while waiting for the room lock ([`job_open`] takes it with the room held).
    let set = |at: Option<Instant>| *inner.light_leave_retry.lock().unwrap_or_else(|e| e.into_inner()) = at;
    let Some(at) = *inner.light_leave_retry.lock().unwrap_or_else(|e| e.into_inner()) else { return };
    if !inner.light_held.load(Ordering::SeqCst) {
        return set(None);
    }
    if Instant::now() < at {
        return;
    }
    let Some(light_id) = catalog_now(inner).entries.iter().find(|e| e.role == Role::Light).map(Entry::router_id) else { return set(None) };
    let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(models) = router_models(inner) else { return };
    if !loaded_now(inner, &models, &light_id) {
        return set(None);
    }
    // A chat message answered by Light now: tried at the next tick after it.
    if inner.keep.lock().unwrap_or_else(|e| e.into_inner()).get(&light_id).is_some_and(|k| k.inflight > 0) {
        return;
    }
    match unload(inner, &light_id) {
        Ok(()) => {
            eprintln!("[earendel-engine] {light_id} unloaded for the job on a later try");
            set(None);
        }
        Err(_) => set(Instant::now().checked_add(unload_retry(inner))),
    }
}

/// Heavy waiting to step down ([`relieve_pressure`]) and idle now: unloaded, back with one slot.
/// Whether no step-down waits any more.
fn step_down_when_idle(inner: &Inner) -> bool {
    let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
    let mut step = inner.step_down.lock().unwrap_or_else(|e| e.into_inner());
    let Some((id, since)) = step.clone() else { return true };
    if inner.keep.lock().unwrap_or_else(|e| e.into_inner()).get(&id).is_some_and(|k| k.inflight > 0) {
        return false;
    }
    *step = None;
    drop(step);
    eprintln!("[earendel-engine] {id} unloaded {:.0} s after held pressure called for it, once its requests ended: back with one slot", since.elapsed().as_secs_f64());
    // A refusal is in engine.log and the requests waiting for the step-down go on with the slots it
    // has; it is not dropped: while the pressure holds, [`relieve_pressure`]'s next tick finds this
    // Heavy idle with its slots and sends it away again (its hold already passed), until it leaves.
    let _ = unload(inner, &id);
    true
}

/// A request for `id` while it waits to step down: it starts once the running ones end and the
/// model is unloaded, so the router loads it again with one slot (at most the answer's time limit).
fn wait_for_step_down(inner: &Inner, id: &str) {
    let until = Instant::now() + WAIT_LIMIT;
    while inner.step_down.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|(m, _)| m == id) {
        if step_down_when_idle(inner) || Instant::now() >= until {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// One developer job open in the engine (audit 2026-11-29, #7). The host's jobs come with their id
/// and their host (`{"id": …, "owner": …}` on open and close; the owner is the host's port, the same
/// after a restart). Such a job stays open until its close, until its host's declaration
/// (`POST /earendel/jobs/declare`, sent when the host starts and every minute) no longer lists it, or
/// until that host has been silent for `job_declare_max`: a job of any length keeps its hold, a
/// crashed host's jobs end when it starts again (or when nothing restarts it), and another host
/// never ends them. A job without an owner (an older caller) ends `job_hold_max` after its last
/// model request.
#[derive(Debug, Clone)]
struct JobOpen {
    /// Local actor admitted for this job while it owns the single model slot.
    actor: Option<String>,
    id: Option<String>,
    owner: Option<String>,
    /// The opening, then its owner's last declaration listing it; without an owner, the last model
    /// request ([`touch_jobs`]).
    seen: Instant,
}

/// A short printable name (a job's `id`, its host's `owner`), or none.
fn short_name(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|id| !id.is_empty() && id.len() <= 128 && !id.chars().any(char::is_control)).map(str::to_string)
}

/// A developer job without an owner no longer holds Light out after this long without a request.
const JOB_HOLD_MAX: Duration = Duration::from_secs(3 * 3600);
/// A host that declared nothing for this long (five of its declarations) no longer holds jobs open.
const JOB_DECLARE_MAX: Duration = Duration::from_secs(5 * 60);

fn is_light(inner: &Inner, id: &str) -> bool {
    catalog_now(inner).entries.iter().any(|e| e.router_id() == id && e.role == Role::Light)
}

/// Developer jobs open now, wherever jobs are counted (audit 2026-11-29: they were dropped only
/// while Light was held out, so a job never closed kept the engine busy for good in one-model mode).
/// A job whose host has been silent for `job_declare_max` is dropped; one without a host, after
/// `job_hold_max` without a model request ([`JobOpen`]).
fn open_jobs(inner: &Inner) -> usize {
    let mut jobs = inner.jobs.lock().unwrap_or_else(|e| e.into_inner());
    jobs.retain(|j| j.seen.elapsed() < if j.owner.is_some() { inner.cfg.job_declare_max } else { inner.cfg.job_hold_max });
    jobs.len()
}

/// The open jobs as (owner, job id), after [`open_jobs`] dropped the ended ones.
fn open_job_ids(inner: &Inner) -> Vec<(String, String)> {
    open_jobs(inner);
    inner.jobs.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(|j| Some((j.owner.clone()?, j.id.clone()?))).collect()
}

/// A cloud hold bound to a host's job stays while that host has the job open (`<pid>-<nonce>` ids
/// under its owner name, opened and declared by the host); one whose host is gone is dropped.
fn prune_cloud_holds(inner: &Inner) {
    let Some(cloud) = &inner.cfg.cloud else { return };
    let open = open_job_ids(inner);
    cloud.prune_holds(&|owner, host| open.iter().any(|(o, id)| o == owner && id.strip_prefix(host).is_some_and(|rest| rest.starts_with('-'))));
}

/// A model request starts or ends: the holds of the jobs without a host run again from now.
/// Requests carry no job id, so any request refreshes every such job; one the host never closed
/// still goes `job_hold_max` after the last request. A job with a host lives by its declarations.
fn touch_jobs(inner: &Inner) {
    let now = Instant::now();
    inner.jobs.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().filter(|j| j.owner.is_none()).for_each(|j| j.seen = now);
}

/// Whether Light is still kept out for open jobs; holds older than `job_hold_max` are dropped.
fn light_still_held(inner: &Inner) -> bool {
    if !inner.light_held.load(Ordering::SeqCst) {
        return false;
    }
    if open_jobs(inner) == 0 {
        inner.light_held.store(false, Ordering::SeqCst);
        eprintln!("[earendel-engine] job hold expired: Light may load again");
        return false;
    }
    true
}

/// An idle Heavy loaded with fewer slots than the memory now allows is unloaded; [`rewarm`] loads it
/// again with them.
fn reload_with_room(inner: &Inner, why: &str) {
    let cat = catalog_now(inner);
    let Some(heavy) = cat.entries.iter().find(|e| e.role == Role::Heavy) else { return };
    let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(models) = router_models(inner) else { return };
    let id = heavy.router_id();
    let idle = inner.keep.lock().unwrap_or_else(|e| e.into_inner()).get(&id).is_none_or(|k| k.inflight == 0);
    let now = slots_of(inner, heavy);
    if !idle || !models.iter().any(|(m, s)| *m == id && in_memory(s)) || now >= heavy.slots.max(1) {
        return;
    }
    let others: Vec<(String, String)> = models.iter().filter(|(m, _)| *m != id).cloned().collect();
    let Some((planned, ..)) = planned_slots(inner, heavy, &others, None) else { return };
    if planned <= now {
        return;
    }
    eprintln!("[earendel-engine] {id} unloaded to load again with {planned} slots ({why}; {now} now)");
    let _ = unload(inner, &id);
}

/// A developer job opens (the host, before its first model call). Light only serves the chat, so
/// when macOS's memory pressure is at "warn" or worse, or Heavy has fewer slots than the Mac's size
/// allows (one, on final22), Light is unloaded and kept out until the last job closes, and an idle
/// Heavy that would get more slots without Light beside it is unloaded to load again with them
/// (final22: Light's 11 GB stayed loaded, unused, while four helpers waited for Heavy's one slot).
/// A chat message during the job loads Light on request, as always.
fn job_open(inner: &Inner, id: Option<String>, owner: Option<String>) {
    let open = {
        let mut jobs = inner.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(j) = id.as_ref().and_then(|id| jobs.iter_mut().find(|j| j.id.as_ref() == Some(id) && j.owner == owner)) {
            j.seen = Instant::now();
            eprintln!("[earendel-engine] job {} opened again ({} open): counted once", id.as_deref().unwrap_or(""), jobs.len());
            return;
        }
        jobs.push(JobOpen { id, owner, actor: None, seen: Instant::now() });
        jobs.len()
    };
    if inner.light_held.load(Ordering::SeqCst) {
        eprintln!("[earendel-engine] job opened ({open} open): Light already kept out");
        return;
    }
    // One model in memory: Light is never beside Heavy, so its leaving frees nothing; reloading Heavy
    // for «the room Light left» cost a full load per job (collaudo-app build 8, 40 GB Q8 + MTP).
    if inner.cfg.one_model {
        eprintln!("[earendel-engine] job opened ({open} open): one model in memory, nothing to make room for");
        return;
    }
    let cat = catalog_now(inner);
    let Some(heavy) = cat.entries.iter().find(|e| e.role == Role::Heavy) else { return };
    let cat = catalog_now(inner);
    let Some(light) = cat.entries.iter().find(|e| e.role == Role::Light) else { return };
    let pressure = inner.cfg.pressure.as_ref().and_then(|read| read());
    let slots = slots_of(inner, heavy);
    let limited = pressure.is_some_and(|p| p >= 2) || slots <= 1 || slots < heavy.slots.max(1);
    let level = pressure.map_or("?".to_string(), |p| p.to_string());
    if !limited {
        eprintln!("[earendel-engine] job opened ({open} open): Light stays (pressure {level}, {} has {slots} slots)", heavy.router_id());
        return;
    }
    inner.light_held.store(true, Ordering::SeqCst);
    // Light's room is Heavy's now: the cap of held pressure no longer stands (final25: Light was
    // unloaded for the job and Heavy stayed at one slot).
    inner.pressure_capped.store(false, Ordering::SeqCst);
    let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(models) = router_models(inner) else { return };
    let loaded = |id: &str| models.iter().any(|(m, s)| m == id && in_memory(s));
    let idle = |id: &str| inner.keep.lock().unwrap_or_else(|e| e.into_inner()).get(id).is_none_or(|k| k.inflight == 0);
    let light_id = light.router_id();
    if loaded(&light_id) && idle(&light_id) {
        eprintln!("[earendel-engine] job opened ({open} open): {light_id} unloaded for the job (pressure {level}, {} has {slots} slots)", heavy.router_id());
        if unload(inner, &light_id).is_err() {
            // Still loaded beside Heavy: tried again a little later while the job holds it out.
            eprintln!("[earendel-engine] {light_id} is tried again in {:.0} s while the job runs", unload_retry(inner).as_secs_f64());
            *inner.light_leave_retry.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now().checked_add(unload_retry(inner));
        }
    } else {
        eprintln!("[earendel-engine] job opened ({open} open): {light_id} kept out for the job, {} (pressure {level}, {} has {slots} slots)",
            if loaded(&light_id) { "unloaded once idle" } else { "not loaded" }, heavy.router_id());
        if loaded(&light_id) {
            // [`held_light_leaves`] waits for its running requests to end, then sends it away.
            *inner.light_leave_retry.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
    }
    // A loaded Heavy runs the job as it is: it is never unloaded only for more slots or room (final
    // build, «two»: every job paid «unloaded to load again with the room Light left», 25.4 GB read
    // again, to come back with the one slot it had). The room Light leaves serves Heavy's next load.
    let heavy_id = heavy.router_id();
    if loaded(&heavy_id) && slots < heavy.slots.max(1) {
        eprintln!("[earendel-engine] {heavy_id} keeps its {slots} slots for the job: a loaded model is not reloaded for room");
    }
}

/// A developer job closes: the one with that id and host, or without an id the last one opened
/// without one (an id not open closes nothing else). With the last one, Light may load again.
fn job_close(inner: &Inner, id: Option<String>, owner: Option<String>) {
    let open = {
        let mut jobs = inner.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let at = match &id {
            Some(id) => jobs.iter().position(|j| j.id.as_ref() == Some(id) && j.owner == owner),
            None => jobs.iter().rposition(|j| j.id.is_none()),
        };
        match at {
            Some(i) => {
                jobs.remove(i);
            }
            None => {
                eprintln!("[earendel-engine] job close for {}: not open ({} open)", id.as_deref().unwrap_or("a job without id"), jobs.len());
                return;
            }
        }
        jobs.len()
    };
    if open > 0 {
        eprintln!("[earendel-engine] job closed ({open} open)");
        return;
    }
    release_after_jobs(inner);
}

/// A host's jobs (`POST /earendel/jobs/declare`, `{"owner": …, "ids": [...]}`), sent when it starts
/// and every minute: they replace that host's jobs. One of its jobs not listed (it crashed and
/// started again) ends now, a listed one stays open from now, and one not open yet (the engine
/// restarted) opens. Other hosts' jobs are left as they are.
fn jobs_declare(inner: &Inner, owner: String, ids: Vec<String>) {
    let owner = Some(owner);
    let (dropped, added) = {
        let mut jobs = inner.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let before = jobs.len();
        jobs.retain(|j| j.owner != owner || j.id.as_ref().is_some_and(|id| ids.contains(id)));
        let dropped = before - jobs.len();
        let now = Instant::now();
        jobs.iter_mut().filter(|j| j.owner == owner).for_each(|j| j.seen = now);
        let added: Vec<String> = ids.iter().filter(|id| !jobs.iter().any(|j| j.owner == owner && j.id.as_ref() == Some(*id))).cloned().collect();
        (dropped, added)
    };
    if dropped > 0 {
        eprintln!("[earendel-engine] the host on {} declared {} job(s): {dropped} no longer open (a host that ended without closing them)", owner.as_deref().unwrap_or(""), ids.len());
    }
    for id in added {
        job_open(inner, Some(id), owner.clone());
    }
    if open_jobs(inner) == 0 && dropped > 0 {
        release_after_jobs(inner);
    }
}

/// No job is open any more: Light may load again. [`rewarm`] brings it back when it fits, and an
/// idle Heavy loaded with Light's room is unloaded so both load again side by side.
fn release_after_jobs(inner: &Inner) {
    if !inner.light_held.swap(false, Ordering::SeqCst) {
        eprintln!("[earendel-engine] job closed (0 open)");
        return;
    }
    let cat = catalog_now(inner);
    let (Some(heavy), Some(light)) = (cat.entries.iter().find(|e| e.role == Role::Heavy), cat.entries.iter().find(|e| e.role == Role::Light)) else { return };
    let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(models) = router_models(inner) else { return };
    let loaded = |id: &str| models.iter().any(|(m, s)| m == id && in_memory(s));
    let (light_id, heavy_id) = (light.router_id(), heavy.router_id());
    let used: f64 = models.iter().filter(|(_, s)| in_memory(s)).filter_map(|(m, _)| memory_of(inner, m)).sum();
    let need = crate::catalog::memory_gb(Role::Light, 1);
    let heavy_idle = inner.keep.lock().unwrap_or_else(|e| e.into_inner()).get(&heavy_id).is_none_or(|k| k.inflight == 0);
    // With the plan Light fits beside Heavy at the plan's slots: Heavy goes back to them when it took
    // Light's room during the job, and never unloads otherwise.
    let room_for_light = match plan(inner) {
        Some(p) => slots_of(inner, heavy) > p.slots_for(Role::Heavy).unwrap_or(1),
        None => fits(inner, available_now(inner), need, used, 0.0) == Some(false) && slots_of(inner, heavy) > 1,
    };
    if !loaded(&light_id) && loaded(&heavy_id) && heavy_idle && room_for_light {
        eprintln!("[earendel-engine] job closed: {heavy_id} unloaded so {light_id} fits again; both load again");
        let _ = unload(inner, &heavy_id);
    } else {
        eprintln!("[earendel-engine] job closed: {light_id} may load again");
    }
}

/// The jobs open, whether Light is kept out, and each model's slots as the job will find them: a
/// Heavy not loaded now counts the slots it will load with.
fn job_reply(inner: &Inner) -> Response {
    let loaded = router_models(inner).unwrap_or_default();
    let slots = |e: &Entry| -> u32 {
        let id = e.router_id();
        if e.role == Role::Heavy && !loaded.iter().any(|(m, s)| *m == id && in_memory(s)) {
            if let Some((n, ..)) = planned_slots(inner, e, &loaded, Some(settled_reading(inner, &loaded))) {
                return n;
            }
        }
        slots_of(inner, e)
    };
    let models: serde_json::Map<String, Value> = catalog_now(inner).entries.iter().map(|e| (e.name.clone(), json!(slots(e)))).collect();
    let cat = catalog_now(inner);
    let limited: Vec<&str> = cat.entries.iter().filter(|e| slots(e) < e.slots.max(1)).map(|e| e.name.as_str()).collect();
    let open = open_jobs(inner);
    Response::json(200, &json!({"jobs": open, "light_held": inner.light_held.load(Ordering::SeqCst), "light_yields": light_yields(inner), "models": models, "memory_limited": limited}))
}

/// A kept model loaded at a smaller window only because swap was growing ([`crate::policy::Window::guard`]) is
/// unloaded once swap has been steady for [`FacadeConfig::swap_window`] since the engine's own last change, no job
/// is open, nothing runs on it and no request started on it within that window; [`rewarm`] loads it again at the largest window that fits then, and its next
/// answer says so (coordinator's decision, 2026-12-11: rc.20 gate, Qwen4 stayed at 64K after its projector arrived). Once per
/// steady window, so it never unloads and loads in a loop.
fn widen_when_steady(inner: &Inner) {
    if inner.cfg.memory_budget_gb.is_none() && inner.cfg.available_memory.is_none() {
        return;
    }
    let window = inner.cfg.swap_window;
    // Steady for a whole window measured after the grace of the engine's own last change.
    if inner.own_change.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < inner.cfg.pressure_settle + window) {
        return;
    }
    if !inner.jobs.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        return;
    }
    let candidates: Vec<String> = {
        let policy = inner.policy.lock().unwrap_or_else(|e| e.into_inner());
        catalog_now(inner).entries.iter().map(|e| e.router_id()).filter(|id| policy.window(id).is_some_and(|w| w.guard)).collect()
    };
    if candidates.is_empty() {
        return;
    }
    let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(models) = router_models(inner) else { return };
    for id in candidates {
        // Only a model something loads again: kept with no deadline, and idle: nothing running on it and no request
        // started within the guard's window, so never between the rounds of an answer that calls tools.
        let kept_idle = inner.keep.lock().unwrap_or_else(|e| e.into_inner()).get(&id).is_some_and(|k| k.forever && k.inflight == 0 && k.last_used.is_none_or(|t| t.elapsed() >= window));
        if !kept_idle || !loaded_now(inner, &models, &id) {
            continue;
        }
        if inner.widened_at.lock().unwrap_or_else(|e| e.into_inner()).get(&id).is_some_and(|t| t.elapsed() < window) {
            continue;
        }
        let v = view(inner, &models);
        let (now_ctx, to) = {
            let policy = inner.policy.lock().unwrap_or_else(|e| e.into_inner());
            (policy.window(&id).map(|w| w.ctx), policy.widen(&v, &id))
        };
        let (Some(now_ctx), Some(to)) = (now_ctx, to) else { continue };
        let read = |g: Option<f64>| g.map_or("?".to_string(), |g| format!("{g:.1}"));
        eprintln!(
            "[earendel-engine] {id} unloaded to load again at {to} instead of {now_ctx}: swap steady for {:.0} s, idle, and its window was smaller only because swap was growing ({} GB read, {} by macOS)",
            window.as_secs_f64(),
            read(v.reading.strict_gb),
            read(v.reading.macos_gb)
        );
        inner.widened_at.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), Instant::now());
        let _ = unload(inner, &id);
    }
}

/// Kept models (`keep_alive` forever: Light and Heavy) not loaded are loaded again once no request is
/// running and they fit ([`crate::policy::Policy::tick`]: Light back beside Heavy, else the first
/// kept resident that fits, Light first). A timer never loads while a request runs: the load would
/// queue behind it.
fn rewarm(inner: &Inner) {
    if inner.cfg.memory_budget_gb.is_none() && inner.cfg.available_memory.is_none() {
        return;
    }
    let paused = || inner.idle_released.load(Ordering::SeqCst);
    if paused() { return; }
    {
        // Nothing kept: no need to ask the router (a voice-only engine has none to answer).
        let keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
        if keep.values().any(|k| k.inflight > 0) || !keep.values().any(|k| k.forever) {
            return;
        }
    }
    light_still_held(inner);
    let Ok(models) = router_models(inner) else { return };
    let v = view(inner, &models);
    let action = inner.policy.lock().unwrap_or_else(|e| e.into_inner()).tick(&v, Instant::now());
    policy_log(inner);
    let Some(crate::policy::Action::Load { id, unload: leave }) = action else { return };
    if inner.rewarm_after.lock().unwrap_or_else(|e| e.into_inner()).get(&id).is_some_and(|t| Instant::now() < *t) {
        return;
    }
    let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
    // The operator may have released memory while this tick waited for room.
    if paused() { return; }
    if inner.keep.lock().unwrap_or_else(|e| e.into_inner()).values().any(|k| k.inflight > 0) {
        return;
    }
    if let Err(why) = send_away(inner, &v, &id, &leave) {
        eprintln!("[earendel-engine] {id} not loaded again: {why}");
        return;
    }
    if v.model(&id).is_some_and(|m| !m.loaded) {
        apply_window(inner, &id);
        window_after_unload(inner, &id, &leave);
    }
    choose_slots(inner, &id);
    let need = memory_of(inner, &id).unwrap_or_else(|| v.model(&id).map_or(0.0, |m| m.gb));
    let used: f64 = v.models.iter().filter(|m| m.loaded).map(|m| m.gb).sum();
    eprintln!("[earendel-engine] {id} loaded again ({need:.1} GB, {used:.1} GB loaded)");
    if let Err(err) = load(inner, &id) {
        eprintln!("[earendel-engine] {id} not loaded again: {err}");
        inner.rewarm_after.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Instant::now() + RELOAD_WINDOW);
    }
}

/// Separate user demand from speculative work and background indexing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadSource { Demand, Speculative, Embedding }

/// Marks a request on `id`; the guard sets the deadline when the request ends.
struct InFlight<'a> {
    inner: &'a Inner,
    id: String,
    keep: Option<Option<Duration>>,
}

impl<'a> InFlight<'a> {
    /// A preload: the person asked for this model, so it may send Heavy away ([`make_room`]).
    fn preload(inner: &'a Inner, id: &str, requested: &Value) -> Result<InFlight<'a>, String> {
        InFlight::enter(inner, id, requested, true, LoadSource::Demand)
    }

    /// Err when a model sent away to make room for `id` did not leave ([`make_room`]): nothing is
    /// marked, and the caller must not use `id` (the router would load it beside that model).
    fn enter(inner: &'a Inner, id: &str, requested: &Value, explicit: bool, source: LoadSource) -> Result<InFlight<'a>, String> {
        wait_for_step_down(inner, id);
        touch_jobs(inner);
        let (fresh, used_before) = {
            let mut keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
            let fresh = !keep.contains_key(id);
            let k = keep.entry(id.into()).or_default();
            k.inflight += 1;
            (fresh, k.last_used.replace(Instant::now()))
        };
        {
            let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
            let admit = if source == LoadSource::Speculative && inner.idle_released.load(Ordering::SeqCst) {
                Err("memory released by user".into())
            } else {
                choose_slots(inner, id);
                make_room(inner, id, explicit)
            };
            if let Err(why) = admit {
                eprintln!("[earendel-engine] {id} not used: {why}");
                // The mark undone as it was: no deadline set, no keep left for a model never used.
                let mut keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(k) = keep.get_mut(id) {
                    k.inflight = k.inflight.saturating_sub(1);
                    if k.inflight == 0 {
                        k.last_used = used_before;
                    }
                    if fresh && k.inflight == 0 && !k.forever && k.deadline.is_none() {
                        keep.remove(id);
                    }
                }
                return Err(why);
            }
            if source == LoadSource::Demand {
                inner.idle_released.store(false, Ordering::SeqCst);
            }
            // The router loads it with this request if it is not loaded.
            inner.unloaded_at.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        }
        Ok(InFlight { inner, id: id.into(), keep: keep_alive(requested) })
    }
}

impl InFlight<'_> {
    /// The same mark, owned, for a stream that outlives this call: never let go in between, where
    /// a `keep_alive: 0` or a step-down would unload the model answering (audit 2026-11-29).
    fn hold(self, inner: Arc<Inner>) -> HeldInFlight {
        let mut me = std::mem::ManuallyDrop::new(self);
        HeldInFlight { inner, id: std::mem::take(&mut me.id), keep: me.keep }
    }
}

/// [`InFlight`] moved into a streamed answer ([`InFlight::hold`]).
struct HeldInFlight {
    inner: Arc<Inner>,
    id: String,
    keep: Option<Option<Duration>>,
}

impl Drop for HeldInFlight {
    fn drop(&mut self) {
        leave(&self.inner, &self.id, self.keep);
    }
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        leave(self.inner, &self.id, self.keep);
    }
}

/// The person chose `id` in the chat (founder, 2026-12-11: «rimane in memoria sempre il modello scelto dall'utente
/// in quel momento»): it is kept until they choose another, whatever keep its chat asks ([`leave`]). The level
/// chosen before, when not one the plan keeps anyway, gets the default keep from now, as any model not kept.
fn choose(inner: &Inner, id: &str) {
    let before = inner.chosen_level.lock().unwrap_or_else(|e| e.into_inner()).replace(id.to_string());
    let Some(before) = before.filter(|b| b != id) else { return };
    if plan(inner).is_some_and(|p| p.is_resident(&before)) {
        return;
    }
    let mut keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = keep.get_mut(&before) {
        k.forever = false;
        k.deadline = inner.cfg.keep_alive_default.and_then(|d| Instant::now().checked_add(d));
        eprintln!("[earendel-engine] {before} is no longer the chosen level ({id} is): it may leave when idle");
    }
}

/// A request on `id` ends: its deadline from `requested_keep` ([`keep_alive`]), unloaded at once
/// for a zero one when no other request runs.
fn leave(inner: &Inner, id: &str, requested_keep: Option<Option<Duration>>) {
    {
        let default = inner.cfg.keep_alive_default;
        touch_jobs(inner);
        let job_open = open_jobs(inner) > 0;
        let unload_now = {
            let mut keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
            let k = keep.entry(id.to_string()).or_default();
            k.inflight = k.inflight.saturating_sub(1);
            let chosen = inner.chosen_level.lock().unwrap_or_else(|e| e.into_inner()).as_deref() == Some(id);
            match requested_keep {
                // The level the person chose stays until they choose another ([`choose`]); a zero keep still unloads.
                Some(Some(d)) if chosen && !d.is_zero() => {
                    k.forever = true;
                    k.deadline = None;
                }
                None if chosen => {
                    k.forever = true;
                    k.deadline = None;
                }
                Some(None) => {
                    k.forever = true;
                    k.deadline = None;
                }
                // A job's turns ask for 30m: a model kept forever stays kept (live final27d: after the
                // job the idle Heavy was unloaded for Light, then loaded again for the answer).
                Some(Some(d)) if job_open && k.forever && !d.is_zero() => {}
                Some(Some(d)) => {
                    k.deadline = Instant::now().checked_add(d);
                    k.forever = k.deadline.is_none();
                }
                None => {
                    if !k.forever {
                        k.deadline = default.and_then(|d| Instant::now().checked_add(d));
                        k.forever = k.deadline.is_none();
                    }
                }
            }
            // The documents model goes soon after its last use, whatever the caller asked.
            let embedding = catalog_now(inner).entries.iter().any(|e| e.role == Role::Embedding && e.router_id() == id);
            if embedding {
                let soon = Instant::now().checked_add(inner.cfg.embedding_idle);
                if k.forever || k.deadline.is_none_or(|d| soon.is_some_and(|s| d > s)) {
                    k.forever = false;
                    k.deadline = soon;
                }
            }
            let now = matches!(requested_keep, Some(Some(d)) if d.is_zero()) && k.inflight == 0;
            if now {
                keep.remove(id);
            }
            now
        };
        if unload_now && unload(inner, id).is_err() {
            retry_unload_later(inner, id);
        }
    }
}

fn not_found(name: &str) -> Response {
    Response::error(404, &format!("model '{name}' not found"))
}

fn parse(req: &Request) -> Result<Value, Response> {
    if req.body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(&req.body).map_err(|e| Response::error(400, &format!("invalid JSON: {e}")))
}

/// The entry and files for a caller's model name.
fn model(inner: &Inner, name: &str) -> Result<Resolved, Response> {
    let cat = catalog_now(inner);
    let e = inner.cfg.store.canonical(name, &cat).ok_or_else(|| not_found(name))?;
    // Kept on the external disk and that disk unplugged: say so, not «not found».
    inner.cfg.store.resolve(e).map_err(|why| if inner.cfg.store.disconnected(e) { Response::error(404, &why) } else { not_found(name) })
}

/// A pinned model not on disk yet that downloads will bring (downloads on).
fn pending(inner: &Inner, name: &str) -> Option<Entry> {
    if inner.cfg.registry.is_empty() {
        return None;
    }
    inner.cfg.store.canonical(name, &catalog_now(inner)).filter(|e| inner.cfg.store.resolve(e).is_err()).cloned()
}

/// A chat level that fits this Mac's budget but is not in the background's order (Heavy where it is
/// not the working level, plan::download_order): downloaded when the person chooses it, not at start.
fn on_request(inner: &Inner, e: &Entry) -> bool {
    !inner.cfg.registry.is_empty()
        && e.role.chat()
        && !inner.cfg.background.is_empty()
        && !inner.cfg.background.contains(&e.name)
        && inner.cfg.memory_budget_gb.is_some_and(|b| crate::catalog::entry_memory_gb(e, 1) <= b + 1e-9)
        && inner.cfg.store.resolve(e).is_err()
}

/// A model whose file failed its checksum and was removed (the start's check, audit 2026-11-29 #8)
/// is downloaded again now, as a level the person chose is ([`request_download`]): its row says
/// `why` until it is downloaded, a failure is tried again, a pause ends it and the bar's resume
/// starts it again. With downloads off its row fails with `why` and what to do instead.
fn repair(inner: &Arc<Inner>, name: &str, why: &str) {
    let Some(e) = catalog_now(inner).entries.iter().find(|e| e.name == name).cloned() else { return };
    if inner.cfg.registry.is_empty() {
        inner.cfg.downloads.fail(&e.name, &trf!("{}. I download sono spenti su questo Mac: con \"allow_pull\": true in model-engine.json e un riavvio di Earendel si scarica di nuovo.", why));
        return;
    }
    inner.cfg.downloads.set_note(&e.name, Some(why));
    inner.repairs.lock().unwrap_or_else(|p| p.into_inner()).insert(e.name.clone());
    request_download_because(inner, &e, "its file failed its checksum");
}

/// The person chose `e` (the chat's model selector, Impostazioni › Modelli): its download starts now,
/// with its progress in `/earendel/downloads` and in the stand-in's note. One thread per model; a
/// failure is tried again after `retry_after`, as the background's models are; a pause ends it, and
/// the bar's resume starts it again ([`resume_chosen`]).
fn request_download(inner: &Arc<Inner>, e: &Entry) {
    request_download_because(inner, e, "the person chose it");
}

/// [`request_download`], its log line saying `why`.
fn request_download_because(inner: &Arc<Inner>, e: &Entry, why: &str) {
    if !inner.chosen.lock().unwrap_or_else(|p| p.into_inner()).insert(e.name.clone()) {
        return;
    }
    if !inner.cfg.downloads.paused() {
        inner.cfg.downloads.set_state(&e.name, State::Downloading);
    }
    eprintln!("[earendel-engine] {} downloads because {why}", e.name);
    let (inner, e) = (inner.clone(), e.clone());
    let spawned = std::thread::Builder::new().name("download on request".into()).spawn({
        let (inner, e) = (inner.clone(), e.clone());
        move || {
            loop {
                // No setup check stands before this one (a level chosen in the chat): the background's floor.
                match pull_tracked(&inner, &e, &mut |_| {}, &inner.cfg.downloads.pause, DOWNLOAD_DISK_FLOOR_GB) {
                    Ok(()) => {
                        inner.repairs.lock().unwrap_or_else(|p| p.into_inner()).remove(&e.name);
                        break;
                    }
                    Err(err) if err == crate::pull::PAUSED || inner.cfg.downloads.paused() => break,
                    Err(err) => eprintln!("[earendel-engine] download of {} failed: {err}; it is tried again in {} s", e.name, inner.cfg.retry_after.as_secs()),
                }
                let since = Instant::now();
                while since.elapsed() < inner.cfg.retry_after && !inner.cfg.downloads.paused() {
                    std::thread::sleep(Duration::from_millis(100));
                }
                if inner.cfg.downloads.paused() {
                    break;
                }
            }
            inner.chosen.lock().unwrap_or_else(|p| p.into_inner()).remove(&e.name);
        }
    });
    if spawned.is_err() {
        inner.chosen.lock().unwrap_or_else(|p| p.into_inner()).remove(&e.name);
    }
}

/// The bar's resume: a level the person chose, or a model being repaired ([`repair`]), whose download
/// stopped (paused, failed) goes on.
fn resume_chosen(inner: &Arc<Inner>) {
    let repairs = inner.repairs.lock().unwrap_or_else(|p| p.into_inner()).clone();
    for e in catalog_now(inner).entries.iter().filter(|e| on_request(inner, e) || repairs.contains(&e.name)) {
        if inner.cfg.downloads.get(&e.name).is_some_and(|p| matches!(p.state, State::Paused | State::Failed | State::Downloading)) {
            request_download(inner, e);
        }
    }
}

/// Keeps [`Inner::loaded_with_projector`] for a model with a projector, from the requests that reach it: one
/// loaded (or about to load) while its projector is missing is blind; one that loads with it on disk sees. A
/// picture for a blind model, its projector now on disk, loads it again once nothing is answering on it, so it
/// never reaches an instance that answers HTTP 500.
fn reload_if_blind(inner: &Inner, id: &str, projector_now: bool, picture: bool) {
    let known = inner.loaded_with_projector.lock().unwrap_or_else(|e| e.into_inner()).get(id).copied();
    if !projector_now {
        inner.loaded_with_projector.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), false);
        return;
    }
    if known == Some(true) {
        return;
    }
    let loaded = models_at_a_glance(inner).is_some_and(|m| loaded_now(inner, &m, id));
    if loaded && known == Some(false) {
        if !picture {
            return;
        }
        while inner.keep.lock().unwrap_or_else(|e| e.into_inner()).get(id).is_some_and(|k| k.inflight > 0) {
            std::thread::sleep(Duration::from_millis(250));
        }
        eprintln!("[earendel-engine] {id} was loaded before its picture projector arrived: loaded again with it");
        if unload(inner, id).is_err() {
            return;
        }
    }
    inner.loaded_with_projector.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), true);
}

/// Whether the request carries a picture: Ollama's `images` on the prompt or on a message.
fn carries_images(body: &Value) -> bool {
    let some = |v: &Value| v.as_array().is_some_and(|i| !i.is_empty());
    some(&body["images"]) || body["messages"].as_array().is_some_and(|m| m.iter().any(|m| some(&m["images"])))
}

/// "si sta ancora scaricando (45 %, circa 12 min)", "è in coda per il download", …
fn waiting_text(inner: &Inner, e: &Entry) -> String {
    // Kept on the external disk and that disk unplugged: nothing will download it.
    if inner.cfg.store.disconnected(e) {
        return tr("non è disponibile: disco non collegato").to_string();
    }
    match inner.cfg.downloads.get(&e.name) {
        Some(p) if p.state == State::Downloading => earendel_host::heavy_model::downloading_text(p.percent(), p.eta_s),
        Some(p) if p.state == State::Failed => tr("non si è ancora scaricato: riprovo tra poco").to_string(),
        _ => tr("è in coda per il download").to_string(),
    }
}

/// Prefer the working model while the chosen level downloads. At first start that
/// level may itself be missing, so use an available smaller level.
fn stand_in(inner: &Inner, e: &Entry) -> Option<Resolved> {
    if !e.role.chat() {
        return None;
    }
    let cat = catalog_now(inner);
    plan(inner).and_then(|p| p.working_level())
        .into_iter()
        .chain([Role::Medium, Role::Light])
        .filter(|r| *r != e.role)
        .filter_map(|r| cat.entries.iter().find(|x| x.role == r))
        .find_map(|x| inner.cfg.store.resolve(x).ok())
}

/// The slot cache's template probe renders «no reasoning» with what `id`'s family reads for it, never
/// an effort the template refuses (Qwen4-35B-A3B and «none»: «Unexpected reasoning effort none» in
/// llama-server.log at every load, rc.3).
fn tell_thinking_off(inner: &Inner, id: &str, control: earendel_core::thinking::Control) {
    if let Some(c) = &inner.cfg.slots {
        c.set_thinking_off(id, earendel_core::thinking::apply(control, &json!(false), None).vars);
    }
}

fn metadata(inner: &Inner, r: &Resolved) -> Option<Map<String, Value>> {
    let mut cache = inner.meta.lock().unwrap_or_else(|e| e.into_inner());
    cache.entry(r.model.clone()).or_insert_with(|| crate::gguf::metadata(&r.model).ok()).clone()
}

// Only the answer has this key. Classifiers have a separate wait-turn key.
fn answer_turn(body: &Value) -> Option<&str> {
    let turn = if job_request(body) { body[earendel_job::ollama::JOB_ANSWER].as_str().or(body["options"]["earendel_turn"].as_str()) }
        else { body["options"]["earendel_turn"].as_str() };
    turn.filter(|t| !t.is_empty() && t.len() <= 80)
}

/// Keep the answering model and its applied level when known (the last 200 turns).
fn remember_applied(inner: &Inner, turn: &str, identity: Value, reported: Option<crate::cloud::ReportedModel>) {
    let mut list = inner.applied.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|row| row.turn != turn);
    list.push_back(AppliedModel { turn: turn.into(), identity, reported });
    while list.len() > 200 {
        list.pop_front();
    }
}

/// `GET /earendel/reasoning/applied?turn=a,b`: answering model and available reasoning metadata.
fn applied_for(inner: &Inner, query: &str) -> Value {
    let wanted: Vec<&str> = query.split('&').filter_map(|kv| kv.strip_prefix("turn=")).flat_map(|v| v.split(',')).filter(|t| !t.is_empty()).take(100).collect();
    let list = inner.applied.lock().unwrap_or_else(|e| e.into_inner());
    let found: Map<String, Value> = list.iter().filter(|row| wanted.contains(&row.turn.as_str())).map(|row| {
        let mut identity = row.identity.clone();
        if let Some(model) = row.reported.as_ref().and_then(|slot| slot.get()) {
            identity["provider_model"] = json!(model);
        }
        (row.turn.clone(), identity)
    }).collect();
    json!({"turns": found})
}

/// `GET /earendel/reasoning`: for each chat model on this Mac, the levels its template really has
/// and its defaults (earendel_core::thinking), keyed by the caller's name, with the model's title.
fn reasoning_table(inner: &Inner) -> Value {
    let mut models = Map::new();
    for e in catalog_now(inner).entries.iter().filter(|e| e.role.chat()) {
        let Ok(r) = inner.cfg.store.resolve(e) else { continue };
        let family = earendel_core::thinking::family_of(metadata(inner, &r).as_ref());
        let mut row = earendel_core::thinking::describe(&family);
        row["title"] = json!(e.title());
        models.insert(e.name.clone(), row);
    }
    if let Some(cloud) = inner.cfg.cloud.as_ref().filter(|c| c.config().enabled) {
        cloud.chatgpt().add_reasoning_rows(&mut models);
    }
    json!({"models": models})
}

/// How long a request waits for a model to step down or an embedding: 15 minutes, as the
/// answer limit was before 2026-11-29 (a wait, not the length of an answer).
pub const WAIT_LIMIT: Duration = Duration::from_secs(900);

/// The longest a working llama-server goes without sending a piece of an answer once it has started
/// (review of 2026-11-29: the length budget of before, ≈ 9 h, never stopped a stuck server in practice).
/// The longest gap is one reading step: llama-server reads a prompt in steps of at most the preset's
/// batch-size (512 tokens) and reports each one (`return_progress`); at the slowest reading measured
/// (80 tokens/s, core reasoning::READ_TOKENS_PER_S) a step takes 6.4 s, and ten times that for a Mac in
/// swap (generation fell from ≈ 55 to 8 tokens/s, LEARNINGS 2026-11): 64 s. Generating, a token comes
/// far more often. Before the first piece a model load may come first: `load_timeout` (900 s) more.
pub const SILENCE_BETWEEN: Duration = Duration::from_secs(READ_STEP_TOKENS * SWAP_SLOWDOWN / SLOWEST_READ_TOKENS_PER_S);
/// The preset's batch-size (preset.rs, role_files.rs): one reading step of llama-server.
const READ_STEP_TOKENS: u64 = 512;
/// The slowest prompt reading measured, tokens per second (core reasoning::READ_TOKENS_PER_S).
const SLOWEST_READ_TOKENS_PER_S: u64 = 80;
/// How much slower a step may run while the Mac swaps (≈ 7× measured, rounded up).
const SWAP_SLOWDOWN: u64 = 10;

/// The silence a request to llama-server for `id` may keep ([`FacadeConfig::silence_between`]): a model
/// load before its first piece, and a wait behind the model's other requests in flight (each watched
/// the same way), which do not count; nor does the time the router is still loading the model (from
/// memory, [`loading_now`]): a load is never cut by the load timeout (9ce7cd04).
fn silence(inner: &Arc<Inner>, id: &str) -> http::Silence {
    let (inner2, id2) = (inner.clone(), id.to_string());
    let (inner3, id3) = (inner.clone(), id.to_string());
    http::Silence {
        first: inner.cfg.load_timeout + inner.cfg.silence_between,
        between: inner.cfg.silence_between,
        queued: Some(Box::new(move || waiting_its_turn(&inner2, &id2))),
        alive: Some(Box::new(move || server_alive(&inner3, &id3))),
        probe_every: inner.cfg.heartbeat,
    }
}

/// The request waits behind the model's other requests in flight, or for its load.
fn waiting_its_turn(inner: &Inner, id: &str) -> bool {
    (!inner.cfg.slots.as_ref().is_some_and(|c| c.slots(id) == 1)
        && inner.keep.lock().unwrap_or_else(|e| e.into_inner()).get(id).is_some_and(|k| k.inflight > 1))
        || loading_now(inner).contains(&id.to_string())
}

/// Whether the model's server is alive while it sends nothing (live test 2026-11-30, item 9: Inkling 2
/// Mini wrote 3,863 tokens of a whole answer with nothing streamed, and was stopped and unloaded as
/// silent). Alive: a slot processing (whatever its counters say: reasoning, one long prompt batch), a
/// request waiting its turn or a load, or a /slots that cannot be read (busy restoring a slot, another
/// shape) while /health answers. Dead: the router cannot reach the model's process, /slots unreadable
/// and /health not answering, or /slots showing nothing processing.
fn server_alive(inner: &Inner, id: &str) -> bool {
    if waiting_its_turn(inner, id) {
        return true;
    }
    if let Ok(answer) = router_call(inner, "GET", &format!("/slots?model={id}"), None, Some(Duration::from_secs(10))) {
        let status = answer.status;
        if let Ok(body) = answer.read_all() {
            if status == 200 {
                if let Some(all) = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v.as_array().cloned()).filter(|all| all.iter().any(|s| s["is_processing"].is_boolean())) {
                    return all.iter().any(|s| s["is_processing"] == true);
                }
            }
            if child_gone(status, &body) {
                return false;
            }
        }
    }
    router_call(inner, "GET", &format!("/health?model={id}"), None, Some(Duration::from_secs(10))).is_ok_and(|r| r.status == 200)
}

fn capabilities(inner: &Inner, r: &Resolved) -> Vec<&'static str> {
    if r.entry.embedding {
        return vec!["embedding"];
    }
    let template = metadata(inner, r).and_then(|m| m.get("tokenizer.chat_template").and_then(Value::as_str).map(str::to_string));
    let chat = matches!(r.entry.role, Role::Light | Role::Medium | Role::Heavy);
    let mut caps = vec!["completion"];
    if template.as_deref().map_or(chat, |t| t.contains("tools")) {
        caps.push("tools");
    }
    // From what the template reads (earendel_core::thinking), never a literal marker: Gemma 4 writes
    // `<|think|>` and was reported as not thinking, so its jobs sent think: false (2026-11-29).
    if earendel_core::thinking::can_think(metadata(inner, r).as_ref(), template.as_deref().map_or(chat, |t| t.contains("<think>"))) {
        caps.push("thinking");
    }
    if r.projector.is_some() {
        caps.push("vision");
    }
    caps
}

fn modified_at(r: &Resolved) -> String {
    let t = std::fs::metadata(&r.model).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    let d = t.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    translate::rfc3339(d.as_secs() as i64, d.subsec_nanos())
}

fn details(inner: &Inner, r: &Resolved) -> Value {
    let family = metadata(inner, r).and_then(|m| m.get("general.architecture").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
    json!({"parent_model": "", "format": "gguf", "family": family, "families": [family], "parameter_size": "", "quantization_level": entry_quantization(&r.entry)})
}

fn tag_of(inner: &Inner, name: &str, r: &Resolved) -> Value {
    let mut tag = json!({"name": name, "model": name, "modified_at": modified_at(r), "size": r.size, "digest": r.entry.manifest_digest, "details": details(inner, r)});
    if r.entry.role.chat() && r.entry.ctx > 0 {
        tag["earendel_prompt_preflight"] = json!(true);
    }
    // The model reads pictures itself: its projector is on disk and loads with it (2026-12-11). The host
    // offers a job's view_image and sends a chat's photo by this.
    if r.projector.is_some() {
        tag["earendel_vision"] = json!(true);
    }
    tag
}

fn tags(inner: &Inner) -> Response {
    let mut models = vec![];
    for e in &catalog_now(inner).entries {
        if let Ok(r) = inner.cfg.store.resolve(e) {
            models.push(tag_of(inner, &e.name, &r));
        }
    }
    // Listed so callers can choose them now (answered by a stand-in until ready); "pending"
    // tells setup that the files are not there yet.
    for e in &catalog_now(inner).entries {
        if pending(inner, &e.name).is_some() {
            models.push(json!({"name": e.name, "model": e.name, "modified_at": translate::now_rfc3339(), "size": 0, "digest": e.manifest_digest,
                "details": {"parent_model": "", "format": "pending", "family": "", "families": [], "parameter_size": "", "quantization_level": ""}}));
        }
    }
    for (alias, target) in inner.cfg.store.aliases() {
        if let Some(r) = target.as_str().and_then(|t| catalog_now(inner).find(t).cloned()).and_then(|e| inner.cfg.store.resolve(&e).ok()) {
            models.push(tag_of(inner, &alias, &r));
        }
    }
    // Cloud models only when they are on, their provider has a key and they have prices, or the
    // ChatGPT plan is signed in.
    if let Some(cloud) = &inner.cfg.cloud {
        for (name, label, family) in cloud.listed() {
            models.push(json!({"name": name, "model": name, "modified_at": translate::now_rfc3339(), "size": 0, "digest": "",
                "details": {"parent_model": "", "format": "cloud", "family": family, "families": [family],
                            "parameter_size": "", "quantization_level": "", "label": label}}));
        }
    }
    // The host reads the memory mode here: with one model the classifier never thinks (chat_agent).
    Response::json(200, &json!({"models": models, "compact_router": true, "memory_mode": if inner.cfg.one_model { "one" } else { "two" }}))
}

fn ps(inner: &Inner) -> Response {
    let loaded = match router_models(inner) {
        Ok(m) => m,
        Err(e) => return Response::error(500, &e),
    };
    let keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut models = vec![];
    for (id, status) in loaded {
        if status != "loaded" && status != "sleeping" {
            continue;
        }
        let cat = catalog_now(inner);
        let Some(e) = cat.entries.iter().find(|e| e.router_id() == id) else { continue };
        let Ok(r) = inner.cfg.store.resolve(e) else { continue };
        // What it takes: llama-server's own measure with the slots it has now (memory_gb), at the smaller
        // window of its last load when it has one.
        let window = inner.window_now.lock().unwrap_or_else(|e| e.into_inner()).get(&id).map(|w| w.1);
        let size = (window.unwrap_or_else(|| crate::catalog::entry_memory_gb(e, slots_of(inner, e))) * 1e9) as u64;
        let expires = match keep.get(&id) {
            Some(k) if k.forever => "2318-01-01T00:00:00.000000000Z".to_string(),
            Some(Keep { deadline: Some(d), .. }) => {
                let left = d.saturating_duration_since(Instant::now());
                let at = SystemTime::now() + left;
                let d = at.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
                translate::rfc3339(d.as_secs() as i64, d.subsec_nanos())
            }
            _ => translate::now_rfc3339(),
        };
        let mut m = tag_of(inner, &e.name, &r);
        m["size"] = json!(size);
        m["size_vram"] = json!(size);
        m["expires_at"] = json!(expires);
        m["context_length"] = json!(ctx_now(inner, e));
        // The host's classifier reasons first only on a model measured to gain from it (a person's
        // own file in the level is not).
        m["router_thinks"] = json!(e.router_thinks && e.file.is_none());
        models.push(m);
    }
    Response::json(200, &json!({"models": models}))
}

fn show(inner: &Inner, body: &Value) -> Response {
    let name = body["model"].as_str().or_else(|| body["name"].as_str()).unwrap_or("");
    if let Some((_, _, family)) = inner.cfg.cloud.as_ref().filter(|_| name.starts_with(crate::cloud::PREFIX)).and_then(|c| c.listed().into_iter().find(|(n, _, _)| n == name)) {
        return Response::json(200, &json!({"modelfile": "", "parameters": "", "template": "", "license": "",
            "details": {"parent_model": "", "format": "cloud", "family": family, "families": [family], "parameter_size": "", "quantization_level": ""},
            "model_info": {}, "capabilities": ["completion", "tools", "vision"], "modified_at": translate::now_rfc3339()}));
    }
    let r = match model(inner, name) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let parameters: Vec<String> = r.params.iter().map(|(k, v)| format!("{k:<30} {v}")).collect();
    let arch = metadata(inner, &r).and_then(|m| m.get("general.architecture").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
    let mut info = Map::new();
    info.insert("general.architecture".into(), json!(arch));
    info.insert(format!("{arch}.context_length"), json!(ctx_served(inner, &r.entry)));
    Response::json(
        200,
        &json!({
            "modelfile": "", "parameters": parameters.join("\n"), "template": "", "license": "",
            "details": details(inner, &r), "model_info": info, "capabilities": capabilities(inner, &r),
            "modified_at": modified_at(&r),
        }),
    )
}

/// Waits until the router reports `id` loaded (Ollama's preload answers after the load). A model
/// whose weights are locked in memory loads once more without the lock when that fails.
fn load(inner: &Inner, id: &str) -> Result<(), String> {
    // Loaded again: no longer one the router may still list after an unload ([`view`]).
    inner.unloaded_at.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    let result = load_once(inner, id);
    let locked = catalog_now(inner).entries.iter().any(|e| e.router_id() == id && e.mlock);
    let Err(why) = &result else { return result };
    let Some(drop_lock) = inner.cfg.on_mlock_failed.as_ref().filter(|_| locked) else { return result };
    if !inner.mlock_dropped.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string()) {
        return result;
    }
    eprintln!("[earendel-engine] {id} did not load with its weights locked in memory ({why}): loading it without the lock");
    drop_lock(id);
    load_once(inner, id)
}

fn load_once(inner: &Inner, id: &str) -> Result<(), String> {
    if let Some(c) = &inner.cfg.slots {
        c.forget(id);
    }
    let _named = LoadingNow::start(inner, id);
    loading(inner);
    if let Some(e) = catalog_now(inner).entries.iter().find(|e| e.router_id() == id && e.mmproj.is_some()) {
        let with = inner.cfg.store.resolve(e).is_ok_and(|r| r.projector.is_some());
        inner.loaded_with_projector.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), with);
    }
    // A failure still listed from an earlier load is not this one's ([`LoadWatch`]).
    let failed_before = models_at_a_glance_raw(inner).and_then(|v| load_status(&v, id)).is_some_and(|(_, failed, _)| failed);
    let (status, body) = router_post(inner, "/models/load", &json!({"model": id}))?;
    if status != 200 {
        let text = String::from_utf8_lossy(&body).to_string();
        if !text.contains("already") {
            return Err(format!("llama-server could not load {id}: {text}"));
        }
    }
    let mut watch = LoadWatch { failed_before, loading_seen: false };
    let mut missed: Option<Instant> = None;
    // No clock ends a load the router is working on (founder: a slow model is never cut, only a
    // dead process). The load ends when it is loaded, when its server stops ([`LoadWatch`]), when
    // the router stays silent ([`LOAD_POLLS_MISSED`]), or when nothing at all has been loading for
    // `load_timeout`: a load the router accepted and never started.
    let mut busy = Instant::now();
    loop {
        // One look that does not answer (the router busy while the model maps) is not a failed load;
        // a router that stays silent for [`LOAD_POLLS_MISSED`] is.
        let asked = Instant::now();
        let listed = match router_get(inner, "/models") {
            Ok(v) => v,
            Err(e) if missed.get_or_insert(asked).elapsed() >= LOAD_POLLS_MISSED => return Err(e),
            Err(_) => {
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
        };
        missed = None;
        let status = load_status(&listed, id);
        let models = models_in(&listed);
        remember_router(inner, &models);
        // This model, or one it waits behind in the router's queue, is loading: the router works.
        if models.iter().any(|(_, s)| s == "loading") {
            busy = Instant::now();
        }
        match watch.step(&load_name(&catalog_now(inner), id), status) {
            Some(Ok(())) => {
                loading(inner);
                return Ok(());
            }
            Some(Err(why)) => return Err(why),
            None if busy.elapsed() >= inner.cfg.load_timeout => {
                return Err(format!(
                    "llama-server never started loading {id}: nothing was loading for {}s after it was asked. Restart Earendel and try again; llama-server.log has the reason.",
                    inner.cfg.load_timeout.as_secs()
                ))
            }
            None => std::thread::sleep(Duration::from_millis(250)),
        }
    }
}

/// The model a load failure names: its title and the router id (`Inkling 2 Mini (qwen3.6-35b-coding)`),
/// so the person reads which model's server stopped, not only the level's caller name.
fn load_name(catalog: &Catalog, id: &str) -> String {
    catalog.entries.iter().find(|e| e.router_id() == id).map_or_else(|| id.to_string(), |e| format!("{} ({id})", e.title()))
}

/// How long the looks at `/models` may go unanswered while a model loads, from the first one that
/// did, before the load fails (each look waits 10 s at most; a router that is gone fails the first).
const LOAD_POLLS_MISSED: Duration = Duration::from_secs(30);

/// `id`'s status as the router lists it: its value (`loaded`, `loading`, `unloaded`, …), whether its
/// last load failed, and the exit code of its server. llama-server's router lists a child that
/// exited while loading as `{"value": "unloaded", "failed": true, "exit_code": N}`, never as "failed".
fn load_status(listed: &Value, id: &str) -> Option<(String, bool, Option<i64>)> {
    let m = listed["data"].as_array()?.iter().find(|m| m["id"] == id)?;
    Some(match &m["status"] {
        Value::Object(s) => (s.get("value").and_then(Value::as_str).unwrap_or("").to_string(), s.get("failed").and_then(Value::as_bool).unwrap_or(false), s.get("exit_code").and_then(Value::as_i64)),
        Value::String(s) => (s.clone(), false, None),
        _ => (String::new(), false, None),
    })
}

/// One load as its looks at `/models` show it ([`load_once`]).
struct LoadWatch {
    /// The router listed a failure before this load was asked: not this load's until it is seen loading.
    failed_before: bool,
    loading_seen: bool,
}

impl LoadWatch {
    /// `Some` when the load ended: loaded, or failed with what happened and what to do. `None` while
    /// it loads, or waits its turn in the router's queue (listed `unloaded`, with no time limit here).
    fn step(&mut self, id: &str, status: Option<(String, bool, Option<i64>)>) -> Option<Result<(), String>> {
        const NEXT: &str = "Free memory or choose a smaller model, then try again; llama-server.log has the reason.";
        let (value, failed, exit_code) = status?;
        match value.as_str() {
            "loaded" => Some(Ok(())),
            "loading" => {
                self.loading_seen = true;
                None
            }
            "failed" | "error" => Some(Err(format!("llama-server could not load {id}: its server stopped while loading. {NEXT}"))),
            _ if failed && (self.loading_seen || !self.failed_before) => {
                let code = exit_code.map_or(String::new(), |c| format!(" (exit code {c})"));
                Some(Err(format!("llama-server could not load {id}: its server stopped while loading{code}. {NEXT}")))
            }
            "unloaded" if self.loading_seen => Some(Err(format!("llama-server could not load {id}: it was loading and is no longer in memory. Try again; llama-server.log has the reason."))),
            _ => None,
        }
    }
}

/// Reloads of one model whose server died, within [`RELOAD_WINDOW`]: then the error stands.
pub const MAX_RELOADS: usize = 3;
pub const RELOAD_WINDOW: Duration = Duration::from_secs(600);

/// The router could not reach the model's own server (2026-10-30: Heavy's child stopped, its port
/// closed, and the router kept listing it as loaded and answering 500 to every request).
fn child_gone(status: u16, body: &[u8]) -> bool {
    let text = String::from_utf8_lossy(body).to_ascii_lowercase();
    status >= 500 && (text.contains("establish connection") || text.contains("connection refused") || text.contains("could not connect"))
}

/// Unloads and loads `id` again, at most [`MAX_RELOADS`] times per [`RELOAD_WINDOW`]. True when
/// the model is loaded again.
fn revive(inner: &Inner, id: &str, sent: Instant) -> bool {
    // Requests that saw the same failure together reload it once: the others wait here and find it
    // reloaded after they were sent (final25: three requests at once, three reloads, the last killed).
    let mut revived = inner.revived.lock().unwrap_or_else(|e| e.into_inner());
    if revived.get(id).is_some_and(|t| *t > sent) {
        return true;
    }
    let again = revive_once(inner, id);
    revived.insert(id.to_string(), Instant::now());
    again
}

fn revive_once(inner: &Inner, id: &str) -> bool {
    {
        let mut reloads = inner.reloads.lock().unwrap_or_else(|e| e.into_inner());
        let recent = reloads.entry(id.to_string()).or_default();
        recent.retain(|t| t.elapsed() < RELOAD_WINDOW);
        if recent.len() >= MAX_RELOADS {
            return false;
        }
        recent.push(Instant::now());
    }
    eprintln!("[earendel-engine] {id}: its llama-server is gone (connection refused) while the router lists it as loaded; reloading it");
    // A refused unload is in engine.log; the load below says whether the model is back.
    let _ = unload(inner, id);
    load(inner, id).is_ok()
}

fn dead_model_error(name: &str) -> Response {
    Response::error(500, &trf!("Il modello {} non risponde: il suo server si è fermato e ricaricarlo non è bastato. Riavvia Earendel.", name))
}

/// Each message of an OpenAI request as `role:kind(length)` (`str`, `list[text,image_url]`, `none`),
/// with `+tool_calls` when it has them: the shape a chat template checks, without any of the text.
fn message_shapes(request: &Value) -> String {
    let Some(messages) = request["messages"].as_array() else { return "none".into() };
    messages
        .iter()
        .map(|m| {
            let role = m["role"].as_str().unwrap_or("?");
            let kind = match &m["content"] {
                Value::String(t) => format!("str({})", t.chars().count()),
                Value::Array(parts) => format!("list[{}]", parts.iter().map(|p| p["type"].as_str().unwrap_or("?")).collect::<Vec<_>>().join(",")),
                Value::Null => "none".into(),
                _ => "other".into(),
            };
            let calls = if m["tool_calls"].as_array().is_some_and(|c| !c.is_empty()) { "+tool_calls" } else { "" };
            format!("{role}:{kind}{calls}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn upstream_error(status: u16, body: &[u8], probe: Option<&Entry>) -> Response {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let msg = v["error"]["message"].as_str().or_else(|| v["error"].as_str()).map(str::to_string).unwrap_or_else(|| String::from_utf8_lossy(body).to_string());
    let status = if status == 400 || status == 404 { status } else { 500 };
    match probe {
        Some(entry) => Response::json(status, &json!({"error":msg, "probe_model":level_and_model(entry)})),
        None => Response::error(status, &msg),
    }
}

/// `/api/chat` and `/api/generate`.
/// A cloud model's request goes through the cloud gate; when the gate may not or could not send
/// it, the configured local model answers instead and its answer starts by saying why. Every other
/// request is the local engine's.
///
/// A cloud model answers only Earendel itself (`from_earendel`: the request carried the cloud pass,
/// [`crate::cloud::Cloud::from_earendel`]) and, for a developer job's request, only while a job on
/// that model holds its estimate ([`crate::cloud::Cloud::job_in_force`]). Any other request for one
/// is refused before anything leaves the Mac, without a local answer in its place.
fn complete(inner: &Arc<Inner>, body: Value, mode: Mode, peer: Option<Arc<std::net::TcpStream>>, from_earendel: bool) -> Response {
    let name = body["model"].as_str().unwrap_or("").to_string();
    if name.starts_with(crate::cloud::PREFIX) && mode == Mode::Generate && body["prompt"].as_str().unwrap_or("").is_empty() {
        // Open WebUI's load and unload (`keep_alive`, no prompt): nothing to send, nothing to keep.
        return text_answer(&name, mode, &body, "");
    }
    if name.starts_with(crate::cloud::PREFIX) {
        if let Some(cloud) = &inner.cfg.cloud {
            if !from_earendel {
                eprintln!("[earendel-engine] cloud: {name} refused: the request did not come from Earendel");
                return Response::error(403, tr("i modelli cloud rispondono solo a Earendel: questa richiesta non porta la chiave di Earendel, quindi niente è uscito dal Mac"));
            }
            // The native chat uses the job tool loop for ordinary messages too.
            // Only a signed-in chat call with its own receipt and no project
            // binding uses the person's model selection as consent. Keep the
            // cloud pass above and require a hold for all developer jobs.
            let project = job_request(&body) && !person_chat(mode, &body);
            if project {
                prune_cloud_holds(inner);
            }
            if project && !cloud.job_in_force(&name) {
                eprintln!("[earendel-engine] cloud: {name} refused: no job on it holds its estimate");
                return Response::error(403, tr("nessun lavoro di Earendel su questo modello cloud è in corso con il consenso per il progetto, quindi niente è uscito dal Mac"));
            }
        }
    }
    if name.starts_with(crate::cloud::PREFIX) && crate::prewarm::is_prewarm(&body) {
        // Nothing to read ahead on the Mac for a cloud model.
        return text_answer(&name, mode, &body, "");
    }
    if !name.starts_with(crate::cloud::PREFIX) {
        return complete_local(inner, body, mode, peer, None);
    }
    let reported = (name.starts_with(crate::cloud::chatgpt::PREFIX) && answer_turn(&body).is_some())
        .then(crate::cloud::ReportedModel::default);
    let mut dispatch = crate::cloud::PayloadDispatch::NotAttempted;
    let started = match &inner.cfg.cloud {
        Some(cloud) => {
            // The cloud's copy: a fallback to the local model below starts from the request as sent.
            let mut sent = body.clone();
            if mode == Mode::Chat && answer_now(&mut sent, true) {
                eprintln!("[earendel-engine] {name} answers without another tool round");
            }
            cloud.start_tracked(&name, &sent, mode, &mut dispatch, reported.clone())
        }
        None => Err(tr("i modelli cloud non sono disponibili in questo motore").to_string()),
    };
    match started {
        Ok((response, identity)) => {
            if let Some(turn) = answer_turn(&body) {
                remember_applied(inner, turn, identity, reported);
            }
            response
        }
        Err(_) if person_chat(mode, &body) => {
            let code = dispatch.chat_error();
            eprintln!("[earendel-engine] cloud chat stopped: {code}");
            Response::error(409, code)
        }
        // A paid job must carry the same stable refusal code as a direct
        // chat. Keep subscription-specific reasons on their existing path.
        Err(_) if job_request(&body) && !name.starts_with("cloud/chatgpt/") => {
            let code = dispatch.chat_error();
            eprintln!("[earendel-engine] cloud job stopped: {code}");
            Response::error(409, code)
        }
        Err(why) if job_request(&body) || selected_router(&body) => {
            eprintln!("[earendel-engine] request for {name} stopped: {why}");
            Response::error(409, &why)
        }
        Err(why) => {
            let local = inner.cfg.cloud.as_ref().map(|c| c.fallback_model()).unwrap_or_else(|| crate::cloud::config::DEFAULT_FALLBACK.to_string());
            eprintln!("[earendel-engine] cloud: {name} answered locally by {local}: {why}");
            let mut body = body;
            body["model"] = json!(local);
            let note = dispatch.fallback_note(&why);
            complete_local(inner, body, mode, peer, Some(note))
        }
    }
}

/// Tool rounds of one chat turn before the model must answer, whatever they bring: only the guard
/// against a runaway. A model going round in circles is stopped long before ([`answer_now`]).
pub const MAX_TOOL_ROUNDS: usize = earendel_host::chat_server::CHAT_TOOL_ROUNDS_BACKSTOP;

/// A request of a developer job's tool loop (the job crate's [`earendel_job::ollama::JOB_MARK`]):
/// one long turn of tool calls, whose tools are never taken away. The mark stays in the engine:
/// the requests built for llama-server and the cloud providers carry only the fields they name.
pub(crate) fn readiness_probe(body: &Value) -> bool {
    internal_call(body) && !job_request(body) && body["prompt"] == earendel_host::resident_model::TOUCH_PROMPT
}

fn job_request(body: &Value) -> bool {
    body[earendel_job::ollama::JOB_MARK] == json!(true)
}

fn person_chat(mode: Mode, body: &Value) -> bool {
    mode == Mode::Chat && native_chat(body) && body["earendel_job_chat"].is_null() && answer_turn(body).is_some()
}

fn native_chat(body: &Value) -> bool {
    job_request(body) && body["options"][earendel_job::ollama::PERSON_MARK] == true && body["earendel_job_id"].is_null()
}

/// Keep other Ollama clients' errors unchanged. The native stream reader
/// carries only the error string through a 503, so mark policy refusals here.
fn memory_refusal(body: &Value, message: &str) -> Response {
    if native_chat(body) {
        return Response::error(503, &format!("{}{message}", earendel_host::chat_v1::MEMORY_REFUSAL));
    }
    Response::error(503, message)
}

/// A job's streamed turn on a local model sent to `/v1/chat/completions` (the job's direct wire,
/// `earendel_job::ollama::Wire::Direct`). Every other OpenAI caller keeps llama-server's own path
/// ([`passthrough`]); a cloud model keeps `/api/chat`, which its providers' bridge reads.
fn direct_job(body: &Value) -> bool {
    job_request(body) && body["stream"] == true && body["model"].as_str().is_some_and(|m| !m.starts_with(crate::cloud::PREFIX))
}

/// The rounds of tool calls since the person's last message: each round's calls (name and arguments)
/// and the results that answered them.
fn tool_rounds(messages: &[Value]) -> Vec<(Vec<(String, Value)>, Vec<String>)> {
    let start = messages.iter().rposition(|m| m["role"] == "user").map_or(0, |i| i + 1);
    let mut rounds: Vec<(Vec<(String, Value)>, Vec<String>)> = vec![];
    for m in &messages[start..] {
        if m["role"] == "assistant" {
            if let Some(calls) = m["tool_calls"].as_array().filter(|c| !c.is_empty()) {
                let calls = calls.iter().map(|c| {
                    let args = &c["function"]["arguments"];
                    // Arguments come as a JSON object or as its text: compared as values either way.
                    let args = args.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()).unwrap_or_else(|| args.clone());
                    (c["function"]["name"].as_str().unwrap_or("").to_string(), args)
                }).collect();
                rounds.push((calls, vec![]));
            }
        } else if m["role"] == "tool" {
            if let Some(round) = rounds.last_mut() {
                let text = m["content"].as_str().map(str::to_string).unwrap_or_else(|| m["content"].to_string());
                round.1.push(text);
            }
        }
    }
    rounds
}

/// Why a chat turn's tool use ends now, if it does: the model goes round in circles (its latest round
/// only repeats calls it already made, or its last two rounds brought no result it had not seen), or the
/// turn reached the [`MAX_TOOL_ROUNDS`] backstop. A model that keeps finding new things goes on.
fn circling(rounds: &[(Vec<(String, Value)>, Vec<String>)]) -> Option<&'static str> {
    if rounds.len() >= MAX_TOOL_ROUNDS {
        return Some("backstop");
    }
    let Some((latest, earlier)) = rounds.split_last() else { return None };
    if latest.0.iter().all(|call| earlier.iter().any(|r| r.0.contains(call))) {
        return Some("repeated call");
    }
    let nothing_new = |i: usize| {
        let (_, results) = &rounds[i];
        !results.is_empty() && results.iter().all(|r| rounds[..i].iter().any(|e| e.1.contains(r)))
    };
    let n = rounds.len();
    if n >= 3 && nothing_new(n - 1) && nothing_new(n - 2) {
        return Some("nothing new");
    }
    None
}

/// The person asked for a file in this turn, the file tool is offered and no write_file of this turn
/// succeeded yet: the last round must still be able to write it (live 2026-11-29: research used every
/// round of a turn that asked for a PDF, and the file never came).
fn file_still_owed(body: &Value, messages: &[Value]) -> bool {
    let offered = body["tools"].as_array().is_some_and(|t| t.iter().any(|t| t["function"]["name"] == "write_file"));
    let start = messages.iter().rposition(|m| m["role"] == "user");
    let asked = start.is_some_and(|i| {
        let content = &messages[i]["content"];
        let text = content.as_str().map(str::to_string).unwrap_or_else(|| {
            content.as_array().map(|parts| parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default()
        });
        earendel_host::chat_agent::asks_for_a_document(&text).is_some()
    });
    let written = messages[start.map_or(0, |i| i + 1)..].iter().any(|m| {
        m["role"] == "tool" && m["content"].as_str().is_some_and(|t| t.contains("\"operation\": \"write_file\"") && t.contains("\"ok\": true"))
    });
    offered && asked && !written
}

/// A chat turn whose model goes round in circles ([`circling`]: the same call again, rounds that bring
/// nothing new, or the runaway backstop) is asked to answer from what it found, so it never reaches Open
/// WebUI's stop («Tool-call limit reached», no text: live test final15, collaudo-finale g4 and h1,
/// LEARNINGS final27y). A model finding new things is not cut at a fixed small number of rounds (founder,
/// 2026-11-29: tonight five rounds of research left none for the PDF asked for). When the person asked
/// for a file not written yet, write_file stays offered alone and the model is asked to write it now. A
/// job's request ([`job_request`], live test final20) keeps its tools.
///
/// The local engine gets the request without tools. A cloud provider (`keep_tools`) gets them still
/// defined with `tool_choice` "none": Anthropic refuses `tool_use` blocks without their tools, and
/// every provider's translation turns "none" into its own form (audit 2026-11-29: cloud requests
/// skipped this stop, and a chat with web search off was not recognised as a chat).
fn answer_now(body: &mut Value, keep_tools: bool) -> bool {
    if job_request(body) || body.get("tools").is_none_or(|t| t.as_array().is_none_or(Vec::is_empty)) {
        return false;
    }
    let Some(messages) = body["messages"].as_array() else { return false };
    let Some(why) = circling(&tool_rounds(messages)) else { return false };
    let owed = file_still_owed(body, messages);
    eprintln!("[earendel-engine] tool use ends in this turn ({why}){}", if owed { ": the file asked for is written now" } else { "" });
    let note = if owed {
        if let Some(tools) = body["tools"].as_array_mut() {
            tools.retain(|t| t["function"]["name"] == "write_file");
        }
        "No more searching in this turn: call write_file now with the complete file the person asked for, made from the results above."
    } else {
        if keep_tools {
            body["tool_choice"] = json!("none");
        } else if let Some(o) = body.as_object_mut() {
            o.remove("tools");
        }
        "No more tool calls in this turn: answer now from the results above, name the sources or tools you used and say what remains uncertain."
    };
    if let Some(messages) = body["messages"].as_array_mut() {
        // A user message: the chat templates refuse a system message anywhere but first.
        messages.push(json!({"role": "user", "content": note}));
    }
    true
}

/// The chat's page tool (Open WebUI's), whose results [`limit_pages`] bounds.
const CHAT_PAGE_TOOL: &str = "fetch_url";
/// Open WebUI's own mark for a page it cut: the engine's cut ends the same way, so a page cut by
/// both reads the same and the cached prompt stays the same from round to round.
const PAGE_CUT_MARK: &str = "\n\n[Content truncated...]";

/// A chat turn reads at most [`CHAT_PAGES_PER_ANSWER`] pages of [`chat_page_chars`] characters for a
/// model served with `ctx` tokens (a quarter of the context in all; audit 2026-11-29, before: two pages
/// of 4,000 for every model): since the person's last message each fetch_url result is cut to the page
/// size, a result past the count is replaced by a short note, and once the count is reached fetch_url
/// is no longer offered. The same input always gives the same prompt, so the engine's cached prefix
/// survives the next round. Says whether it changed something, and how many pages of the latest round
/// were cut (here or already by Open WebUI) or not read, for the note the answer opens with.
///
/// [`CHAT_PAGES_PER_ANSWER`]: earendel_host::chat_server::CHAT_PAGES_PER_ANSWER
/// [`chat_page_chars`]: earendel_host::chat_server::chat_page_chars
fn limit_pages(body: &mut Value, ctx: u32) -> PageLimit {
    use earendel_host::chat_server::{chat_page_chars, CHAT_PAGES_PER_ANSWER};
    let page_chars = chat_page_chars(ctx);
    let mut out = PageLimit::default();
    let Some(messages) = body["messages"].as_array_mut() else { return out };
    let start = messages.iter().rposition(|m| m["role"] == "user").map_or(0, |i| i + 1);
    // The latest round: the tool results after the last assistant message (an earlier round's pages
    // were noted when that round was answered).
    let latest = messages.iter().rposition(|m| m["role"] == "assistant").map_or(start, |i| i + 1).max(start);
    let mut pages = 0;
    // The calls a tool message answers, in order (as translate.rs pairs them): by id, else the next.
    let mut pending: Vec<(Option<String>, bool)> = vec![];
    for (index, m) in messages.iter_mut().enumerate().skip(start) {
        if m["role"] == "assistant" {
            if let Some(calls) = m["tool_calls"].as_array().filter(|c| !c.is_empty()) {
                pending = calls.iter().map(|c| (c["id"].as_str().map(str::to_string), c["function"]["name"] == CHAT_PAGE_TOOL)).collect();
            }
            continue;
        }
        if m["role"] != "tool" {
            continue;
        }
        let is_page = match m["tool_call_id"].as_str().and_then(|id| pending.iter().position(|(p, _)| p.as_deref() == Some(id))) {
            Some(i) => pending.remove(i).1,
            None if !pending.is_empty() => pending.remove(0).1,
            None => false,
        };
        if !is_page {
            continue;
        }
        pages += 1;
        let Some(text) = m["content"].as_str() else { continue };
        let now = index >= latest;
        let kept = if pages > CHAT_PAGES_PER_ANSWER {
            out.not_read += now as usize;
            format!("Not read: this answer already read {CHAT_PAGES_PER_ANSWER} pages. Answer from the pages above.")
        } else if text.strip_suffix(PAGE_CUT_MARK).unwrap_or(text).chars().count() > page_chars {
            out.cut += now as usize;
            let mut cut: String = text.chars().take(page_chars).collect();
            cut.push_str(PAGE_CUT_MARK);
            cut
        } else {
            // Open WebUI already cut it at its own size.
            out.cut += (now && text.ends_with(PAGE_CUT_MARK)) as usize;
            continue;
        };
        if kept != text {
            m["content"] = json!(kept);
            out.changed = true;
        }
    }
    if pages >= CHAT_PAGES_PER_ANSWER {
        if let Some(tools) = body["tools"].as_array_mut() {
            let before = tools.len();
            tools.retain(|t| t["function"]["name"] != CHAT_PAGE_TOOL);
            out.changed |= tools.len() != before;
        }
    }
    out
}

/// What [`limit_pages`] did.
#[derive(Default)]
struct PageLimit {
    changed: bool,
    /// Pages of the latest round kept only in part.
    cut: usize,
    /// Pages of the latest round past the count.
    not_read: usize,
}

impl PageLimit {
    /// The line the answer opens with when the latest round lost text: what happened and what the
    /// person can do (audit 2026-11-29: the rest of every page was cut and nobody was told).
    fn note(&self) -> Option<String> {
        let mut parts = Vec::new();
        match self.cut {
            0 => {}
            1 => parts.push(tr("Di 1 pagina web ho letto solo l'inizio: il resto non entrava in questa risposta.").to_string()),
            n => parts.push(trf!("Di {} pagine web ho letto solo l'inizio: il resto non entrava in questa risposta.", n)),
        }
        match self.not_read {
            0 => {}
            1 => parts.push(trf!("1 pagina web non è stata letta: una risposta ne legge al massimo {}.", earendel_host::chat_server::CHAT_PAGES_PER_ANSWER)),
            n => parts.push(trf!("{} pagine web non sono state lette: una risposta ne legge al massimo {}.", n, earendel_host::chat_server::CHAT_PAGES_PER_ANSWER)),
        }
        if parts.is_empty() {
            return None;
        }
        parts.push(tr("Se ti serve il resto, chiedi della parte che ti interessa in un nuovo messaggio.").to_string());
        Some(format!("_{}_\n\n", parts.join(" ")))
    }
}

/// The final request, after stand-in selection, tool results and document injection. Small text
/// requests fit at one token per UTF-8 byte plus template overhead. Near the boundary use the
/// pinned server's own template and tokenizer. Media has no byte-to-token estimate.
fn prompt_room(ctx: u32, text_bytes: Option<usize>, reply: u32, count: impl FnOnce() -> Result<u64, Response>) -> Result<(), Response> {
    let available = ctx.saturating_sub(reply.clamp(1, 4096));
    if ctx == 0 || text_bytes.is_some_and(|bytes| bytes.saturating_add(1024) <= available as usize) {
        return Ok(());
    }
    if count()? <= u64::from(available) {
        return Ok(());
    }
    Err(Response::error(413, earendel_i18n::pick(
        "Questa richiesta supera il contesto disponibile per rispondere. Apri una nuova chat con i passaggi necessari o chiedi una parte alla volta.",
        "This request exceeds the context available for an answer. Start a new chat with the necessary steps or ask about one part at a time.",
    )))
}

/// The local engine's answer; `extra` is Earendel's own line put before it.
fn complete_local(inner: &Arc<Inner>, body: Value, mode: Mode, peer: Option<Arc<std::net::TcpStream>>, extra: Option<String>) -> Response {
    // Decide after cloud dispatch: the very same call can reach this point through local fallback.
    let permit = if job_request(&body) || body[earendel_job::ollama::LOCAL_JOB_CALL_MARK] == true {
        // The helper slots of an open local job stay usable together. A cloud fallback has
        // no local job reservation. Arbitrary caller-supplied IDs cannot bypass the queue.
        let owner = body["earendel_job_id"].as_str().filter(|id| extra.is_none()
            && inner.jobs.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|j| j.owner.is_some() && j.id.as_deref() == Some(*id)));
        let Some(permit) = inner.local_job_calls.acquire(owner, || !peer.as_deref().is_some_and(http::gone)) else {
            return Response::error(499, "the caller went away");
        };
        Some(permit)
    } else {
        None
    };
    holding(run_local(inner, body, mode, peer, extra), permit)
}

fn run_local(inner: &Arc<Inner>, body: Value, mode: Mode, peer: Option<Arc<std::net::TcpStream>>, extra: Option<String>) -> Response {
    let mut body = body;
    let mut extra = extra;
    if mode == Mode::Chat {
        let ctx = body["model"].as_str().and_then(|n| catalog_now(inner).find(n).map(|e| ctx_now(inner, e))).unwrap_or(crate::catalog::NATIVE_CTX);
        let pages = limit_pages(&mut body, ctx);
        if pages.changed {
            eprintln!("[earendel-engine] web pages in this turn held to {} of {} characters", earendel_host::chat_server::CHAT_PAGES_PER_ANSWER, earendel_host::chat_server::chat_page_chars(ctx));
        }
        if let Some(note) = pages.note() {
            extra = Some(format!("{}{note}", extra.unwrap_or_default()));
        }
    }
    if mode == Mode::Chat && answer_now(&mut body, false) {
        eprintln!("[earendel-engine] answering without another tool round");
    }
    let mut name = body["model"].as_str().unwrap_or("").to_string();
    let mut note: Option<String> = None;
    let r = match model(inner, &name) {
        Ok(r) => r,
        Err(resp) if selected_router(&body) => return resp,
        Err(resp) => match pending(inner, &name) {
            None => return resp,
            Some(e) => match stand_in(inner, &e) {
                Some(r) => {
                    if on_request(inner, &e) {
                        request_download(inner, &e);
                    }
                    note = Some(match inner.cfg.downloads.get(&e.name) {
                        Some(p) if p.state == State::Downloading => earendel_host::heavy_model::downloading_chat_note(e.role.label(), p.percent(), p.eta_s, r.entry.role.label()),
                        _ => trf!("_{} {}: rispondo con {}._\n\n", e.role.label(), waiting_text(inner, &e), r.entry.role.label()),
                    });
                    // The answer names the model that gives it (the trottola, 2026-11-24).
                    name = r.entry.name.clone();
                    r
                }
                None => return Response::error(503, &trf!("{} {} e nessun altro modello di chat è ancora pronto.", e.role.label(), waiting_text(inner, &e))),
            },
        },
    };
    // A level usable without its picture projector (an install from before 2026-12-11) gets it now, beside the answer.
    if let Some(e) = catalog_now(inner).entries.iter().find(|e| e.router_id() == r.entry.router_id()).filter(|e| !inner.cfg.registry.is_empty() && !inner.cfg.store.complete(e)) {
        request_download_because(inner, e, "its picture projector is missing");
    }
    // A picture for a model that cannot read it (its projector still downloading, a file chosen without one): a
    // sentence that says why, never llama-server's HTTP 500 «image input is not supported».
    if r.projector.is_none() && carries_images(&body) {
        let e = r.entry.clone();
        let text = match &e.mmproj {
            Some(_) => trf!("Non posso ancora guardare le immagini con {}: il suo proiettore delle immagini {}. Riprova appena il download è finito.", e.title(), waiting_text(inner, &e)),
            None => trf!("{} non legge le immagini: non ha un proiettore delle immagini.", e.title()),
        };
        return text_answer(&name, mode, &body, &text);
    }
    // Loaded before its projector arrived: loaded again (the preset names the projector now) once nothing is
    // answering on it, so the picture never reaches an instance that cannot read it.
    if r.entry.mmproj.is_some() {
        reload_if_blind(inner, &r.entry.router_id(), r.projector.is_some(), carries_images(&body));
    }
    let stand_in_for_pending = note.is_some();
    if let Some(x) = extra {
        note = Some(format!("{x}{}", note.unwrap_or_default()));
    }
    // A JSON answer must parse: no note in it.
    if !body["format"].is_null() {
        note = None;
    }
    if r.entry.embedding {
        return Response::error(400, &format!("\"{name}\" does not support {}", if mode == Mode::Chat { "chat" } else { "generate" }));
    }
    let mut r = r;
    let mut id = r.entry.router_id();
    let empty = match mode {
        Mode::Chat => body["messages"].as_array().is_none_or(|m| m.is_empty()),
        Mode::Generate => body["prompt"].as_str().is_none_or(str::is_empty) && body["images"].as_array().is_none_or(|i| i.is_empty()),
    };
    // The memory policy (docs/design/memory-plan.md): who answers when `id` is not loaded. A model
    // that does not fit is answered by a loaded one, which says so; nothing loads into swap. A preload
    // is explicit, and so is a chat that names a chat model outside the plan (Medium: only the person
    // picks it, in the chat's selector or Verifica): idle residents but Light may leave for it (final27o).
    let explicit = r.entry.role.chat() && plan(inner).is_some_and(|p| !p.is_resident(&id));
    let auto_stand_in = native_chat(&body) && body["options"][earendel_host::chat_v1::AUTO_STAND_IN] == true;
    let unloading = empty && matches!(keep_alive(&body["keep_alive"]), Some(Some(d)) if d.is_zero());
    let mut deferred = false;
    // Do not let a queued chat primer pick a level or displace another model.
    if mode == Mode::Chat && crate::prewarm::is_prewarm(&body) && inner.idle_released.load(Ordering::SeqCst) {
        return text_answer(&name, mode, &body, "");
    }
    if let (Some(p), false) = (plan(inner), unloading) {
        let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
        let models = router_models(inner).unwrap_or_default();
        let mut v = view(inner, &models);
        // A temporary Auto assignment never becomes the person's pinned
        // level. A stale snapshot cannot evict a newer choice to load it.
        if auto_stand_in && !loaded_now(inner, &models, &id) {
            return memory_refusal(&body, earendel_i18n::pick("Il modello temporaneo non è più in memoria. Riprova con Auto.", "The temporary model is no longer in memory. Try Auto again."));
        }
        let chosen = inner.cfg.one_model && !empty && !auto_stand_in && (!internal_call(&body) || selected_router(&body));
        // Only the first live host job may lift its own hold to select its actor. A chat,
        // classifier or later job cannot evict this job's working level between two turns.
        let lease = body["earendel_job_id"].as_str().filter(|_| chosen && job_request(&body) && r.entry.role.chat());
        let (registered, owns_hold, active_actor) = if inner.cfg.one_model {
            let jobs = inner.jobs.lock().unwrap_or_else(|e| e.into_inner());
            let first = jobs.first();
            let owns = lease.is_some_and(|id| first.is_some_and(|j| j.owner.is_some() && j.id.as_deref() == Some(id)));
            let registered = lease.is_some_and(|id| jobs.iter().any(|j| j.owner.is_some() && j.id.as_deref() == Some(id)));
            (registered, owns, first.and_then(|j| j.actor.clone()))
        } else {
            (false, false, None)
        };
        if lease.is_some() && !registered {
            return Response::error(503, earendel_i18n::pick("Il motore non riconosce più questo progetto in esecuzione. Riprova tra poco.", "The engine no longer recognizes this running project. Try again shortly."));
        }
        if owns_hold {
            v.light_held = inner.light_held.load(Ordering::SeqCst);
        }
        let decision = inner.policy.lock().unwrap_or_else(|e| e.into_inner()).admit_level(&v, &id, chosen, explicit, empty, Instant::now());
        policy_log(inner);
        match decision {
            crate::policy::Decision::Use { id: by, unload: leave, note: why } => {
                if !owns_hold && active_actor.as_ref().is_some_and(|actor| leave.contains(actor)) {
                    return Response::error(503, earendel_i18n::pick("Il modello è impegnato in un progetto. Riprova quando il lavoro è terminato.", "The model is working on a project. Try again when that job has finished."));
                }
                // Memory can change after the host selected the actor. Never stream a
                // different identity to its reader, or unload anything for a refused turn.
                if let Some(reason) = why.as_ref().filter(|_| job_request(&body) && by != id) {
                    return memory_refusal(&body, &reason.refusal(p.budget_gb));
                }
                if registered && by != id && why.is_none() {
                    return Response::error(503, earendel_i18n::pick("Il modello scelto per questo progetto non è disponibile. Riprova tra poco.", "The selected model is unavailable for this project. Try again shortly."));
                }
                if selected_router(&body) && by != id {
                    return Response::error(503, earendel_i18n::pick("Il modello scelto non è disponibile per questo messaggio.", "The selected model is unavailable for this message."));
                }
                // Its window, smaller or back to the planned one, before it loads; never under a loaded model.
                if v.model(&by).is_some_and(|m| !m.loaded) {
                    apply_window(inner, &by);
                }
                let switched = if inner.cfg.one_model { level_switch(inner, &v, &by, &leave) } else { Ok(false) };
                match switched {
                    // Loaded already: nothing left for the request to load.
                    Ok(true) => {}
                    Ok(false) => {
                        if let Err(why) = send_away(inner, &v, &by, &leave) {
                            return Response::error(503, &why);
                        }
                        window_after_unload(inner, &by, &leave);
                        says_it_loads(&v, &by);
                    }
                    Err(why) => return Response::error(503, &why),
                }
                if owns_hold {
                    let mut jobs = inner.jobs.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(job) = jobs.first_mut().filter(|j| j.id.as_deref() == lease) {
                        job.actor = Some(by.clone());
                    }
                }
                if let Some(n) = &why {
                    if n.resident {
                        keep_forever(inner, &id);
                    }
                }
                if by != id {
                    let Some(s) = catalog_now(inner).entries.iter().find(|e| e.router_id() == by).and_then(|e| inner.cfg.store.resolve(e).ok()) else {
                        return Response::error(503, &why.map_or_else(String::new, |n| n.refusal(p.budget_gb)));
                    };
                    match &why {
                        Some(n) => {
                            eprintln!("[earendel-engine] {id}: {}; {by} answers", n.log_line(p.budget_gb));
                            if inner.cfg.one_model && n.asked.chat() && s.entry.role.chat() && slots_of(inner, &s.entry) > 1 {
                                eprintln!("[earendel-engine] {by} stands in for {id} with {} slots: once its requests end it leaves, and comes back with one", slots_of(inner, &s.entry));
                                *inner.stand_in.lock().unwrap_or_else(|e| e.into_inner()) = Some(by.clone());
                            }
                            if body["format"].is_null() {
                                note = Some(format!("{}{}", note.unwrap_or_default(), n.text(p.budget_gb, s.entry.role)));
                            }
                        }
                        None => eprintln!("[earendel-engine] {id} yields its room: {by} answers"),
                    }
                    // A stand-in's answer names the model that gives it, so a job's journal records who
                    // answered (the trottola, 2026-11-24: Qwen3.6 35B answered as Qwen3.8 27B). Light's
                    // requests while it yields (no note) keep the name asked: that is the design.
                    if why.is_some() {
                        name = s.entry.name.clone();
                    }
                    id = by;
                    r = s;
                }
            }
            crate::policy::Decision::Refuse(n) => {
                eprintln!("[earendel-engine] {id} not loaded: {}", n.log_line(p.budget_gb));
                // The internal readiness probe can ask for Light after it
                // yielded. Carry the actor the policy actually evaluated,
                // independent of the localized wording of its memory numbers.
                if mode == Mode::Generate && internal_call(&body) && !job_request(&body) {
                    return Response::json(503, &json!({
                        "error": n.refusal(p.budget_gb), "memory_refusal": {"actor": n.asked.as_str()}
                    }));
                }
                return memory_refusal(&body, &n.refusal(p.budget_gb));
            }
            crate::policy::Decision::Defer(n) => {
                keep_forever(inner, &id);
                match n {
                    Some(n) => eprintln!("[earendel-engine] {id} preload deferred: {}; it loads by itself once it fits", n.log_line(p.budget_gb)),
                    None => eprintln!("[earendel-engine] {id} preload deferred: it yields its room to Heavy until both fit"),
                }
                deferred = true;
            }
        }
    }
    if empty {
        // A preload, or with keep_alive 0 an unload (Ollama's own conventions).
        let reason = if unloading {
            // Unloading a model still downloading never unloads its stand-in.
            if !stand_in_for_pending {
                inner.keep.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                if let Err(why) = unload(inner, &id) {
                    // Still loaded, its keep gone: the reaper tries again a little later.
                    retry_unload_later(inner, &id);
                    return Response::error(502, &trf!("{} non è stato tolto dalla memoria: {}. Riprova tra poco; se succede ancora, riavvia Earendel.", name, why));
                }
            }
            "unload"
        } else if deferred {
            // A resident that does not fit now is loaded by [`rewarm`] once it does.
            "deferred"
        } else {
            let guard = match InFlight::preload(inner, &id, &body["keep_alive"]) {
                Ok(g) => g,
                Err(why) => return Response::error(503, &why),
            };
            if let Err(e) = load(inner, &id) {
                drop(guard);
                return Response::error(500, &e);
            }
            drop(guard);
            "load"
        };
        let mut f = json!({"model": name, "created_at": translate::now_rfc3339(), "done": true, "done_reason": reason});
        match mode {
            Mode::Chat => f["message"] = json!({"role": "assistant", "content": ""}),
            Mode::Generate => f["response"] = json!(""),
        }
        return Response::json(200, &f);
    }
    // The first answer at a smaller window says which and why; never in a JSON answer, a call of the
    // host's own or a prewarm, which the person does not read.
    if body["format"].is_null() && !internal_call(&body) && !crate::prewarm::is_prewarm(&body) {
        if let Some(told) = take_window_note(inner, &id) {
            note = Some(format!("{}{told}", note.unwrap_or_default()));
        }
    }
    // The window it is served at now bounds its output.
    r.entry.ctx = ctx_now(inner, &r.entry);
    // What this model's template reads to think more or less (earendel_core::thinking), from its file.
    let family = earendel_core::thinking::family_of(metadata(inner, &r).as_ref());
    tell_thinking_off(inner, &id, family.control);
    // Apply the actor's fallback only in the absence of an explicit setting or request budget.
    let fallback = crate::thinking_budget::actor_default(&body, family.id);
    let budget = crate::thinking_budget::current_or(&inner.cfg.pieces_support, fallback);
    if let Some(why) = crate::thinking_budget::apply(&mut body, budget, family.id) {
        eprintln!("[earendel-engine] {why}");
    }
    let request = match mode {
        Mode::Chat => translate::chat_request_with(&body, &r.params, &id, family.control),
        Mode::Generate => translate::generate_request_with(&body, &r.params, &id, family.control),
    };
    let (mut request, applied) = match request {
        Ok(v) => v,
        Err(e) => return Response::error(400, &e),
    };
    // The model's maximum output is the context this level is served with.
    if r.entry.ctx > 0 && request["max_tokens"].as_i64().is_some_and(|n| n > i64::from(r.entry.ctx)) {
        request["max_tokens"] = json!(r.entry.ctx);
    }
    // The model that ran: a level given a person's own file («Usa per») names that file's model.
    let reasoning = applied.record(&r.entry.title());
    if mode == Mode::Chat && crate::prewarm::is_prewarm(&body) {
        if note.is_some() {
            // Another model would stand in: its slot is not the question's.
            return text_answer(&name, mode, &body, "");
        }
        return prewarm_local(inner, &name, &id, &body, request, peer);
    }
    // A prewarm of this request's start is waited for; one of another start stops.
    if let Some(warming) = inner.warming.running_start(&id).filter(|_| mode == Mode::Chat) {
        let marks = crate::prewarm::prefix(&id, &request);
        let waited = Instant::now();
        match inner.warming.make_way(&id, &marks, PREWARM_WAIT) {
            crate::prewarm::Yield::Wait => eprintln!("[earendel-engine] {id}: waited {:.1} s for the prewarm of this request's start", waited.elapsed().as_secs_f64()),
            crate::prewarm::Yield::Cancel => eprintln!("[earendel-engine] {id}: a request of another start stopped the prewarm: {}",
                if warming.first() != marks.first() { "tools or template variables changed".into() } else { crate::prewarm::parting(&warming, &marks) }),
            crate::prewarm::Yield::Ahead => eprintln!("[earendel-engine] {id}: the prewarm of this request's start had not started reading: stopped, the request reads it now"),
            crate::prewarm::Yield::Go => {}
        }
    }
    let mut request = request;
    let streaming = request["stream"] == true;
    // A job's direct wire (`/v1/chat/completions`): llama-server's own chunks go back, not Ollama's frames.
    let direct = body[translate::DIRECT_WIRE] == "direct" && streaming && mode == Mode::Chat;
    // Always streamed from llama-server, a whole answer too (gathered here): each piece and each reading
    // step (`return_progress`, also shown on the status line) says the server works, so only a server
    // that sends nothing is stopped, never a long answer (founder, 2026-11-29).
    request["stream"] = json!(true);
    request["return_progress"] = json!(true);
    // Its counts in the last piece, as every streamed request asks (translate::common).
    request["stream_options"] = json!({"include_usage": true});
    // Bounded by the facade (no bound of the caller's): a cut answer says so.
    let bounded_here = translate::default_cap(&body, &r.params);
    let say_cut = bounded_here && body["format"].is_null();
    let guard = match InFlight::enter(inner, &id, &body["keep_alive"], explicit && id == r.entry.router_id(), LoadSource::Demand) {
        Ok(g) => g,
        Err(why) => return Response::error(503, &why),
    };
    // The person's own message to a chat level they chose (not a job's turn, not the host's own calls): that level
    // stays loaded until they choose another (founder, 2026-12-11). The web chat's turn carries the job mark as a
    // job's turns do (`ChatTurn` sends it on every turn), and its own mark, `options.earendel_person`; a job's turn
    // may carry no job id (a plan job, a planning call, the bench), so the id does not tell them apart.
    // With no memory plan (an engine run without one, as Ollama) a request's own keep_alive decides.
    let person = !job_request(&body) || body["options"][earendel_job::ollama::PERSON_MARK] == json!(true);
    if plan(inner).is_some() && r.entry.role.chat() && !internal_call(&body) && person && !auto_stand_in && id == r.entry.router_id() {
        choose(inner, &id);
    }
    // The chat this request continues; its saved slot is restored if the model holds another one.
    // Every slot busy (a job's turn writing): it waits here for one, while the caller stays, so the
    // chat in that slot is saved before this one replaces it (collaudo 2026-11-25, `slots`).
    let caller_here = || !peer.as_deref().is_some_and(http::gone);
    let turn = slots::Turn {
        job: job_request(&body),
        chat: body["earendel_job_chat"].as_str().and_then(earendel_host::session_search::id_of).map(str::to_owned),
        message: crate::prewarm::turn_of(&body).map(str::to_owned),
    };
    let chat = match &inner.cfg.slots {
        Some(c) => c.acquire_turn(inner.cfg.router_port, &id, &request, &caller_here, Duration::MAX, turn).map(|lease| {
            if let Some(what) = &lease.note {
                eprintln!("[earendel-engine] {what}");
            }
            let warm_other = lease.held.as_ref().filter(|h| h.warm).is_some_and(|h| h.tools != lease.shape.tools);
            if warm_other {
                eprintln!("[earendel-engine] {id}: the slot held a prewarm with other tools; this request's tools: {}", crate::prewarm::tool_names(&request));
            }
            (c.clone(), lease)
        }),
        _ => None,
    };
    // With more than one slot the request goes to the slot it took (llama-server's `id_slot`).
    let mut request = request;
    if let Some((c, lease)) = &chat {
        if let (Some(slot), true) = (lease.slot, c.slots(&id) > 1) {
            request["id_slot"] = json!(slot);
        }
    }
    if chat.as_ref().is_some_and(|(_, lease)| lease.slot.is_none()) {
        // The caller left the queue. No slot was changed and no request went upstream.
        return Response::error(499, "the caller went away");
    }
    let mut slot_guard = SlotGuard(chat, id.clone());
    if !caller_here() {
        return Response::error(499, "the caller went away");
    }
    let ended = |w: &Option<http::Watch>| w.as_ref().map_or(http::Ended::Running, http::Watch::ended);
    let payload = request.to_string();
    // The automatic preflight reserve follows the chat budget (context_budget.py). The
    // output ceiling sent to llama-server remains the served window, even on a small GGUF.
    let reply = if bounded_here { r.entry.ctx / 4 } else { request["max_tokens"].as_u64().unwrap_or(4096).min(4096) as u32 };
    // Limit the cheap estimate to the shipped templates and a small number of wrappers.
    // A custom template or a long list of empty messages can expand independently of text size.
    let simple = request["messages"].as_array().is_some_and(|list| list.len() <= 16 && list.iter().all(|m| m["content"].is_string()))
        && request["tools"].as_array().is_none_or(|list| list.len() <= 32)
        && r.entry.file.is_none();
    // A readiness check can ask for Light after it yielded. Only the engine
    // knows which model actually received the prompt, including at preflight.
    let probe = (mode == Mode::Generate && readiness_probe(&body)).then_some(&r.entry);
    if let Err(error) = prompt_room(r.entry.ctx, simple.then_some(payload.len()), reply, || {
        let fail = |e: std::io::Error| Response::error(500, &format!("llama-server: {e}"));
        let sent = router_send(inner, "POST", "/v1/chat/completions/input_tokens", Some(payload.as_bytes())).map_err(fail)?;
        let _watch = http::Watch::start(peer.clone(), sent.socket().map_err(fail)?, Some(silence(inner, &id)));
        let up = sent.response().map_err(fail)?;
        let status = up.status;
        let bytes = up.read_all().map_err(fail)?;
        if status != 200 {
            return Err(upstream_error(status, &bytes, probe));
        }
        serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| v["input_tokens"].as_u64())
            .ok_or_else(|| Response::error(502, "llama-server: missing input_tokens"))
    }) {
        return error;
    }
    let mut revived = false;
    let (watch, mut up) = loop {
        let asked = Instant::now();
        let sent = match router_send(inner, "POST", "/v1/chat/completions", Some(payload.as_bytes())) {
            Ok(s) => s,
            Err(e) => return Response::error(500, &format!("llama-server: {e}")),
        };
        // The caller leaving (or the server's silence) closes the upstream request: llama-server stops.
        // It watches from the moment the request is sent: the head comes after a model load.
        let watch = match sent.socket() {
            Ok(socket) => Some(http::Watch::start(peer.clone(), socket, Some(silence(inner, &id)))),
            Err(_) => None,
        };
        let response = sent.response();
        match ended(&watch) {
            http::Ended::CallerGone => return Response::error(499, "the caller went away"),
            http::Ended::TimeLimit => {
                drop(guard);
                restart_stuck(inner, &id);
                if direct {
                    let mut s = translate::SseRelay::new(&name).with_reasoning(Some(reasoning.clone()));
                    s.stall();
                    return Response::raw(200, "text/event-stream", format!("{}{}", s.note(tr(STALL_TEXT).trim_start()), s.finish()).into_bytes());
                }
                let mut answer = text_frame(&name, mode, tr(STALL_TEXT).trim_start(), true);
                answer["done_reason"] = json!("length");
                return Response::json(200, &answer);
            }
            _ => {}
        }
        let up = match response {
            Ok(u) => u,
            Err(e) => return Response::error(500, &format!("llama-server: {e}")),
        };
        if up.status != 200 {
            let status = up.status;
            let b = up.read_all().unwrap_or_default();
            if child_gone(status, &b) {
                // Once per request: the model's server died; load it again and ask again.
                if !revived && revive(inner, &id, asked) {
                    revived = true;
                    continue;
                }
                return dead_model_error(&name);
            }
            if String::from_utf8_lossy(&b).contains("raise_exception") {
                // The chat template refused the messages (final28l: «No user query found in messages.»
                // on a follow-up, intermittent, its chat deleted before anyone looked): their shape,
                // never their text, so the next one can be read.
                eprintln!("[earendel-engine] {id}: the chat template refused the request; messages: {}", message_shapes(&request));
            }
            return upstream_error(status, &b, probe);
        }
        break (watch, up);
    };
    if let Some(turn) = answer_turn(&body) {
        let mut record = reasoning.clone();
        record["id"] = json!(r.entry.name);
        record["slot"] = json!(r.entry.role.label());
        record["quant"] = json!(entry_quantization(&r.entry));
        remember_applied(inner, turn, record, None);
    }
    if !streaming {
        let stalled = |guard: InFlight| {
            drop(guard);
            restart_stuck(inner, &id);
            let mut answer = text_frame(&name, mode, tr(STALL_TEXT).trim_start(), true);
            answer["done_reason"] = json!("length");
            Response::json(200, &answer)
        };
        let mut s = Stream::new(&name, mode).with_reasoning(Some(reasoning.clone()));
        let mut usage = slots::Usage::default();
        if up.header("content-type").is_some_and(|t| t.contains("event-stream")) {
            // The whole answer gathered from llama-server's stream, the same way as a streamed one (its
            // reading steps only say the server works: the status line shows the streamed answers').
            let mut answered = false;
            let mut silent = false;
            loop {
                let read = up.line();
                if let (Ok(Some(_)), Some(w)) = (&read, &watch) {
                    w.touch();
                }
                match ended(&watch) {
                    http::Ended::CallerGone => return Response::error(499, "the caller went away"),
                    http::Ended::TimeLimit => {
                        s.stall();
                        silent = true;
                        break;
                    }
                    http::Ended::Running => {}
                }
                let line = match read {
                    Ok(Some(l)) => l,
                    Ok(None) if answered && !s.finished() => {
                        return Response::error(500, "llama-server ended the answer early: its model stopped before finishing");
                    }
                    Ok(None) => break,
                    Err(e) => return Response::error(500, &format!("llama-server stream ended: {e}")),
                };
                let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
                if data == "[DONE]" {
                    break;
                }
                let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
                if crate::prewarm::progress_of(&v).is_some() {
                    continue;
                }
                usage = usage.merge(slots::Usage::of(&v));
                if let Some(err) = v.get("error") {
                    let msg = err["message"].as_str().map(str::to_string).unwrap_or_else(|| err.to_string());
                    return Response::error(500, &msg);
                }
                answered |= v["choices"].as_array().is_some_and(|c| !c.is_empty());
                s.push(&v);
            }
            drop(watch);
            if silent {
                drop(guard);
                restart_stuck(inner, &id);
                // What arrived stays, with what happened and what to do; the slot is not saved as read.
                let mut answer = s.response();
                let field = if mode == Mode::Chat { &mut answer["message"]["content"] } else { &mut answer["response"] };
                let text = format!("{}{}", field.as_str().unwrap_or(""), tr(STALL_TEXT));
                *field = json!(text.trim_start());
                return Response::json(200, &answer);
            }
            // A stream with no answer in it (no `choices`) is not an empty answer.
            if !answered {
                return Response::error(500, "llama-server answered with no answer in it (no choices)");
            }
        } else {
            let read = up.read_all();
            match ended(&watch) {
                http::Ended::CallerGone => return Response::error(499, "the caller went away"),
                http::Ended::TimeLimit => return stalled(guard),
                http::Ended::Running => {}
            }
            drop(watch);
            let b = match read {
                Ok(b) => b,
                Err(e) => return Response::error(500, &e.to_string()),
            };
            let v: Value = match serde_json::from_slice(&b) {
                Ok(v) => v,
                Err(e) => return Response::error(500, &format!("llama-server answered something that is not JSON: {e}")),
            };
            // A 200 with no answer in it (no `choices[0]`) is not an empty answer.
            if v["choices"].as_array().and_then(|c| c.first()).is_none() {
                return Response::error(500, "llama-server answered with no answer in it (no choices)");
            }
            s.push(&v);
            usage = slots::Usage::of(&v);
        }
        slot_guard.finish(&inner.cfg, usage);
        let cut = s.cut();
        let mut answer = s.response();
        if cut && say_cut {
            let field = if mode == Mode::Chat { &mut answer["message"]["content"] } else { &mut answer["response"] };
            *field = json!(format!("{}{}", field.as_str().unwrap_or(""), tr(CUT_TEXT)));
        }
        if let Some(n) = &note {
            let field = if mode == Mode::Chat { &mut answer["message"]["content"] } else { &mut answer["response"] };
            *field = json!(format!("{n}{}", field.as_str().unwrap_or("")));
        }
        return Response::json(200, &answer);
    }
    let guard = guard.hold(inner.clone());
    let inner = inner.clone();
    let internal = internal_call(&body);
    Response::stream(
        if direct { "text/event-stream" } else { "application/x-ndjson" },
        Box::new(move |out| {
            let _guard = guard;
            // The slot stays taken while the answer streams; freed here on every way out.
            let mut slot_guard = slot_guard;
            let mut s = if direct {
                Relay::Direct(translate::SseRelay::new(&name).with_reasoning(Some(reasoning.clone())))
            } else {
                Relay::Ollama(Stream::new(&name, mode).with_reasoning(Some(reasoning.clone())).with_call_progress(internal), mode)
            };
            if let Some(n) = &note {
                out.send(s.note(n).as_bytes())?;
            }
            let mut usage = slots::Usage::default();
            let _reading = ReadingEnd(&inner, &id);
            let mut stalled = false;
            // While llama-server works with nothing to send (a long prompt, a tool call's arguments),
            // an empty frame now and then: a caller that hears nothing at all for long knows the engine
            // stopped working (audit 2026-11-29, the job's dead-engine detection).
            let mut last_sent = Instant::now();
            let heartbeat = inner.cfg.heartbeat;
            // llama-server's lines are read on a thread of their own, so the relay can look at the
            // engine while nothing arrives: an empty frame goes out only while llama-server says it
            // works (a line of any kind, or its slot's decoded count growing), never on a timer alone,
            // so a caller that hears nothing for long knows the engine stopped working.
            let (lines, read_lines) = std::sync::mpsc::channel();
            let reader = std::thread::Builder::new().name("earendel-relay-read".into()).spawn(move || loop {
                let line = up.line();
                let end = !matches!(line, Ok(Some(_)));
                if lines.send(line).is_err() || end {
                    break;
                }
            });
            if let Err(e) = reader {
                return out.send(s.error(&format!("llama-server stream: {e}")).as_bytes());
            }
            let mut decoded: Option<i64> = None;
            loop {
                let read = match read_lines.recv_timeout(heartbeat) {
                    Ok(read) => read,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Ok(None),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        match ended(&watch) {
                            http::Ended::CallerGone => return Err(std::io::Error::other("the caller went away")),
                            http::Ended::TimeLimit => {
                                s.stall();
                                stalled = true;
                                break;
                            }
                            http::Ended::Running => {}
                        }
                        match slot_work(&inner, &id, &mut decoded) {
                            SlotWork::Decoding => {
                                // A slot still decoding is a server at work, not a stuck one: its silence
                                // starts again (a long tool call's arguments may arrive in one piece).
                                if let Some(w) = &watch {
                                    w.touch();
                                }
                                out.send(s.heartbeat().as_bytes())?;
                                last_sent = Instant::now();
                            }
                            SlotWork::Unreadable => {
                                // Slots the relay cannot read show no work: the caller is not cut for
                                // that, but the server's silence keeps counting, so a server that sends
                                // nothing and shows no work is stopped at its silence limit (review
                                // 2026-11-29: these heartbeats reset it and a stuck server ran forever).
                                out.send(s.heartbeat().as_bytes())?;
                                last_sent = Instant::now();
                            }
                            SlotWork::Idle => {}
                        }
                        continue;
                    }
                };
                if let (Ok(Some(_)), Some(w)) = (&read, &watch) {
                    w.touch();
                }
                match ended(&watch) {
                    http::Ended::CallerGone => return Err(std::io::Error::other("the caller went away")),
                    http::Ended::TimeLimit => {
                        s.stall();
                        stalled = true;
                        break;
                    }
                    http::Ended::Running => {}
                }
                let line = match read {
                    Ok(Some(l)) => l,
                    // Ended with no finish_reason and no [DONE]: the model's server went away
                    // mid-answer (audit 2026-11-29). Not a finished answer: no closing frame, no
                    // half tool call, the slot is not saved as read.
                    Ok(None) if !s.finished() => {
                        return out.send(s.error("llama-server ended the answer early: its model stopped before finishing").as_bytes());
                    }
                    Ok(None) => break,
                    Err(e) => {
                        return out.send(s.error(&format!("llama-server stream ended: {e}")).as_bytes());
                    }
                };
                let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
                if data == "[DONE]" {
                    break;
                }
                let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
                if let Some(p) = crate::prewarm::progress_of(&v) {
                    inner.reading.set(&id, p, false);
                    if last_sent.elapsed() >= heartbeat {
                        out.send(s.heartbeat().as_bytes())?;
                        last_sent = Instant::now();
                    }
                    continue;
                }
                usage = usage.merge(slots::Usage::of(&v));
                if let Some(err) = v.get("error") {
                    let msg = err["message"].as_str().map(str::to_string).unwrap_or_else(|| err.to_string());
                    return out.send(s.error(&msg).as_bytes());
                }
                let frames = s.push(&v);
                if frames.is_empty() && last_sent.elapsed() >= heartbeat {
                    out.send(s.heartbeat().as_bytes())?;
                    last_sent = Instant::now();
                }
                for f in frames {
                    inner.reading.clear(&id);
                    out.send(f.as_bytes())?;
                    last_sent = Instant::now();
                }
            }
            drop(watch);
            if stalled {
                restart_stuck(&inner, &id);
                out.send(s.note(tr(STALL_TEXT)).as_bytes())?;
            } else if s.cut() && say_cut {
                out.send(s.note(tr(CUT_TEXT)).as_bytes())?;
            }
            out.send(s.finish().as_bytes())?;
            // After the last frame: the caller has the answer while the slot is written.
            if !stalled {
                slot_guard.finish(&inner.cfg, usage);
            }
            Ok(())
        }),
    )
}

/// How often an answer that has nothing to send yet, while llama-server works on it, sends an empty
/// frame ([`FacadeConfig::heartbeat`]; see the relay loop).
pub const HEARTBEAT: Duration = Duration::from_secs(5);

/// A model server stopped for sending nothing and showing no work (its silence limit) is stuck or dead:
/// the router is asked to unload it, so the next request loads it fresh instead of meeting the same stuck
/// process (review 2026-11-29). Its chats' slots are not saved first: that would ask the stuck server.
fn restart_stuck(inner: &Inner, id: &str) {
    eprintln!("[earendel-engine] {id}: its llama-server sent nothing and showed no work for its silence limit; unloading it so the next request loads it again");
    if let Some(c) = &inner.cfg.slots {
        c.forget(id);
    }
    let _ = router_unload(inner, id);
}

/// What llama-server's slots show for `router_id` while its answer sends nothing ([`slot_work`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotWork {
    /// Some slot is processing and the slots' decoded count changed since the last look: the server
    /// works (a tool call's arguments may come in one piece at the end).
    Decoding,
    /// The router does not answer, or the slots say nothing is decoding or nothing moved.
    Idle,
    /// /slots answered in a shape the relay does not know (an HTTP error, no JSON, no `is_processing`,
    /// a busy slot without `n_decoded`): no sign of work, and none of a stop either.
    Unreadable,
}

/// Whether llama-server's slot for `router_id` is decoding now (`last`: the decoded count of the last
/// look). Only [`SlotWork::Decoding`] is work in progress and starts the server's silence again; a
/// server that sends nothing and shows no work (stuck, or slots that cannot be read) is stopped at its
/// silence limit like any other (founder decision 2026-11-29: a slow model is never cut, only a dead
/// process is; review 2026-11-29: unreadable slots counted as work and a stuck server was never stopped).
fn slot_work(inner: &Inner, router_id: &str, last: &mut Option<i64>) -> SlotWork {
    let Ok(answer) = router_call(inner, "GET", &format!("/slots?model={router_id}"), None, Some(Duration::from_secs(10))) else { return SlotWork::Idle };
    let status = answer.status;
    let Ok(body) = answer.read_all() else { return SlotWork::Idle };
    if status != 200 {
        return SlotWork::Unreadable;
    }
    let Ok(slots) = serde_json::from_slice::<Value>(&body) else { return SlotWork::Unreadable };
    let Some(all) = slots.as_array().filter(|all| all.iter().any(|s| s["is_processing"].is_boolean())) else { return SlotWork::Unreadable };
    let busy: Vec<&Value> = all.iter().filter(|s| s["is_processing"] == true).collect();
    if busy.is_empty() {
        return SlotWork::Idle;
    }
    // llama-server 0.9 answers each slot with `next_token: [{n_decoded}]` and `n_prompt_tokens_processed`
    // (seen on the live router, 2026-11-29, GET /slots?model=<alias>): tokens written and prompt tokens
    // read both count as work in progress.
    let decoded = |slot: &Value| -> Option<i64> {
        let next = &slot["next_token"];
        let one = |v: &Value| v["n_decoded"].as_i64();
        let written: Option<i64> = match next.as_array() {
            Some(each) => each.iter().map(one).sum(),
            None => one(next),
        };
        written.map(|w| w + slot["n_prompt_tokens_processed"].as_i64().unwrap_or(0))
    };
    let Some(now) = busy.iter().map(|s| decoded(s)).sum::<Option<i64>>() else { return SlotWork::Unreadable };
    let moved = *last != Some(now);
    *last = Some(now);
    if moved { SlotWork::Decoding } else { SlotWork::Idle }
}

/// How long a question waits for the prewarm of its start (≤160 KB of text: ≈55K tokens at ≈400
/// tok/s), and a prewarm waits for its model and the jobs to be idle.
const PREWARM_WAIT: Duration = Duration::from_secs(300);

/// `response` with `work` held until its stream ends (dropped at once for a whole answer).
fn holding<T: Send + 'static>(response: Response, work: Option<T>) -> Response {
    match (response.body, work) {
        (http::Body::Stream(f), Some(work)) => Response {
            status: response.status,
            content_type: response.content_type,
            body: http::Body::Stream(Box::new(move |out| {
                let _work = work;
                f(out)
            })),
        },
        (body, _) => Response { status: response.status, content_type: response.content_type, body },
    }
}

/// The reading shown for `id` ends with its request, however it ends.
struct ReadingEnd<'a>(&'a Inner, &'a str);

impl Drop for ReadingEnd<'_> {
    fn drop(&mut self) {
        self.0.reading.clear(self.1);
    }
}

/// The prewarm ends (`Warming::end`) however its request ends.
struct WarmEnd<'a>(&'a Inner, u64);

impl Drop for WarmEnd<'_> {
    fn drop(&mut self) {
        self.0.warming.end(self.1);
    }
}

/// Whether any model is answering or a developer job is open: a prewarm waits.
fn engine_busy(inner: &Inner) -> bool {
    // The documents model indexes on the CPU (n-gpu-layers 0), for minutes on a long text (live
    // final27z: the whole wait for a prewarm of the file it was indexing): not work to yield to.
    let catalog = catalog_now(inner);
    let indexing = |id: &str| catalog.entries.iter().any(|e| e.role == Role::Embedding && e.router_id() == id);
    inner.keep.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(id, k)| k.inflight > 0 && !indexing(id))
        || open_jobs(inner) > 0
}

/// An attached document read before its question (`crate::prewarm`): `request` (as translated for
/// the question to come, with the mark for the question) is read into a slot with `n_predict` 0
/// once the engine is idle, and the slot keeps the start for the question. Answers an empty turn.
fn prewarm_local(inner: &Arc<Inner>, name: &str, id: &str, body: &Value, request: Value, peer: Option<Arc<std::net::TcpStream>>) -> Response {
    let mut request = crate::prewarm::request(&request);
    let start = crate::prewarm::prefix(id, &request);
    let ticket = if internal_call(body) {
        let Some(ticket) = inner.warming.begin_if_free(id, start) else {
            return text_answer(name, Mode::Chat, body, "");
        };
        ticket
    } else {
        inner.warming.begin(id, start)
    };
    let _end = WarmEnd(inner, ticket);
    let done = |why: &str| {
        eprintln!("[earendel-engine] prewarm {id}: {why}");
        text_answer(name, Mode::Chat, body, "")
    };
    let asked = Instant::now();
    while engine_busy(inner) {
        if internal_call(body) && body["format"].is_null() {
            return done("chat startup skipped while busy");
        }
        if inner.warming.cancelled(ticket) || peer.as_deref().is_some_and(http::gone) {
            return done("cancelled while waiting for the engine");
        }
        if asked.elapsed() >= PREWARM_WAIT {
            return done("the engine stayed busy: not read ahead");
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if inner.warming.cancelled(ticket) {
        return done("cancelled");
    }
    let waited = asked.elapsed().as_secs_f64();
    eprintln!("[earendel-engine] prewarm {id}: starts reading after {waited:.1} s waiting for the engine");
    let guard = match InFlight::enter(inner, id, &body["keep_alive"], false, LoadSource::Speculative) {
        Ok(g) => g,
        Err(why) => return done(&format!("not read ahead: {why}")),
    };
    let chat = inner.cfg.slots.as_ref().and_then(|c| {
        c.acquire_start(inner.cfg.router_port, id, &request).map(|lease| {
            if let Some(what) = &lease.note {
                eprintln!("[earendel-engine] {what}");
            }
            (c.clone(), lease)
        })
    });
    if let Some((c, lease)) = &chat {
        if let (Some(slot), true) = (lease.slot, c.slots(id) > 1) {
            request["id_slot"] = json!(slot);
        }
    }
    if chat.as_ref().is_some_and(|(_, lease)| lease.slot.is_none()) {
        return done("the slot was taken by another request");
    }
    let mut slot_guard = SlotGuard(chat, id.to_string());
    let _reading = ReadingEnd(inner, id);
    let started = Instant::now();
    let sent = match router_send(inner, "POST", "/v1/chat/completions", Some(request.to_string().as_bytes())) {
        Ok(s) => s,
        Err(e) => return done(&format!("llama-server: {e}")),
    };
    let watch = sent.socket().ok().map(|socket| http::Watch::start(peer.clone(), socket, Some(silence(inner, id))));
    if let Ok(socket) = sent.socket() {
        inner.warming.attach(ticket, socket);
    }
    let stalled = || watch.as_ref().is_some_and(|w| w.ended() == http::Ended::TimeLimit);
    let failure = || Response::error(504, tr(STALL_TEXT).trim_start().trim_matches('_'));
    let mut up = match sent.response() {
        Ok(u) if u.status == 200 => u,
        Ok(u) => return done(&format!("llama-server answered {}", u.status)),
        Err(_) if stalled() => return failure(),
        Err(e) => return done(&format!("llama-server: {e}")),
    };
    let mut usage = slots::Usage::default();
    // A read that ends with no [DONE] and no finish_reason (the model's server went away) is not a
    // slot read to the end: it is not saved as one.
    let mut complete = false;
    let mut processed = None;
    loop {
        match up.line() {
            Ok(Some(line)) => {
                let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
                if data == "[DONE]" {
                    complete = true;
                    break;
                }
                let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
                complete |= v["choices"][0]["finish_reason"].is_string();
                if let Some(p) = crate::prewarm::progress_of(&v) {
                    if processed.is_none_or(|last| p.processed > last) {
                        if let Some(w) = &watch {
                            w.touch();
                        }
                        processed = Some(p.processed);
                    }
                    inner.reading.set(id, p, true);
                } else {
                    usage = usage.merge(slots::Usage::of(&v));
                }
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    if stalled() {
        return failure();
    }
    drop(watch);
    if inner.warming.cancelled(ticket) || usage.prompt <= 0 || !complete {
        // The slot keeps what it read, as a cut request does (`SlotCache::abandon`).
        return done(&format!("stopped after {:.1} s", started.elapsed().as_secs_f64()));
    }
    let cached = usage.cached.unwrap_or(0);
    eprintln!(
        "[earendel-engine] prewarm {id}: read {} of {} prompt tokens ({cached} already in the slot) in {:.1} s, after {waited:.1} s waiting for the engine, tools: {}; the question on this start reuses them",
        usage.prompt - cached,
        usage.prompt,
        started.elapsed().as_secs_f64(),
        crate::prewarm::tool_names(&request)
    );
    slot_guard.finish(&inner.cfg, usage);
    drop(guard);
    text_answer(name, Mode::Chat, body, "")
}

/// Appended to an answer the facade's bound (the model's maximum output) cut.
const CUT_TEXT: &str = "\n\n_Risposta interrotta: troppo lunga._";
/// The model's server sent nothing for its silence ([`SILENCE_BETWEEN`], a load before the first piece): stuck, not slow.
const STALL_TEXT: &str = "\n\n_Risposta interrotta: il server del modello non mandava più niente. Invia di nuovo il messaggio; se succede ancora, riavvia Earendel._";

/// One Ollama frame carrying `text` from Earendel itself.
fn text_frame(name: &str, mode: Mode, text: &str, done: bool) -> Value {
    let mut f = json!({"model": name, "created_at": translate::now_rfc3339(), "done": done});
    match mode {
        Mode::Chat => f["message"] = json!({"role": "assistant", "content": text}),
        Mode::Generate => f["response"] = json!(text),
    }
    if done {
        f["done_reason"] = json!("stop");
    }
    f
}

/// The relay's encoding of llama-server's stream: Ollama's NDJSON frames, or on a job's direct wire
/// llama-server's own chunks as SSE ([`translate::SseRelay`]). Each method gives the bytes to send.
enum Relay {
    Ollama(Stream, Mode),
    Direct(translate::SseRelay),
}

impl Relay {
    fn push(&mut self, v: &Value) -> Vec<String> {
        match self {
            Relay::Ollama(s, _) => s.push(v).into_iter().map(|f| format!("{f}\n")).collect(),
            Relay::Direct(s) => s.push(v),
        }
    }
    fn heartbeat(&mut self) -> String {
        match self {
            Relay::Ollama(s, _) => format!("{}\n", s.heartbeat()),
            Relay::Direct(s) => s.heartbeat(),
        }
    }
    fn note(&self, text: &str) -> String {
        match self {
            Relay::Ollama(s, mode) => format!("{}\n", text_frame(s.model(), *mode, text, false)),
            Relay::Direct(s) => s.note(text),
        }
    }
    fn error(&self, message: &str) -> String {
        match self {
            Relay::Ollama(..) => format!("{}\n", json!({"error": message})),
            Relay::Direct(_) => translate::SseRelay::error(message),
        }
    }
    fn cut(&self) -> bool {
        match self {
            Relay::Ollama(s, _) => s.cut(),
            Relay::Direct(s) => s.cut(),
        }
    }
    fn finished(&self) -> bool {
        match self {
            Relay::Ollama(s, _) => s.finished(),
            Relay::Direct(s) => s.finished(),
        }
    }
    fn stall(&mut self) {
        match self {
            Relay::Ollama(s, _) => s.stall(),
            Relay::Direct(s) => s.stall(),
        }
    }
    fn finish(&mut self) -> String {
        match self {
            Relay::Ollama(s, _) => format!("{}\n", s.finish()),
            Relay::Direct(s) => s.finish(),
        }
    }
}

/// A whole answer written by Earendel (no model runs), streamed or not as asked.
fn text_answer(name: &str, mode: Mode, body: &Value, text: &str) -> Response {
    if body["stream"] == false {
        return Response::json(200, &text_frame(name, mode, text, true));
    }
    let frames = format!("{}\n{}\n", text_frame(name, mode, text, false), text_frame(name, mode, "", true));
    Response::raw(200, "application/x-ndjson", frames.into_bytes())
}

/// A request owns the upstream slot through its final frame. Dropping an unfinished
/// request abandons its slot, including when its caller disconnects.
struct SlotGuard(Option<(Arc<SlotCache>, slots::Lease)>, String);

impl SlotGuard {
    fn finish(&mut self, cfg: &FacadeConfig, usage: slots::Usage) {
        let Some((cache, lease)) = self.0.take() else { return };
        if let Some(line) = slots::reuse_line(&self.1, &lease, usage) {
            eprintln!("[earendel-engine] {line}");
        }
        if let Some(line) = cache.release_with(cfg.router_port, &self.1, &lease, usage) {
            eprintln!("[earendel-engine] {line}");
        }
    }
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        if let Some((c, lease)) = &self.0 {
            c.abandon(&self.1, lease);
        }
    }
}

fn embed(inner: &Inner, body: &Value, legacy: bool) -> Response {
    let name = body["model"].as_str().unwrap_or("");
    let r = match model(inner, name) {
        Ok(r) => r,
        Err(resp) => match pending(inner, name) {
            Some(e) => return Response::error(503, &trf!("Il modello {} {}: la ricerca nei documenti non è ancora disponibile.", e.role.label(), waiting_text(inner, &e))),
            None => return resp,
        },
    };
    let id = r.entry.router_id();
    // When it arrived, before waiting its turn: a reload done meanwhile by another request counts.
    let sent = Instant::now();
    // One at a time, from the memory decision on: on the CPU nothing is gained by more, Open WebUI's
    // dozens of requests at once were refused by the model's server, which the engine then took for
    // dead (final25, 59:25), and each was refused on its own while swap grew (final28b).
    let mut gave_up = inner.embedding.lock().unwrap_or_else(|e| e.into_inner());
    {
        let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
        place_documents_model(inner, &r.entry);
    }
    if let Some(p) = plan(inner) {
        // While swap grows the pieces wait for it to settle, with growing pauses, for at most two
        // growth windows from their arrival: the growth is measured over one. final28b: refused on the
        // spot, a long document's pieces wrote dozens of identical lines within seconds.
        let until = sent + inner.cfg.swap_window * 2;
        let mut pause = Duration::from_millis(250);
        let mut waited = false;
        loop {
            let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
            let models = router_models(inner).unwrap_or_default();
            let v = view(inner, &models);
            let decision = inner.policy.lock().unwrap_or_else(|e| e.into_inner()).admit(&v, &id, false, false, Instant::now());
            policy_log(inner);
            match decision {
                crate::policy::Decision::Use { id: by, unload: leave, .. } if by == id => {
                    if let Err(why) = send_away(inner, &v, &id, &leave) {
                        return Response::error(503, &why);
                    }
                    says_it_loads(&v, &id);
                    if waited {
                        eprintln!("[earendel-engine] {id} loads after waiting {:.0} s for swap to settle", sent.elapsed().as_secs_f64());
                    }
                    break;
                }
                crate::policy::Decision::Refuse(n) => {
                    // A piece that arrived before the last one gave up is refused with it, quietly.
                    let earlier = gave_up.is_some_and(|t| sent <= t);
                    if n.swap_growth_gb.is_some() && !earlier && Instant::now() + pause <= until {
                        if !waited {
                            eprintln!("[earendel-engine] {id} waits for swap to settle: {}", n.log_line(p.budget_gb));
                            waited = true;
                        }
                        drop(_one);
                        std::thread::sleep(pause);
                        pause = (pause * 2).min(Duration::from_secs(8));
                        continue;
                    }
                    if n.swap_growth_gb.is_some() {
                        *gave_up = Some(Instant::now());
                    }
                    if !earlier {
                        eprintln!("[earendel-engine] {id} not loaded: {}", n.log_line(p.budget_gb));
                    }
                    return Response::error(503, &n.refusal(p.budget_gb));
                }
                _ => break,
            }
        }
    }
    let request = match translate::embed_request(body, &id) {
        Ok(v) => v,
        Err(e) => return Response::error(400, &e),
    };
    let _guard = match InFlight::enter(inner, &id, &body["keep_alive"], false, LoadSource::Embedding) {
        Ok(g) => g,
        Err(why) => return Response::error(503, &why),
    };
    // A whole document's pieces on the CPU take longer than a command (final22: the 30 s of a
    // command cut the embedding twice, "os error 35", and the attached file was never indexed).
    let within = WAIT_LIMIT;
    let mut answer = router_post_within(inner, "/v1/embeddings", &request, within);
    if matches!(&answer, Ok((status, b)) if child_gone(*status, b)) {
        // A refused connection may be a busy server: ask once more before reloading it.
        std::thread::sleep(inner.cfg.gone_retry);
        answer = router_post_within(inner, "/v1/embeddings", &request, within);
    }
    if matches!(&answer, Ok((status, b)) if child_gone(*status, b)) {
        if !revive(inner, &id, sent) {
            return dead_model_error(name);
        }
        answer = router_post_within(inner, "/v1/embeddings", &request, within);
    }
    match answer {
        Ok((200, b)) => match serde_json::from_slice::<Value>(&b) {
            Ok(v) => Response::json(200, &translate::embed_response(&v, name, legacy)),
            Err(e) => Response::error(500, &e.to_string()),
        },
        Ok((status, b)) => upstream_error(status, &b, None),
        Err(e) => Response::error(500, &e),
    }
}

fn models_changed(inner: &Inner) {
    if let Some(f) = &inner.cfg.on_models_changed {
        f();
    }
}

/// Downloads `e` under its lock, keeping its state for `/earendel/downloads`.
/// GB a download of a level's model leaves free at least on the models' disk: past it the download
/// does not start, and says so (a 64 GB Mac with 70 GB free would otherwise fill its disk with the
/// three Q8_0 levels).
pub const DOWNLOAD_DISK_FLOOR_GB: f64 = 20.0;

/// GB a download through `/api/pull` (the setup's, which checks the model's size + 5 GB first in
/// prepare_models) leaves free, so the first start does not pass the setup's check and then stop at
/// the engine's (audit 2026-11-29). A level chosen in the chat keeps [`DOWNLOAD_DISK_FLOOR_GB`].
pub const REQUESTED_DOWNLOAD_DISK_FLOOR_GB: f64 = 5.0;

/// GB free on the disk that holds the models.
fn models_disk_free_gb(inner: &Inner) -> Option<f64> {
    match &inner.cfg.disk_free_gb {
        Some(read) => read(),
        None => disk_free_gb(&inner.cfg.store.own),
    }
}

/// A Hugging Face level ([`Entry::hf`]): its GGUF (every part of a split one) and its MTP head, each resumed, hashed and marked
/// as the offers' downloads are, with `/api/pull`'s events (`digest`, `total`, `completed`).
fn pull_hf(inner: &Inner, e: &Entry, progress: &mut dyn FnMut(Value), stop: &AtomicBool, floor_gb: f64) -> Result<(), String> {
    // The external models folder for a model kept there, else the internal one.
    let root = inner.cfg.store.download_root(e)?;
    let models = &root;
    let store = &inner.cfg.store;
    let files: Vec<&crate::catalog::HfFile> = e.hf_files();
    let missing: Vec<&&crate::catalog::HfFile> = files.iter().filter(|f| store.hf_present(f).is_none()).collect();
    if missing.is_empty() {
        progress(json!({"status": "success"}));
        return Ok(());
    }
    if inner.cfg.registry.is_empty() {
        return Err(format!("{} is not on this Mac and downloads are off", e.name));
    }
    let need = missing.iter().map(|f| f.size).sum::<u64>() as f64 / 1e9;
    let free = if root == store.own { models_disk_free_gb(inner) } else { disk_free_gb(&root) };
    if let Some(why) = crate::downloads::disk_short(&level_and_model(e), need, free, floor_gb) {
        return Err(why);
    }
    for f in files {
        let digest = format!("sha256:{}", f.sha256);
        if store.hf_present(f).is_some() {
            progress(json!({"status": format!("pulling {}", &f.sha256[..12]), "digest": digest, "total": f.size, "completed": f.size}));
            continue;
        }
        let url = f.url(&inner.cfg.offers_base);
        let result = crate::offer_downloads::fetch(&url, &f.path(models), f.size, &f.sha256, &mut |done| {
            progress(json!({"status": format!("pulling {}", &f.sha256[..12]), "digest": digest, "total": f.size, "completed": done}));
        }, stop);
        if let Err(err) = result {
            return Err(if stop.load(Ordering::SeqCst) { crate::pull::PAUSED.to_string() } else { crate::downloads::hf_failure(&f.file, &err) });
        }
    }
    progress(json!({"status": "success"}));
    Ok(())
}

/// A piece ([`crate::pieces`]) downloaded under its lock, its bytes and state in `/earendel/downloads`
/// as a level's: every file announced first, so the whole total shows from the start.
fn fetch_piece(inner: &Inner, p: &crate::pieces::Piece, stop: &AtomicBool) -> Result<(), String> {
    let lock = inner.cfg.downloads.lock_for(&p.id);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let support = &inner.cfg.pieces_support;
    if !p.missing(support) {
        return Ok(());
    }
    let need = p.total() as f64 / 1e9;
    if let Some(why) = crate::downloads::disk_short(&p.title(), need, disk_free_gb(support), DOWNLOAD_DISK_FLOOR_GB) {
        inner.cfg.downloads.fail(&p.id, &why);
        return Err(why);
    }
    let d = inner.cfg.downloads.clone();
    d.set_state(&p.id, State::Downloading);
    // The package mirror's own status file, which the sandbox reads to say how far it is.
    let eco = crate::mirror::ecosystem(&p.id);
    let mut said = -1i64;
    let tell = |state: &str, percent: f64| {
        if let Some(e) = eco {
            if let Err(err) = crate::mirror::set_status(support, e, state, percent) {
                eprintln!("[earendel-engine] {}: status not written: {err}", p.id);
            }
        }
    };
    tell("downloading", 0.0);
    for f in &p.files {
        d.on_event(&p.id, &json!({"digest": f.name, "total": f.size, "completed": 0}));
    }
    eprintln!("[earendel-engine] downloading {} ({:.2} GB) in the background", p.title(), need);
    let sizes: HashMap<String, u64> = p.files.iter().map(|f| (f.name.clone(), f.size)).collect();
    // Stopped by a pause, or once the person no longer wants it (the level turned back to open): what
    // arrived stays, nothing more is fetched.
    let halt = AtomicBool::new(false);
    let mut asked = Instant::now();
    let mut result = p.fetch(support, &mut |file, done| {
        if stop.load(Ordering::SeqCst) {
            halt.store(true, Ordering::SeqCst);
        }
        if asked.elapsed() >= Duration::from_secs(1) {
            asked = Instant::now();
            if !p.wanted(support) {
                halt.store(true, Ordering::SeqCst);
            }
        }
        if !(stop.load(Ordering::SeqCst) && d.paused()) {
            d.on_event(&p.id, &json!({"digest": file, "total": sizes.get(file).copied().unwrap_or(done), "completed": done}));
            let percent = d.get(&p.id).and_then(|g| g.percent()).unwrap_or(0.0);
            if percent.floor() as i64 != said {
                said = percent.floor() as i64;
                tell("downloading", percent);
            }
        }
    }, &halt);
    if result.is_ok() {
        result = crate::mirror::finished(support, p);
    }
    match &result {
        Ok(()) => {
            d.set_state(&p.id, State::Downloaded);
            eprintln!("[earendel-engine] {} downloaded and verified", p.title());
        }
        Err(err) if err == crate::pull::PAUSED => {
            d.set_state(&p.id, State::Paused);
            tell("paused", d.get(&p.id).and_then(|g| g.percent()).unwrap_or(0.0));
        }
        Err(err) => {
            d.fail(&p.id, err);
            tell("failed", d.get(&p.id).and_then(|g| g.percent()).unwrap_or(0.0));
        }
    }
    result
}

/// `floor_gb`: [`REQUESTED_DOWNLOAD_DISK_FLOOR_GB`] for a download asked for, else
/// [`DOWNLOAD_DISK_FLOOR_GB`] (the background's).
fn pull_tracked(inner: &Inner, e: &Entry, progress: &mut dyn FnMut(Value), stop: &AtomicBool, floor_gb: f64) -> Result<(), String> {
    let lock = inner.cfg.downloads.lock_for(&e.name);
    let _held = lock.lock().unwrap_or_else(|p| p.into_inner());
    // Kept on an external disk that is not connected: nothing is downloaded onto the internal one.
    if inner.cfg.store.disconnected(e) {
        return Err(inner.cfg.store.resolve(e).err().unwrap_or_default());
    }
    if !inner.cfg.store.complete(e) {
        inner.cfg.downloads.set_state(&e.name, State::Downloading);
    }
    let d = inner.cfg.downloads.clone();
    if e.hf.is_some() && e.file.is_none() {
        let result = pull_hf(inner, e, &mut |ev| {
            if !(stop.load(Ordering::SeqCst) && d.paused()) {
                d.on_event(&e.name, &ev);
            }
            progress(ev);
        }, stop, floor_gb);
        match &result {
            Ok(()) => {
                inner.cfg.downloads.set_state(&e.name, State::Downloaded);
                models_changed(inner);
            }
            Err(err) if err == crate::pull::PAUSED => inner.cfg.downloads.set_state(&e.name, State::Paused),
            Err(err) => inner.cfg.downloads.fail(&e.name, err),
        }
        return result;
    }
    let result = crate::pull::pull_with_floor(
        e,
        &inner.cfg.store,
        &inner.cfg.registry,
        &mut |ev| {
            // A late event after a pause must not turn the model back to "downloading".
            if !(stop.load(Ordering::SeqCst) && d.paused()) {
                d.on_event(&e.name, &ev);
            }
            progress(ev);
        },
        stop,
        models_disk_free_gb(inner),
        floor_gb,
    );
    match &result {
        Ok(()) => {
            inner.cfg.downloads.set_state(&e.name, State::Downloaded);
            models_changed(inner);
        }
        Err(err) if err == crate::pull::PAUSED => inner.cfg.downloads.set_state(&e.name, State::Paused),
        Err(err) => inner.cfg.downloads.fail(&e.name, err),
    }
    result
}

fn pull(inner: &Arc<Inner>, body: &Value) -> Response {
    let name = body["model"].as_str().or_else(|| body["name"].as_str()).unwrap_or("").to_string();
    let Some(entry) = inner.cfg.store.canonical(&name, &catalog_now(inner)).cloned() else {
        return Response::error(400, &format!("pull model manifest: {name} is not one of Earendel's pinned models"));
    };
    let inner = inner.clone();
    if body["stream"] == false {
        return match pull_tracked(&inner, &entry, &mut |_| {}, &AtomicBool::new(false), REQUESTED_DOWNLOAD_DISK_FLOOR_GB) {
            Ok(()) => Response::json(200, &json!({"status": "success"})),
            Err(e) => Response::error(500, &e),
        };
    }
    Response::stream(
        "application/x-ndjson",
        Box::new(move |out| {
            // The background downloads may hold this model: show their progress until they end.
            let lock = inner.cfg.downloads.lock_for(&entry.name);
            while matches!(lock.try_lock(), Err(std::sync::TryLockError::WouldBlock)) {
                if let Some(p) = inner.cfg.downloads.get(&entry.name).filter(|p| p.total > 0) {
                    out.send(format!("{}\n", json!({"status": format!("pulling {}", entry.name), "digest": format!("download:{}", entry.name), "total": p.total, "completed": p.done})).as_bytes())?;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            // The last event with numbers, and when anything was last sent: repeated while the pull
            // waits to try again.
            let mut last: (Option<Value>, Instant) = (None, Instant::now());
            let mut result = pull_sending(&inner, &entry, out, &mut last, false)?;
            // The network failed once bytes had arrived (a Wi-Fi drop, a lid closed, a CDN reset):
            // tried again from the partial file while the setup waits, as its screen promises
            // (audit 2026-11-29: one attempt, and the first start stopped). Nothing arrived yet (no
            // network at all), an HTTP error, a checksum or the disk still end it with the reason.
            let mut attempt = 0;
            loop {
                let err = match result {
                    Ok(()) => return Ok(()),
                    Err(e) => e,
                };
                let arrived = inner.cfg.downloads.get(&entry.name).is_some_and(|p| p.done > 0);
                if !(arrived && network_failure(&err)) {
                    return out.send(format!("{}\n", json!({"error": err})).as_bytes());
                }
                let wait = pull_retry_wait(inner.cfg.pull_retry, attempt);
                attempt += 1;
                eprintln!("[earendel-engine] download of {} interrupted ({err}); tried again in {:.0} s from what arrived", entry.name, wait.as_secs_f64());
                inner.cfg.downloads.set_state(&entry.name, State::Downloading);
                // The setup reads with a 120 s timeout: the last event with numbers again (the same
                // digest and bytes, so its totals stay right) now, every so often while waiting for
                // the next attempt or for the background holding the model, and just before the
                // attempt. A stalled read (60 s) plus a re-hash and a connect stay under its limit.
                let repeat = |out: &mut crate::http::Chunks, last: &mut (Option<Value>, Instant)| -> std::io::Result<()> {
                    if let Some(ev) = &last.0 {
                        out.send(format!("{ev}\n").as_bytes())?;
                    }
                    last.1 = Instant::now();
                    Ok(())
                };
                repeat(out, &mut last)?;
                let since = Instant::now();
                while since.elapsed() < wait || matches!(lock.try_lock(), Err(std::sync::TryLockError::WouldBlock)) {
                    if last.1.elapsed() >= PULL_KEEPALIVE {
                        repeat(out, &mut last)?;
                    }
                    std::thread::sleep(Duration::from_millis(50).min(wait));
                }
                repeat(out, &mut last)?;
                result = pull_sending(&inner, &entry, out, &mut last, true)?;
            }
        }),
    )
}

/// [`pull_tracked`] with its events sent to `out`; `last` keeps the last one with numbers (`total`)
/// and when anything was sent. On a `retry` only events with numbers and the success go out: a
/// «pulling manifest» without numbers reads in the setup as the files being verified. The caller
/// gone is the outer error.
fn pull_sending(inner: &Inner, entry: &Entry, out: &mut crate::http::Chunks, last: &mut (Option<Value>, Instant), retry: bool) -> std::io::Result<Result<(), String>> {
    let mut send_err = None;
    let result = pull_tracked(
        inner,
        entry,
        &mut |ev| {
            let numbers = ev.get("total").is_some();
            if retry && !numbers && ev["status"] != "success" {
                return;
            }
            if send_err.is_none() {
                if let Err(e) = out.send(format!("{ev}\n").as_bytes()) {
                    send_err = Some(e);
                }
            }
            last.1 = Instant::now();
            if numbers {
                last.0 = Some(ev);
            }
        },
        &AtomicBool::new(false),
        REQUESTED_DOWNLOAD_DISK_FLOOR_GB,
    );
    match send_err {
        Some(e) => Err(e),
        None => Ok(result),
    }
}

/// How often a streamed pull waiting to try again repeats its numbers: under the setup's 120 s read
/// timeout, and rare enough that its «non avanza» hint (after 30 s without news) stays up.
const PULL_KEEPALIVE: Duration = Duration::from_secs(90);

/// The wait before attempt `attempt + 1` of a streamed pull: 1, 3, 6, then 12 times `first`.
fn pull_retry_wait(first: Duration, attempt: u32) -> Duration {
    first * [1, 3, 6, 12][attempt.min(3) as usize]
}

/// A download error that is the network (connect, timeout, a connection cut or closed before the
/// end): worth trying again from the partial file. Not an HTTP status, a checksum, the disk.
fn network_failure(err: &str) -> bool {
    const LEAD: &str = " non raggiungibile (";
    if let Some(i) = err.find(LEAD) {
        return !err[i + LEAD.len()..].starts_with("HTTP Error");
    }
    err.contains(": arrivati ") && err.contains(" byte su ")
}

/// The models of `cfg.background` that are missing, one after the other; a failed one is tried
/// again after `retry_after`. Heavy is loaded as soon as it is on disk.
fn background(inner: &Arc<Inner>, stop: &AtomicBool) {
    let entries: Vec<Entry> = inner.cfg.background.iter().filter_map(|n| catalog_now(inner).find(n).cloned()).collect();
    for e in &entries {
        if !inner.cfg.store.complete(e) && inner.cfg.downloads.get(&e.name).is_none() {
            inner.cfg.downloads.set_state(&e.name, State::Queued);
        }
    }
    let pieces: Vec<&crate::pieces::Piece> = inner.cfg.background.iter().filter_map(|n| inner.cfg.pieces.iter().find(|p| &p.id == n)).collect();
    let listed: Vec<String> = inner.cfg.background.iter().filter(|n| entries.iter().any(|e| &e.name == *n) || pieces.iter().any(|p| &p.id == *n)).cloned().collect();
    let support = &inner.cfg.pieces_support;
    // When each model last failed: it waits `retry_after` while the ones after it go on (a disk too
    // small for Heavy no longer keeps the documents model and Medium from downloading).
    let mut failed: HashMap<String, Instant> = HashMap::new();
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let missing = |n: &str| match entries.iter().find(|e| e.name == n) {
            Some(e) => !inner.cfg.store.complete(e),
            None => pieces.iter().find(|p| p.id == n).is_some_and(|p| p.missing(support)),
        };
        // A piece only while the person wants it (a fenced terminal level, the voice chosen): asked
        // again on every round, so turning it on in Settings starts it and turning it off stops it.
        let order: Vec<String> = listed.iter().filter(|n| pieces.iter().find(|p| &p.id == *n).is_none_or(|p| p.wanted(support))).cloned().collect();
        if !order.iter().any(|n| missing(n)) {
            // A piece nobody wants yet may be wanted later: the thread waits for it.
            if !listed.iter().any(|n| missing(n)) {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        if inner.cfg.downloads.paused() {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        let Some(name) = crate::downloads::next_to_download(&order, missing, &failed, Instant::now(), inner.cfg.retry_after).map(str::to_string) else {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        };
        if let Some(p) = pieces.iter().find(|p| p.id == name) {
            match fetch_piece(inner, p, &inner.cfg.downloads.pause) {
                Ok(()) => {
                    failed.remove(&p.id);
                }
                Err(err) if err == crate::pull::PAUSED => {}
                Err(err) => {
                    eprintln!("[earendel-engine] background download of {} failed: {err}; the others go on, it is tried again in {} s", p.id, inner.cfg.retry_after.as_secs());
                    failed.insert(p.id.clone(), Instant::now());
                }
            }
            continue;
        }
        let Some(e) = entries.iter().find(|e| e.name == name) else { return };
        match pull_tracked(inner, e, &mut |_| {}, &inner.cfg.downloads.pause, DOWNLOAD_DISK_FLOOR_GB) {
            Ok(()) if !inner.cfg.store.complete(e) => {
                // Reported done but not on disk: wait as for a failure, never a loop without pause.
                eprintln!("[earendel-engine] background download of {} ended but the model is not on disk; it is tried again in {} s", e.name, inner.cfg.retry_after.as_secs());
                failed.insert(e.name.clone(), Instant::now());
            }
            Ok(()) => {
                failed.remove(&e.name);
                if inner.cfg.warm_after_download.contains(&e.name) && plan(inner).is_some_and(|p| p.is_resident(&e.router_id())) {
                    keep_forever(inner, &e.router_id());
                    eprintln!("[earendel-engine] {} downloaded; it loads once it fits in the memory available", e.name);
                } else if inner.cfg.warm_after_download.contains(&e.name) {
                    let id = e.router_id();
                    match InFlight::enter(inner, &id, &json!(-1), false, LoadSource::Speculative) {
                        Ok(guard) => {
                            if let Err(err) = load(inner, &id) {
                                eprintln!("[earendel-engine] {} downloaded, not loaded: {err}", e.name);
                            }
                            drop(guard);
                        }
                        // Its next request loads it, once the model that stayed has left.
                        Err(why) => eprintln!("[earendel-engine] {} downloaded, not loaded now: {why}", e.name),
                    }
                }
            }
            Err(err) if err == crate::pull::PAUSED => {}
            Err(err) => {
                eprintln!("[earendel-engine] background download of {} failed: {err}; the others go on, it is tried again in {} s", e.name, inner.cfg.retry_after.as_secs());
                failed.insert(e.name.clone(), Instant::now());
            }
        }
    }
}

/// `POST /earendel/models/use` `{role, gguf, mmproj?}` or `{role, reset: true}`: «Usa per». The file
/// is read as GGUF and must fit this Mac beside what the level keeps loaded; the choice is saved in
/// model-engine.json and applies at the engine's next start.
fn external_missing_text() -> String {
    pick("La cartella dei modelli esterna non c'è: collega il disco o scegline un'altra.", "The external models folder is not there: connect the disk or choose another folder.").into()
}

/// Saves the external folder and the models kept there in model-engine.json.
fn save_external(inner: &Inner) -> Result<(), String> {
    let path = inner.cfg.settings_file.clone().ok_or(tr("le impostazioni del motore non sono disponibili"))?;
    let x = inner.cfg.store.external();
    crate::settings::save_external(&path, x.dir.as_deref(), &x.models).map_err(|e| trf!("non salvato: {}", e))
}

/// «Download to external disk»: `name` is kept on the external folder (its disk plugged in) from now on.
fn keep_outside(inner: &Inner, name: &str) -> Result<(), String> {
    if !inner.cfg.store.external_connected() {
        return Err(external_missing_text());
    }
    if inner.cfg.store.remember_external(name) {
        save_external(inner)?;
    }
    Ok(())
}

/// Settings › Models › External models folder: `{"path": "/Volumes/…"}` chooses it (an existing folder,
/// absolute), `{"path": null}` removes it (the models kept there are forgotten: they are searched
/// inside only). Saved in model-engine.json and applied at once; the router's preset follows.
fn set_external_folder(inner: &Inner, body: &Value) -> Result<Value, String> {
    let dir = match &body["path"] {
        Value::Null => None,
        Value::String(p) if !p.is_empty() => {
            let p = std::path::PathBuf::from(p);
            if !p.is_absolute() || !p.is_dir() {
                return Err(pick("serve il percorso completo di una cartella che esiste", "a full path to an existing folder is needed").into());
            }
            Some(p)
        }
        _ => return Err(pick("serve il percorso completo di una cartella che esiste", "a full path to an existing folder is needed").into()),
    };
    let models = if dir.is_some() && dir == inner.cfg.store.external().dir { inner.cfg.store.external().models } else { Vec::new() };
    inner.cfg.store.set_external(dir.clone(), models);
    save_external(inner)?;
    // Looked at again now: the models already there are found (and their files checked); the router's
    // preset follows the folder that is gone.
    *inner.external_seen.lock().unwrap_or_else(|p| p.into_inner()) = None;
    watch_external(inner);
    if dir.is_none() {
        models_changed(inner);
    }
    Ok(json!({"path": dir, "connected": inner.cfg.store.external_connected()}))
}

/// Every reaper tick: when the external folder appears or goes (its disk plugged in or out, or a new
/// folder chosen), the catalog's Hugging Face models found there are remembered as kept there, a file
/// copied there by hand is checked against its SHA-256 (once, on its own thread: a 28 GB file takes a
/// minute), and the router's preset is rewritten, so the model comes back or goes with no restart.
fn watch_external(inner: &Inner) {
    // The chosen models folder on a disk that went away or came back: the router's preset follows.
    if inner.cfg.store.own_chosen {
        let unplugged = inner.cfg.store.own_unplugged();
        let previous = inner.own_seen.lock().unwrap_or_else(|p| p.into_inner()).replace(unplugged);
        if previous.is_some_and(|was| was != unplugged) {
            eprintln!("[earendel-engine] the models folder {} {}", inner.cfg.store.own.display(),
                if unplugged { "is not there (disk not connected)" } else { "is back" });
            models_changed(inner);
        }
    }
    let connected = inner.cfg.store.external().dir.map(|d| d.is_dir());
    let previous = inner.external_seen.lock().unwrap_or_else(|p| p.into_inner()).replace(connected);
    if previous == Some(connected) {
        return;
    }
    if connected != Some(true) {
        // Unplugged while it was there: the models kept on it leave the router's preset. At the first
        // look there is nothing to change: the start's preset was written without them.
        if previous == Some(Some(true)) {
            eprintln!("[earendel-engine] the external models folder is not there (disk not connected)");
            models_changed(inner);
        }
        return;
    }
    if inner.external_checking.swap(true, Ordering::SeqCst) {
        return;
    }
    let store = inner.cfg.store.clone();
    // The levels only: an alternative shares its level's name, so finding one there must not mark the level.
    let entries: Vec<Entry> = inner.base.entries.iter().filter(|e| e.hf.is_some() && e.file.is_none()).cloned().collect();
    let settings_file = inner.cfg.settings_file.clone();
    let changed = inner.cfg.on_models_changed.clone();
    let checking = inner.external_checking.clone();
    let _ = std::thread::Builder::new().name("external models".into()).spawn(move || {
        let mut remembered = false;
        for e in &entries {
            let on_disk = e.hf_files().iter().all(|f| store.adopt_external(f));
            let inside = e.hf_files().iter().all(|f| f.present(&store.own).is_some());
            if on_disk && !inside && store.remember_external(&e.name) {
                eprintln!("[earendel-engine] {} found on the external models folder", e.name);
                remembered = true;
            }
        }
        if remembered {
            if let Some(path) = &settings_file {
                let x = store.external();
                if let Err(err) = crate::settings::save_external(path, x.dir.as_deref(), &x.models) {
                    eprintln!("[earendel-engine] external models not saved: {err}");
                }
            }
        }
        if let Some(f) = &changed {
            f();
        }
        checking.store(false, Ordering::SeqCst);
    });
}

fn use_for(inner: &Inner, body: &Value) -> Result<Value, String> {
    let role = match body["role"].as_str() {
        Some("light") => Role::Light,
        Some("medium") => Role::Medium,
        Some("heavy") => Role::Heavy,
        _ => return Err(tr("livello sconosciuto: light, medium o heavy").into()),
    };
    let path = inner.cfg.settings_file.clone().ok_or(tr("le impostazioni del motore non sono disponibili"))?;
    if body["reset"] == json!(true) {
        crate::role_files::save(&path, role, None).map_err(|e| trf!("non salvato: {}", e))?;
        let own = inner.base.entries.iter().find(|e| e.role == role).cloned().ok_or(tr("questo livello non c'è"))?;
        let applied = change_level(inner, own);
        return Ok(json!({"role": role.as_str(), "reset": true, "applied": applied}));
    }
    let file = crate::role_files::read(&json!({"roles": {role.as_str(): {"gguf": body["gguf"], "mmproj": body["mmproj"], "mtp": body["mtp"], "draft": body["draft"]}}}))
        .into_iter().next().map(|(_, f)| f).ok_or(tr("serve il percorso completo di un file .gguf"))?;
    let mut e = inner.base.entries.iter().find(|e| e.role == role).cloned().ok_or(tr("questo livello non c'è"))?;
    let kv = e.kv_cache.clone().unwrap_or_else(|| "f16".into());
    let budget = models_budget(inner);
    let room = budget.map(|b| crate::role_files::room_gb_in(role, b, inner.cfg.one_model));
    let checked = crate::role_files::check_measured(&file, &kv, e.ctx, room, inner.cfg.measure.as_deref().map(|m| m as &crate::role_files::Measure))?;
    if let Some(budget) = budget {
        if !crate::role_files::fits_in(role, checked.gb, budget, inner.cfg.one_model) {
            return Err(trf!("serve {:.1} GB di memoria: è più di quanto questo Mac lascia ai modelli", checked.gb));
        }
    }
    crate::role_files::save(&path, role, Some(&file)).map_err(|e| trf!("non salvato: {}", e))?;
    crate::role_files::apply(&mut e, &file, &checked);
    let applied = change_level(inner, e);
    Ok(json!({"role": role.as_str(), "file": file.gguf, "architecture": checked.architecture, "ctx": checked.ctx, "gb": (checked.gb * 10.0).round() / 10.0, "applied": applied}))
}

/// Whether a job or a turn runs on the level with router id `id`: its change waits.
fn level_busy(inner: &Inner, id: &str) -> bool {
    open_jobs(inner) > 0
        || inner.keep.lock().unwrap_or_else(|e| e.into_inner()).get(id).is_some_and(|k| k.inflight > 0)
}

/// Gives a level its new entry now when it is free (true), else when it becomes free
/// ([`apply_pending`]). The saved choice in model-engine.json applies at the next start either way.
fn change_level(inner: &Inner, e: Entry) -> bool {
    let role = e.role;
    {
        let mut pending = inner.pending_roles.lock().unwrap_or_else(|p| p.into_inner());
        pending.retain(|p| p.role != role);
        pending.push(e);
    }
    apply_pending(inner);
    let waiting = inner.pending_roles.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|p| p.role == role);
    if waiting {
        eprintln!("[earendel-engine] {} changes when the work in progress ends", role.label());
    }
    !waiting
}

/// The level's model leaves memory with its chats' saved slots (another model's cache must not be
/// restored into the new one); the preset is rewritten and the router reloads it. A level kept
/// loaded loads again from the new file through [`rewarm`], with the same check of memory; the
/// others at their next request.
fn swap_level(inner: &Inner, e: &Entry) -> bool {
    let _room = inner.room.lock().unwrap_or_else(|p| p.into_inner());
    let id = e.router_id();
    // Checked again under the lock: a request that started meanwhile keeps its model.
    if level_busy(inner, &id) {
        return false;
    }
    // Its slots are not saved: another model's cache must not be restored into the new one. A
    // refusal leaves the change waiting, tried again with the next pending changes.
    if router_unload(inner, &id).is_err() {
        return false;
    }
    if let Some(c) = &inner.cfg.slots {
        c.forget(&id);
        c.set_load(&id, &slots::load_of(e));
        let prefix = format!("{id}-");
        for f in std::fs::read_dir(c.dir()).into_iter().flatten().flatten() {
            if f.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    inner.rewarm_after.lock().unwrap_or_else(|p| p.into_inner()).remove(&id);
    let catalog = {
        let mut now = inner.catalog.write().unwrap_or_else(|p| p.into_inner());
        let mut next = (**now).clone();
        match next.entries.iter_mut().find(|x| x.role == e.role) {
            Some(slot) => *slot = e.clone(),
            None => return true,
        }
        *now = Arc::new(next);
        now.clone()
    };
    inner.meta.lock().unwrap_or_else(|p| p.into_inner()).clear();
    if let Some(f) = &inner.cfg.on_catalog {
        f(&catalog);
    }
    eprintln!("[earendel-engine] {} now uses {}", e.name, e.file.as_ref().map(|f| f.gguf.display().to_string()).unwrap_or_else(|| "Arc's own model".into()));
    true
}

/// The level changes «Usa per» left waiting, each as soon as its level is free.
fn apply_pending(inner: &Inner) {
    let waiting: Vec<Entry> = inner.pending_roles.lock().unwrap_or_else(|p| p.into_inner()).clone();
    for e in waiting {
        if swap_level(inner, &e) {
            inner.pending_roles.lock().unwrap_or_else(|p| p.into_inner()).retain(|p| !(p.role == e.role && p.file == e.file));
        }
    }
    let removals: Vec<std::path::PathBuf> = inner.pending_removals.lock().unwrap_or_else(|p| p.into_inner()).clone();
    for path in removals {
        if level_using(inner, &path).is_some() {
            continue;
        }
        // A queued removal must keep the same isolation as the original request.
        let result = removal_root(inner, &path).ok_or_else(|| preview_read_only().to_owned())
            .and_then(|root| crate::offer_downloads::remove(&root, &path, &protected_model_files(inner)));
        match result {
            Ok(freed) => eprintln!("[earendel-engine] removed {} ({:.1} GB)", path.display(), freed as f64 / 1e9),
            Err(why) => eprintln!("[earendel-engine] {} not removed: {why}", path.display()),
        }
        inner.pending_removals.lock().unwrap_or_else(|p| p.into_inner()).retain(|p| *p != path);
    }
}

/// The level whose file is `path`, if one uses it now.
fn level_using(inner: &Inner, path: &std::path::Path) -> Option<Role> {
    let same = |p: &std::path::Path| p == path || p.canonicalize().ok().is_some_and(|c| path.canonicalize().ok().is_some_and(|d| c == d));
    catalog_now(inner).entries.iter().find(|e| e.file.as_ref().is_some_and(|f| same(&f.gguf))).map(|e| e.role)
}

/// Files needed after resetting a slot and companions still assigned to a live or pending role.
/// Compute their identities from the declared paths, even when a download lacks its receipt.
fn protected_model_files(inner: &Inner) -> std::collections::HashSet<std::path::PathBuf> {
    let mut paths = Vec::new();
    for entry in &inner.base.entries {
        for part in entry.hf_files() {
            paths.push(part.path(&inner.cfg.store.own));
            paths.extend(inner.cfg.store.external().dir.map(|d| part.path(&d)));
        }
        if let Some(file) = &entry.file {
            paths.push(file.gguf.clone());
            paths.extend(file.mmproj.iter().chain(&file.draft).cloned());
        }
    }
    let catalog = catalog_now(inner);
    let pending = inner.pending_roles.lock().unwrap_or_else(|p| p.into_inner());
    for file in catalog.entries.iter().chain(pending.iter()).filter_map(|e| e.file.as_ref()) {
        paths.extend(file.mmproj.iter().chain(&file.draft).cloned());
    }
    paths.into_iter().filter_map(|p| p.canonicalize().ok()).collect()
}

/// «Rimuovi» on a downloaded model: a level that uses it goes back to Arc's own model first (at once
/// when free, after the work in progress otherwise), then the file is deleted.
fn remove_model(inner: &Inner, body: &Value) -> Result<Value, String> {
    let gguf = std::path::PathBuf::from(body["gguf"].as_str().ok_or(tr("serve il percorso del modello"))?);
    let models = removal_root(inner, &gguf).ok_or_else(|| preview_read_only().to_owned())?;
    let file = crate::offer_downloads::removable(&models, &gguf, &protected_model_files(inner))?;
    let bytes = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    let mut role = None;
    if let Some(r) = level_using(inner, &file) {
        role = Some(r.as_str());
        if let Some(path) = &inner.cfg.settings_file {
            crate::role_files::save(path, r, None).map_err(|e| trf!("non salvato: {}", e))?;
        }
        let own = inner.base.entries.iter().find(|e| e.role == r).cloned().ok_or(tr("questo livello non c'è"))?;
        if !change_level(inner, own) {
            inner.pending_removals.lock().unwrap_or_else(|p| p.into_inner()).push(file.clone());
            return Ok(json!({"removed": false, "waiting": true, "role": role, "bytes": bytes}));
        }
    }
    let freed = crate::offer_downloads::remove(&models, &file, &protected_model_files(inner))?;
    Ok(json!({"removed": true, "freed_bytes": freed, "role": role}))
}

/// The processor does not change while the engine is running. Cache a missing reading too.
fn mac_chip() -> Option<&'static str> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    static CHIP: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    CHIP.get_or_init(|| {
        let output = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "machdep.cpu.brand_string"]).output().ok()?;
        if !output.status.success() {
            return None;
        }
        let name = String::from_utf8(output.stdout).ok()?;
        let name = name.trim();
        (!name.is_empty()).then(|| name.to_owned())
    }).as_deref()
}

/// «Questo Mac» (Impostazioni › Fornitori › Arc): the Mac's memory, what all models together may
/// take ([`crate::catalog::models_budget_gb`]), what macOS has free now, the loaded models and what
/// each role takes at its slots. Read only; no model is touched.
fn machine(inner: &Inner) -> Value {
    let loaded: Vec<String> = router_models(inner).unwrap_or_default().into_iter().filter(|(_, st)| st == "loaded").map(|(id, _)| id).collect();
    let rows: Vec<Value> = catalog_now(inner).entries.iter().filter(|e| loaded.contains(&e.router_id()))
        .map(|e| json!({"name": e.name, "label": e.role.label(), "gb": if e.on_cpu { 0.0 } else { crate::catalog::entry_memory_gb(e, slots_of(inner, e)) }, "on_cpu": e.on_cpu}))
        .collect();
    let used: f64 = rows.iter().filter_map(|r| r["gb"].as_f64()).sum();
    let memory_gb = inner.cfg.memory_bytes.map(|b| b as f64 / 1e9);
    let swap = inner.cfg.swap.as_ref().and_then(|read| read());
    let roles: Vec<Value> = [Role::Light, Role::Medium, Role::Heavy].iter().map(|r| {
        let cat = catalog_now(inner);
        let entry = cat.entries.iter().find(|e| e.role == *r);
        let slots = entry.map(|e| slots_of(inner, e)).unwrap_or(1);
        let gb = entry.map(|e| crate::catalog::entry_memory_gb(e, slots)).unwrap_or_else(|| crate::catalog::memory_gb(*r, slots));
        json!({"role": r.as_str(), "label": r.label(), "gb": gb, "slots": slots, "file": entry.and_then(|e| e.file.as_ref()).map(|f| f.gguf.clone())})
    }).collect();
    let mut info = json!({
        "memory_gb": memory_gb,
        "budget_gb": inner.cfg.memory_budget_gb,
        // The engine's own reading (the counters its budget uses), less what the loaded models take
        // back: free and used never add up past the Mac (final26).
        "available_gb": crate::memory::free_beside_models(available_now(inner), memory_gb, used),
        "used_gb": used,
        "swap_used_gb": swap.map(|s| s.0),
        "swap_total_gb": swap.map(|s| s.1),
        "swap_almost_full": crate::memory::swap_almost_full(swap),
        // GB swap grew in the last minute, null while steady: the stop signal, not swap's level.
        "swap_growth_gb": swap_growth(inner),
        "loaded": rows,
        "roles": roles,
        "runtime": format!("llama.cpp {}", crate::LLAMA_CPP_RELEASE),
        "disk_free_gb": disk_free_gb(&inner.cfg.store.own),
        "hf_disk_free_gb": if inner.cfg.read_only_models {
            preview_downloads(inner).and_then(|d| disk_free_gb(&d))
        } else { disk_free_gb(&inner.cfg.store.own) },
        // The free space above is the models folder's disk: «external» when that is not the Mac's own.
        "models_disk": if inner.cfg.store.own_on_external_disk() { "external" } else { "mac" },
    });
    if let Some(chip) = mac_chip() {
        info["chip"] = Value::from(chip);
    }
    info
}

/// «Arc Heavy (Qwen3.6 35B-A3B)»: a level named with its model, as a person reads it.
pub(crate) fn level_and_model(e: &Entry) -> String {
    format!("{} ({})", e.role.label(), e.title())
}

/// GB free on the disk that holds Earendel's models, for «Questo Mac».
pub(crate) fn disk_free_gb(path: &std::path::Path) -> Option<f64> {
    let mut dir = path.to_path_buf();
    while !dir.exists() {
        dir = dir.parent()?.to_path_buf();
    }
    let c = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string and a zeroed struct the call fills.
    (unsafe { libc::statvfs(c.as_ptr(), &mut stat) } == 0).then(|| stat.f_bavail as f64 * stat.f_frsize as f64 / 1e9)
}

/// The quantization in a catalog tag ("35b-a3b-coding-mtp-q4_K_M" → "Q4_K_M"), "" when none.
pub fn quantization(tag: &str) -> String {
    // A Hugging Face level's tag is its file name (`Qwen3.5-4B-Q8_0.gguf`).
    let tag = tag.strip_suffix(".gguf").unwrap_or(tag);
    // A split GGUF's part (`…-Q8_0-00001-of-00003`): the quantisation comes before the part number.
    let tag = match tag.rsplitn(4, '-').collect::<Vec<_>>().as_slice() {
        [total, "of", part, rest] if [total, part].iter().all(|n| n.len() == 5 && n.bytes().all(|b| b.is_ascii_digit())) => rest,
        _ => tag,
    };
    let quant = tag.rsplit('-').next().unwrap_or_default();
    // Q8_0, Q4_K_M; i-quants: IQ4_NL, IQ4_XS.
    let digit_after = |n: usize| quant.as_bytes().get(n).is_some_and(u8::is_ascii_digit);
    let k_quant = quant.starts_with(['q', 'Q']) && digit_after(1);
    let i_quant = quant.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("IQ")) && digit_after(2);
    if quant.eq_ignore_ascii_case("MXFP4") || k_quant || i_quant {
        quant.to_ascii_uppercase()
    } else {
        String::new()
    }
}

/// The quantization of the model a level uses: the chosen file's, else its tag's ("" when none).
fn entry_quantization(e: &crate::catalog::Entry) -> String {
    match &e.file {
        Some(f) => quantization(f.gguf.file_stem().and_then(|s| s.to_str()).unwrap_or("")),
        None => quantization(&e.tag),
    }
}

/// Projects and native chat resolve the actor before creating a strict stream reader.
fn memory_stand_in(inner: &Inner, cat: &Catalog, router: &[(String, String)], name: &str) -> Option<Value> {
    let asked = cat.find(name).filter(|e| e.role.chat())?;
    let id = asked.router_id();
    if loaded_now(inner, router, &id) {
        return None;
    }
    let plan = plan(inner)?;
    let v = view(inner, router);
    // Admission also records waits and window changes. Preview it on a copy: reading status
    // must not change the memory policy or evict an active model.
    let mut trial = inner.policy.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let decision = trial.admit_level(&v, &id, inner.cfg.one_model, !plan.is_resident(&id), false, Instant::now());
    let crate::policy::Decision::Use { id: by, note: Some(why), .. } = decision else { return None };
    let other = cat.entries.iter().find(|e| e.role.chat() && e.router_id() == by && by != id)?;
    Some(json!({"asked": asked.name, "model": other.name, "reason": why.why(plan.budget_gb)}))
}

/// `GET /earendel/downloads`: every pinned model's state for the setup screen and the bar.
fn downloads_status(inner: &Inner, job_model: Option<&str>, startup: bool) -> Response {
    let router = router_models(inner).unwrap_or_default();
    let loaded: Vec<&str> = router.iter().filter(|(_, st)| st == "loaded").map(|(id, _)| id.as_str()).collect();
    let on = !inner.cfg.registry.is_empty();
    let cat = catalog_now(inner);
    let models: Vec<Value> = cat
        .entries
        .iter()
        .map(|e| {
            let on_disk = inner.cfg.store.resolve(e).ok();
            let mut p = inner.cfg.downloads.get(&e.name);
            let mut row = match (&on_disk, &mut p) {
                // Usable, its picture projector still arriving (an install from before 2026-12-11): that download shows.
                (Some(_), Some(p)) if !inner.cfg.store.complete(e) => p.to_json(&e.name, e.role.label(), e.role.as_str()),
                (Some(r), _) => {
                    let mut v = json!({"name": e.name, "label": e.role.label(), "role": e.role.as_str(), "done_bytes": r.size, "total_bytes": r.size,
                        "percent": 100.0, "speed_bps": 0, "eta_s": null, "error": null});
                    v["state"] = json!(if loaded.contains(&e.router_id().as_str()) { "loaded" } else { "downloaded" });
                    v["ready_at"] = json!(p.as_ref().and_then(|p| p.ready_at));
                    v
                }
                (None, Some(p)) => p.to_json(&e.name, e.role.label(), e.role.as_str()),
                (None, None) => {
                    let mut v = json!({"name": e.name, "label": e.role.label(), "role": e.role.as_str(), "done_bytes": 0, "total_bytes": null,
                        "percent": null, "speed_bps": 0, "eta_s": null, "error": null});
                    // Not in the background's order: larger than this Mac's budget, never downloaded by
                    // itself (plan::download_order); «queued» would stay on the bar for good.
                    let skipped = on && !inner.cfg.background.is_empty() && !inner.cfg.background.contains(&e.name);
                    // Fits, but downloaded when the person chooses it (Heavy on a Mac working on Medium).
                    v["state"] = json!(if !on { "missing" } else if on_request(inner, e) { "on_request" } else if skipped { "skipped" } else { "queued" });
                    v
                }
            };
            row["usable"] = json!(on_disk.is_some());
            // Kept on an external disk that is not plugged in: not «missing», and nothing downloads it.
            if inner.cfg.store.disconnected(e) {
                row["state"] = json!("disconnected");
                row["error"] = Value::Null;
            }
            row["location"] = json!(on_disk.as_ref().map(|r| inner.cfg.store.location(&r.model)));
            row["disk"] = json!(on_disk.as_ref().map(|r| inner.cfg.store.disk(&r.model)));
            // The model the level uses now: Arc's own, or the file «Usa per» chose (a catalog
            // offer's name, else the file's name).
            row["model"] = json!(e.file.as_ref().map_or_else(|| e.name.clone(), crate::role_files::RoleFile::file_title));
            // Impostazioni › Arc's card: «Qwen3.6 35B-A3B coding», or the chosen offer's name.
            row["title"] = json!(e.title());
            // Impostazioni › Modelli di Arc: the model itself, not only its download.
            row["quant"] = json!(entry_quantization(e));
            row["ctx"] = json!(ctx_now(inner, e));
            row["slots"] = json!(slots_of(inner, e));
            row["path"] = json!(on_disk.as_ref().map(|r| r.model.display().to_string()));
            row["size_bytes"] = json!(on_disk.as_ref().map(|r| r.size));
            // The picture module's size from the catalog, so the chat can name it while it has not arrived.
            row["projector_bytes"] = json!(e.mmproj.as_ref().map(|m| m.size));
            row
        })
        .collect();
    let mut models = models;
    // The pieces the first chat does not need, beside the levels (the bar and its list show them).
    for p in &inner.cfg.pieces {
        let usable = !p.missing(&inner.cfg.pieces_support);
        // Nothing is shown of a piece the person does not want (the package copy at the open level,
        // the voice not chosen) and that is not on this Mac.
        if !usable && !p.wanted(&inner.cfg.pieces_support) {
            continue;
        }
        let mut row = match (usable, inner.cfg.downloads.get(&p.id)) {
            (true, prog) => {
                let mut v = json!({"name": p.id, "label": p.title(), "role": p.role(), "state": "downloaded", "done_bytes": p.total(), "total_bytes": p.total(),
                    "percent": 100.0, "speed_bps": 0, "eta_s": null, "error": null});
                v["ready_at"] = json!(prog.and_then(|g| g.ready_at));
                v
            }
            (false, Some(prog)) => prog.to_json(&p.id, &p.title(), p.role()),
            (false, None) => json!({"name": p.id, "label": p.title(), "role": p.role(), "state": if on { "queued" } else { "missing" }, "done_bytes": 0,
                "total_bytes": p.total(), "percent": null, "speed_bps": 0, "eta_s": null, "error": null}),
        };
        row["usable"] = json!(usable);
        row["title"] = json!(p.label);
        models.push(row);
    }
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
    // The level the plan keeps for work (Heavy, or Medium on 64 GB, Light on smaller Macs): the
    // setup warms that one.
    let working = plan(inner).and_then(|p| p.working_level()).and_then(|r| catalog_now(inner).entries.iter().find(|e| e.role == r).map(|e| e.name.clone()));
    let job = job_model.and_then(|name| memory_stand_in(inner, &cat, &router, name));
    // Keep the plan used by setup intact. Only advertise a temporary Auto
    // actor that the same admission policy would serve and is already loaded.
    let auto = working.as_deref().filter(|name| {
        models.iter().any(|m| m["name"] == *name && m["state"] == "downloaded")
            && cat.entries.iter().any(|e| e.role.chat() && loaded.contains(&e.router_id().as_str()))
    }).and_then(|name| {
        if job_model == Some(name) { job.clone() } else { memory_stand_in(inner, &cat, &router, name) }
    }).filter(|advice| models.iter().any(|m| m["name"] == advice["model"] && m["state"] == "loaded"));
    let mut status = json!({"working": working, "downloads_on": on, "paused": inner.cfg.downloads.paused(), "updated_at": now, "active": inner.cfg.downloads.active(), "models": models});
    // Only setup asks for this reading. Frequent UI polls must not spawn vm_stat.
    // Avoid evicting apps for a cold, unrequested load. Explicit turns still
    // use normal admission and can select a smaller context as before.
    if startup {
        let defer = inner.idle_released.load(Ordering::SeqCst) || working.as_deref().and_then(|name| cat.find(name)).is_some_and(|e| {
            if loaded.contains(&e.router_id().as_str()) || runs_on_cpu(inner, e) { return false; }
            let free = inner.cfg.reclaimable_memory.as_ref().and_then(|read| read())
                .map(|r| crate::memory::beside_loaded_weights(r, loaded_weights_gb(inner)))
                .or_else(|| available_now(inner));
            let cost = crate::catalog::entry_memory_gb(e, 1);
            free.is_some_and(|gb| gb < cost + crate::catalog::AVAILABLE_MARGIN_GB)
        });
        status["defer_startup_load"] = json!(defer);
    }
    if let Some(actor) = auto {
        status["auto_stand_in"] = actor;
    }
    if let Some(stand_in) = job {
        status["job_stand_in"] = stand_in;
    }
    Response::json(200, &status)
}

/// `POST /earendel/models/unload-idle`: every loaded model without a running request leaves memory
/// (Verifica Earendel's «Libera memoria», when it found too little free). Kept models come back on
/// their next request. Waiting alone never cancels the release.
fn unload_idle(inner: &Inner) -> Value {
    // Serialize the snapshot with the last stages of a background load.
    // A user can also ask to keep memory free while no model fits yet.
    let _one = inner.room.lock().unwrap_or_else(|e| e.into_inner());
    inner.idle_released.store(true, Ordering::SeqCst);
    let Ok(models) = router_models(inner) else { return json!({"unloaded": [], "not_unloaded": [], "freed_gb": 0.0}) };
    let idle: Vec<String> = {
        let keep = inner.keep.lock().unwrap_or_else(|e| e.into_inner());
        models.iter().filter(|(_, s)| s == "loaded").map(|(m, _)| m.clone()).filter(|m| keep.get(m).is_none_or(|k| k.inflight == 0)).collect()
    };
    let mut freed = 0.0;
    let (mut names, mut refused) = (vec![], vec![]);
    for id in &idle {
        let label = catalog_now(inner).entries.iter().find(|e| e.router_id() == *id).map(|e| e.role.label().to_string()).unwrap_or_else(|| id.clone());
        // Only what left is counted freed. A refusal is listed and in engine.log.
        if unload(inner, id).is_err() {
            refused.push(label);
            continue;
        }
        eprintln!("[earendel-engine] {id} unloaded on request: memory for the person's work");
        freed += memory_of(inner, id).unwrap_or(0.0);
        names.push(label);
    }
    json!({"unloaded": names, "not_unloaded": refused, "freed_gb": (freed * 10.0_f64).round() / 10.0})
}

/// `/v1/*` (OpenAI-compatible clients): the model name rewritten to the router's id. A generation is
/// streamed from llama-server whatever the caller asked (a whole answer is gathered here), with its
/// reading steps (`return_progress`, not passed on): only a server that sends nothing is stopped.
fn passthrough(inner: &Arc<Inner>, req: &Request) -> Response {
    let generates = req.method == "POST" && matches!(req.path(), "/v1/chat/completions" | "/v1/completions");
    let mut whole = false;
    if req.method == "GET" && req.path() == "/v1/models" {
        let data: Vec<Value> = inner
            .cfg
            .catalog
            .entries
            .iter()
            .filter(|e| inner.cfg.store.resolve(e).is_ok())
            .map(|e| json!({"id": e.name, "object": "model", "created": 0, "owned_by": "earendel"}))
            .collect();
        return Response::json(200, &json!({"object": "list", "data": data}));
    }
    let mut body = req.body.clone();
    let mut id = None;
    let mut generation = None;
    if let Ok(mut v) = serde_json::from_slice::<Value>(&req.body) {
        if let Some(name) = v["model"].as_str().map(str::to_string) {
            match model(inner, &name) {
                Ok(r) => {
                    let rid = r.entry.router_id();
                    tell_thinking_off(inner, &rid, earendel_core::thinking::family_of(metadata(inner, &r).as_ref()).control);
                    v["model"] = json!(rid);
                    id = Some(rid);
                    if generates {
                        translate::bound_openai(&mut v);
                        whole = v["stream"] != true;
                        v["stream"] = json!(true);
                        v["return_progress"] = json!(true);
                        if whole {
                            v["stream_options"] = json!({"include_usage": true});
                        }
                    }
                    body = v.to_string().into_bytes();
                    if generates {
                        generation = Some(v);
                    }
                }
                Err(resp) => return resp,
            }
        }
    }
    let guard = match id.as_ref().map(|i| InFlight::enter(inner, i, &Value::Null, false, LoadSource::Demand)).transpose() {
        Ok(g) => g,
        Err(why) => return Response::error(503, &why),
    };
    // OpenAI callers share the same single slot as Ollama chats. Reserve it before the
    // upstream POST, and release it only after its final frame (including for a streamed reply).
    let mut slot_guard = SlotGuard(None, id.clone().unwrap_or_default());
    if let (Some(request), Some(model), Some(cache)) = (generation, &id, &inner.cfg.slots) {
        if cache.slots(model) == 1 {
            let shape = if req.path() == "/v1/completions" {
                json!({"messages":[{"role":"user","content":request["prompt"]}],"tools":"raw_completion"})
            } else {
                request
            };
            let connected = || !req.peer.as_deref().is_some_and(http::gone);
            let lease = cache.acquire_turn(inner.cfg.router_port, model, &shape, &connected, Duration::MAX, slots::Turn::default());
            if let Some(lease) = lease {
                if lease.slot.is_none() {
                    return Response::error(499, "the caller went away");
                }
                slot_guard.0 = Some((cache.clone(), lease));
            }
        }
    }
    let mut usage = slots::Usage::default();
    let sent = match router_send(inner, &req.method, &req.target, (!body.is_empty()).then_some(&body[..])) {
        Ok(s) => s,
        Err(e) => return Response::error(500, &format!("llama-server: {e}")),
    };
    // A generation ends when its caller leaves, or when its server sends nothing for its silence.
    let watch = if generates {
        sent.socket().ok().map(|socket| http::Watch::start(req.peer.clone(), socket, id.as_deref().map(|i| silence(inner, i))))
    } else {
        None
    };
    let ended = |w: &Option<http::Watch>| w.as_ref().map_or(http::Ended::Running, http::Watch::ended);
    let stalled = || Response::error(504, tr(STALL_TEXT).trim_start().trim_matches('_'));
    let mut up = match sent.response() {
        Ok(u) => u,
        Err(_) if ended(&watch) == http::Ended::TimeLimit => return stalled(),
        Err(e) => return Response::error(500, &format!("llama-server: {e}")),
    };
    let ctype = up.header("content-type").unwrap_or("application/json").to_string();
    let status = up.status;
    if !ctype.contains("event-stream") {
        let b = up.read_all().unwrap_or_default();
        if status == 200 {
            if let Ok(value) = serde_json::from_slice::<Value>(&b) {
                slot_guard.finish(&inner.cfg, slots::Usage::of(&value));
            }
        }
        drop(watch);
        drop(guard);
        return Response::raw(status, &ctype, b);
    }
    if whole {
        let mut gathered = translate::OpenAiGather::default();
        loop {
            let read = up.line();
            if let (Ok(Some(_)), Some(w)) = (&read, &watch) {
                w.touch();
            }
            match ended(&watch) {
                http::Ended::CallerGone => return Response::error(499, "the caller went away"),
                http::Ended::TimeLimit => return stalled(),
                http::Ended::Running => {}
            }
            let line = match read {
                Ok(Some(l)) => l,
                Ok(None) if gathered.answered() && !gathered.finished() => {
                    return Response::error(500, "llama-server ended the answer early: its model stopped before finishing");
                }
                Ok(None) => break,
                Err(e) => return Response::error(500, &format!("llama-server stream ended: {e}")),
            };
            let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
            if data == "[DONE]" {
                break;
            }
            let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
            if crate::prewarm::progress_of(&v).is_some() {
                continue;
            }
            if let Some(err) = v.get("error") {
                let msg = err["message"].as_str().map(str::to_string).unwrap_or_else(|| err.to_string());
                return Response::error(500, &msg);
            }
            usage = usage.merge(slots::Usage::of(&v));
            gathered.push(&v);
        }
        drop(watch);
        if !gathered.answered() {
            return Response::error(500, "llama-server answered with no answer in it (no choices)");
        }
        slot_guard.finish(&inner.cfg, usage);
        return Response::json(status, &gathered.response());
    }
    // Held while the answer streams (audit 2026-11-29: let go here, the model counted idle).
    let guard = guard.map(|g| g.hold(inner.clone()));
    let inner = inner.clone();
    let mut resp = Response::stream(
        &ctype,
        Box::new(move |out| {
            let _guard = guard;
            // The reading steps are the engine's own: the caller never asked for them.
            let mut after_progress = false;
            loop {
                let read = up.line();
                if let (Ok(Some(_)), Some(w)) = (&read, &watch) {
                    w.touch();
                }
                match ended(&watch) {
                    http::Ended::CallerGone => return Err(std::io::Error::other("the caller went away")),
                    http::Ended::TimeLimit => {
                        let note = json!({"error": {"message": tr(STALL_TEXT).trim_start().trim_matches('_'), "type": "server_error", "code": 504}});
                        return out.send(format!("data: {note}\n\n").as_bytes());
                    }
                    http::Ended::Running => {}
                }
                let Some(line) = read? else { return Ok(()) };
                let data = line.strip_prefix("data:").map(str::trim);
                if data == Some("[DONE]") && status == 200 {
                    slot_guard.finish(&inner.cfg, usage);
                }
                let frame = data.and_then(|d| serde_json::from_str::<Value>(d).ok());
                if let Some(frame) = &frame {
                    usage = usage.merge(slots::Usage::of(frame));
                }
                let progress = frame.as_ref().is_some_and(|v| crate::prewarm::progress_of(v).is_some());
                if progress {
                    after_progress = true;
                    continue;
                }
                if after_progress && line.is_empty() {
                    after_progress = false;
                    continue;
                }
                after_progress = false;
                out.send(format!("{line}\n").as_bytes())?;
            }
        }),
    );
    resp.status = status;
    resp
}

fn engine_status(inner: &Inner) -> Response {
    let models: Vec<Value> = inner
        .cfg
        .catalog
        .entries
        .iter()
        .map(|e: &Entry| match inner.cfg.store.resolve(e) {
            Ok(r) => json!({"name": e.name, "role": e.role.as_str(), "ctx": e.ctx, "origin": r.origin.as_str(), "model": r.model, "projector": r.projector}),
            Err(why) => json!({"name": e.name, "role": e.role.as_str(), "missing": why}),
        })
        .collect();
    let supervisor = inner.cfg.status.as_ref().map(|f| f()).unwrap_or(Value::Null);
    Response::json(200, &json!({"engine": "embedded", "llama_cpp": crate::LLAMA_CPP_RELEASE, "router_port": inner.cfg.router_port, "supervisor": supervisor, "models": models}))
}

/// The host part of a `Host` header or an origin's authority, without port or brackets.
fn host_name(authority: &str) -> String {
    let a = authority.trim().to_ascii_lowercase();
    if let Some(rest) = a.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("").to_string();
    }
    a.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map(|(h, _)| h.to_string()).unwrap_or(a)
}

fn local_name(h: &str) -> bool {
    matches!(h, "127.0.0.1" | "localhost" | "::1" | "0.0.0.0")
}

/// Ollama's own protection against web pages (DNS rebinding, cross-site requests): the `Host`
/// must be a loopback name (or Docker's `host.docker.internal`, how Open WebUI reaches it), and
/// an `Origin`, when a browser sends one, must be a loopback page or an app scheme.
fn allowed(req: &Request) -> bool {
    if let Some(host) = req.header("host") {
        let h = host_name(host);
        if !local_name(&h) && h != "host.docker.internal" {
            return false;
        }
    }
    match req.header("origin") {
        None => true,
        Some(o) => {
            let o = o.trim().to_ascii_lowercase();
            if ["app://", "file://", "tauri://", "vscode-webview://"].iter().any(|p| o.starts_with(p)) {
                return true;
            }
            match o.strip_prefix("http://").or_else(|| o.strip_prefix("https://")) {
                Some(authority) => local_name(&host_name(authority.split('/').next().unwrap_or(""))),
                None => false,
            }
        }
    }
}

/// `/v1/audio/transcriptions` and `/v1/audio/speech` ([`crate::voice`]); their memory decision is
/// taken under the same lock as the chat models' ([`make_room`]).
fn audio(inner: &Inner, req: &Request) -> Response {
    let Some(voice) = &inner.cfg.voice else { return Response::error(404, "voice is not installed") };
    let refused = |r: crate::voice::Refusal| Response::json(r.0, &json!({"error": {"message": r.1}}));
    // What macOS reads now, by the chat models' rule ([`crate::policy::Reading::room`]); final28e: the
    // strict figure alone read 0.0 GB with 62 % of memory free, and every chunk was refused. Not the
    // settled window: the voice server is small and leaves once idle.
    let reading = || {
        if inner.cfg.available_memory.is_none() && inner.cfg.macos_available.is_none() {
            return crate::policy::Reading::default();
        }
        crate::policy::Reading { strict_gb: available_now(inner), macos_gb: inner.cfg.macos_available.as_ref().and_then(|read| read()), swap_growth_gb: swap_growth(inner) }
    };
    match (req.method.as_str(), req.path()) {
        ("POST", "/v1/audio/transcriptions") => {
            match voice.transcribe(req.header("content-type").unwrap_or(""), &req.body, &inner.room, &reading) {
                Ok(v) => Response::json(200, &v),
                Err(r) => refused(r),
            }
        }
        ("POST", "/v1/audio/speech") => {
            let body: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Response::error(400, "invalid JSON"),
            };
            match voice.speak(&body, &inner.room, &reading) {
                Ok(wav) => Response::raw(200, "audio/wav", wav),
                Err(r) => refused(r),
            }
        }
        _ => Response::error(404, "not found"),
    }
}

/// Whether `req` comes from Earendel's host: it carries the admin token (`X-Earendel-Admin`).
fn from_host(inner: &Inner, req: &Request) -> bool {
    inner.cfg.cloud.as_ref().is_some_and(|c| c.admin(req.header(crate::cloud::ADMIN_HEADER)))
}

/// Whether `req` carries the cloud pass (the host and the chat Earendel configures send it): in
/// `X-Earendel-Cloud`, or as the connection's key (`Authorization: Bearer`), which Open WebUI sends on
/// every request to the engine, its text completions included.
fn from_earendel(inner: &Inner, req: &Request) -> bool {
    let bearer = req.header("authorization").and_then(|a| a.trim().strip_prefix("Bearer "));
    inner.cfg.cloud.as_ref().is_some_and(|c| c.from_earendel(req.header(earendel_address::CLOUD_PASS_HEADER)) || c.from_earendel(bearer))
}

/// The manual catalog and alias operations can write even with automatic
/// downloads disabled. Role selection itself only writes private settings.
fn writes_models(method: &str, path: &str) -> bool {
    matches!((method, path),
        ("DELETE", "/api/delete") |
        ("POST", "/api/copy" | "/api/pull" | "/earendel/models/download" | "/earendel/models/remove" | "/earendel/models/external"))
}

#[test]
fn preview_blocks_model_mutations_and_keeps_catalog_and_selection() {
    for path in ["/api/copy", "/api/pull", "/earendel/models/download", "/earendel/models/remove", "/earendel/models/external"] {
        assert!(writes_models("POST", path));
    }
    assert!(writes_models("DELETE", "/api/delete"));
    assert!(!writes_models("GET", "/earendel/models/catalog"));
    assert!(!writes_models("POST", "/earendel/models/use"));
    assert!(!writes_models("POST", "/api/chat"));
}

fn preview_read_only() -> &'static str {
    pick("L’anteprima usa i modelli su disco in sola lettura.", "The preview uses installed models in read-only mode.")
}

/// The preview's settings live under its isolated support directory. Never
/// fall back to the borrowed store, even after a pending role change.
fn preview_root(inner: &Inner, name: &str) -> Option<std::path::PathBuf> {
    if !inner.cfg.read_only_models { return None; }
    let support = inner.cfg.settings_file.as_deref()?.parent()?;
    if !support.is_absolute() || support.is_symlink() { return None; }
    let root = support.canonicalize().ok()?.join(name);
    if root.is_symlink() || root.join("offers").is_symlink() { return None; }
    let store = &inner.cfg.store;
    for shared in [Some(&store.own), store.ollama.as_ref(), store.external().dir.as_ref()].into_iter().flatten() {
        let shared = shared.canonicalize().unwrap_or_else(|_| shared.clone());
        if root.starts_with(&shared) || shared.starts_with(&root) { return None; }
    }
    Some(root)
}

fn preview_downloads(inner: &Inner) -> Option<std::path::PathBuf> {
    preview_root(inner, "preview-downloads")
}

fn preview_catalog(inner: &Inner) -> Option<std::path::PathBuf> {
    preview_root(inner, "preview-catalog")
}

fn removal_root(inner: &Inner, file: &std::path::Path) -> Option<std::path::PathBuf> {
    if !inner.cfg.read_only_models { return Some(inner.cfg.store.own.clone()); }
    if !file.is_absolute() || file.canonicalize().ok()? != file { return None; }
    if let Some(root) = preview_downloads(inner).filter(|r| file.starts_with(r.join("offers"))) {
        return (file.with_extension("gguf.selection.json").is_file()
            && crate::offer_downloads::found_private(&root).iter().any(|row| row["path"].as_str() == file.to_str())).then_some(root);
    }
    let root = preview_catalog(inner).filter(|r| file.starts_with(r.join("offers")))?;
    let offer = crate::offers::OFFERS.iter().find(|o| file.file_name().and_then(|f| f.to_str()) == Some(o.file))?;
    (crate::offer_downloads::private_offer_safe(&root, offer)
        && crate::offer_downloads::installed(&root, offer).is_some_and(|(path, _)| path == file)).then_some(root)
}

/// A separate path to the *private* store. No preview mutation reaches
/// the normal handlers for pulls, aliases, levels, catalog or external disks.
fn preview_model_write(inner: &Arc<Inner>, req: &Request) -> Response {
    let denied = || Response::error(403, preview_read_only());
    if req.method != "POST" || !matches!(req.path(), "/earendel/models/download" | "/earendel/models/remove")
        || !inner.cfg.cloud.as_ref().is_some_and(|c| c.admin(req.header(crate::cloud::ADMIN_HEADER))) {
        return denied();
    }
    let body = match parse(req) { Ok(v) => v, Err(resp) => return resp };
    let result = if req.path() == "/earendel/models/download" {
        if !body["file"].is_string() || !body["role"].is_null()
            || !body["model"].is_null() || (!body["external"].is_null() && body["external"] != false) {
            return denied();
        }
        if body["repo"].is_string() {
            let Some(root) = preview_downloads(inner) else { return denied() };
            inner.offer_downloads.start_found(&body, &root, &inner.cfg.offers_base)
        } else {
            let Some(root) = preview_catalog(inner) else { return denied() };
            let Some(offer) = crate::offers::OFFERS.iter().find(|o| body["file"] == o.file) else { return denied() };
            if !body["repo"].is_null() || !crate::offer_downloads::private_offer_safe(&root, offer) { return denied(); }
            // Only the pinned, explicitly selected catalog blobs. The registry
            // stays disabled for pulls, startup repairs and role downloads.
            inner.offer_downloads.start(offer.file, &root, &inner.cfg.offers_base, crate::REGISTRY)
        }
    } else {
        let Some(file) = body["gguf"].as_str().map(std::path::Path::new) else { return denied() };
        if removal_root(inner, file).is_none() { return denied(); }
        remove_model(inner, &body)
    };
    match result {
        Ok(v) => Response::json(200, &v),
        Err(e) => Response::error(400, &e),
    }
}

fn handle(inner: &Arc<Inner>, req: Request) -> Response {
    if !allowed(&req) {
        return Response::error(403, "forbidden: this address serves only Earendel on this Mac");
    }
    if inner.cfg.read_only_models && writes_models(&req.method, req.path()) {
        return preview_model_write(inner, &req);
    }
    if req.path().starts_with("/v1/audio/") {
        return audio(inner, &req);
    }
    let body = match (req.method.as_str(), req.path()) {
        ("POST", _) | ("DELETE", _) => match parse(&req) {
            Ok(v) => v,
            Err(resp) => return resp,
        },
        _ => Value::Null,
    };
    match (req.method.as_str(), req.path()) {
        ("GET" | "HEAD", "/") => Response::raw(200, "text/plain; charset=utf-8", b"Ollama is running".to_vec()),
        ("GET", "/api/version") => Response::json(200, &json!({"version": OLLAMA_API_VERSION, "engine": format!("llama.cpp {}", crate::LLAMA_CPP_RELEASE)})),
        ("GET", "/api/tags") => tags(inner),
        ("GET", "/api/ps") => ps(inner),
        ("POST", "/api/show") => show(inner, &body),
        ("POST", "/api/chat") => {
            // Held from now (a wait for a slot or a load included) until the answer's stream ends.
            let work = crate::prewarm::turn_of(&body).map(|turn| inner.working.enter(turn));
            holding(complete(inner, body, Mode::Chat, req.peer.clone(), from_earendel(inner, &req)), work)
        }
        ("POST", "/v1/chat/completions") if direct_job(&body) => match translate::envelope_of_openai(&body) {
            // A job's turn on the direct wire: the same admission, memory, slots and relay as /api/chat,
            // llama-server's own chunks back.
            Ok(envelope) => {
                let work = crate::prewarm::turn_of(&envelope).map(|turn| inner.working.enter(turn));
                holding(complete(inner, envelope, Mode::Chat, req.peer.clone(), from_earendel(inner, &req)), work)
            }
            Err(why) => Response::error(400, &why),
        },
        ("POST", "/api/generate") => complete(inner, body, Mode::Generate, req.peer.clone(), from_earendel(inner, &req)),
        ("POST", "/api/embed") => embed(inner, &body, false),
        ("POST", "/api/embeddings") => embed(inner, &body, true),
        ("POST", "/api/pull") => pull(inner, &body),
        ("POST", "/api/copy") => {
            let (s, d) = (body["source"].as_str().unwrap_or(""), body["destination"].as_str().unwrap_or(""));
            match inner.cfg.store.copy(s, d, &catalog_now(inner)) {
                Ok(()) => Response::raw(200, "application/json", vec![]),
                Err(e) => Response::error(404, &e),
            }
        }
        ("DELETE", "/api/delete") => {
            let name = body["model"].as_str().or_else(|| body["name"].as_str()).unwrap_or("");
            match inner.cfg.store.delete(name, &catalog_now(inner)) {
                Ok(()) => Response::raw(200, "application/json", vec![]),
                Err(e) => Response::error(if e.contains("not found") { 404 } else { 400 }, &e),
            }
        }
        ("GET", "/earendel/engine") => engine_status(inner),
        ("GET", "/earendel/reading") => {
            // With the requests waiting for a busy slot: the host says so under a waiting answer.
            let mut v = inner.reading.value();
            let waiting = inner.cfg.slots.as_ref().map(|c| c.waiting()).unwrap_or_default();
            if !waiting.is_empty() {
                v["waiting"] = json!(waiting);
            }
            let queued = inner.cfg.slots.as_ref().map(|c| c.queued_ms()).unwrap_or_default();
            if !queued.is_empty() {
                v["queued_ms"] = json!(queued);
            }
            // The answers in progress: the host never cuts one of them for silence.
            let working = inner.working.turns();
            if !working.is_empty() {
                v["working"] = json!(working);
            }
            Response::json(200, &v)
        }
        // The host: the file was removed, a newer one attached or the window closed.
        ("POST", "/earendel/prewarm/cancel") => {
            if !from_host(inner, &req) {
                return Response::error(403, "forbidden: Earendel's host only");
            }
            Response::json(200, &json!({"cancelled": inner.warming.cancel_all()}))
        }
        ("GET", "/earendel/downloads") => {
            let requested = req.target.split_once('?').and_then(|(_, q)| earendel_host::task_loop::web::parse_qs_get(q, "job_model"));
            let startup = req.target.split_once('?').is_some_and(|(_, query)| query == "startup=1");
            downloads_status(inner, requested.as_ref().and_then(|names| names.first()).map(String::as_str), startup)
        }
        ("GET", "/earendel/reasoning") => Response::json(200, &reasoning_table(inner)),
        ("GET", "/earendel/reasoning/applied") => Response::json(200, &applied_for(inner, req.target.split_once('?').map_or("", |(_, q)| q))),
        ("GET", "/earendel/machine") => Response::json(200, &machine(inner)),
        ("POST", "/earendel/models/use") => {
            // Changes what a level loads: Earendel's settings only (the cloud gate's admin token).
            if !inner.cfg.cloud.as_ref().is_some_and(|c| c.admin(req.header(crate::cloud::ADMIN_HEADER))) {
                return Response::error(403, "forbidden: Earendel's settings only");
            }
            match use_for(inner, &body) {
                Ok(v) => Response::json(200, &v),
                Err(e) => Response::error(400, &e),
            }
        }
        ("GET", "/earendel/models/catalog") => {
            let own = |role: Role| catalog_now(inner).entries.iter().find(|e| e.role == role).and_then(|e| inner.cfg.store.resolve(e).ok()).map(|r| r.size);
            let mut v = crate::offers::catalog_for(inner.cfg.memory_budget_gb, &own, inner.cfg.one_model);
            let private = preview_catalog(inner);
            if inner.cfg.read_only_models { v["preview_private"] = json!(true); }
            // Settings › Models: every catalog model for this Mac, most capable first (catalog.rs `choices`).
            let pinned = Catalog::pinned();
            let mut choices = pinned.choices(inner.cfg.memory_budget_gb);
            // «Adesso»: the window each would work at if chosen now, with what macOS has free and what is loaded.
            let ruled = plan(inner).is_some();
            let now_view = ruled.then(|| models_at_a_glance(inner)).flatten().map(|models| view(inner, &models));
            for (row, e) in choices.iter_mut().zip(pinned.chat_models()) {
                let fits = row["fits"].as_bool().unwrap_or(false);
                let (max_ctx, max_gb) = (row["window"].as_u64().unwrap_or(0) as u32, row["gb_exact"].as_f64().unwrap_or(0.0));
                let now = now_view.as_ref().filter(|_| fits).and_then(|v| window_if_chosen(inner, v, e, max_ctx, max_gb));
                row["window_now"] = json!(now);
                row["now_known"] = json!(now_view.is_some());
            }
            // Whether each one's files are all on disk, and on which disk (bug060 A1: Qwen4 35B-A3B, Heavy's model,
            // has no offer, and the page called it «Not downloaded» on the SSD whenever it was not in memory).
            for (row, e) in choices.iter_mut().zip(pinned.chat_models()) {
                let found = inner.cfg.store.resolve(e).ok();
                row["on_disk"] = json!(found.is_some());
                if let Some(r) = found {
                    if inner.cfg.read_only_models { row["borrowed"] = json!(true); }
                    row["path"] = json!(r.model);
                    row["location"] = json!(inner.cfg.store.location(&r.model));
                    row["disk"] = json!(inner.cfg.store.disk(&r.model));
                } else if inner.cfg.store.disconnected(e) {
                    row["disconnected"] = json!(true);
                }
            }
            v["choices"] = json!(choices);
            // Settings › Models › External models folder: where it is and whether its disk is plugged in.
            v["external"] = json!({"path": inner.cfg.store.external().dir, "connected": inner.cfg.store.external_connected()});
            // The models folder chosen in model-engine.json (`models_dir`), and whether it is on another disk than
            // the Mac's: the page names it instead of «models stay on this Mac's disk».
            if inner.cfg.store.own_chosen {
                v["models_folder"] = json!({"path": inner.cfg.store.own, "external_disk": inner.cfg.store.own_on_external_disk()});
            }
            // Each offer's download and, once its bytes are verified, its files for «Usa per».
            if let Some(rows) = v["offers"].as_array_mut() {
                for row in rows {
                    let Some(offer) = crate::offers::OFFERS.iter().find(|o| row["file"] == o.file) else { continue };
                    let external = inner.cfg.store.external().dir.filter(|d| d.is_dir());
                    let local = private.as_ref().and_then(|d| crate::offer_downloads::installed(d, offer)
                        .filter(|_| crate::offer_downloads::private_offer_safe(d, offer)));
                    let private_copy = local.is_some();
                    let done = local.or_else(|| crate::offer_downloads::installed(&inner.cfg.store.own, offer))
                        .or_else(|| external.as_ref().and_then(|d| crate::offer_downloads::installed(d, offer)));
                    row["installed"] = json!(done.is_some());
                    if let Some((model, mmproj)) = &done {
                        row["path"] = json!(model);
                        row["mmproj_path"] = json!(mmproj);
                    }
                    if let Some(p) = inner.offer_downloads.progress(offer.file) {
                        row["download"] = json!({"state": p.state, "done": p.done, "total": p.total, "error": p.error});
                    }
                    row["in_use"] = json!(catalog_now(inner).entries.iter().any(|e| e.file.as_ref().is_some_and(|f| done.as_ref().is_some_and(|(m, _)| *m == f.gguf))));
                    // Arc's own model for the level, in its own file: on the Mac, nothing to download;
                    // in use while «Usa per» has not given the level another file.
                    let own = inner.base.entries.iter().find(|e| !private_copy && offer.is_model_of(e));
                    if let Some(e) = own {
                        if inner.cfg.store.disconnected(e) {
                            row["disconnected"] = json!(true);
                        }
                    }
                    if let Some(at) = done.as_ref().map(|(m, _)| m.clone()).or_else(|| own.and_then(|e| inner.cfg.store.resolve(e).ok()).map(|r| r.model)) {
                        if inner.cfg.read_only_models { row["borrowed"] = json!(!private_copy); }
                        row["location"] = json!(inner.cfg.store.location(&at));
                        row["disk"] = json!(inner.cfg.store.disk(&at));
                    }
                    if let Some(e) = own.filter(|e| inner.cfg.store.resolve(e).is_ok()) {
                        row["arc_level"] = json!(offer.role.as_str());
                        if catalog_now(inner).entries.iter().any(|c| c.name == e.name && c.role == e.role && c.file.is_none()) {
                            row["in_use"] = json!(true);
                        }
                    }
                }
            }
            Response::json(200, &v)
        }
        ("GET", "/earendel/models/search") | ("GET", "/earendel/models/files") => {
            let query: std::collections::HashMap<String, String> = req.target.split_once('?').map(|(_, q)| q).unwrap_or("").split('&')
                .filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), v.replace('+', " ").replace("%20", " ").replace("%2F", "/"))).collect();
            let answer = if req.path().ends_with("/search") && query.get("ranking").is_some_and(|s| s == "downloads") {
                crate::model_search::popular(&inner.cfg.offers_base)
            } else if req.path().ends_with("/search") {
                crate::model_search::search(&inner.cfg.offers_base, query.get("q").map(String::as_str).unwrap_or(""))
            } else {
                crate::model_search::files(&inner.cfg.offers_base, query.get("repo").map(String::as_str).unwrap_or(""))
            };
            match answer {
                Ok(v) => Response::json(200, &v),
                Err(e) => Response::error(400, &e),
            }
        }
        ("POST", "/earendel/models/external") => {
            if !inner.cfg.cloud.as_ref().is_some_and(|c| c.admin(req.header(crate::cloud::ADMIN_HEADER))) {
                return Response::error(403, "forbidden: Earendel's settings only");
            }
            match set_external_folder(inner, &body) {
                Ok(v) => Response::json(200, &v),
                Err(e) => Response::error(400, &e),
            }
        }
        ("GET", "/earendel/models/found") => {
            // Read progress before walking the store. A download finishing between the two
            // reads may cause one extra poll, but cannot leave a finished file undiscovered.
            let transfers = inner.offer_downloads.found_transfers();
            let mut found = crate::offer_downloads::found(&inner.cfg.store.own);
            if inner.cfg.read_only_models {
                for row in &mut found { row["borrowed"] = json!(true); }
            }
            if let Some(root) = preview_downloads(inner) {
                found.extend(crate::offer_downloads::found_private(&root));
            }
            Response::json(200, &json!({"found": found, "transfers": transfers}))
        }
        ("POST", "/earendel/models/unload-idle") => Response::json(200, &unload_idle(inner)),
        ("POST", "/earendel/models/inspect") => {
            if !inner.cfg.cloud.as_ref().is_some_and(|c| c.admin(req.header(crate::cloud::ADMIN_HEADER))) {
                return Response::error(403, "forbidden: Earendel's settings only");
            }
            match crate::model_search::inspect_for(&body, crate::settings::DEFAULT_KV_CACHE, models_budget(inner), inner.cfg.one_model, inner.cfg.measure.as_deref().map(|m| m as &crate::role_files::Measure)) {
                Ok(v) => Response::json(200, &v),
                Err(e) => Response::error(400, &e),
            }
        }
        ("POST", "/earendel/models/remove") => {
            if !inner.cfg.cloud.as_ref().is_some_and(|c| c.admin(req.header(crate::cloud::ADMIN_HEADER))) {
                return Response::error(403, "forbidden: Earendel's settings only");
            }
            match remove_model(inner, &body) {
                Ok(v) => Response::json(200, &v),
                Err(e) => Response::error(400, &e),
            }
        }
        ("POST", "/earendel/models/download") | ("POST", "/earendel/models/download/cancel") => {
            if !inner.cfg.cloud.as_ref().is_some_and(|c| c.admin(req.header(crate::cloud::ADMIN_HEADER))) {
                return Response::error(403, "forbidden: Earendel's settings only");
            }
            // The chat selects the caller ID; Settings selects the role. Both start the same
            // tracked download, including a queued level still waiting behind another model.
            if req.path() == "/earendel/models/download" && body["file"].is_null() && (body["role"].is_string() || body["model"].is_string()) {
                let cat = catalog_now(inner);
                let Some(e) = cat.entries.iter().find(|e| e.role.chat() && (body["model"] == e.name || body["role"] == e.role.as_str())) else {
                    return Response::error(400, "unknown level");
                };
                // «Download to external disk»: the level is kept on the external folder from now on.
                if body["external"] == json!(true) {
                    if let Err(why) = keep_outside(inner, &e.name) {
                        return Response::error(400, &why);
                    }
                }
                let missing = pending(inner, &e.name).is_some();
                let started = missing && (inner.cfg.background.contains(&e.name) || on_request(inner, e));
                if started {
                    inner.cfg.downloads.mark_chosen(&e.name);
                    if inner.cfg.downloads.paused() {
                        inner.cfg.downloads.set_paused(false);
                        resume_chosen(inner);
                    }
                    if !inner.cfg.downloads.get(&e.name).is_some_and(|p| p.state == State::Downloading) {
                        request_download(inner, e);
                    }
                }
                return Response::json(200, &json!({"role": e.role.as_str(), "started": started}));
            }
            let Some(file) = body["file"].as_str() else { return Response::error(400, "file required") };
            let file = &if body["repo"].is_string() { format!("{}/{file}", body["repo"].as_str().unwrap_or("")) } else { file.to_string() };
            if req.path().ends_with("/cancel") {
                return Response::json(200, &json!({"file": file, "cancelled": inner.offer_downloads.cancel(file)}));
            }
            let root = if body["external"] == json!(true) {
                let Some(d) = inner.cfg.store.external().dir.filter(|d| d.is_dir()) else {
                    return Response::error(400, &external_missing_text());
                };
                // Arc's own model of a level, downloaded outside: the level is kept there from now on.
                if let Some(offer) = crate::offers::OFFERS.iter().find(|o| o.file == file.as_str()) {
                    for e in inner.base.entries.iter().filter(|e| offer.is_model_of(e)) {
                        if let Err(why) = keep_outside(inner, &e.name) {
                            return Response::error(400, &why);
                        }
                    }
                }
                d
            } else if inner.cfg.store.own_unplugged() {
                // The chosen models folder is on a disk that is not connected: nothing is made in its place.
                return Response::error(400, &crate::store::disk_not_connected(file, &inner.cfg.store.own));
            } else {
                inner.cfg.store.own.clone()
            };
            let started = if body["repo"].is_string() {
                inner.offer_downloads.start_found(&body, &root, &inner.cfg.offers_base)
            } else {
                inner.offer_downloads.start(file, &root, &inner.cfg.offers_base, &inner.cfg.registry)
            };
            match started {
                Ok(v) => Response::json(200, &v),
                Err(e) => Response::error(400, &e),
            }
        }
        ("GET", "/earendel/slots") => {
            let models: serde_json::Map<String, Value> = catalog_now(inner).entries.iter().map(|e| (e.name.clone(), json!(slots_of(inner, e)))).collect();
            // Fewer slots than the Mac's size allows because its memory is taken: helpers wait in turn.
            let cat = catalog_now(inner);
            let limited: Vec<&str> = cat.entries.iter().filter(|e| slots_of(inner, e) < e.slots.max(1)).map(|e| e.name.as_str()).collect();
            // Light yielded its room to Heavy (memory plan): Heavy routes and answers until both fit.
            // `loading`: the models the engine is loading now, so setup follows a slow load (and
            // knows the engine is still at work) instead of a clock of its own. From memory: a look
            // at the router can wait 10 s while it maps a model, and this answer must come at once
            // (the host asks with a 1 s limit, then runs jobs on one slot).
            let loading = loading_in(&cat.entries, &loading_now(inner));
            Response::json(200, &json!({"models": models, "memory_limited": limited, "light_yields": light_yields(inner), "loading": loading}))
        }
        // The job flag decides which models stay loaded: the host's to change (its admin token).
        ("POST", "/earendel/job/open") | ("POST", "/earendel/job/close") | ("POST", "/earendel/jobs/declare") if !from_host(inner, &req) => {
            Response::error(403, "forbidden: Earendel's host only")
        }
        ("POST", "/earendel/job/open") => {
            job_open(inner, short_name(&body["id"]), short_name(&body["owner"]));
            job_reply(inner)
        }
        ("POST", "/earendel/job/close") => {
            job_close(inner, short_name(&body["id"]), short_name(&body["owner"]));
            job_reply(inner)
        }
        ("POST", "/earendel/jobs/declare") => {
            let Some(owner) = short_name(&body["owner"]) else {
                return Response::error(400, "owner required: the declaring host's port");
            };
            let Some(ids) = body["ids"].as_array().map(|a| a.iter().filter_map(short_name).collect::<Vec<_>>()) else {
                return Response::error(400, "ids required: the list of the host's open job ids");
            };
            if let Some(holds) = body.get("cloud_holds") {
                let Some(ids) = holds.as_array().and_then(|a| a.iter().map(short_name).collect::<Option<Vec<_>>>()) else {
                    return Response::error(400, "cloud_holds must list reservation ids");
                };
                if let Some(cloud) = &inner.cfg.cloud {
                    cloud.declare_turn_holds(&owner, &ids);
                }
            }
            jobs_declare(inner, owner, ids);
            prune_cloud_holds(inner);
            job_reply(inner)
        }
        ("GET", "/earendel/cloud") => match &inner.cfg.cloud {
            Some(c) => Response::json(200, &c.status()),
            None => Response::json(200, &json!({"enabled": false, "available": false})),
        },
        ("POST", "/earendel/cloud/config") | ("POST", "/earendel/cloud/key") | ("POST", "/earendel/cloud/connect") | ("POST", "/earendel/cloud/chatgpt/connect") | ("POST", "/earendel/cloud/chatgpt/disconnect")
        | ("POST", "/earendel/cloud/chatgpt/diagnose") | ("POST", "/earendel/cloud/job") | ("POST", "/earendel/cloud/job/release") => {
            let Some(cloud) = &inner.cfg.cloud else { return Response::error(404, "cloud gate not available") };
            if !cloud.admin(req.header(crate::cloud::ADMIN_HEADER)) {
                return Response::error(403, "forbidden: Earendel's settings only");
            }
            let changed = match req.path() {
                "/earendel/cloud/key" => cloud.set_key(&body),
                "/earendel/cloud/connect" => cloud.connect(&body),
                "/earendel/cloud/chatgpt/connect" => cloud.chatgpt_connect(),
                "/earendel/cloud/chatgpt/disconnect" => cloud.chatgpt_disconnect(),
                "/earendel/cloud/chatgpt/diagnose" => return Response::json(200, &cloud.chatgpt().diagnose(cloud, &body)),
                // A developer job's hold (design docs/design/cloud-tools.md §4): 409 says why it stays local.
                "/earendel/cloud/job" => return match cloud.job_hold(&body) {
                    Ok(v) => Response::json(200, &v),
                    Err(e) => Response::json(409, &json!({"reason": e})),
                },
                "/earendel/cloud/job/release" => cloud.job_release(&body),
                _ => cloud.set_config(&body),
            };
            match changed {
                Ok(status) => Response::json(200, &status),
                Err(e) => Response::error(400, &e),
            }
        }
        ("POST", "/earendel/downloads/pause") | ("POST", "/earendel/downloads/resume") => {
            inner.cfg.downloads.set_paused(req.path().ends_with("/pause"));
            if req.path().ends_with("/resume") {
                resume_chosen(inner);
            }
            Response::json(200, &json!({"paused": inner.cfg.downloads.paused()}))
        }
        (_, p) if p.starts_with("/v1/") => passthrough(inner, &req),
        (_, p) if p.starts_with("/api/") => Response::error(501, &format!("{p} is not served by Earendel's embedded engine")),
        _ => Response::error(404, "not found"),
    }
}

#[cfg(test)]
mod load_watch_tests {
    use super::{load_status, LoadWatch};
    use serde_json::json;

    fn listed(status: serde_json::Value) -> Option<(String, bool, Option<i64>)> {
        load_status(&json!({"data": [{"id": "other", "status": {"value": "loaded"}}, {"id": "m", "status": status}]}), "m")
    }

    #[test]
    fn a_server_that_exits_while_loading_ends_the_load_with_its_exit_code() {
        let mut w = LoadWatch { failed_before: false, loading_seen: false };
        assert!(w.step("m", listed(json!({"value": "loading"}))).is_none());
        let why = w.step("m", listed(json!({"value": "unloaded", "failed": true, "exit_code": 134}))).unwrap().unwrap_err();
        assert!(why.contains("exit code 134") && why.contains("try again"), "{why}");
        // Too quick to be seen loading: the failure is new, so it is this load's.
        let mut quick = LoadWatch { failed_before: false, loading_seen: false };
        assert!(quick.step("m", listed(json!({"value": "unloaded", "failed": true, "exit_code": 1}))).is_some_and(|r| r.is_err()));
    }

    /// A server that crashes while loading is reported with the model's name, not the level's caller
    /// name alone (Heavy's router id is `qwen3.6-35b-coding`, its model Qwen4 35B-A3B since 2026-12-05).
    #[test]
    fn a_failed_load_names_the_model() {
        let catalog = crate::catalog::Catalog::pinned();
        let heavy = catalog.entries.iter().find(|e| e.role == crate::catalog::Role::Heavy).unwrap().router_id();
        let name = super::load_name(&catalog, &heavy);
        assert_eq!(name, format!("Qwen4 35B-A3B ({heavy})"));
        let mut w = LoadWatch { failed_before: false, loading_seen: true };
        let why = w.step(&name, listed(json!({"value": "unloaded", "failed": true, "exit_code": 139}))).unwrap().unwrap_err();
        assert!(why.contains("Qwen4 35B-A3B") && why.contains("exit code 139"), "{why}");
        assert_eq!(super::load_name(&catalog, "unknown-id"), "unknown-id");
    }

    #[test]
    fn an_earlier_failure_and_a_queued_load_keep_waiting() {
        let mut w = LoadWatch { failed_before: true, loading_seen: false };
        assert!(w.step("m", listed(json!({"value": "unloaded", "failed": true, "exit_code": 1}))).is_none(), "the earlier load's failure");
        assert!(w.step("m", listed(json!({"value": "loading"}))).is_none());
        assert!(w.step("m", listed(json!({"value": "unloaded", "failed": true, "exit_code": 1}))).is_some_and(|r| r.is_err()), "seen loading: this load's");
        let mut queued = LoadWatch { failed_before: false, loading_seen: false };
        assert!(queued.step("m", listed(json!({"value": "unloaded"}))).is_none(), "waiting its turn");
        assert!(queued.step("m", None).is_none(), "not listed yet");
        assert!(queued.step("m", listed(json!("loading"))).is_none(), "the status as a plain string");
        assert!(queued.step("m", listed(json!({"value": "loaded"}))).is_some_and(|r| r.is_ok()));
    }

    #[test]
    fn a_model_that_stops_loading_without_a_failure_ends_the_load_too() {
        let mut w = LoadWatch { failed_before: false, loading_seen: false };
        assert!(w.step("m", listed(json!({"value": "loading"}))).is_none());
        assert!(w.step("m", listed(json!({"value": "unloaded"}))).is_some_and(|r| r.is_err()));
    }
}

#[cfg(test)]
mod loading_tests {
    use super::loading_in;
    use crate::catalog::{Catalog, Role};

    /// `GET /earendel/slots` lists what the engine is loading, by the names setup asks for.
    #[test]
    fn the_slots_answer_names_the_models_loading_now() {
        let c = Catalog::pinned();
        let light = c.entries.iter().find(|e| e.role == Role::Light).unwrap();
        let router = vec![light.router_id(), "other".to_string()];
        assert_eq!(loading_in(&c.entries, &router), vec![light.name.clone()]);
        assert!(loading_in(&c.entries, &[]).is_empty());
    }
}

#[cfg(test)]
mod message_shape_tests {
    use super::message_shapes;
    use serde_json::json;

    #[test]
    fn a_refused_request_is_logged_by_shape_never_by_text() {
        let request = json!({"messages": [
            {"role": "system", "content": "Sei Arc."},
            {"role": "user", "content": [{"type": "text", "text": "segreto"}, {"type": "image_url", "image_url": {"url": "data:"}}]},
            {"role": "assistant", "content": null, "tool_calls": [{"id": "c"}]},
            {"role": "tool", "content": "risultato"}]});
        let shapes = message_shapes(&request);
        assert_eq!(shapes, "system:str(8) user:list[text,image_url] assistant:none+tool_calls tool:str(9)");
        assert!(!shapes.contains("segreto") && !shapes.contains("risultato"));
        assert_eq!(message_shapes(&json!({})), "none");
    }
}

#[cfg(test)]
mod prompt_window_tests {
    use super::*;

    #[test]
    fn a_dense_request_keeps_answer_room_in_the_window_that_will_actually_serve_it() {
        let ctx = 32768;
        assert!(prompt_room(ctx, Some(60_000), 4096, || Ok(26_000)).is_ok());
        assert_eq!(prompt_room(ctx, Some(60_000), 4096, || Ok(30_000)).err().unwrap().status, 413);
        assert!(prompt_room(ctx, Some(60_000), 16, || Ok(32_752)).is_ok());
        assert_eq!(prompt_room(ctx, Some(60_000), 16, || Ok(32_753)).err().unwrap().status, 413);
        assert_eq!(prompt_room(ctx, None, 4096, || Ok(30_000)).err().unwrap().status, 413);
        assert!(prompt_room(ctx, Some(1000), 4096, || panic!("a short request needs no second tokenization")).is_ok());
    }
}
