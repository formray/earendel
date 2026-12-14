//! The memory policy (docs/design/memory-plan.md): who loads, who leaves and who answers, decided
//! from a [`View`] of the models and of what macOS reads, with no I/O. The facade builds the view and
//! carries out the decision; `tests/memory_sim.rs` runs the same decisions over recorded memory
//! timelines and checks the invariants on every step. One rule for every load:
//!
//! - it fits: the model (and Light still to load beside it) plus [`LOAD_HEADROOM_GB`] within the
//!   reading (macOS's own figure while swap is steady, the strict one alone while it grows) plus what
//!   idle models that may leave free, within the fixed budget; or it takes the place of idle models at
//!   least as large. Swap growing stops only what the strict figure cannot hold (final27v). A model
//!   that does not fit at its planned window loads at the largest smaller measured window of at least
//!   [`JOB_MIN_CTX`] that fits ([`Policy::window`]), rather than wait;
//! - only idle models leave: outside the plan always, residents only for the person's explicit
//!   choice (never Light), and Light for Heavy when the two do not fit together (Heavy first);
//!   Light's requests then go to the chat model loaded in its place, so roles never go back and
//!   forth while memory stays the same;
//! - otherwise a loaded chat model answers and says so, or the request is refused with the reason.
//!   Nothing waits for memory: a resident that does not fit is loaded later by [`Policy::tick`].
//! - the reading is the lowest room outside the engine of the last [`ROOM_WINDOW`] ([`Settle`]):
//!   room that appears for a moment, while an app restarts, is not room; what the engine frees is.

use earendel_i18n::{tr, trf};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::catalog::{heavy_slots_sized, Role, AVAILABLE_MARGIN_GB, JOB_MIN_CTX, LOAD_HEADROOM_GB};
use crate::plan::{Plan, Wait};

/// The levels that work: the one the person chose stays loaded, and Light leaves its room to it first
/// (founder, 2026-12-11).
fn working(r: Role) -> bool {
    matches!(r, Role::Medium | Role::Heavy)
}

/// The working level the plan keeps (Heavy before Medium).
fn kept_level(v: &View) -> Option<&Model> {
    [Role::Heavy, Role::Medium].into_iter().filter_map(|r| v.role(r)).find(|m| m.resident)
}

/// A kept model this large (Heavy) never leaves for a smaller one unless the person asks.
pub const BIG_KEPT_GB: f64 = 20.0;
/// After this long a waiting resident's note stops saying «aspetta» (final27g: Heavy waited for good).
pub const WAIT_MAX: Duration = Duration::from_secs(600);

const EPS: f64 = 1e-9;

/// A model of the catalog as the decision sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// The router id.
    pub id: String,
    /// The model's name a person reads («Inkling 2 Mini»): the notes name it beside its level.
    pub name: String,
    pub role: Role,
    /// GB it takes at the slots it has, or will load with; 0 on the CPU.
    pub gb: f64,
    /// The window it is planned at (`gb` is its cost there).
    pub ctx: u32,
    /// Smaller measured windows it may load at when `gb` does not fit, with their GB at one slot, largest
    /// first (catalog `costs`). Only measured windows: a cost between two is never guessed.
    pub windows: Vec<(u32, f64)>,
    /// GB it takes in memory on the CPU (0 on the GPU, where `gb` counts): outside the budget, but
    /// while swap grows it must fit the strict figure (final28b: judged as 0.0 GB, «servono 0,0 GB»).
    pub cpu_gb: f64,
    pub loaded: bool,
    /// A request runs on it now.
    pub busy: bool,
    /// In the plan's resident set.
    pub resident: bool,
    /// Kept loaded with no deadline.
    pub kept: bool,
    /// It reads images.
    pub projector: bool,
    pub last_used: Option<Instant>,
}

/// What macOS reads now: the engine's strict figure beside the loaded models, macOS's own estimate,
/// and swap's growth in the recent window when it is past the stop threshold.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reading {
    pub strict_gb: Option<f64>,
    pub macos_gb: Option<f64>,
    pub swap_growth_gb: Option<f64>,
}

impl Reading {
    /// The room a load is judged by ([`fit`]): the larger of the strict figure and macOS's own while
    /// swap is steady, the strict figure alone while it grows.
    pub fn room(&self) -> Option<f64> {
        match (self.strict_gb, self.macos_gb) {
            (Some(a), Some(b)) if self.swap_growth_gb.is_none() => Some(a.max(b)),
            (None, b) if self.swap_growth_gb.is_none() => b,
            (a, _) => a,
        }
    }
}

/// How long room outside the engine must have been there before a load counts on it ([`Settle`]).
pub const ROOM_WINDOW: Duration = Duration::from_secs(120);
/// While the person's level waits for memory and no chat level is loaded (nothing answers), room
/// counts once it has held this long, a few readings, not [`ROOM_WINDOW`]: rc.4 on Giuseppe's Mac
/// (2026-12-06), another engine's Qwen4 left at about 01:24, macOS had 81 % free, and the deferred
/// Heavy had still not loaded when the app was restarted two minutes later; setup stayed at «Models».
/// Light coming back beside a loaded Heavy keeps the whole window (final27s).
pub const WAITING_WINDOW: Duration = Duration::from_secs(15);
/// After the engine's own memory changes (a load, an unload), readings wait this long before they
/// are recorded: macOS shows the change a moment later.
pub const ENGINE_SETTLE: Duration = Duration::from_secs(20);

/// The readings of the last [`ROOM_WINDOW`], each recorded with what the engine's models held then:
/// decisions take the lowest room outside the engine, less what the engine holds now. So memory free
/// for a moment outside it does not count, and what the engine itself frees counts at once.
/// final27s, «Riavvia ora»: the old app, host and Open WebUI quit, the reaper saw room and loaded
/// Light («back beside Heavy … 20.9 left»), the new copies took their memory back and swap grew
/// 15.6 -> 21.5 GB. final27u: a job unloaded Light and Heavy (36.5 GB) so Heavy loads again with two
/// slots, and Heavy waited 2 min 15 s on the readings taken while both were loaded («macOS ne ha
/// liberi 7,6»). Swap's growth is the current one.
#[derive(Debug, Clone)]
pub struct Settle {
    window: Duration,
    /// [`ENGINE_SETTLE`], shorter in tests.
    lag: Duration,
    seen: VecDeque<(Instant, Reading)>,
    /// The engine's GB and since when they hold.
    engine: Option<(f64, Instant)>,
}

impl Settle {
    pub fn new(window: Duration, lag: Duration) -> Settle {
        Settle { window, lag, seen: VecDeque::new(), engine: None }
    }

    /// Records `now`'s reading, taken while the engine's models hold `engine_gb`, and returns the
    /// lowest of the window as room beside them. A reading taken within `lag` of a change
    /// of `engine_gb` is used only when there is no other.
    pub fn reading(&mut self, now: Instant, r: Reading, engine_gb: f64) -> Reading {
        let window = self.window;
        self.reading_within(now, r, engine_gb, window)
    }

