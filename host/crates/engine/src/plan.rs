//! The memory plan (docs/design/memory-plan.md): a budget for every model loaded at once (the Mac
//! less a reserve for macOS, Docker's VM, Open WebUI and the person's apps) and the models that
//! stay resident within it. A resident never unloads to make room for another model; a model
//! outside the set loads only when it fits beside them, or by an explicit preload. The idea comes
//! from DwarfStar (antirez/ds4: allocations checked against RAM less a fixed reserve, refused
//! rather than swapped); no code is taken from it.

use earendel_i18n::trf;
use crate::catalog::{entry_memory_gb, Entry, Role, AVAILABLE_MARGIN_GB, LOAD_HEADROOM_GB};

/// The reserve is at least this many GB: the least macOS, Docker and the apps hold (this Mac idle,
/// Docker on: 6.4-7.0 GB wired; output/classifica-modelli/RAPPORTO.md, «Regola della RAM»).
pub const RESERVE_FLOOR_GB: f64 = 8.0;
/// ...and at least this share of the Mac's memory: on 64 GiB 22.3 GB, a 46.4 GB budget, where Qwen4-35B-A3B
/// Q8_0 at 256K (41.38 GB) is the working model with the 5 GB margin (founder, 2026-12-05: «Alziamo i limiti»;
/// run there with no swap, docs/models/qwen4-m2/). Before: 34.5 % and 45.0 GB (founder, 2026-11-24,
/// `memory_reserve_gb` 23.719), and before that 40 % and 16 GB: 41.2. The one other plan this moves: 36 GiB
/// keeps the documents model loaded too.
pub const RESERVE_SHARE: f64 = 0.325;
/// GB a model needs beyond its Metal cost (weights, KV and compute of target and MTP head): the
/// measured gap between the Mac's wired memory and that cost on six loads at 256K, 0.3-1.5 GB
/// (RAPPORTO.md). Light and the level loaded together only when both fit with it.
pub const NEED_MARGIN_GB: f64 = 1.5;

/// GB kept for everything but the models on a Mac with `ram_gb`.
pub fn default_reserve_gb(ram_gb: f64) -> f64 {
    (ram_gb * RESERVE_SHARE).max(RESERVE_FLOOR_GB).min(ram_gb.max(0.0))
}

/// GB all loaded models may take together: the Mac's memory less `reserve_gb` (model-engine.json's
/// `memory_reserve_gb`; a missing or negative one is [`default_reserve_gb`]). Never negative.
pub fn budget_gb(memory_bytes: u64, reserve_gb: Option<f64>) -> f64 {
    let ram = memory_bytes as f64 / 1e9;
    let reserve = reserve_gb.filter(|r| r.is_finite() && *r >= 0.0).unwrap_or_else(|| default_reserve_gb(ram));
    (ram - reserve).max(0.0)
}

/// The Mac check before any download: whether Arc Light, the first model every start loads, fits
/// this Mac's budget at all. Not whether it fits now: that depends on the apps open.
#[derive(Debug, Clone, PartialEq)]
pub struct MacFit {
    pub fits: bool,
    /// GB Light needs ([`entry_memory_gb`], one slot).
    pub need_gb: f64,
    /// GB all models may take on this Mac ([`budget_gb`]).
    pub budget_gb: f64,
    /// The least memory (GB, 10^9) a Mac needs for Light to fit, with the same reserve rule.
    pub min_memory_gb: f64,
}

/// [`MacFit`] for a Mac with `memory_bytes` and model-engine.json's `memory_reserve_gb`; `None`
/// when `entries` has no Light.
pub fn mac_fits(memory_bytes: u64, reserve_gb: Option<f64>, entries: &[Entry]) -> Option<MacFit> {
    let light = entries.iter().find(|e| e.role == Role::Light && !e.embedding)?;
    let need_gb = entry_memory_gb(light, 1);
    let budget = budget_gb(memory_bytes, reserve_gb);
    let min_memory_gb = match reserve_gb.filter(|r| r.is_finite() && *r >= 0.0) {
        Some(reserve) => need_gb + reserve,
        // The least `ram` with ram - max(ram * share, floor) >= need.
        None => (need_gb + RESERVE_FLOOR_GB).max(need_gb / (1.0 - RESERVE_SHARE)),
    };
    Some(MacFit { fits: need_gb <= budget + 1e-9, need_gb, budget_gb: budget, min_memory_gb })
}

/// The memory sizes Apple silicon Macs are sold with, in GB (GiB): what "a Mac with at least N GB"
/// can name.
pub const MAC_MEMORY_GIB: [u32; 13] = [8, 16, 18, 24, 32, 36, 48, 64, 96, 128, 192, 256, 512];

