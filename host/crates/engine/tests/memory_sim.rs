//! A deterministic simulator for the memory policy (docs/design/memory-plan.md, `policy.rs`): a Mac
//! with the founder's RAM, the memory other apps hold, the compressor and swap, over recorded
//! timelines (LEARNINGS 2026-11-02, output/final27-esiti.md), with sequences of requests. Every step
//! checks the invariants:
//!
//! 1. no load ever grows swap; while swap grows, a load leaves the margin by the strict figure alone,
//!    a model on the CPU by its own size (final27v: a growth of 0.9 GB caused earlier kept Heavy out
//!    with 36.4 GB free; final28b: the documents model on the CPU was judged as 0 GB);
//! 2. no model serving a running request is unloaded;
//! 3. Light and Heavy swap roles at most once per change of memory or of the level the person chose
//!    (founder, 2026-12-11: Light leaves its room to the chosen level first and comes back beside it once
//!    both fit), and Light's own calls (the classifier) never send away the chat model the person is
//!    using;
//! 4. every note's numbers are the decision's, and say why (needed > left, or swap growing);
//! 5. every request is answered in the step it arrives; a resident waits at most `WAIT_MAX`, then the
//!    note says the resident model answers until memory frees;
//! 6. the person's explicit choice (Medium) loads whenever it fits once idle models left, Light last
//!    and only while swap is steady (founder, 2026-12-11; before, Light never left for it);
//! 7. a request for Heavy never waits when, with the memory outside the engine unchanged for
//!    `ROOM_WINDOW`, Heavy fits once the idle models leave: the engine's own unloads count at once;
//!    while swap grows, by the strict figure;
//! 8. Heavy loads with a second slot only while swap is steady and the strict figure leaves the margin
//!    beside it (final27v: two slots under pressure for 11 minutes of a job).
//!
//! The policy is the facade's own code; only the Mac and the request sequence are simulated.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use earendel_engine::catalog::{Role, AVAILABLE_MARGIN_GB, LOAD_HEADROOM_GB};

/// The Q4_K_M levels the recorded timelines were taken with (2026-10-31 measures): the simulator tests
/// the policy on them, not the catalog's Q8_0 models of 2026-11-25.
fn memory_gb(role: Role, slots: u32) -> f64 {
    match role {
        Role::Light => 11.09,
        Role::Medium => 26.56,
        Role::Heavy => 25.35 + 3.61 * f64::from(slots.max(1) - 1),
        other => earendel_engine::catalog::memory_gb(other, slots),
    }
}
use earendel_engine::memory::room_for;
use earendel_engine::plan::budget_gb;
use earendel_engine::policy::{heavy_slots_for, load_margin_gb, Action, Decision, Model, Note, Policy, Reading, Settle, View, ENGINE_SETTLE, ROOM_WINDOW, WAIT_MAX};

/// The founder's M2 Max: 64 GiB.
const RAM: f64 = 68.72;
const STEP: u64 = 60;

/// What the Mac holds outside the models: wired and anonymous memory of macOS, Docker and the apps
/// (`outside`), what the compressor can still absorb without swap (`compress`).
#[derive(Debug, Clone, Copy)]
struct Mem {
    outside: f64,
    compress: f64,
}

/// LEARNINGS 2026-11-02 and final27 esiti.
/// Idle Mac, Docker off: ≈9 GB wired by macOS and the GPU, few apps.
const IDLE: Mem = Mem { outside: 18.0, compress: 6.0 };
/// The founder's apps (final27h): with Light loaded ≈23 GB left beside it by the strict reading, so 34.1
/// beside nothing; macOS ≈65 % free (44.6 GB) with Heavy alone loaded (final27p), so macOS's figure is
/// the strict one plus ≈35.8 GB it can reclaim without swap. The simulator trusts that figure, as the
/// engine does while swap is steady; live use must confirm it.
const APPS: Mem = Mem { outside: 34.6, compress: 35.8 };
/// The same apps when macOS's figure was only a little above the strict one (final27h, before the
/// numbers above): Light and Heavy do not fit together.
const APPS_TIGHT: Mem = Mem { outside: 34.6, compress: 6.0 };
/// Apps growing during a job: anonymous 17.7 → 25 GB, compressor up to 17 GB.
const APPS_GROWN: Mem = Mem { outside: 42.0, compress: 4.0 };
/// final27r, 23:3x: eight compilers of other sessions; with Light loaded the strict reading said 3.8 GB,
/// `memory_pressure` 53 % free (36.4 GB of 68.72), swap steady (16.78 -> 16.77 GB).
const COMPILE: Mem = Mem { outside: 53.83, compress: 32.6 };
/// final27f: Docker on, ≈9 GB wired outside the models, 25.9 GB available at start.
const DOCKER: Mem = Mem { outside: 42.8, compress: 3.0 };
/// final27u, 02:01: 34.6 GB read before any model, macOS 21.3 GB free with Heavy alone at one slot,
/// 7.6 with Light beside it.
const JOB_START: Mem = Mem { outside: 34.1, compress: 12.0 };
/// final27v, 02:40: a job opened, Light and Heavy unloaded, swap had grown 0.9 GB in the last minute and
/// the strict figure left 36.4 GB beside no model.
const JOB_SWAP: Mem = Mem { outside: 32.32, compress: 12.0 };