    /// [`Settle::reading`], the lowest taken from the readings of the last `within` only (all of the
    /// window still recorded); the whole window when none of them was steady.
    pub fn reading_within(&mut self, now: Instant, r: Reading, engine_gb: f64, within: Duration) -> Reading {
        if self.engine.is_none_or(|(gb, _)| (gb - engine_gb).abs() > 0.05) {
            self.engine = Some((engine_gb, now));
        }
        let steady = self.engine.is_some_and(|(_, since)| now.saturating_duration_since(since) >= self.lag);
        let outside = |g: Option<f64>| g.map(|g| g + engine_gb);
        if steady {
            self.seen.push_back((now, Reading { strict_gb: outside(r.strict_gb), macos_gb: outside(r.macos_gb), swap_growth_gb: None }));
        }
        while self.seen.front().is_some_and(|(t, _)| now.saturating_duration_since(*t) > self.window) {
            self.seen.pop_front();
        }
        if self.seen.is_empty() {
            return r;
        }
        let span = if self.seen.iter().any(|(t, _)| now.saturating_duration_since(*t) <= within) { within } else { self.window };
        let recent = || self.seen.iter().filter(move |(t, _)| now.saturating_duration_since(*t) <= span);
        let low = |f: fn(&Reading) -> Option<f64>| recent().filter_map(|(_, r)| f(r)).reduce(f64::min).map(|g| (g - engine_gb).max(0.0));
        Reading { strict_gb: low(|r| r.strict_gb), macos_gb: low(|r| r.macos_gb), swap_growth_gb: r.swap_growth_gb }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub budget_gb: Option<f64>,
    pub models: Vec<Model>,
    pub reading: Reading,
    /// A developer job keeps Light out.
    pub light_held: bool,
}

impl View {
    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }

    pub fn role(&self, role: Role) -> Option<&Model> {
        self.models.iter().find(|m| m.role == role)
    }

    fn used_gb(&self, except: &str) -> f64 {
        self.models.iter().filter(|m| m.loaded && m.id != except).map(|m| m.gb).sum()
    }

    /// No rule: neither a budget nor a reading.
    fn unruled(&self) -> bool {
        self.budget_gb.is_none() && self.reading.strict_gb.is_none() && self.reading.macos_gb.is_none()
    }
}

/// Whether a load fits, the numbers that decided, and who leaves first.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    pub ok: bool,
    pub need_gb: f64,
    /// GB left for it once every idle model that may leave has left: the smaller of the budget's room
    /// and the reading's less the margin. When it does not fit, `need_gb > left_gb` (or it runs on the
    /// CPU and swap grows).
    pub left_gb: f64,
    /// Idlest first, only as many as it takes; empty when it does not fit.
    pub unload: Vec<String>,
    pub swap_growth_gb: Option<f64>,
}

/// How much swap grew within `samples` (the window's readings, oldest first, the last one now) when past
/// the stop threshold: the Mac is paging out now. Growth the engine itself caused is not counted (coordinator's
/// decision, 2026-12-11, rc.20 gate): the window starts `settle` (the facade's `pressure_settle`, 60 s) after
/// `own_change`, when the engine's last model
/// load or unload started or ended, from the first reading then; until then, and while `loading` (the engine loads a
/// model now), there is none. macOS keeps paging out for a few seconds after the router says a model is loaded (rc.20
/// gate: +0.99, +0.53, +0.44 and +0.19 GB within 2-6 s of «loaded»; Qwen4 reloaded with its projector at 96K on the
/// +0.53), so those seconds are the load's.
pub fn swap_growth(samples: &[(Instant, f64)], own_change: Option<Instant>, settle: Duration, loading: bool) -> Option<f64> {
    if loading {
        return None;
    }
    let (now, used) = *samples.last()?;
    let from = own_change.map(|c| c + settle);
    if from.is_some_and(|f| now < f) {
        return None;
    }
    let low = samples.iter().filter(|(t, _)| from.is_none_or(|f| *t >= f)).map(|(_, u)| *u).fold(f64::INFINITY, f64::min);
    Some(used - low).filter(|g| *g > SWAP_GROWTH_GB)
}

/// Swap growth below this (GB) within the window is noise, not the Mac paging out.
pub const SWAP_GROWTH_GB: f64 = 0.5;

/// The one rule for a load of `need` GB for `want` (see the module's doc). The room is the larger of
/// the strict reading and macOS's own estimate while swap is steady, the strict reading while it grows:
/// growth caused earlier, by another app or the engine's own unloads, does not stop a load the strict
/// figure holds with the margin (final27v: «lo swap è cresciuto di 0,9 GB … macOS ne ha liberi 36,4»,
/// and a job waited for Heavy's 34.0).
/// `explicit` (the person chose it) no longer changes the reading; it is kept for the callers.
pub fn fit(v: &View, want: &str, need: f64, explicit: bool, may_leave: impl Fn(&Model) -> bool) -> Fit {
    let growth = v.reading.swap_growth_gb;
    // macOS's own figure counts while swap is steady, for every load (final27r: the strict reading said
    // 3.8 GB with `memory_pressure` at 53 % free and swap still, and Heavy waited).
    let _ = explicit;
    let room = v.reading.room();
    let used = v.used_gb(want);
    let mut leaving: Vec<&Model> = v.models.iter().filter(|m| m.loaded && !m.busy && m.id != want && may_leave(m)).collect();
    leaving.sort_by(|a, b| a.kept.cmp(&b.kept).then(a.gb.total_cmp(&b.gb)).then(a.last_used.cmp(&b.last_used)));
    // Nothing to load on the GPU (a CPU model) fits while swap is steady; while swap grows its own size
    // must fit the strict figure with the margin, without anything leaving for it. While swap grows a
    // load needs the strict reading: what leaves goes to the apps paging out.
    let cpu = if need <= EPS { v.model(want).map_or(0.0, |m| m.cpu_gb) } else { 0.0 };
    let margin = load_margin_gb(growth);
    let by_room = |freed: f64| match room {
        Some(a) => need + margin <= a + freed + EPS || (growth.is_none() && need <= freed + EPS),
        None => growth.is_none(),
    };
    let fits_with = |freed: f64| {
        if need <= EPS {
            return growth.is_none() || room.is_some_and(|a| cpu + margin <= a + EPS);
        }
        by_room(freed) && v.budget_gb.is_none_or(|b| used - freed + need <= b + EPS)
    };
    let mut freed = 0.0;
    let mut unload = Vec::new();
    for m in &leaving {
        if fits_with(freed) {
            break;
        }
        freed += m.gb;
        unload.push(m.id.clone());
    }
    let ok = fits_with(freed);
    let all: f64 = leaving.iter().map(|m| m.gb).sum();
    if need <= EPS {
        return Fit { ok, need_gb: cpu, left_gb: room.map_or(cpu, |a| (a - margin).max(0.0)), unload: Vec::new(), swap_growth_gb: growth };
    }
    let left = [v.budget_gb.map(|b| b - used + all), room.map(|a| a + all - margin)].into_iter().flatten().fold(f64::INFINITY, f64::min);
    Fit { ok, need_gb: need, left_gb: if left.is_finite() { left.max(0.0) } else { need }, unload: if ok { unload } else { Vec::new() }, swap_growth_gb: growth }
}

