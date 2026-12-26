//! Today's cloud spending, for the daily budget and the counter in the status bar. One small file
//! (`cloud-usage.json`), reset when the local date changes.
//!
//! A call's cost is known only at its end, so before it leaves the gate takes a reservation
//! ([`Usage::reserve`]): the prompt's estimated cost plus the most its answer may cost. Calls in
//! flight hold their reservations under the same lock, so concurrent calls cannot together pass the
//! budget. The answer's bound (`max_tokens`) is lowered to what the remaining budget pays for;
//! below [`MIN_ANSWER_TOKENS`] the call is refused. At the end the reservation is replaced by the
//! best available cost, with its source ([`Usage::settle_with_source`]).
//!
//! A developer job on a cloud model first holds its estimated cost ([`Usage::hold`], design
//! docs/design/cloud-tools.md §4): other models' calls cannot spend what is held, the job's own
//! calls (same model name) draw from it as they settle, and the hold ends with the job
//! ([`Usage::release`]) or at its time limit.

use earendel_i18n::trf;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "cloud-usage.json";
/// An answer bound smaller than this is not worth a call: refused as over budget.
pub const MIN_ANSWER_TOKENS: u64 = 256;

/// Where a call's charge came from. A token count alone does not confirm a dollar amount.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CostSource {
    Provider,
    Calculated,
    Estimated,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Day {
    pub date: String,
    pub spent_usd: f64,
    pub calls: u64,
    /// Positive charges with a dollar receipt from the provider.
    pub provider_calls: u64,
    /// Positive charges estimated without usage data, including unclassified legacy spend.
    pub estimated_calls: u64,
    /// Positive charges calculated from reported token counts and model prices.
    pub calculated_calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// The costliest call of the day (shown in Settings).
    pub largest_usd: f64,
    /// Calls in flight: their reservations, not saved.
    pub reserved_usd: f64,
    /// Jobs' holds, not saved.
    pub holds: Vec<Hold>,
}

/// What a job on a cloud model holds of today's budget.
#[derive(Debug, Clone, PartialEq)]
pub struct Hold {
    pub id: String,
    /// The cloud model name (`cloud/<provider>/<model>`) whose calls draw from it.
    pub model: String,
    pub left_usd: f64,
    /// Unix seconds after which the hold lapses (a job that never released it). A hold with a
    /// [`Hold::job_of`] lapses instead when that host's job is no longer open.
    pub until: u64,
    /// The host that asked for it: (its owner name, its process id), as it names its open jobs to the
    /// engine (`<pid>-<nonce>` under that owner).
    pub job_of: Option<(String, String)>,
    /// Per-turn holds expire unless this owner declares their individual ID.
    turn_owner: Option<String>,
    /// Unix seconds when it was made: a job opens in the engine just after its hold.
    pub made: u64,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Day {
    /// What other models' holds keep from a call on `model`.
    fn held_from(&self, model: &str) -> f64 {
        self.holds.iter().filter(|h| h.model != model).map(|h| h.left_usd).sum()
    }
}

/// What a call in flight holds against the budget.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reservation {
    pub usd: f64,
    /// The answer's bound the reservation pays for.
    pub max_tokens: u64,
}

impl Day {
    fn to_json(&self) -> Value {
        json!({"date": self.date, "spent_usd": self.spent_usd, "calls": self.calls, "input_tokens": self.input_tokens,
               "provider_calls": self.provider_calls, "estimated_calls": self.estimated_calls, "calculated_calls": self.calculated_calls,
               "output_tokens": self.output_tokens, "largest_usd": self.largest_usd})
    }

    fn from_json(v: &Value) -> Day {
        let n = |k: &str| v[k].as_f64().filter(|x| x.is_finite() && *x >= 0.0).unwrap_or(0.0);
        let u = |k: &str| v[k].as_u64().unwrap_or(0);
        let spent_usd = n("spent_usd");
        // Even a partial record with positive spending represents at least one charge.
        let calls = u("calls").max(u64::from(spent_usd > 0.0));
        // Older files recorded no source. Keep their full spend against the budget, but never
        // present an unclassified amount as a provider-reported bill.
        let (estimated_calls, calculated_calls) = match (v["estimated_calls"].as_u64(), v["calculated_calls"].as_u64()) {
            _ if spent_usd == 0.0 => (0, 0),
            (Some(e), Some(c)) if e <= calls && c <= calls - e => (e, c),
            _ => (calls, 0),
        };
        let provider_calls = u("provider_calls").min(calls - estimated_calls - calculated_calls);
        Day { date: v["date"].as_str().unwrap_or("").to_string(), spent_usd, calls, provider_calls, estimated_calls, calculated_calls,
              input_tokens: u("input_tokens"), output_tokens: u("output_tokens"), largest_usd: n("largest_usd"), reserved_usd: 0.0, holds: vec![] }
    }
}