/// What the Mac check before any download says (`earendel-engine fits`, mac-setup.sh check_memory).
#[derive(Debug, Clone, PartialEq)]
pub enum MacCheck {
    Fits,
    /// Light fits this Mac, but macOS has less free now than Light and what a load needs beside it
    /// ([`LOAD_HEADROOM_GB`]): it loads once apps are closed.
    Tight { need_gb: f64, available_gb: f64 },
    /// Light can never fit: the smallest Mac sold ([`MAC_MEMORY_GIB`]) whose budget, with the same
    /// reserve, holds it.
    Small { smallest_mac_gib: u32 },
}

/// [`MacCheck`] from [`mac_fits`], the same `reserve_gb` and macOS's free memory now (`None` when
/// unknown: nothing is warned).
pub fn mac_check(fit: &MacFit, reserve_gb: Option<f64>, available_gb: Option<f64>) -> MacCheck {
    if !fit.fits {
        let gib = |s: u32| u64::from(s) * 1024 * 1024 * 1024;
        let smallest = MAC_MEMORY_GIB.iter().copied().find(|s| budget_gb(gib(*s), reserve_gb) + 1e-9 >= fit.need_gb);
        // Past the largest Mac sold: the least memory the rule gives, rounded up.
        let smallest_mac_gib = smallest.unwrap_or_else(|| (fit.min_memory_gb * 1e9 / 1_073_741_824.0).ceil() as u32);
        return MacCheck::Small { smallest_mac_gib };
    }
    let need_gb = fit.need_gb + LOAD_HEADROOM_GB;
    match available_gb {
        Some(available_gb) if available_gb < need_gb => MacCheck::Tight { need_gb, available_gb },
        _ => MacCheck::Fits,
    }
}

/// Why a resident waits to load: GB it needs (with Light still to load and the margin), GB macOS has
/// free beside the loaded models, and how much swap grew in the recent window when that stops it.
#[derive(Debug, Clone, PartialEq)]
pub struct Wait {
    pub need_gb: f64,
    pub available_gb: f64,
    pub swap_growth_gb: Option<f64>,
}

/// A model kept loaded by the plan.
#[derive(Debug, Clone, PartialEq)]
pub struct Resident {
    /// The router id ([`Entry::router_id`]).
    pub id: String,
    pub role: Role,
    pub slots: u32,
    pub gb: f64,
}

/// How many models stay in memory (`memory_mode` in model-engine.json; output/memoria-modelli,
/// 2026-11-23). Two: Light (the classifier) beside the level that works, each in Q4 on 64 GB. One:
/// only the level that works, with the whole budget, so a lighter compression fits at 256K (Inkling
/// 2 Mini Q8_0, 38.82 GB, passed 7 of 8 one-shot Arc Bench tasks where IQ4_NL passed 4); the classifier
/// is that model, without thinking, after the fixed rules. Auto (the default since 2026-11-25): one
/// when Light does not fit beside the level that works, each with [`NEED_MARGIN_GB`], or no level but
/// Light works; two otherwise (2026-11-29: 64 GB with Inkling 2 Mini: one; 48 GB with Gemma 4 12B and
/// 96-128 GB: two).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryMode {
    Two,
    One,
    Auto,
}

impl MemoryMode {
    pub fn parse(s: &str) -> Option<MemoryMode> {
        match s {
            "two" => Some(MemoryMode::Two),
            "one" => Some(MemoryMode::One),
            "auto" => Some(MemoryMode::Auto),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            MemoryMode::Two => "two",
            MemoryMode::One => "one",
            MemoryMode::Auto => "auto",
        }
    }

    /// Whether only the working level stays in memory with `entries` (their measured memory at one
    /// slot) and `budget_gb`.
    pub fn one_model(self, budget_gb: f64, entries: &[Entry]) -> bool {
        match self {
            MemoryMode::Two => false,
            MemoryMode::One => true,
            MemoryMode::Auto => {
                // Beside the level that works ([`Plan::with_mode`]'s rule), not the largest level: a level
                // that cannot work on this Mac never loads, so it must not keep Light out (founder,
                // 2026-11-29: if two fit, two run; 48 GB, Gemma 4 12B with Gemma 4 E4B beside it).
                let gb = |r: Role| entries.iter().find(|e| e.role == r && !e.embedding).map(|e| entry_memory_gb(e, 1) + NEED_MARGIN_GB).unwrap_or(0.0);
                let works = |r: Role| entries.iter().find(|e| e.role == r && !e.embedding).is_some_and(|e| entry_memory_gb(e, 1) + AVAILABLE_MARGIN_GB <= budget_gb + 1e-9);
                let working = [Role::Heavy, Role::Medium].into_iter().find(|r| works(*r));
                // No level works here (16, 24 GB): Light is the working level, alone.
                working.is_none_or(|r| gb(Role::Light) + gb(r) > budget_gb + 1e-9)
            }
        }
    }
}