/// GB a load asks to be free beyond its cost: [`LOAD_HEADROOM_GB`] while swap is steady; while it grows
/// the planning margin ([`AVAILABLE_MARGIN_GB`]), as before 2026-11-29. The strict figure is floored at
/// 0 once apps are past the RAM, so what idle models free first goes back to them: with the smaller
/// figure the memory simulator loaded Medium in place of a two-slot Heavy while swap grew 12 GB, 14.8 GB
/// free once Heavy left (invariant 1).
pub fn load_margin_gb(swap_growth_gb: Option<f64>) -> f64 {
    if swap_growth_gb.is_some() { AVAILABLE_MARGIN_GB } else { LOAD_HEADROOM_GB }
}

/// Heavy's slots for a load now, at most `cap`: as many as fit in `available_gb` (the settled strict
/// figure) beside `pending_gb` and the margin, and one while swap grows. final27v: Heavy loaded with two
/// slots a minute after swap grew 0.9 GB, and ran a job for 11 minutes under held pressure.
pub fn heavy_slots(cap: u32, available_gb: f64, pending_gb: f64, swap_growth_gb: Option<f64>) -> u32 {
    heavy_slots_for(|n| crate::catalog::memory_gb(Role::Heavy, n), cap, available_gb, pending_gb, swap_growth_gb)
}

/// [`heavy_slots`] for a Heavy of `gb_at(slots)` GB (its own file's size, [`crate::catalog::entry_memory_gb`]).
pub fn heavy_slots_for(gb_at: impl Fn(u32) -> f64, cap: u32, available_gb: f64, pending_gb: f64, swap_growth_gb: Option<f64>) -> u32 {
    heavy_slots_sized(gb_at, if swap_growth_gb.is_some() { 1 } else { cap }, available_gb, pending_gb)
}

/// Why a model does not answer itself: the numbers of its [`Fit`].
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub asked: Role,
    pub need_gb: f64,
    pub left_gb: f64,
    pub swap_growth_gb: Option<f64>,
    /// A resident: it loads by itself later ([`Policy::tick`]).
    pub resident: bool,
    /// It has waited longer than [`Policy::wait_max`]: the note no longer says it waits.
    pub waited_long: bool,
    /// The model's name a person reads: with it, a resident chat level's wait is told with the model,
    /// what it waits for and what the person can do ([`Note::why`]).
    pub model: Option<String>,
    /// The smallest window it was tried at when smaller than its planned one: `need_gb` is its cost there.
    pub min_ctx: Option<u32>,
}

/// A window as a person reads it: 131072 is «128K».
pub fn window_label(ctx: u32) -> String {
    format!("{}K", ctx / 1024)
}

impl Note {
    fn of(asked: &Model, f: &Fit, resident: bool, waited_long: bool, min_ctx: Option<u32>) -> Note {
        let model = Some(asked.name.clone()).filter(|n| !n.is_empty());
        Note { asked: asked.role, need_gb: f.need_gb, left_gb: f.left_gb, swap_growth_gb: f.swap_growth_gb, resident, waited_long, model, min_ctx }
    }

    fn wait(&self) -> Wait {
        let margin = load_margin_gb(self.swap_growth_gb);
        Wait { need_gb: self.need_gb + margin, available_gb: self.left_gb + margin, swap_growth_gb: self.swap_growth_gb }
    }

    /// A chat level the person uses, named (the planned one or one chosen outside the plan), that fits at
    /// none of its windows, Light gone: the load is refused, with the model, the GB missing at its smallest
    /// window, and what the person can do (coordinator, 2026-12-11: never swap, never wait; live use
    /// 2026-11-29: Arc Light answered for ten minutes with only the numbers). «Left» is what the budget or
    /// macOS leaves, whichever is smaller. While swap grows (the strict figure alone decides) the sentence
    /// says so, and promises no wait either.
    fn waits_for_memory(&self) -> Option<String> {
        let model = self.model.as_ref().filter(|_| self.asked.chat())?;
        let w = self.wait();
        let (need, free) = crate::plan::need_and_free(w.need_gb, w.available_gb);
        let missing = crate::plan::shown_gb((((w.need_gb - w.available_gb) * 10.0).ceil() / 10.0).max(0.1), 1);
        if let Some(g) = self.swap_growth_gb {
            return Some(trf!("{} non carica {}: lo swap sta crescendo (+{} GB nell'ultimo minuto) e mancano {} GB (ne servono {} liberi, ne restano {}). Chiudi un'app o scegli un modello più leggero", self.asked.label(), model, crate::plan::shown_gb(g, 1), missing, need, free));
        }
        Some(match self.min_ctx {
            Some(ctx) => trf!("{} non carica {}: anche alla finestra più piccola ({}) mancano {} GB (ne servono {} liberi, ne restano {}). Chiudi un'app o scegli un modello più leggero", self.asked.label(), model, window_label(ctx), missing, need, free),
            None => trf!("{} non carica {}: mancano {} GB (ne servono {} liberi, ne restano {}). Chiudi un'app o scegli un modello più leggero", self.asked.label(), model, missing, need, free),
        })
    }

    /// The same sentence for the chat's note (`by` answers) and engine.log, or for a refusal (`None`).
    pub fn why(&self, budget_gb: f64) -> String {
        if let Some(text) = self.waits_for_memory() {
            return text;
        }
        let p = Plan { budget_gb, resident: Vec::new() };
        if self.resident && !self.waited_long {
            return p.wait_why(self.asked, &self.wait());
        }
        let w = self.wait();
        match (self.resident, self.swap_growth_gb) {
            (true, None) => {
                let (need, free) = crate::plan::need_and_free(w.need_gb, w.available_gb);
                trf!("{} non entra in memoria con quello che il Mac ha aperto adesso (servono {} GB compreso il margine, macOS ne ha liberi {})", self.asked.label(), need, free)
            }
            (true, Some(_)) => p.wait_why(self.asked, &w),
            (false, Some(g)) => {
                let name = if self.asked.chat() { self.asked.label().to_string() } else { trf!("Il modello {}", self.asked.label()) };
                let (need, left) = crate::plan::need_and_free(self.need_gb, self.left_gb);
                trf!("{} non entra adesso in memoria: lo swap è cresciuto di {} GB di recente (servono {} GB, ne restano {})", name, crate::plan::shown_gb(g, 1), need, left)
            }
            (false, None) => p.why(self.asked, self.need_gb, self.left_gb),
        }
    }