/// The local calendar date, `YYYY-MM-DD` (the budget is the person's day, not UTC's).
pub fn local_date() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as libc::time_t;
    // SAFETY: localtime_r writes only into `tm`, which lives for the whole call.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&now, &mut tm).is_null() };
    if !ok {
        return String::new();
    }
    format!("{:04}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday)
}

pub struct Usage {
    path: PathBuf,
    today: fn() -> String,
    day: Mutex<Day>,
}

impl Usage {
    pub fn open(dir: &Path) -> Usage {
        Usage::with_clock(dir, local_date)
    }

    pub fn with_clock(dir: &Path, today: fn() -> String) -> Usage {
        let path = dir.join(FILE);
        let day = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).map(|v| Day::from_json(&v)).unwrap_or_default();
        Usage { path, today, day: Mutex::new(day) }
    }

    fn current(&self) -> std::sync::MutexGuard<'_, Day> {
        let mut day = self.day.lock().unwrap_or_else(|e| e.into_inner());
        let today = (self.today)();
        if day.date != today {
            // Calls still in flight and jobs still running keep their share across midnight.
            let (reserved, holds) = (day.reserved_usd, std::mem::take(&mut day.holds));
            *day = Day { date: today, reserved_usd: reserved, holds, ..Day::default() };
        }
        let now = unix_now();
        day.holds.retain(|h| h.job_of.is_some() || h.until > now);
        day
    }

    /// Today's figures.
    pub fn snapshot(&self) -> Day {
        self.current().clone()
    }

    /// Reserves one call: its prompt costs `input_usd`, each answer token `output_usd_per_token`,
    /// and the caller wants at most `wanted_tokens`. The reservation's `max_tokens` is the bound to
    /// send (lowered to what the budget left pays for); the error is the sentence the person reads.
    /// `model` is the cloud model's name: a job's hold on it is this call's to spend, other
    /// models' holds are not.
    pub fn reserve(&self, budget: f64, model: &str, input_usd: f64, output_usd_per_token: f64, wanted_tokens: u64) -> Result<Reservation, String> {
        let mut day = self.current();
        let refused = |day: &Day| trf!("budget giornaliero raggiunto ({} di {})", dollars(day.spent_usd + day.reserved_usd + day.held_from(model)), dollars(budget));
        let left = budget - day.spent_usd - day.reserved_usd - day.held_from(model) - input_usd.max(0.0);
        if !(budget > 0.0) || !left.is_finite() || left <= 0.0 {
            return Err(refused(&day));
        }
        // The small epsilon keeps 0.9 / 1e-5 from flooring to 89,999 through rounding.
        let affordable = if output_usd_per_token > 0.0 { (left / output_usd_per_token + 1e-6).floor() } else { wanted_tokens as f64 };
        let max_tokens = (wanted_tokens as f64).min(affordable).max(0.0) as u64;
        if max_tokens < MIN_ANSWER_TOKENS.min(wanted_tokens.max(1)) {
            return Err(refused(&day));
        }
        let usd = input_usd.max(0.0) + max_tokens as f64 * output_usd_per_token.max(0.0);
        day.reserved_usd += usd;
        Ok(Reservation { usd, max_tokens })
    }

    /// A call ended: its reservation is released, its tokens and cost are added and saved
    /// (`counted` false: it failed before any answer, nothing to count).
    /// A call on `model` draws its cost from that model's holds first.
    pub fn settle(&self, r: Reservation, model: &str, cost_usd: f64, input_tokens: u64, output_tokens: u64, counted: bool) {
        self.settle_with_source(r, model, cost_usd, input_tokens, output_tokens, counted, CostSource::Estimated);
    }

    /// Release and charge under one lock so another reservation cannot use the same budget.
    pub fn settle_with_source(&self, r: Reservation, model: &str, cost_usd: f64, input_tokens: u64, output_tokens: u64, counted: bool, source: CostSource) {
        let mut day = self.current();
        day.reserved_usd = (day.reserved_usd - r.usd).max(0.0);
        if !counted {
            return;
        }
        let mut owed = if cost_usd.is_finite() { cost_usd.max(0.0) } else { 0.0 };
        for h in day.holds.iter_mut().filter(|h| h.model == model) {
            let taken = owed.min(h.left_usd);
            h.left_usd -= taken;
            owed -= taken;
        }
        self.record(&mut day, cost_usd, input_tokens, output_tokens, source);
    }

    /// Without an explicit source the cost is treated as an estimate.
    pub fn add(&self, cost_usd: f64, input_tokens: u64, output_tokens: u64) {
        self.record(&mut self.current(), cost_usd, input_tokens, output_tokens, CostSource::Estimated);
    }

    fn record(&self, day: &mut Day, cost_usd: f64, input_tokens: u64, output_tokens: u64, source: CostSource) {
        let cost = if cost_usd.is_finite() && cost_usd > 0.0 { cost_usd } else { 0.0 };
        day.spent_usd += cost;
        day.calls += 1;
        if cost > 0.0 {
            match source {
                CostSource::Provider => day.provider_calls += 1,
                CostSource::Calculated => day.calculated_calls += 1,
                CostSource::Estimated => day.estimated_calls += 1,
            }
        }
        day.input_tokens += input_tokens;
        day.output_tokens += output_tokens;
        day.largest_usd = day.largest_usd.max(cost);
        // Writers share a temporary filename. Serialize the save with the update.
        let text = format!("{}\n", day.to_json());
        if let Err(e) = super::write_private(&self.path, text.as_bytes()) {
            eprintln!("[earendel-engine] cloud: usage not saved: {e}");
        }
    }

    /// Holds `usd` of today's budget for a job on `model` for at most `seconds`: the hold's id, or
    /// why it does not fit (the sentence the person reads).
    pub fn hold(&self, budget: f64, model: &str, usd: f64, seconds: u64) -> Result<String, String> {
        let mut day = self.current();
        let free = budget - day.spent_usd - day.reserved_usd - day.holds.iter().map(|h| h.left_usd).sum::<f64>();
        if !(usd.is_finite() && usd >= 0.0) || !(budget > 0.0) || usd > free {
            return Err(trf!("la stima del lavoro ({}) supera il budget rimasto oggi ({} di {})", dollars(usd), dollars(free.max(0.0)), dollars(budget)));
        }
        let id = format!("hold-{:016x}", rand_u64());
        day.holds.push(Hold { id: id.clone(), model: model.to_string(), left_usd: usd, until: unix_now() + seconds.max(1), job_of: None, turn_owner: None, made: unix_now() });
        Ok(id)
    }

    /// A hold of nothing for a job on `model` (the ChatGPT plan, whose own limit applies) for at most
    /// `seconds`: its id.
    pub fn hold_without_budget(&self, model: &str, seconds: u64) -> String {
        let mut day = self.current();
        let id = format!("hold-{:016x}", rand_u64());
        day.holds.push(Hold { id: id.clone(), model: model.to_string(), left_usd: 0.0, until: unix_now() + seconds.max(1), job_of: None, turn_owner: None, made: unix_now() });
        id
    }

    /// Ties hold `id` to the job its host runs: it then stays until released or until `job_open`
    /// says that host has no such job open any more, however long the job sits idle.
    pub fn bind(&self, id: &str, owner: &str, host: &str) {
        if let Some(h) = self.current().holds.iter_mut().find(|h| h.id == id) {
            h.job_of = Some((owner.to_string(), host.to_string()));
        }
    }

    pub fn bind_turn(&self, id: &str, owner: &str, grace_seconds: u64) {
        if let Some(h) = self.current().holds.iter_mut().find(|h| h.id == id) {
            h.turn_owner = Some(owner.to_owned());
            h.until = unix_now() + grace_seconds;
        }
    }

    /// The host declares its active reservation IDs every minute. A missing ID
    /// keeps only its initial grace, so a declaration racing admission is harmless.
    pub fn declare_turns(&self, owner: &str, ids: &[String], grace_seconds: u64) {
        let now = unix_now();
        self.current().holds.retain_mut(|h| {
            if h.turn_owner.as_deref() != Some(owner) {
                return true;
            }
            if ids.contains(&h.id) {
                h.until = now + grace_seconds;
                return true;
            }
            now < h.made + grace_seconds
        });
    }

    /// Drops the bound holds whose host no longer has a job open (`open(owner, host)` false), once
    /// `grace_seconds` have passed since they were made (the job opens in the engine just after).
    pub fn prune(&self, open: &dyn Fn(&str, &str) -> bool, grace_seconds: u64) {
        let now = unix_now();
        self.current().holds.retain(|h| match &h.job_of {
            Some((owner, host)) => now < h.made + grace_seconds || open(owner, host),
            None => true,
        });
    }

    /// Whether a job on `model` holds part of the budget now (a hold not released, lapsed or pruned).
    pub fn holds(&self, model: &str) -> bool {
        self.current().holds.iter().any(|h| h.model == model)
    }

    /// Every hold's time limit and making set far in the past (tests: days of silence).
    #[doc(hidden)]
    pub fn age_holds_for_tests(&self) {
        for h in self.day.lock().unwrap_or_else(|e| e.into_inner()).holds.iter_mut() {
            h.until = 1;
            h.made = 1;
        }
    }

    /// The job ended: what it did not spend is free again.
    pub fn release(&self, id: &str) -> bool {
        let mut day = self.current();
        let before = day.holds.len();
        day.holds.retain(|h| h.id != id);
        day.holds.len() != before
    }

    pub fn to_json(&self) -> Value {
        let day = self.snapshot();
        let mut v = day.to_json();
        v["reserved_usd"] = json!(day.reserved_usd);
        v["held_usd"] = json!(day.holds.iter().map(|h| h.left_usd).sum::<f64>());
        v
    }
}