#[derive(Debug, Clone)]
enum Ev {
    Mem(Mem),
    /// Swap grows by this much in the step whatever the models do (another app paging out).
    SwapGrows(f64),
    /// The engine starts: Light and Heavy kept forever (the host's preloads).
    Start,
    /// A person's chat: the classifier on Light, then the answer on this level.
    Chat(Role),
    Preload(Role),
    /// A developer job on Heavy for this many minutes.
    Job(u64),
    /// An attached document: the embedding model, on the GPU when it fits, else the CPU.
    Attach,
    /// An attached image: the vision model.
    Image,
    /// A cloud chat: no local model may load or leave.
    Cloud,
    /// Held pressure: the facade's `relieve_pressure` unloads an idle Heavy, which comes back with one
    /// slot; a chat arrives before the reaper runs.
    Pressure,
    /// «Riavvia ora» (final27s): the app, the host and Open WebUI quit and start again; for one step
    /// their memory (`gb`) is free, then the new copies take it back. The engine keeps running.
    Restart(f64),
    /// Verifica asks for room to start (GB).
    Verify(f64),
    Wait(u64),
}

struct Sim {
    name: &'static str,
    t: u64,
    base: Instant,
    mem: Mem,
    swap: f64,
    swap_total: f64,
    swap_seen: VecDeque<(u64, f64)>,
    external_growth: f64,
    budget: f64,
    models: Vec<Model>,
    policy: Policy,
    /// Model id → step when its running request ends.
    busy_until: HashMap<String, u64>,
    held: bool,
    /// Role swaps (Light leaving for Heavy, or coming back) since the last change of memory.
    swaps: u32,
    /// Since when each resident's requests have been answered by another model.
    waiting_since: HashMap<&'static str, u64>,
    answered: u32,
    settle: Settle,
    /// The step in which an app's memory is only briefly free (a restart's gap).
    gap: bool,
    /// Whether Light yielded before the decision being carried out.
    yielded: bool,
    /// Model id → step of its last request (the reaper's keep_alive of 5 minutes).
    last_used: HashMap<String, u64>,
    /// When the memory outside the engine last changed (invariant 7).
    mem_since: u64,
    /// The chat level the person last chose (invariant 3 counts swaps per choice).
    chosen: Option<Role>,
}

fn model(id: &str, role: Role, resident: bool, projector: bool) -> Model {
    Model { id: id.into(), name: String::new(), role, gb: memory_gb(role, 1), ctx: 262_144, windows: vec![], cpu_gb: 0.0, loaded: false, busy: false, resident, kept: false, projector, last_used: None }
}

impl Sim {
    fn new(name: &'static str, mem: Mem, swap: (f64, f64)) -> Sim {
        Sim {
            name,
            t: 0,
            base: Instant::now(),
            mem,
            swap: swap.0,
            swap_total: swap.1,
            swap_seen: VecDeque::new(),
            external_growth: 0.0,
            budget: budget_gb(64 * 1024 * 1024 * 1024, None),
            models: vec![
                model("light", Role::Light, true, true),
                model("heavy", Role::Heavy, true, false),
                model("medium", Role::Medium, false, false),
                model("embedding", Role::Embedding, false, false),
            ],
            policy: Policy::new(Duration::from_secs(300)),
            busy_until: HashMap::new(),
            held: false,
            swaps: 0,
            waiting_since: HashMap::new(),
            answered: 0,
            settle: Settle::new(ROOM_WINDOW, ENGINE_SETTLE),
            gap: false,
            yielded: false,
            last_used: HashMap::new(),
            mem_since: 0,
            chosen: None,
        }
    }

    fn now(&self) -> Instant {
        self.base + Duration::from_secs(self.t)
    }

    fn loaded_gb(&self) -> f64 {
        self.models.iter().filter(|m| m.loaded).map(|m| m.gb).sum()
    }

    fn strict(&self) -> f64 {
        (RAM - self.mem.outside - self.loaded_gb()).max(0.0)
    }

    /// Swap's growth within the last minute, past the engine's threshold (facade `SWAP_GROWTH_GB`).
    fn growth(&self) -> Option<f64> {
        let low = self.swap_seen.iter().filter(|(t, _)| self.t - t <= STEP).map(|(_, s)| *s).fold(self.swap, f64::min);
        Some(self.swap - low).filter(|g| *g > 0.5)
    }

    fn get(&mut self, id: &str) -> &mut Model {
        self.models.iter_mut().find(|m| m.id == id).unwrap()
    }