    /// [`Note::why`] for engine.log: English in either language (final28b: the Italian note in a log
    /// whose other lines are English).
    pub fn log_line(&self, budget_gb: f64) -> String {
        earendel_i18n::in_english(|| self.why(budget_gb))
    }

    /// The note that opens an answer given by `by`.
    pub fn text(&self, budget_gb: f64, by: Role) -> String {
        if let Some(text) = self.waits_for_memory() {
            return trf!("_{}. Rispondo con {}._\n\n", text, by.label());
        }
        let tail = if self.resident && self.waited_long { tr(" finché non si libera memoria") } else { "" };
        trf!("_{}: rispondo con {}{}._\n\n", self.why(budget_gb), by.label(), tail)
    }

    /// The reason of a refusal (no model can answer).
    pub fn refusal(&self, budget_gb: f64) -> String {
        // A chat level the person chose that does not fit at any window: the GB missing and what to do, no wait
        // promised (coordinator, 2026-12-11).
        if let Some(text) = self.waits_for_memory().filter(|_| !self.resident || self.swap_growth_gb.is_some()) {
            return format!("{text}.");
        }
        if self.resident {
            trf!("{}. Non lo carico per non mandare il Mac in swap: si carica da solo appena c'è spazio.", self.why(budget_gb))
        } else {
            trf!("{}. Non lo carico per non mandare il Mac in swap: aspetto che un modello non residente lasci la memoria. Riprova tra qualche minuto.", self.why(budget_gb))
        }
    }
}

/// A model loaded at a smaller window than its planned one ([`Policy::window`]), and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub role: Role,
    pub name: String,
    /// The window it loads at, and its GB there.
    pub ctx: u32,
    pub gb: f64,
    pub planned_ctx: u32,
    /// GB free the planned window needed (its cost and [`LOAD_HEADROOM_GB`]), and GB free then.
    pub planned_need_gb: f64,
    pub free_gb: f64,
    /// Smaller only because swap was growing: the planned window fit the same reading without the guard's
    /// margin. Such a window grows back once swap is steady and the model idle ([`Policy::widen`]).
    pub guard: bool,
}

impl Window {
    /// The sentence that opens the first answer given at this window; at its planned window, the sentence
    /// that says it works at it again.
    pub fn note(&self) -> String {
        if self.ctx >= self.planned_ctx {
            return trf!("_{} lavora di nuovo con {} alla finestra di {}: lo swap si è fermato._\n\n", self.role.label(), self.name, window_label(self.ctx));
        }
        let (need, free) = crate::plan::need_and_free(self.planned_need_gb, self.free_gb);
        trf!("_{} lavora con {} a una finestra di {} invece di {}, perché macOS ha {} GB liberi e per {} ne servono {}._\n\n", self.role.label(), self.name, window_label(self.ctx), window_label(self.planned_ctx), free, window_label(self.planned_ctx), need)
    }
}

/// [`fit`] at `want`'s planned cost plus `extra`, else at its largest smaller measured window of at
/// least [`JOB_MIN_CTX`] that fits (never a guessed one between two). Returns the fit that decided and
/// the window it loads at (`None`: the planned one). When none fits, the fit at the smallest window: what
/// the model waits for.
fn fit_window(v: &View, want: &Model, extra: f64, may_leave: impl Fn(&Model) -> bool) -> (Fit, Option<Window>) {
    let planned = fit(v, &want.id, want.gb + extra, false, &may_leave);
    if planned.ok {
        return (planned, None);
    }
    let mut last = None;
    for &(ctx, gb) in want.windows.iter().filter(|(ctx, gb)| *ctx >= JOB_MIN_CTX && *ctx < want.ctx && *gb < want.gb) {
        let f = fit(v, &want.id, gb + extra, false, &may_leave);
        if f.ok {
            // The same reading without the guard (swap steady): would the planned window have fit?
            let guard = v.reading.swap_growth_gb.is_some() && {
                let steady = View { reading: Reading { swap_growth_gb: None, ..v.reading }, ..v.clone() };
                fit(&steady, &want.id, want.gb + extra, false, &may_leave).ok
            };
            let w = Window { role: want.role, name: want.name.clone(), ctx, gb, planned_ctx: want.ctx, planned_need_gb: planned.need_gb + load_margin_gb(planned.swap_growth_gb), free_gb: planned.left_gb + load_margin_gb(planned.swap_growth_gb), guard };
            return (f, Some(w));
        }
        last = Some(f);
    }
    (last.unwrap_or(planned), None)
}

/// The smallest window [`fit_window`] tries for `want`, when smaller than its planned one.
fn min_window(want: &Model) -> Option<u32> {
    want.windows.iter().filter(|(ctx, gb)| *ctx >= JOB_MIN_CTX && *ctx < want.ctx && *gb < want.gb).map(|(ctx, _)| *ctx).min()
}

/// What [`Policy::rewindow`] chose from its reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rewindow {
    /// The planned window fits.
    Planned,
    /// Only a smaller measured window fits.
    Smaller,
    /// No measured window fits: the window chosen before stands.
    Kept,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// Answer with `id` (the asked model, or a stand-in when `note` says why) once `unload` left.
    /// `note` is `None` for Light's requests while it yields to Heavy: they go as they are.
    Use { id: String, unload: Vec<String>, note: Option<Note> },
    /// No model can answer without swap.
    Refuse(Note),
    /// A preload of a resident that does not fit now: it loads by itself later.
    Defer(Option<Note>),
}

/// What [`Policy::tick`] does: at most one model a tick.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Load `id` once `unload` (an idle Light yielding to Heavy) left.
    Load { id: String, unload: Vec<String> },
}

/// The decisions that depend on time: Light yielding to Heavy, residents waiting.
#[derive(Debug, Clone)]
pub struct Policy {
    pub wait_max: Duration,
    pub light_return_after: Duration,
    yields_since: Option<Instant>,
    waiting: HashMap<String, Instant>,
    told_long: HashSet<String>,
    /// Lines for engine.log, taken by the caller ([`Policy::take_log`]).
    log: Vec<String>,
    /// One model in memory ([`crate::plan::MemoryMode`]): Light yields for good.
    one_model: bool,
    /// One model in memory: the level loaded in place of the planned one while that one does not fit
    /// (or is not on disk yet), which gives its place back once it fits ([`Policy::tick`]). `None` once
    /// the person chooses the level loaded.
    standing_in: Option<String>,
    /// Models whose last load was decided at a smaller window than their planned one ([`Policy::window`]).
    windows: HashMap<String, Window>,
}

impl Policy {
    pub fn new(light_return_after: Duration) -> Policy {
        Policy::with_mode(light_return_after, false)
    }

    /// [`Policy::new`]; with `one_model` Light never loads for the classifier and never comes back
    /// beside the working level: its requests go to the level loaded in its place.
    pub fn with_mode(light_return_after: Duration, one_model: bool) -> Policy {
        Policy { wait_max: WAIT_MAX, light_return_after, yields_since: None, waiting: HashMap::new(), told_long: HashSet::new(), log: Vec::new(), one_model, standing_in: None, windows: HashMap::new() }
    }