/// The order the engine downloads the models in the background (names): Light first (the chat
/// starts on it), then the level the plan keeps for work, then the documents and images models, and
/// another level only where the plan keeps it loaded. A model larger than the budget alone is never
/// downloaded by itself: it could never load on this Mac (2026-11-26: a 32 GB Mac downloaded Heavy's
/// 40 GB first). A level the plan does not use is downloaded when the person chooses it (2026-11-28: a
/// 64 GB Mac, working on Medium, downloaded Heavy's 42 GB at its first start; 2026-11-29: with Heavy
/// Inkling 2 Mini working on 64 GB, Medium's 27.3 GB would have come too).
pub fn download_order(budget_gb: f64, entries: &[Entry], one_model: bool) -> Vec<String> {
    let plan = Plan::with_mode(budget_gb, entries, one_model);
    let working = plan.working_level();
    let mut roles = vec![Role::Light];
    roles.extend(working.filter(|r| *r != Role::Light));
    roles.extend([Role::Embedding, Role::Vision]);
    roles.extend([Role::Heavy, Role::Medium].into_iter().filter(|r| plan.resident.iter().any(|m| m.role == *r)));
    let mut out: Vec<String> = Vec::new();
    for r in roles {
        if let Some(e) = entries.iter().find(|e| e.role == r && entry_memory_gb(e, 1) <= budget_gb + 1e-9) {
            if !out.contains(&e.name) {
                out.push(e.name.clone());
            }
        }
    }
    out
}

/// `v` GB with `decimals`, the decimal comma in Italian.
pub(crate) fn shown_gb(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if earendel_i18n::english() { s } else { s.replace('.', ",") }
}

/// The GB a load needs and the GB free, as a note prints them: one decimal, more when one decimal would
/// show a refusal as two equal numbers (live test 2026-11-29: «needs 43.8 GB …, macOS has 43.8 free» for
/// 43.82 and 43.78).
pub(crate) fn need_and_free(need_gb: f64, free_gb: f64) -> (String, String) {
    let mut decimals = 1;
    while decimals < 3 && need_gb > free_gb && shown_gb(need_gb, decimals) == shown_gb(free_gb, decimals) {
        decimals += 1;
    }
    (shown_gb(need_gb, decimals), shown_gb(free_gb, decimals))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub budget_gb: f64,
    pub resident: Vec<Resident>,
}

impl Plan {
    /// Residents in this order while they fit: Light with one slot (every chat message and every
    /// routing call uses it), Heavy with the most slots up to its cap, the documents model.
    pub fn new(budget_gb: f64, entries: &[Entry]) -> Plan {
        Plan::with_mode(budget_gb, entries, false)
    }

    /// [`Plan::new`]; with `one_model` Light is left out ([`MemoryMode`]). With two, Medium stays too
    /// when it fits after the documents model (a Mac with more memory: the levels that fit stay loaded
    /// together, 2026-11-25).
    pub fn with_mode(budget_gb: f64, entries: &[Entry], one_model: bool) -> Plan {
        let mut plan = Plan { budget_gb, resident: Vec::new() };
        // One model: the level that works is the largest whose cost and the margin every load needs
        // beside the apps ([`AVAILABLE_MARGIN_GB`]) fit the budget, Light when none does (16 GB).
        // Founder, 2026-11-26 15:40: no Q4; on 64 GB the app works on Medium (32.67 + 5 in 45.0), Heavy
        // (42.11 + 5 = 47.1) is for Macs with more memory or the person's pick: a planned Heavy needed
        // 45.2 GB free with ordinary apps open and macOS had 44.7, so it never loaded.
        let level = |r: Role| entries.iter().find(|e| e.role == r && !e.embedding).is_some_and(|e| entry_memory_gb(e, 1) + AVAILABLE_MARGIN_GB <= budget_gb + 1e-9);
        let working = [Role::Heavy, Role::Medium, Role::Light].into_iter().find(|r| level(*r)).unwrap_or(Role::Light);
        let one = [working, Role::Embedding];
        let roles: &[Role] = if one_model {
            &one
        } else if working == Role::Medium {
            // At 36 GiB, reserving documents first displaces the working 12B model.
            &[Role::Light, Role::Medium, Role::Embedding]
        } else {
            &[Role::Light, Role::Heavy, Role::Embedding, Role::Medium]
        };
        for &role in roles {
            let Some(e) = entries.iter().find(|e| e.role == role) else { continue };
            let room = budget_gb - plan.resident_gb();
            // Medium joins only with room for its margin beside the others: never into swap.
            let on_gpu = plan.resident.iter().filter(|r| r.role != Role::Embedding).count() as f64;
            let room = if role == Role::Medium { room - NEED_MARGIN_GB * (on_gpu + 1.0) } else { room };
            let cap = if role == Role::Heavy { e.slots.max(1) } else { 1 };
            if let Some(slots) = (1..=cap).rev().find(|n| entry_memory_gb(e, *n) <= room + 1e-9) {
                plan.resident.push(Resident { id: e.router_id(), role, slots, gb: entry_memory_gb(e, slots) });
            }
        }
        plan
    }