    fn role_id(&self, role: Role) -> String {
        self.models.iter().find(|m| m.role == role).unwrap().id.clone()
    }

    /// The view the facade builds: Heavy not loaded counts the slots it would load with (cap two), from
    /// the settled strict figure.
    fn view(&mut self) -> View {
        let strict = self.strict();
        let light_pending = !self.held && !self.policy.light_yields() && !self.models.iter().any(|m| m.role == Role::Light && m.loaded);
        let loaded = self.loaded_gb();
        let budget = self.budget;
        let now = self.now();
        // macOS's figure is the strict one plus what the compressor can still absorb, from the strict one
        // before it is floored at 0: apps past the RAM have already taken that much of the compressor
        // (invariant 1 counts RAM + compressor the same way).
        let macos = (RAM - self.mem.outside - loaded + self.mem.compress).max(0.0);
        let reading = self.settle.reading(now, Reading { strict_gb: Some(strict), macos_gb: Some(macos), swap_growth_gb: self.growth() }, loaded);
        for m in self.models.iter_mut() {
            m.busy = self.busy_until.get(&m.id).is_some_and(|until| *until > self.t);
            if m.role == Role::Heavy && !m.loaded {
                let pending = if light_pending { memory_gb(Role::Light, 1) } else { 0.0 };
                let available = strict.min(reading.strict_gb.unwrap()).min(budget - loaded + AVAILABLE_MARGIN_GB);
                m.gb = memory_gb(Role::Heavy, heavy_slots_for(|n| memory_gb(Role::Heavy, n), 2, available, pending, reading.swap_growth_gb));
            }
        }
        View {
            budget_gb: Some(self.budget),
            models: self.models.clone(),
            reading,
            light_held: self.held,
        }
    }

    fn fail(&self, what: String) -> ! {
        panic!("[{} t={} min] {what}\nmodels: {:?}\nmem {:?} swap {:.1}", self.name, self.t / 60, self.models.iter().filter(|m| m.loaded).map(|m| (&m.id, m.gb)).collect::<Vec<_>>(), self.mem, self.swap)
    }

    /// Invariants 1 and 2 on every unload and load.
    fn unload(&mut self, id: &str) {
        if std::env::var("SIM_TRACE").is_ok() {
            eprintln!("t={} unload {id}", self.t / 60);
        }
        let busy = self.busy_until.get(id).is_some_and(|until| *until > self.t);
        if busy {
            self.fail(format!("invariant 2: {id} unloaded while a request runs on it"));
        }
        let m = self.get(id);
        assert!(m.loaded, "{id} unloaded but not loaded");
        m.loaded = false;
    }

    /// Unloads `unload` for `by`: Light leaving for Heavy is a swap of roles.
    fn make_room(&mut self, by: &str, unload: &[String]) {
        for u in unload {
            if self.role_id(Role::Light) == *u && self.role_id(Role::Heavy) == by {
                self.swaps += 1;
            }
            self.unload(u);
        }
    }

    fn load(&mut self, id: &str, gb: f64) {
        if self.gap {
            self.fail(format!("invariant 1: {id} loaded into memory a restarting app frees for a moment and takes back"));
        }
        if let Some(g) = self.growth() {
            // On the CPU by its own size (final28b: judged as 0 GB).
            let size = if gb <= 1e-9 { self.models.iter().find(|m| m.id == id).unwrap().cpu_gb } else { gb };
            if size <= 1e-9 || size + AVAILABLE_MARGIN_GB > self.strict() + 1e-6 {
                self.fail(format!("invariant 1: {id} ({gb:.1} GB) loaded while swap grew {g:.1} GB with {:.1} GB free by the strict figure", self.strict()));
            }
        }
        let role = self.models.iter().find(|m| m.id == id).unwrap().role;
        if role == Role::Heavy && gb > memory_gb(Role::Heavy, 1) + 1e-6 && (self.growth().is_some() || gb + AVAILABLE_MARGIN_GB > self.strict() + 1e-6) {
            self.fail(format!("invariant 8: Heavy loaded with a second slot ({gb:.1} GB) with {:.1} GB free by the strict figure, swap {:?}", self.strict(), self.growth()));
        }
        let after = self.mem.outside + self.loaded_gb() + gb;
        if after > RAM + self.mem.compress + 1e-6 {
            self.fail(format!("invariant 1: {id} ({gb:.1} GB) loaded with {:.1} GB available: {after:.1} GB > RAM + compressor {:.1}", self.strict() + self.mem.compress, RAM + self.mem.compress));
        }
        let yielded = self.yielded;
        let m = self.get(id);
        m.loaded = true;
        m.gb = gb;
        m.last_used = None;
        if m.role == Role::Light && yielded {
            self.swaps += 1;
        }
        if self.swaps > 1 {
            self.fail(format!("invariant 3: Light and Heavy swapped roles {} times without a change of memory", self.swaps));
        }
    }