    /// Whether Light has yielded its room to Heavy: its requests go to Heavy.
    pub fn light_yields(&self) -> bool {
        self.one_model || self.yields_since.is_some()
    }

    /// The level loaded in place of the planned one ([`Policy::tick`]), if any.
    pub fn standing_in(&self) -> Option<&str> {
        self.standing_in.as_deref()
    }

    /// The smaller window `id`'s last load was decided at; `None` when it loads at its planned one. The
    /// facade applies it before the load and never under a loaded model: the window goes back to the
    /// planned one at the next load that fits it.
    pub fn window(&self, id: &str) -> Option<&Window> {
        self.windows.get(id)
    }

    /// The larger window `id` would load at now, when its smaller one came from the swap guard alone
    /// ([`Window::guard`]), it is loaded and idle, and swap is steady in `v`: the planned window when it fits
    /// with `id`'s own memory leaving, else the largest measured one larger than now. `None`: nothing to do.
    /// The caller unloads it (never under a job) and the next load decides with the reading of then.
    pub fn widen(&self, v: &View, id: &str) -> Option<u32> {
        let w = self.windows.get(id).filter(|w| w.guard)?;
        let m = v.model(id).filter(|m| m.loaded && !m.busy)?;
        if v.reading.swap_growth_gb.is_some() {
            return None;
        }
        // The trial: `id` not loaded, its memory now (at the smaller window) as a loaded model that leaves for it.
        let now_id = format!("{id}#loaded-now");
        let mut trial = v.clone();
        trial.models.retain(|x| x.id != id);
        trial.models.push(Model { id: now_id.clone(), gb: w.gb, busy: false, ..m.clone() });
        let want = Model { loaded: false, ..m.clone() };
        trial.models.push(want.clone());
        let (f, window) = fit_window(&trial, &want, self.light_pending(&trial, &want), |x: &Model| x.id == now_id);
        let ctx = window.map_or(want.ctx, |n| n.ctx);
        (f.ok && ctx > w.ctx).then_some(ctx)
    }

    /// Records the window a load of `id` was decided at, with a line for engine.log when it is smaller.
    fn loads_at(&mut self, id: &str, w: Option<Window>) {
        match w {
            Some(w) => {
                self.log.push(format!(
                    "{id} loads at {} instead of {}: {:.1} GB free, {} needs {:.1} (the load figure included), {} needs {:.1}",
                    window_label(w.ctx), window_label(w.planned_ctx), w.free_gb, window_label(w.planned_ctx), w.planned_need_gb, window_label(w.ctx), w.gb + LOAD_HEADROOM_GB
                ));
                self.windows.insert(id.to_string(), w);
            }
            None => {
                self.windows.remove(id);
            }
        }
    }

    /// Option A (Giuseppe, 2026-12-09, bug 060): a load that sent `left` away chooses its window again once
    /// they left, from `v`, a fresh reading taken `waited_s` seconds after they left: the planned window whenever
    /// it fits, else the largest measured one that does. The rc.18 gate decided before Qwen4 left, from 0.0 GB
    /// read with Qwen4 still loaded and swap growing, and Inkling loaded at 128K for the whole job. When not even
    /// the smallest window fits the fresh reading, the window chosen before they left stands (that choice counted
    /// their memory as freed); engine.log says which, with the real numbers.
    pub fn rewindow(&mut self, v: &View, id: &str, left: &[String], waited_s: f64) -> Rewindow {
        let Some(want) = v.model(id).filter(|m| !m.loaded).cloned() else { return Rewindow::Planned };
        let extra = self.light_pending(v, &want);
        let planned = fit(v, id, want.gb + extra, false, |_: &Model| false);
        let margin = load_margin_gb(planned.swap_growth_gb);
        let read = |g: Option<f64>| g.map_or("?".to_string(), |g| format!("{g:.1}"));
        let swap = v.reading.swap_growth_gb.map_or(String::new(), |g| format!(", swap grew {g:.1} GB in the last minute"));
        let gone = left.join(", ");
        let fresh = format!(
            "{id} after {gone} left, read {waited_s:.1} s later: {} GB read, {} by macOS{swap}; {} needs {:.1} with {:.1} free",
            read(v.reading.strict_gb), read(v.reading.macos_gb), window_label(want.ctx), planned.need_gb + margin, planned.left_gb + margin
        );
        let before = self.windows.get(id).map(|w| w.ctx);
        let (f, window) = fit_window(v, &want, extra, |_: &Model| false);
        if !f.ok {
            let kept = window_label(before.unwrap_or(want.ctx));
            self.log.push(format!(
                "{fresh}: no measured window fits this reading, so it keeps the window chosen before {gone} left, which counted their memory as freed: it loads at {kept}"
            ));
            return Rewindow::Kept;
        }
        let outcome = if window.is_some() { Rewindow::Smaller } else { Rewindow::Planned };
        let at = window_label(window.as_ref().map_or(want.ctx, |w| w.ctx));
        let why = if outcome == Rewindow::Smaller { ", the largest measured window that fits" } else { "" };
        self.log.push(format!("{fresh}: it loads at {at}{why}"));
        self.loads_at(id, window);
        outcome
    }

    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Heavy first at a start (final27h): Light not loaded yet, Heavy kept and not loaded, and the two do not fit
    /// together while Heavy fits alone: Light yields before it loads, so it is not loaded to be sent
    /// away a moment later.
    fn heavy_first_at_start(&self, v: &View, tick: bool) -> bool {
        let (Some(l), Some(h)) = (v.role(Role::Light), kept_level(v)) else { return false };
        if l.loaded || h.loaded || !h.resident || !h.kept || v.light_held || v.reading.swap_growth_gb.is_some() {
            return false;
        }
        let rule = self.leaves_for(v, h, false);
        let leaves = |m: &Model| !tick && rule(m);
        !fit(v, &h.id, h.gb + l.gb, false, leaves).ok && fit(v, &h.id, h.gb, false, leaves).ok
    }