    /// The chat level the plan keeps for work: Heavy when it fits, else the largest that does.
    pub fn working_level(&self) -> Option<Role> {
        [Role::Heavy, Role::Medium, Role::Light].into_iter().find(|r| self.resident.iter().any(|m| m.role == *r))
    }

    pub fn resident_gb(&self) -> f64 {
        self.resident.iter().map(|r| r.gb).sum()
    }

    pub fn is_resident(&self, id: &str) -> bool {
        self.resident.iter().any(|r| r.id == id)
    }

    /// The slots the plan gives `role`; `None` when it is not resident.
    pub fn slots_for(&self, role: Role) -> Option<u32> {
        self.resident.iter().find(|r| r.role == role).map(|r| r.slots)
    }

    /// GB left in the budget beside `loaded_gb`, once `freed_gb` (idle models that may leave) is gone.
    pub fn free_gb(&self, loaded_gb: f64, freed_gb: f64) -> f64 {
        (self.budget_gb - loaded_gb + freed_gb).max(0.0)
    }

    pub fn fits(&self, need_gb: f64, loaded_gb: f64, freed_gb: f64) -> bool {
        need_gb <= self.free_gb(loaded_gb, freed_gb) + 1e-9
    }

    pub(crate) fn why(&self, asked: Role, need_gb: f64, free_gb: f64) -> String {
        let name = if asked.chat() { asked.label().to_string() } else { trf!("Il modello {}", asked.label()) };
        let (need, free) = need_and_free(need_gb, free_gb);
        trf!("{} non entra adesso in memoria accanto ai modelli che restano caricati (servono {} GB, ne restano {} dei {} per i modelli)", name, need, free, shown_gb(self.budget_gb, 1))
    }

    /// The note that opens an answer given by `answering` in place of `asked`.
    pub fn stand_in_note(&self, asked: Role, need_gb: f64, free_gb: f64, answering: Role) -> String {
        trf!("_{}: rispondo con {}._\n\n", self.why(asked, need_gb, free_gb), answering.label())
    }

    /// Why `asked`, a resident, waits: the same words in the chat's note and in engine.log.
    pub fn wait_why(&self, asked: Role, w: &Wait) -> String {
        let (need, free) = need_and_free(w.need_gb, w.available_gb);
        let numbers = trf!("servono {} GB compreso il margine, macOS ne ha liberi {}", need, free);
        match w.swap_growth_gb {
            Some(g) => trf!("{} aspetta che il Mac liberi memoria: lo swap è cresciuto di {} GB di recente ({})", asked.label(), shown_gb(g, 1), numbers),
            None => trf!("{} aspetta che il Mac liberi memoria ({})", asked.label(), numbers),
        }
    }

    /// The note that opens an answer given by `answering` while `asked`, a resident, waits for memory.
    pub fn wait_note(&self, asked: Role, w: &Wait, answering: Role) -> String {
        trf!("_{}: rispondo con {}._\n\n", self.wait_why(asked, w), answering.label())
    }

    /// Why a resident is not loaded now, with no other model to answer.
    pub fn wait_reason(&self, asked: Role, w: &Wait) -> String {
        trf!("{}. Non lo carico per non mandare il Mac in swap: si carica da solo appena c'è spazio.", self.wait_why(asked, w))
    }

    /// Why a model with no stand-in (images, documents) is not loaded now, and what it waits for.
    pub fn refusal(&self, asked: Role, need_gb: f64, free_gb: f64) -> String {
        trf!("{}. Non lo carico per non mandare il Mac in swap: aspetto che un modello non residente lasci la memoria. Riprova tra qualche minuto.", self.why(asked, need_gb, free_gb))
    }
}