    /// Invariant 4: the note's numbers are the decision's, and they say why.
    fn check_note(&self, n: &Note, text: &str) {
        let gb = |v: f64| format!("{v:.1}").replace('.', ",");
        if !text.contains(&gb(n.need_gb)) && !text.contains(&gb(n.need_gb + load_margin_gb(n.swap_growth_gb))) {
            self.fail(format!("invariant 4: note without the GB needed ({:.1}): {text}", n.need_gb));
        }
        if n.swap_growth_gb.is_some() {
            if !text.contains("swap è cresciuto") {
                self.fail(format!("invariant 4: swap growth decided but the note does not say it: {text}"));
            }
        } else if n.need_gb <= n.left_gb {
            self.fail(format!("invariant 4: the note says {:.1} GB needed and {:.1} left, yet refused: {text}", n.need_gb, n.left_gb));
        }
    }

    /// One request through the policy, carried out like the facade does. Returns who answered.
    fn request(&mut self, asked: Role, explicit: bool, preload: bool, hold_for: u64) -> Option<String> {
        let id = self.role_id(asked);
        let v = self.view();
        // Invariant 6's oracle: Medium fits once idle models leave, Light among them (swap is steady here).
        let medium_fits = (asked == Role::Medium && explicit && v.reading.swap_growth_gb.is_none()).then(|| {
            let idle: f64 = v.models.iter().filter(|m| m.loaded && !m.busy).map(|m| m.gb).sum();
            let room = v.reading.strict_gb.unwrap().max(v.reading.macos_gb.unwrap());
            let need = memory_gb(Role::Medium, 1);
            need + LOAD_HEADROOM_GB <= room + idle && self.loaded_gb() - idle + need <= self.budget
        });
        // Invariant 7's oracle: outside memory settled, Heavy fits by what the Mac holds now once the
        // idle models leave (the strict figure alone while swap grows).
        let heavy_fits = (asked == Role::Heavy && !preload && self.t >= self.mem_since + ROOM_WINDOW.as_secs()).then(|| {
            let idle: f64 = self.models.iter().filter(|m| m.loaded && !m.busy && m.role != Role::Heavy).map(|m| m.gb).sum();
            let need = v.model(&id).unwrap().gb;
            let reclaim = if v.reading.swap_growth_gb.is_some() { 0.0 } else { self.mem.compress };
            need + load_margin_gb(v.reading.swap_growth_gb) <= self.strict() + reclaim + idle && self.loaded_gb() - idle + need <= self.budget
        });
        self.yielded = self.policy.light_yields();
        let decision = self.policy.admit(&v, &id, explicit, preload, self.now());
        if std::env::var("SIM_TRACE").is_ok() {
            eprintln!("t={} {asked:?} explicit={explicit} preload={preload} strict={:.1} -> {decision:?} {:?}", self.t / 60, v.reading.strict_gb.unwrap(), self.policy.take_log());
        }
        self.answered += 1;
        let used = match decision {
            Decision::Use { id: by, unload, note } => {
                if asked == Role::Light && unload.iter().any(|u| self.models.iter().any(|m| m.id == *u && m.role.chat())) {
                    self.fail(format!("invariant 3: a call for Light sent away a chat model: {unload:?} for {by}"));
                }
                self.make_room(&by, &unload);
                let by_model = self.models.iter().find(|m| m.id == by).unwrap().clone();
                if !by_model.loaded {
                    let gb = v.model(&by).map_or(by_model.gb, |m| m.gb);
                    self.load(&by, gb);
                }
                if let Some(n) = &note {
                    let text = n.text(self.budget, by_model.role);
                    self.check_note(n, &text);
                    if !text.contains(&format!("rispondo con {}", by_model.role.label())) {
                        self.fail(format!("invariant 4: answered by {} but the note says otherwise: {text}", by_model.role.label()));
                    }
                    if n.resident {
                        let since = *self.waiting_since.entry(asked.as_str()).or_insert(self.t);
                        if self.t - since > WAIT_MAX.as_secs() + STEP && text.contains("aspetta") {
                            self.fail(format!("invariant 5: {} still «aspetta» after {} min: {text}", asked.label(), (self.t - since) / 60));
                        }
                    }
                } else if by != id && !(asked == Role::Light && self.policy.light_yields() && by_model.role.chat()) {
                    self.fail(format!("invariant 4: {} answered for {} with no note", by, id));
                }
                if by == id {
                    self.waiting_since.remove(asked.as_str());
                }
                if hold_for > 0 {
                    self.busy_until.insert(by.clone(), self.t + hold_for);
                }
                self.last_used.insert(by.clone(), self.t + hold_for);
                Some(by)
            }
            Decision::Refuse(n) => {
                let text = n.refusal(self.budget);
                self.check_note(&n, &text);
                // Invariant 5: a chat is refused only when no chat model is loaded or fits.
                if asked.chat() && !preload && self.models.iter().any(|m| m.loaded && m.role.chat()) {
                    self.fail(format!("invariant 5: a chat for {} refused while a chat model is loaded: {text}", asked.label()));
                }
                None
            }
            Decision::Defer(n) => {
                if let Some(n) = n {
                    let text = n.refusal(self.budget);
                    self.check_note(&n, &text);
                }
                self.get(&id).kept = true;
                None
            }
        };
        if heavy_fits == Some(true) && used.as_deref() != Some("heavy") {
            self.fail(format!("invariant 7: Heavy fits once idle models leave ({:.1} GB strict, {:.1} by macOS now, swap {:?}), yet answered by {used:?}", self.strict(), self.strict() + self.mem.compress, self.growth()));
        }
        if medium_fits == Some(true) && used.as_deref() != Some("medium") {
            self.fail(format!("invariant 6: Medium chosen and it fits once idle models leave, yet answered by {used:?}"));
        }
        used
    }