fn rand_u64() -> u64 {
    let mut bytes = [0u8; 8];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = std::io::Read::read_exact(&mut f, &mut bytes);
    }
    u64::from_le_bytes(bytes) ^ unix_now()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(name: &str) -> Usage {
        let dir = std::env::temp_dir().join(format!("earendel-usage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Usage::with_clock(&dir, || "2026-10-30".to_string())
    }

    #[test]
    fn daily_cost_sources_survive_restart_and_reset_together_at_local_midnight() {
        let u = usage("sources");
        for (cost, source) in [
            (0.25, CostSource::Provider),
            (0.125, CostSource::Calculated),
            (0.0625, CostSource::Calculated),
            (0.03125, CostSource::Estimated),
        ] {
            let r = u.reserve(2.0, "m", 0.25, 0.0, 256).unwrap();
            u.settle_with_source(r, "m", cost, 10, 3, true, source);
        }
        let dir = u.path.parent().unwrap();
        let mut restarted = Usage::with_clock(dir, u.today);
        let day = restarted.snapshot();
        assert_eq!(day, u.snapshot());
        assert_eq!((day.calls, day.input_tokens, day.output_tokens), (4, 40, 12));
        assert_eq!((day.spent_usd, day.largest_usd), (0.46875, 0.25));
        assert_eq!((day.estimated_calls, day.calculated_calls), (1, 2));
        assert_eq!(restarted.to_json()["provider_calls"], 1);
        assert_eq!(restarted.to_json()["estimated_calls"], 1);
        assert_eq!(restarted.to_json()["calculated_calls"], 2);

        let r = restarted.reserve(2.0, "m", 0.125, 0.0, 256).unwrap();
        restarted.today = || "2026-10-31".to_string();
        let next = restarted.snapshot();
        assert_eq!(next, Day { date: "2026-10-31".into(), reserved_usd: r.usd, ..Day::default() });
        restarted.settle_with_source(r, "m", 0.125, 8, 1, true, CostSource::Provider);
        let saved = Usage::with_clock(dir, restarted.today).snapshot();
        assert_eq!((saved.calls, saved.spent_usd, saved.input_tokens, saved.output_tokens), (1, 0.125, 8, 1));
        assert_eq!((saved.estimated_calls, saved.calculated_calls, saved.reserved_usd), (0, 0, 0.0));
    }

    #[test]
    fn failed_and_free_calls_do_not_change_the_source_of_spending() {
        let u = usage("free");
        for source in [CostSource::Estimated, CostSource::Calculated] {
            let r = u.reserve(2.0, "m", 0.25, 0.0, 256).unwrap();
            u.settle_with_source(r, "m", 0.25, 5, 6, false, source);
            let r = u.reserve(2.0, "m", 0.25, 0.0, 256).unwrap();
            u.settle_with_source(r, "m", 0.0, 1, 2, true, source);
        }
        let day = Usage::with_clock(u.path.parent().unwrap(), u.today).snapshot();
        assert_eq!((day.calls, day.input_tokens, day.output_tokens), (2, 2, 4));
        assert_eq!((day.estimated_calls, day.calculated_calls, day.spent_usd), (0, 0, 0.0));
        assert_eq!(day, u.snapshot());
    }

    #[test]
    fn unclassified_spending_is_never_reported_as_provider_billing() {
        let u = usage("legacy");
        let legacy = json!({"date": (u.today)(), "calls": 2, "spent_usd": 0.375, "input_tokens": 40, "output_tokens": 8});
        std::fs::write(&u.path, legacy.to_string()).unwrap();
        let dir = u.path.parent().unwrap();
        let loaded = Usage::with_clock(dir, u.today);
        let day = loaded.snapshot();
        assert_eq!((day.spent_usd, day.calls, day.estimated_calls, day.calculated_calls), (0.375, 2, 2, 0));
        let r = loaded.reserve(2.0, "m", 0.125, 0.0, 256).unwrap();
        loaded.settle(r, "m", 0.125, 2, 1, true);
        loaded.add(0.25, 4, 1);
        let saved = Usage::with_clock(dir, u.today).snapshot();
        assert_eq!((saved.calls, saved.spent_usd, saved.input_tokens, saved.output_tokens), (4, 0.75, 46, 10));
        assert_eq!((saved.estimated_calls, saved.calculated_calls), (4, 0));
        let free = Day::from_json(&json!({"calls": 2, "spent_usd": 0.0}));
        assert_eq!((free.estimated_calls, free.calculated_calls), (0, 0));
        let incomplete = Day::from_json(&json!({"spent_usd": 0.5}));
        assert_eq!((incomplete.calls, incomplete.estimated_calls, incomplete.spent_usd), (1, 1, 0.5));
    }

    #[test]
    fn calls_in_flight_cannot_pass_the_budget_together() {
        let u = usage("inflight");
        // $1 budget, prompt $0.10, answers up to 100k tokens at $10/M ($1): lowered to fit.
        let a = u.reserve(1.0, "m", 0.10, 10.0 / 1e6, 100_000).unwrap();
        assert_eq!(a.max_tokens, 90_000);
        assert!((a.usd - 1.0).abs() < 1e-9);
        // The first holds the whole budget: a second, concurrent call is refused before it leaves.
        assert!(u.reserve(1.0, "m", 0.10, 10.0 / 1e6, 100_000).unwrap_err().contains("budget"));
        // It cost less than reserved: the rest is free again.
        u.settle(a, "m", 0.20, 1000, 10_000, true);
        assert!((u.snapshot().spent_usd - 0.20).abs() < 1e-9 && u.snapshot().reserved_usd == 0.0);
        let b = u.reserve(1.0, "m", 0.10, 10.0 / 1e6, 100_000).unwrap();
        assert_eq!(b.max_tokens, 70_000);
    }

    #[test]
    fn a_failed_call_releases_its_reservation_and_counts_nothing() {
        let u = usage("failed");
        let r = u.reserve(2.0, "m", 0.01, 1e-6, 1000).unwrap();
        u.settle(r, "m", 0.0, 0, 0, false);
        let d = u.snapshot();
        assert_eq!((d.calls, d.reserved_usd, d.spent_usd), (0, 0.0, 0.0));
    }

    #[test]
    fn a_jobs_hold_is_kept_from_other_models_and_spent_by_its_own_calls() {
        let u = usage("hold");
        let job = u.hold(1.0, "cloud/anthropic/claude-haiku-5-5", 0.60, 3600).unwrap();
        assert!(u.hold(1.0, "cloud/xai/grok-4.3", 0.50, 3600).unwrap_err().contains("supera il budget"), "only $0.40 left");
        // Another model sees $0.40: its answer bound is lowered to fit.
        let other = u.reserve(1.0, "cloud/xai/grok-4.3", 0.0, 10.0 / 1e6, 100_000).unwrap();
        assert_eq!(other.max_tokens, 40_000);
        u.settle(other, "cloud/xai/grok-4.3", 0.0, 0, 0, false);
        // The job's own model sees the whole budget less what is spent.
        let own = u.reserve(1.0, "cloud/anthropic/claude-haiku-5-5", 0.0, 10.0 / 1e6, 100_000).unwrap();
        assert_eq!(own.max_tokens, 100_000);
        u.settle(own, "cloud/anthropic/claude-haiku-5-5", 0.25, 1000, 100, true);
        let d = u.snapshot();
        assert!((d.holds[0].left_usd - 0.35).abs() < 1e-9, "the job's call drew from its hold: {d:?}");
        assert!(u.release(&job) && !u.release(&job));
        assert!(u.snapshot().holds.is_empty());
        assert!(u.hold(0.0, "m", 0.0, 60).is_err(), "no budget, no hold");
    }

    #[test]
    fn a_hold_lapses_at_its_time_limit() {
        let u = usage("lapse");
        u.hold(1.0, "m", 1.0, 3600).unwrap();
        u.day.lock().unwrap().holds[0].until = 1;
        assert!(u.snapshot().holds.is_empty());
        assert!(u.reserve(1.0, "other", 0.0, 1e-6, 1000).is_ok());
    }

    /// A hold bound to its host's job stays however long the job sits idle, well past any time
    /// limit; it goes when that host no longer has the job open (after the grace for the job to
    /// open), and an unbound hold still lapses at its time limit.
    #[test]
    fn a_bound_hold_lasts_as_long_as_its_job_is_open() {
        let u = usage("bound");
        let id = u.hold(1.0, "m", 0.5, 60).unwrap();
        u.bind(&id, "47321", "123");
        u.day.lock().unwrap().holds[0].until = 1;
        u.day.lock().unwrap().holds[0].made = 1;
        assert!(u.holds("m"), "no time limit for a bound hold");
        u.prune(&|owner, host| owner == "47321" && host == "123", 300);
        assert!(u.holds("m"), "its job is open");
        u.prune(&|_, _| false, 300);
        assert!(!u.holds("m"), "its host's job is gone");
        let fresh = u.hold(1.0, "m", 0.1, 60).unwrap();
        u.bind(&fresh, "47321", "456");
        u.prune(&|_, _| false, 300);
        assert!(u.holds("m"), "a hold just made waits for its job to open");
    }

    #[test]
    fn cloud_turn_heartbeats_refresh_only_named_reservations_for_this_owner() {
        let u = usage("turn-heartbeat");
        let make = |model, owner| {
            let id = u.hold_without_budget(model, 1);
            u.bind_turn(&id, owner, 300);
            id
        };
        let active = make("active", "a");
        make("stale", "a");
        make("other", "b");
        u.declare_turns("a", &[], 300);
        assert!(u.holds("stale"), "admission may race its first declaration");
        for h in &mut u.day.lock().unwrap().holds {
            h.made = 1;
        }
        u.declare_turns("a", &[active], 300);
        u.prune(&|_, _| false, 300);
        assert!(u.holds("active") && u.holds("other"));
        assert!(!u.holds("stale"));
        u.age_holds_for_tests();
        assert!(!u.holds("active"), "a silent host can no longer renew its hold");
    }

    #[test]
    fn too_little_left_for_a_useful_answer_is_refused() {
        let u = usage("little");
        u.add(0.999, 0, 0);
        assert!(u.reserve(1.0, "m", 0.0, 10.0 / 1e6, 16_384).is_err(), "100 tokens left: refused");
        assert!(u.reserve(0.0, "m", 0.0, 0.0, 10).is_err(), "a zero budget refuses everything");
    }
}

/// `$0.12`, `$2.00` (the providers bill in dollars).
pub fn dollars(x: f64) -> String {
    format!("${:.2}", (x * 100.0).round() / 100.0)
}