    /// Who may leave for `want` on a request: idle models outside the plan (a big kept one only for a
    /// larger model or the person's choice); with the person's choice, idle residents but Light; and
    /// Light for Heavy while it yields. `v` is the view `want` is asked in.
    fn leaves_for<'a>(&self, v: &View, want: &'a Model, explicit: bool) -> impl Fn(&Model) -> bool + 'a {
        let yields = self.light_yields();
        let one = self.one_model;
        // While swap grows the strict figure is floored at 0: what Light frees goes to the apps paging
        // out, so Light does not leave for the person's choice then (the memory simulator: Medium loaded
        // in place of Light and Heavy with swap growing 12 GB and 25.9 GB free by the strict figure).
        let steady = v.reading.swap_growth_gb.is_none();
        move |m: &Model| {
            // One model in memory: the level asked replaces an idle level, resident or kept (2026-11-24,
            // the trottola: Qwen3.6 35B answered turns 1-8 of a job that named Qwen3.8 27B).
            if one && want.role.chat() && m.role.chat() {
                return true;
            }
            // The working levels replace each other in «two» too: the level asked gets its model, the
            // idle previous one leaves (collaudo-app build 20: Medium, kept and larger, stayed loaded
            // and answered Heavy's job, which failed in 46 s).
            let working = |r: Role| matches!(r, Role::Medium | Role::Heavy);
            if working(want.role) && working(m.role) {
                return true;
            }
            if m.resident {
                // Light leaves first for a working level: the person's choice, or the level it yields to.
                (explicit && (m.role != Role::Light || (working(want.role) && steady))) || (yields && working(want.role) && m.role == Role::Light)
            } else {
                explicit || !m.kept || m.gb <= want.gb || m.gb < BIG_KEPT_GB
            }
        }
    }

    /// The idle models that leave so `id` loads now, for a caller that did not ask [`Policy::admit`]
    /// (the facade's `make_room`); empty when it does not fit: it loads beside them or not at all.
    pub fn room_for(&self, v: &View, id: &str, explicit: bool) -> Vec<String> {
        let Some(want) = v.model(id) else { return Vec::new() };
        if want.loaded || v.unruled() {
            return Vec::new();
        }
        let explicit = explicit && !want.resident;
        // At the window its load was decided at ([`Policy::window`]), so the same models leave.
        let gb = self.windows.get(id).map_or(want.gb, |w| w.gb);
        let rule = self.leaves_for(v, want, explicit);
        let others = fit(v, id, gb, explicit, |m: &Model| m.role != Role::Light && rule(m));
        if others.ok {
            return others.unload;
        }
        fit(v, id, gb, explicit, rule).unload
    }

    /// [`fit_window`] with Light the last to leave (founder, 2026-12-11): the planned window once the
    /// other idle models may leave, then with Light gone too, and only then a smaller measured window.
    /// `fit` sends the smaller models first, so without the first pass Light left for an explicit Medium
    /// even where Heavy's leaving alone made room (memory simulator, idle Mac).
    fn fit_light_last(&self, v: &View, want: &Model, explicit: bool) -> (Fit, Option<Window>) {
        let rule = self.leaves_for(v, want, explicit);
        let others = fit(v, &want.id, want.gb, false, |m: &Model| m.role != Role::Light && rule(m));
        if others.ok {
            return (others, None);
        }
        fit_window(v, want, 0.0, rule)
    }

    /// Light still to load beside `want`: it always stays beside Heavy unless a job holds it out or
    /// it yields.
    fn light_pending(&self, v: &View, want: &Model) -> f64 {
        match v.role(Role::Light) {
            Some(l) if want.role != Role::Light && want.resident && l.resident && !l.loaded && !v.light_held && !self.light_yields() => l.gb,
            _ => 0.0,
        }
    }

    /// A resident `want`, not loaded: it loads now (with who leaves), or it waits with the numbers.
    /// `tick`: no request asks for it, so nothing leaves for it but Light for Heavy.
    fn place(&mut self, v: &View, want: &Model, now: Instant, tick: bool) -> Result<Vec<String>, Note> {
        let rule = self.leaves_for(v, want, false);
        let leaves = |m: &Model| !tick && rule(m);
        let pending = self.light_pending(v, want);
        let f = fit(v, &want.id, want.gb + pending, false, leaves);
        if f.ok {
            if self.waiting.remove(&want.id).is_some() {
                self.log.push(format!("{} was waiting for memory: it loads now ({:.1} GB with the load figure, {:.1} GB left)", want.id, f.need_gb + load_margin_gb(f.swap_growth_gb), f.left_gb + load_margin_gb(f.swap_growth_gb)));
            }
            self.told_long.remove(&want.id);
            self.loads_at(&want.id, None);
            return Ok(f.unload);
        }
        // Light leaves first (final27h; founder, 2026-12-11): the working level does not fit beside Light
        // but fits once an idle Light yields, at its planned window, else at a smaller measured one: the
        // window steps down only after Light has left.
        if working(want.role) && f.swap_growth_gb.is_none() && !v.light_held {
            // On the reaper's turn nobody asked for `want`: a loaded Light stays, only one still to load
            // yields (the memory simulator: Heavy came back beside the person's Medium and sent Light away).
            if let Some(light) = v.role(Role::Light).filter(|l| !l.busy && ((l.loaded && !tick) || pending > 0.0)) {
                let light_leaves = |m: &Model| m.id == light.id || leaves(m);
                let alone = fit(v, &want.id, want.gb, false, light_leaves);
                let (alone, window) = if alone.ok { (alone, None) } else { fit_window(v, want, 0.0, light_leaves) };
                if alone.ok {
                    self.yields_since = Some(now);
                    self.waiting.remove(&want.id);
                    self.told_long.remove(&want.id);
                    let at = window.as_ref().map_or_else(String::new, |w| format!(" at {}", window_label(w.ctx)));
                    self.log.push(format!(
                        "roles swapped: {} stays resident{at} and {} yields its room ({:.1} GB with Light, {:.1} left; {:.1} GB alone); Light's requests go to {} until both fit",
                        want.id, light.id, f.need_gb, f.left_gb, window.as_ref().map_or(want.gb, |w| w.gb), want.id
                    ));
                    self.loads_at(&want.id, window);
                    return Ok(alone.unload);
                }
            }
        }
        // A smaller measured window that fits loads now, rather than wait (live use 2026-11-29).
        let (smallest, window) = fit_window(v, want, pending, leaves);
        if window.is_some() {
            self.waiting.remove(&want.id);
            self.told_long.remove(&want.id);
            self.loads_at(&want.id, window);
            return Ok(smallest.unload);
        }
        let since = *self.waiting.entry(want.id.clone()).or_insert(now);
        let long = now.duration_since(since) >= self.wait_max;
        if long && self.told_long.insert(want.id.clone()) {
            self.log.push(format!("{} has waited {:.0} min for memory: it stops waiting, the resident model answers until memory frees", want.id, self.wait_max.as_secs_f64() / 60.0));
        }
        Err(Note::of(want, &smallest, true, long, min_window(want)))
    }

    /// A chat model already loaded, else a resident one that fits now, answers for `asked` with `note`;
    /// else the request is refused.
    fn stand_in(&mut self, v: &View, asked: &Model, note: Note, now: Instant) -> Decision {
        if !asked.role.chat() {
            return Decision::Refuse(note);
        }
        // A job holds Light out: Heavy, its level (the host sends the person's Heavy chats to Light
        // during a job), is refused with the reason, never answered by another level (a job run by a
        // model it did not ask for fails without saying why).
        if v.light_held && asked.role == Role::Heavy {
            self.log.push(format!("{} not loaded for a job: refused with the reason, no other level answers it", asked.id));
            return Decision::Refuse(note);
        }
        let can = |m: &&Model| m.id != asked.id && m.role.chat();
        let order = [Role::Heavy, Role::Light, Role::Medium];
        if let Some(m) = order.iter().filter_map(|r| v.role(*r)).filter(can).find(|m| m.loaded) {
            return Decision::Use { id: m.id.clone(), unload: Vec::new(), note: Some(note) };
        }
        for role in [Role::Light, Role::Heavy] {
            let Some(m) = v.role(role).filter(can).filter(|m| m.resident && !(m.role == Role::Light && self.light_yields())) else { continue };
            let m = m.clone();
            let waiting = self.waiting.contains_key(&m.id);
            match self.place(v, &m, now, false) {
                Ok(unload) => return Decision::Use { id: m.id, unload, note: Some(note) },
                Err(_) if !waiting => {
                    self.waiting.remove(&m.id);
                }
                Err(_) => {}
            }
        }
        Decision::Refuse(note)
    }

    /// A request for `asked`: `explicit` when the person chose it (a chat naming a model outside the
    /// plan, a preload), `preload` for Ollama's empty request.
    pub fn admit(&mut self, v: &View, asked: &str, explicit: bool, preload: bool, now: Instant) -> Decision {
        self.admit_level(v, asked, false, explicit, preload, now)
    }

    /// [`Policy::admit`]; `chosen` when the request is the person's own chat on a level (not the
    /// classifier, not a preload). With one model in memory (2026-11-25, founder: the three levels are
    /// three models the person chooses, one at a time on 64 GB) a chosen Light takes the place of the
    /// idle level loaded, as Medium and Heavy do; the classifier's requests still go to the level
    /// loaded, and so do Light's while a job holds it out.
    pub fn admit_level(&mut self, v: &View, asked: &str, chosen: bool, explicit: bool, preload: bool, now: Instant) -> Decision {
        let mut d = self.decide(v, asked, chosen, explicit, preload, now);
        // Light sent away to make room yields: its requests go to the level loaded in its place, so they never
        // send that level away (invariant 3).
        if let (Decision::Use { unload, .. }, Some(l)) = (&d, v.role(Role::Light)) {
            if unload.contains(&l.id) && self.yields_since.is_none() {
                self.yields_since = Some(now);
                self.log.push(format!("{} leaves its room to {}: its requests go to the level loaded in its place until both fit", l.id, asked));
            }
        }
        // One model in memory: a chat level that loads sends every idle loaded level away, also when
        // there would be room beside it (one level at a time, whatever the Mac has free).
        if let (true, Decision::Use { id, unload, .. }) = (self.one_model, &mut d) {
            if v.model(id).is_some_and(|m| m.role.chat() && !m.loaded) {
                for m in v.models.iter().filter(|m| m.loaded && !m.busy && m.role.chat() && m.id != *id) {
                    if !unload.contains(&m.id) {
                        unload.push(m.id.clone());
                    }
                }
            }
        }
        // One model in memory: a level the person chose is theirs; a level that loads for anything
        // else in place of the planned one stands in for it until the planned one fits.
        if let (true, Decision::Use { id, .. }) = (self.one_model, &d) {
            if let Some(m) = v.model(id).filter(|m| m.role.chat()) {
                // The person's pick: their own chat, or an explicit preload of the level (Settings,
                // Verifica), which the classifier's calls never are.
                if (chosen || (explicit && preload)) && *id == asked {
                    if self.standing_in.take().is_some_and(|s| s == *id) {
                        self.log.push(format!("{id} chosen by the person: it no longer stands in for the planned level"));
                    }
                } else if !m.resident && !m.loaded {
                    self.standing_in = Some(id.clone());
                }
            }
        }
        d
    }

    /// One model in memory, the reaper's turn: the planned level takes a stand-in's place once it fits
    /// with the stand-in gone; with no level loaded and the planned one not fitting, the largest level
    /// on disk that fits now loads in its place (2026-11-26 00:43: Heavy did not fit, every request was
    /// refused with its numbers, and the setup stopped with no chat).
    fn stand_in_tick(&mut self, v: &View) -> Option<Action> {
        if self.standing_in.as_ref().is_some_and(|s| !v.model(s).is_some_and(|m| m.loaded)) {
            self.standing_in = None;
        }
        let planned = v.models.iter().find(|m| m.resident && m.kept && m.role.chat() && !m.loaded)?.clone();
        if let Some(s) = self.standing_in.clone() {
            // At its planned window, else at a smaller measured one that fits.
            let (f, window) = fit_window(v, &planned, 0.0, |m: &Model| m.id == s);
            if !f.ok {
                return None;
            }
            // `standing_in` stays until the stand-in is gone ([`Policy::tick`]'s first check): if
            // the caller drops this load, the swap is tried again at the next tick.
            self.waiting.remove(&planned.id);
            self.log.push(format!("{} fits now ({:.1} GB with the load figure, {:.1} left once {s} leaves): it takes the place of {s}, which stood in for it", planned.id, f.need_gb + load_margin_gb(f.swap_growth_gb), f.left_gb + load_margin_gb(f.swap_growth_gb)));
            self.loads_at(&planned.id, window);
            return Some(Action::Load { id: planned.id, unload: vec![s] });
        }
        if v.light_held || v.models.iter().any(|m| m.loaded && m.role.chat()) {
            return None;
        }
        // It fits, at its planned window or a smaller measured one: [`Policy::tick`] loads it.
        let (wanted, _) = fit_window(v, &planned, 0.0, |_: &Model| false);
        if wanted.ok {
            return None;
        }
        // A model loaded for a moment outside the plan (the images model after a photo) is in the
        // planned level's room: the level comes back when that leaves, by its keep_alive or at the
        // next chat. No other level loads beside it meanwhile, to be sent away a moment later.
        let visitor = |m: &Model| !m.role.chat() && !m.resident && !m.kept;
        if v.models.iter().any(|m| m.loaded && visitor(m)) && fit_window(v, &planned, 0.0, visitor).0.ok {
            return None;
        }
        let mut others: Vec<&Model> = v.models.iter().filter(|m| m.role.chat() && m.id != planned.id && !m.loaded && m.gb < planned.gb).collect();
        others.sort_by(|a, b| b.gb.total_cmp(&a.gb));
        let m = others.into_iter().find(|m| fit(v, &m.id, m.gb, false, |_: &Model| false).ok)?.clone();
        self.standing_in = Some(m.id.clone());
        self.log.push(format!(
            "{} stands in for {}: {} does not fit in the memory free now at any window ({:.1} GB with the load figure, {:.1} free); {} is the largest level that fits, and gives its place back once {} fits",
            m.id, planned.id, planned.id, wanted.need_gb + load_margin_gb(wanted.swap_growth_gb), wanted.left_gb + load_margin_gb(wanted.swap_growth_gb), m.id, planned.id
        ));
        // A stand-in loads at its own planned window: a smaller one of an earlier load is not kept.
        self.loads_at(&m.id, None);
        Some(Action::Load { id: m.id, unload: Vec::new() })
    }

    fn decide(&mut self, v: &View, asked: &str, chosen: bool, explicit: bool, preload: bool, now: Instant) -> Decision {
        let Some(m) = v.model(asked).cloned() else { return Decision::Use { id: asked.to_string(), unload: Vec::new(), note: None } };
        if m.loaded || v.unruled() {
            return Decision::Use { id: m.id, unload: Vec::new(), note: None };
        }
        // Light yielded its room: its requests (the classifier's among them) go as they are to the chat
        // model loaded in its place, Heavy or the person's Medium; reloading Light for them would send
        // that model away at the next answer (the simulator: Medium, Light, Heavy, Light, ...).
        if m.role == Role::Light && !self.light_yields() && self.heavy_first_at_start(v, false) {
            self.yields_since = Some(now);
            self.log.push(format!("{} yields its room before it loads: it does not fit beside Heavy, Heavy fits alone", m.id));
        }
        if m.role == Role::Light && self.light_yields() {
            if preload {
                return Decision::Defer(None);
            }
            if chosen && self.one_model && !v.light_held {
                let f = fit(v, &m.id, m.gb, true, self.leaves_for(v, &m, true));
                if f.ok {
                    self.log.push(format!("{} chosen by the person: it takes the place of the level loaded (one model in memory)", m.id));
                    self.loads_at(&m.id, None);
                    return Decision::Use { id: m.id, unload: f.unload, note: None };
                }
            }
            if let Some(h) = [Role::Heavy, Role::Medium].iter().filter_map(|r| v.role(*r)).find(|h| h.loaded) {
                return Decision::Use { id: h.id.clone(), unload: Vec::new(), note: None };
            }
            // No chat model loaded in its place: the working level, when it fits, rather than Light sent away later.
            if let Some(h) = kept_level(v).cloned() {
                if let Ok(unload) = self.place(v, &h, now, false) {
                    return Decision::Use { id: h.id, unload, note: None };
                }
                // One model in memory: Light never loads, not even while Heavy waits for memory (collaudo-app
                // build 8: the classifier loaded Light at the start). Its request is Heavy's, with Heavy's
                // numbers when it is refused.
                if self.one_model {
                    return self.admit(v, &h.id, false, false, now);
                }
                self.waiting.remove(&h.id);
            }
        }
        if m.resident {
            return match self.place(v, &m, now, false) {
                Ok(unload) => {
                    if m.role == Role::Light && self.yields_since.take().is_some() {
                        self.log.push(format!("{} loads again for a request: no chat model is loaded in its place", m.id));
                    }
                    Decision::Use { id: m.id, unload, note: None }
                }
                Err(note) if preload => Decision::Defer(Some(note)),
                Err(note) if m.role == Role::Light && [Role::Heavy, Role::Medium].iter().filter_map(|r| v.role(*r)).any(|h| h.loaded) => {
                    // Light does not fit beside the loaded working level: it yields, its requests go to it.
                    let h = [Role::Heavy, Role::Medium].iter().filter_map(|r| v.role(*r)).find(|h| h.loaded).map(|h| h.id.clone()).unwrap_or_default();
                    self.yields_since = Some(now);
                    self.waiting.remove(&m.id);
                    self.log.push(format!("{} yields its room: {:.1} GB do not fit beside the loaded models ({:.1} left); {h} answers", m.id, note.need_gb, note.left_gb));
                    Decision::Use { id: h, unload: Vec::new(), note: None }
                }
                Err(note) => self.stand_in(v, &m, note, now),
            };
        }
        let explicit = explicit && m.role.chat() || preload;
        let (f, window) = self.fit_light_last(v, &m, explicit);
        if f.ok {
            self.loads_at(&m.id, window);
            return Decision::Use { id: m.id, unload: f.unload, note: None };
        }
        let note = Note::of(&m, &f, false, false, min_window(&m));
        if preload {
            return Decision::Refuse(note);
        }
        self.stand_in(v, &m, note, now)
    }

    /// The reaper's turn, when no request runs: Light back beside a loaded Heavy after it yielded for
    /// [`Policy::light_return_after`] and fits (with Heavy not loaded, Heavy loads first); else the first kept resident not loaded that fits,
    /// Light first. Nothing leaves for them but Light for Heavy (Heavy first).
    pub fn tick(&mut self, v: &View, now: Instant) -> Option<Action> {
        if v.models.iter().any(|m| m.busy) || v.unruled() {
            return None;
        }
        if self.one_model {
            if let Some(a) = self.stand_in_tick(v) {
                return Some(a);
            }
        }
        let light = v.role(Role::Light).cloned();
        if light.as_ref().is_some_and(|l| l.kept) && !self.light_yields() && self.heavy_first_at_start(v, true) {
            self.yields_since = Some(now);
            self.log.push("Light yields its room before it loads: it does not fit beside Heavy, Heavy fits alone".to_string());
        }
        if let (Some(since), Some(l)) = (self.yields_since, &light) {
            if l.loaded {
                self.yields_since = None;
            } else if !v.light_held && now.duration_since(since) >= self.light_return_after && [Role::Heavy, Role::Medium].iter().filter_map(|r| v.role(*r)).any(|h| h.loaded) {
                let f = fit(v, &l.id, l.gb, false, |_: &Model| false);
                if f.ok {
                    self.yields_since = None;
                    self.log.push(format!("{} back beside Heavy ({:.1} GB with the load figure fit in {:.1} left)", l.id, l.gb + load_margin_gb(f.swap_growth_gb), f.left_gb + load_margin_gb(f.swap_growth_gb)));
                    self.loads_at(&l.id, None);
                    return Some(Action::Load { id: l.id.clone(), unload: Vec::new() });
                }
            }
        }
        // Without a plan every kept model comes back the same way.
        let planned = v.models.iter().any(|m| m.resident);
        // One model in memory: the level the person chose stays alone; no other level comes back
        // beside it, whatever room there is (2026-11-25: one level at a time).
        let level_loaded = self.one_model && v.models.iter().any(|m| m.loaded && m.role.chat());
        let mut order: Vec<Model> = v.models.iter().filter(|m| m.kept && (m.resident || !planned) && !m.loaded).filter(|m| !(m.role == Role::Light && (v.light_held || self.light_yields()))).filter(|m| !(level_loaded && m.role.chat())).cloned().collect();
        order.sort_by_key(|m| m.role != Role::Light);
        for m in order {
            if let Ok(unload) = self.place(v, &m, now, true) {
                return Some(Action::Load { id: m.id, unload });
            }
        }
        None
    }

    /// Light still yields after a load of Light done by someone else: clear the state.
    pub fn loaded(&mut self, v: &View) {
        if v.role(Role::Light).is_some_and(|l| l.loaded) {
            self.yields_since = None;
        }
    }
}