    fn tick(&mut self) {
        let v = self.view();
        self.yielded = self.policy.light_yields();
        let action = self.policy.tick(&v, self.now());
        if std::env::var("SIM_TRACE").is_ok() && action.is_some() {
            eprintln!("t={} tick strict={:.1} -> {action:?} {:?}", self.t / 60, v.reading.strict_gb.unwrap(), self.policy.take_log());
        }
        if let Some(Action::Load { id, unload }) = action {
            self.make_room(&id, &unload);
            let gb = v.model(&id).unwrap().gb;
            self.load(&id, gb);
        }
    }

    /// One minute passes: the Mac pages out what does not fit, the reaper runs.
    fn advance(&mut self) {
        self.swap_seen.push_back((self.t, self.swap));
        while self.swap_seen.front().is_some_and(|(t, _)| self.t - t > STEP) {
            self.swap_seen.pop_front();
        }
        self.t += STEP;
        let over = self.mem.outside + self.loaded_gb() - RAM - self.mem.compress;
        self.swap = (self.swap + over.max(0.0) + self.external_growth).min(self.swap_total.max(self.swap + over.max(0.0) + self.external_growth));
        let expired: Vec<String> = self
            .models
            .iter()
            .filter(|m| m.loaded && !m.kept && !self.busy_until.get(&m.id).is_some_and(|u| *u > self.t))
            .filter(|m| self.last_used.get(&m.id).is_none_or(|t| self.t - t >= 5 * STEP))
            .map(|m| m.id.clone())
            .collect();
        for id in expired {
            self.unload(&id);
        }
        if self.held && !self.models.iter().any(|m| m.role == Role::Heavy && self.busy_until.get(&m.id).is_some_and(|u| *u > self.t)) {
            self.held = false;
        }
        self.tick();
    }

    fn run(&mut self, evs: &[Ev]) {
        for ev in evs {
            match ev.clone() {
                Ev::Mem(m) => {
                    self.mem = m;
                    self.swaps = 0;
                    self.mem_since = self.t;
                }
                Ev::SwapGrows(g) => self.external_growth = g,
                Ev::Start => {
                    // The host's preloads, Light then Heavy, with keep_alive -1.
                    for role in [Role::Light, Role::Heavy] {
                        self.request(role, false, true, 0);
                        let id = self.role_id(role);
                        self.get(&id).kept = true;
                    }
                }
                Ev::Chat(role) => {
                    self.chose(role);
                    self.request(Role::Light, false, false, 0);
                    self.request(role, role == Role::Medium, false, 0);
                }
                Ev::Preload(role) => {
                    self.chose(role);
                    self.request(role, true, true, 0);
                }
                Ev::Job(mins) => {
                    let heavy = self.role_id(Role::Heavy);
                    // The facade's job_open: with Heavy at one slot, Light is kept out and an idle one
                    // unloaded, and an idle Heavy unloaded to load again with two (final27u).
                    if self.models.iter().any(|m| m.id == heavy && m.loaded && m.gb < memory_gb(Role::Heavy, 2)) {
                        self.held = true;
                        let light = self.role_id(Role::Light);
                        if self.models.iter().any(|m| m.id == light && m.loaded) {
                            self.unload(&light);
                        }
                        if !self.busy_until.get(&heavy).is_some_and(|u| *u > self.t) {
                            self.unload(&heavy);
                        }
                    }
                    let by = self.request(Role::Heavy, false, false, mins * STEP);
                    assert!(by.is_some(), "[{}] a job got no model", self.name);
                    for i in 0..mins {
                        self.advance();
                        // Chats during the job: the classifier, Medium chosen, an image (read by the chat model itself).
                        self.request(Role::Light, false, false, 0);
                        match i % 3 {
                            0 => self.request(Role::Medium, true, false, 0),
                            1 => self.request(Role::Light, false, false, 0),
                            _ => self.request(Role::Heavy, false, false, 0),
                        };
                    }
                }
                Ev::Attach => {
                    // place_documents_model: on the GPU only when it fits beside the loaded models.
                    let v = self.view();
                    let gpu = earendel_engine::policy::fit(&v, "embedding", memory_gb(Role::Embedding, 1), false, |_| false).ok;
                    let m = self.get("embedding");
                    (m.gb, m.cpu_gb) = if gpu { (memory_gb(Role::Embedding, 1), 0.0) } else { (0.0, memory_gb(Role::Embedding, 1)) };
                    self.request(Role::Embedding, false, false, 0);
                }
                Ev::Pressure => {
                    let heavy = self.role_id(Role::Heavy);
                    if self.loaded(Role::Heavy) && !self.busy_until.get(&heavy).is_some_and(|u| *u > self.t) {
                        self.unload(&heavy);
                    }
                    self.request(Role::Light, false, false, 0);
                }
                Ev::Restart(gb) => {
                    let before = self.mem;
                    self.mem.outside -= gb;
                    self.gap = true;
                    self.advance();
                    self.gap = false;
                    self.mem = before;
                    self.mem_since = self.t;
                }
                Ev::Image => {
                    // Since 2026-12-11 the chat model reads the picture with its own projector: no other model loads.
                    self.request(Role::Light, false, false, 0);
                }
                Ev::Cloud => {
                    let before: Vec<bool> = self.models.iter().map(|m| m.loaded).collect();
                    self.answered += 1;
                    assert_eq!(before, self.models.iter().map(|m| m.loaded).collect::<Vec<_>>());
                }
                Ev::Verify(need) => {
                    let v = self.view();
                    let room = room_for(need, v.reading.strict_gb, v.reading.macos_gb, Some((self.swap, self.swap_total)), v.reading.swap_growth_gb);
                    let fits = v.reading.swap_growth_gb.is_none() && v.reading.macos_gb.unwrap() >= need;
                    if room.allowed != fits {
                        self.fail(format!("Verifica: allowed {} with {:.1} GB free by macOS and swap {:?}: {}", room.allowed, v.reading.macos_gb.unwrap(), v.reading.swap_growth_gb, room.reason));
                    }
                }
                Ev::Wait(mins) => {
                    for _ in 0..mins {
                        self.advance();
                    }
                }
            }
            self.advance();
        }
    }

    /// The person picks a level in the chat or in Settings: a change of choice, like one of memory, may
    /// move Light once more (invariant 3). The chats inside a job are not counted as a choice.
    fn chose(&mut self, role: Role) {
        if role != Role::Light && self.chosen != Some(role) {
            self.chosen = Some(role);
            self.swaps = 0;
        }
    }

    fn loaded(&self, role: Role) -> bool {
        self.models.iter().any(|m| m.role == role && m.loaded)
    }
}

use Ev::*;

/// Every request of the day, on any Mac: chats on each level, a job with a chat during it, a
/// document, an image, a cloud chat, Verifica.
fn day() -> Vec<Ev> {
    vec![Start, Wait(2), Chat(Role::Heavy), Chat(Role::Light), Attach, Image, Cloud, Chat(Role::Medium), Chat(Role::Medium), Wait(6), Chat(Role::Heavy), Job(8), Wait(6), Pressure, Chat(Role::Heavy), Verify(2.1), Preload(Role::Medium), Wait(6), Chat(Role::Heavy)]
}

fn scenario(name: &'static str, mem: Mem, swap: (f64, f64), middle: &[Ev]) -> Sim {
    let mut s = Sim::new(name, mem, swap);
    s.run(&day());
    s.run(middle);
    s.run(&day());
    s
}

#[test]
fn idle_mac_keeps_light_and_heavy_side_by_side() {
    let s = scenario("idle", IDLE, (1.0, 2.0), &[]);
    assert!(s.loaded(Role::Light) && s.loaded(Role::Heavy), "both resident on an idle Mac");
}

#[test]
fn the_founders_apps_keep_light_and_heavy_on_macos_s_figure() {
    let s = scenario("apps", APPS, (18.0, 19.5), &[Wait(30)]);
    assert!(s.loaded(Role::Heavy) && s.loaded(Role::Light), "44.6 GB free by macOS: both resident");
}

#[test]
fn tight_apps_keep_heavy_and_light_yields_once() {
    let s = scenario("apps tight", APPS_TIGHT, (18.0, 19.5), &[Wait(30)]);
    assert!(s.loaded(Role::Heavy), "Heavy first");
    // Light and a two-slot Heavy do not fit together. Since 2026-12-11 Light comes back beside the
    // person's Medium, and Heavy returns after it at the one slot that fits beside Light, by macOS's figure.
    let heavy_gb = s.models.iter().find(|m| m.id == "heavy").unwrap().gb;
    assert!(!s.loaded(Role::Light) || heavy_gb < memory_gb(Role::Heavy, 2) - 1e-6, "Light beside a two-slot Heavy ({heavy_gb:.1} GB)");
}

#[test]
fn apps_growing_during_a_job_never_bring_a_load_into_swap() {
    let mut s = Sim::new("growing", APPS_TIGHT, (18.0, 19.5));
    s.run(&day());
    s.run(&[Job(3), Mem(APPS_GROWN), Wait(3), Chat(Role::Light), Chat(Role::Heavy), Chat(Role::Medium), Attach, Image, Wait(20), Chat(Role::Heavy)]);
    s.run(&[Mem(APPS), Wait(8)]);
    s.run(&day());
}

#[test]
fn swap_full_but_steady_does_not_stop_anything_that_fits() {
    let s = scenario("swap full steady", APPS, (15.5, 16.4), &[Verify(2.1), Wait(10), Verify(2.1)]);
    assert!(s.loaded(Role::Heavy));
}

#[test]
fn swap_growing_loads_only_what_the_strict_figure_holds_and_every_chat_is_still_answered() {
    let mut s = Sim::new("swap growing", IDLE, (5.0, 8.0));
    s.run(&[Start, Wait(2), Chat(Role::Heavy)]);
    s.run(&[Mem(DOCKER), SwapGrows(1.0), Wait(2), Chat(Role::Heavy), Chat(Role::Medium), Preload(Role::Medium), Attach, Image, Verify(2.1), Job(3), Wait(5)]);
    s.run(&[SwapGrows(0.0), Mem(APPS), Wait(3)]);
    s.run(&day());
}

#[test]
fn docker_at_start_heavy_waits_then_stops_waiting_and_loads_when_memory_frees() {
    // final27f: 25.9 GB available at start with Docker on.
    let mut s = Sim::new("docker start", DOCKER, (12.4, 20.0));
    s.run(&[Start, Wait(1), Chat(Role::Heavy), Wait(15), Chat(Role::Heavy), Chat(Role::Medium), Job(4)]);
    assert!(!s.loaded(Role::Heavy));
    s.run(&[Mem(IDLE), Wait(10), Chat(Role::Heavy)]);
    assert!(s.loaded(Role::Heavy) && s.loaded(Role::Light), "Docker closed: both resident");
}

#[test]
fn memory_going_up_and_down_swaps_roles_at_most_once_each_time() {
    let mut s = Sim::new("oscillating", IDLE, (2.0, 4.0));
    s.run(&[Start, Wait(2)]);
    for mem in [APPS, IDLE, APPS_TIGHT, APPS_GROWN, IDLE, DOCKER, APPS, APPS_TIGHT, IDLE] {
        s.run(&[Mem(mem), Chat(Role::Heavy), Wait(7), Chat(Role::Light), Chat(Role::Medium), Wait(7), Chat(Role::Heavy)]);
    }
    assert!(s.answered > 40);
}

/// final27r: «Arc Heavy aspetta che il Mac liberi memoria (servono 30,4 GB compreso il margine, macOS ne
/// ha liberi 3,8)» while macOS said 53 % free and swap held still. Decisions use macOS's own figure,
/// stopped only by swap growing: Heavy loads beside Light and the wait ends.
#[test]
fn compile_load_with_macos_half_free_and_swap_steady_lets_heavy_load() {
    let mut s = Sim::new("compile", COMPILE, (16.78, 20.0));
    s.models.iter_mut().filter(|m| m.role == Role::Light).for_each(|m| {
        m.loaded = true;
        m.kept = true;
    });
    let v = s.view();
    assert!((v.reading.strict_gb.unwrap() - 3.8).abs() < 0.01 && (v.reading.macos_gb.unwrap() - 36.4).abs() < 0.01, "{:?}", v.reading);
    s.run(&[Preload(Role::Heavy), Chat(Role::Heavy)]);
    assert!(s.loaded(Role::Heavy) && s.loaded(Role::Light), "Heavy loads beside Light on macOS's 36.4 GB");
    s.run(&day());
}

/// final27s, «English and back»: two «Riavvia ora» in 43 s; Heavy alone resident, Light yielding for
/// more than five minutes. While the old app, host and Open WebUI had quit and the new ones were
/// starting, the reaper saw room: «qwen3.5-9b back beside Heavy (16.1 GB with the margin fit in 20.9
/// left)», and swap grew 15.6 -> 21.5 GB once the new copies took their memory back.
#[test]
fn a_restart_s_moment_of_free_memory_loads_nothing() {
    // Apps a little larger than APPS_TIGHT, so Light and Heavy do not fit together with the load figure
    // (37.72 GB by macOS's figure, 38.44 needed): the final27s state, Heavy alone and Light yielding.
    // With APPS_TIGHT they fitted once the 5 GB planning margin was no longer asked at load time.
    let mut s = Sim::new("restart", Mem { outside: 37.0, compress: 6.0 }, (14.8, 22.0));
    s.run(&[Start, Wait(6)]);
    assert!(s.loaded(Role::Heavy) && !s.loaded(Role::Light), "Heavy first, Light yields");
    s.run(&[Restart(7.0), Wait(1), Restart(7.0), Wait(3), Chat(Role::Heavy)]);
    s.run(&day());
}


/// final27u, 02:01: a job opened with Heavy at one slot; the engine unloaded Light and Heavy (36.5 GB)
/// so Heavy loads again with two, and Heavy then waited 2 min 15 s («macOS ne ha liberi 7,6 … 10,3»)
/// because the readings of the last two minutes were taken with both still loaded. The engine's own
/// unloads count at once: the job starts on Heavy in the step it opens.
#[test]
fn a_job_starts_at_once_after_the_engine_s_own_unloads() {
    let mut s = Sim::new("job start", JOB_START, (15.0, 25.6));
    s.run(&[Start, Wait(3), Chat(Role::Heavy)]);
    assert!(s.loaded(Role::Heavy) && s.loaded(Role::Light), "both loaded, Heavy at one slot");
    assert!(s.models.iter().any(|m| m.role == Role::Heavy && m.gb < memory_gb(Role::Heavy, 2)));
    s.run(&[Job(3), Wait(2), Chat(Role::Heavy), Job(2)]);
    s.run(&day());
}

/// final27v, 02:40: a job opened; swap had grown 0.9 GB in the minute before, from nothing the job
/// loaded, and Heavy waited with 36.4 GB free («lo swap è cresciuto di 0,9 GB di recente (servono
/// 34,0 GB …, macOS ne ha liberi 36,4)»); then it loaded with two slots and ran under held pressure for
/// 11 minutes. Swap growth now stops only a load the strict figure cannot hold, and a load while it
/// grows takes one slot: the job starts at once on Heavy at one slot.
#[test]
fn swap_grown_earlier_does_not_hold_a_job_and_heavy_takes_one_slot() {
    let mut s = Sim::new("job swap", JOB_SWAP, (15.0, 25.6));
    s.run(&[Start, Wait(3), Chat(Role::Heavy)]);
    assert!(s.loaded(Role::Heavy) && s.loaded(Role::Light), "both loaded, Heavy at one slot");
    // Invariant 7: the job starts on Heavy in the step it opens; invariant 8: with one slot.
    s.run(&[SwapGrows(0.9), Job(4)]);
    s.run(&[SwapGrows(0.0), Wait(3), Job(2)]);
    s.run(&day());
}

/// rc.4 (2026-12-06): while a level waits with nothing loaded, room counts once a few readings held it
/// ([`earendel_engine::policy::WAITING_WINDOW`]); a reading free for a moment still does not, and the
/// whole window still decides any other load.
#[test]
fn a_waiting_level_counts_room_once_a_few_readings_held_it() {
    let base = Instant::now();
    let at = |s: u64| base + Duration::from_secs(s);
    let read = |gb: f64| Reading { strict_gb: Some(gb), macos_gb: Some(gb), swap_growth_gb: None };
    let mut settle = Settle::new(ROOM_WINDOW, ENGINE_SETTLE);
    let waiting = earendel_engine::policy::WAITING_WINDOW;
    // The engine holds nothing and the Mac is short for two minutes.
    for s in (0..=120).step_by(5) {
        settle.reading_within(at(s), read(7.6), 0.0, waiting);
    }
    // Memory frees: the first readings after it still see the short ones within the wait.
    assert_eq!(settle.reading_within(at(125), read(52.0), 0.0, waiting).strict_gb, Some(7.6));
    let mut s = 125;
    while at(s).duration_since(at(120)) <= waiting {
        s += 5;
        settle.reading_within(at(s), read(52.0), 0.0, waiting);
    }
    assert_eq!(settle.reading_within(at(s + 5), read(52.0), 0.0, waiting).strict_gb, Some(52.0), "{} s after it freed", s + 5 - 120);
    // The whole window still sees the short readings.
    assert_eq!(settle.reading(at(s + 10), read(52.0), 0.0).strict_gb, Some(7.6));
    // Free for one reading, short again: the wait does not count it.
    let mut blip = Settle::new(ROOM_WINDOW, ENGINE_SETTLE);
    for s in (0..=60).step_by(5) {
        blip.reading_within(at(s), read(7.6), 0.0, waiting);
    }
    blip.reading_within(at(65), read(52.0), 0.0, waiting);
    assert_eq!(blip.reading_within(at(70), read(7.6), 0.0, waiting).strict_gb, Some(7.6));
}

/// Invariant 3 still catches a flap: Light sent away for Heavy and back twice with nothing changed.
#[test]
#[should_panic(expected = "invariant 3")]
fn invariant_three_catches_light_and_heavy_swapping_twice_under_the_same_memory_and_choice() {
    let mut s = Sim::new("flap", IDLE, (1.0, 2.0));
    s.run(&[Start, Wait(1)]);
    for _ in 0..2 {
        s.make_room("heavy", &["light".to_string()]);
        s.yielded = true;
        s.load("light", memory_gb(Role::Light, 1));
        s.yielded = false;
    }
}
