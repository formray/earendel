//! Routines: a saved request that runs on a schedule in one project, through the same path a
//! person's request takes (so the same checks and labels), one at a time behind any model job.
//! Stored per project in `.earendel/routines.json`; the scheduler is driven by `tick`.

pub mod http;
pub mod schedule;
pub mod service;
pub mod store;

use schedule::{Schedule, Zone};
use serde_json::{json, Value};

/// A run that starts more than this long after its time is shown "in ritardo".
pub const GRACE: i64 = 300;
/// Times outside 1970..3000 are refused when read: no schedule arithmetic can overflow.
pub const LATEST: i64 = 32_503_680_000;

fn time(value: &Value, what: &str) -> Result<Option<i64>, String> {
    match value {
        Value::Null => Ok(None),
        v => v.as_i64().filter(|t| (0..=LATEST).contains(t)).map(Some).ok_or_else(|| format!("routine: {what} out of range")),
    }
}

/// Runs kept per routine.
pub const HISTORY: usize = 20;
/// Failed runs in a row after which the card invites to pause the routine.
pub const PAUSE_AFTER: usize = 3;
/// A run that did not start because Earendel was not open is tried once more, this much later.
pub const RETRY_DELAY: i64 = 600;
/// The routine's notepad, sent with each run.
pub const NOTES_LIMIT: usize = 2000;
/// The monitor's output kept for the run that follows a change.
pub const MONITOR_OUTPUT: usize = 4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Running,
    Verified,
    /// Delivered with reservations ("Consegnato con riserve").
    Reserved,
    /// The job delivered ("Consegnato"): every delivery since the host stopped judging them
    /// (founder decision 2026-11-25).
    Delivered,
    /// Answered in the chat path (no project job).
    Answered,
    Failed,
    Stopped,
    NotStarted,
    /// A monitor's command printed what it printed last time: no model was called.
    Unchanged,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Running => "running",
            Outcome::Verified => "verified",
            Outcome::Reserved => "reserved",
            Outcome::Delivered => "delivered",
            Outcome::Answered => "answered",
            Outcome::Failed => "failed",
            Outcome::Stopped => "stopped",
            Outcome::NotStarted => "not_started",
            Outcome::Unchanged => "unchanged",
        }
    }

    pub fn parse(text: &str) -> Option<Outcome> {
        [Outcome::Running, Outcome::Verified, Outcome::Reserved, Outcome::Delivered, Outcome::Answered, Outcome::Failed, Outcome::Stopped, Outcome::NotStarted, Outcome::Unchanged]
            .into_iter()
            .find(|o| o.as_str() == text)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The scheduled time (for "esegui ora", when it was asked).
    pub due: i64,
    pub started: i64,
    pub manual: bool,
    pub late: bool,
    pub session: Option<String>,
    pub outcome: Outcome,
    pub finished: Option<i64>,
    pub detail: Option<String>,
    /// The second try of a run that did not start because Earendel was not open.
    pub retry: bool,
}

/// Monitor mode: a local command whose output is hashed at each run; the model runs only when the
/// output changed since the last check (Hermes study, point 7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub command: String,
    /// SHA-256 of the last output; None before the first check.
    pub hash: Option<String>,
    /// The output that changed, for the run it starts (bounded).
    pub output: String,
    /// The output before it changed (bounded): what the run is told changed is the difference.
    pub previous: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routine {
    pub id: String,
    pub name: String,
    pub request: String,
    pub project: String,
    pub schedule: Schedule,
    pub enabled: bool,
    pub created: i64,
    /// None while paused.
    pub next_run: Option<i64>,
    pub last_run: Option<Run>,
    /// Oldest first, at most [`HISTORY`].
    pub history: Vec<Run>,
    /// A run waiting its turn (saved: a queued run survives the app quitting).
    pub pending: Option<Pending>,
    /// The routine's notepad: what the person wants each run to remember.
    pub notes: String,
    pub monitor: Option<Monitor>,
    /// Digests of the last 64 accepted external events, persisted with the queue.
    recent_events: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub due: i64,
    pub manual: bool,
    pub retry: bool,
}

impl Routine {
    pub fn new(id: String, name: String, request: String, project: String, schedule: Schedule, created: i64, zone: &dyn Zone) -> Routine {
        let next_run = Some(schedule.next_after(created, created, zone));
        Routine { id, name, request, project, schedule, enabled: true, created, next_run, last_run: None, history: Vec::new(), pending: None,
                  notes: String::new(), monitor: None, recent_events: Vec::new() }
    }

    pub fn pause(&mut self) {
        self.enabled = false;
        self.next_run = None;
        self.pending = None;
    }

    /// "Esegui ora": queued once, paused or not; the schedule is unchanged.
    pub fn queue_now(&mut self, now: i64) {
        if self.pending.is_none() && self.running_session().is_none() {
            self.pending = Some(Pending { due: now, manual: true, retry: false });
        }
    }

    /// The run's session id changes (the host's placeholder → the chat the app opened).
    pub fn rename_session(&mut self, old: &str, new: &str) -> bool {
        let mut found = false;
        for run in self.history.iter_mut().chain(self.last_run.iter_mut()) {
            if run.session.as_deref() == Some(old) {
                run.session = Some(new.into());
                found = true;
            }
        }
        found
    }

    /// Resumes from `now`: days missed while paused are not caught up.
    pub fn resume(&mut self, now: i64, zone: &dyn Zone) {
        self.enabled = true;
        self.next_run = Some(self.schedule.next_after(now, self.created, zone));
    }

    /// A new schedule takes effect from `now`.
    pub fn reschedule(&mut self, schedule: Schedule, now: i64, zone: &dyn Zone) {
        self.schedule = schedule;
        if self.enabled {
            self.next_run = Some(self.schedule.next_after(now, self.created, zone));
        }
    }

    fn record(&mut self, run: Run) {
        self.history.push(run.clone());
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
        self.last_run = Some(run);
    }

    /// The run of `session` ended with `outcome`. False when no run of this routine has it.
    pub fn finish(&mut self, session: &str, outcome: Outcome, at: i64) -> bool {
        self.finish_with(session, outcome, None, at)
    }

    /// [`Routine::finish`] with a short reason ("app_not_open", "timeout").
    pub fn finish_with(&mut self, session: &str, outcome: Outcome, detail: Option<&str>, at: i64) -> bool {
        let mut found = false;
        for run in self.history.iter_mut().chain(self.last_run.iter_mut()) {
            if run.session.as_deref() == Some(session) && run.outcome == Outcome::Running {
                run.outcome = outcome;
                run.finished = Some(at);
                run.detail = detail.map(str::to_string);
                found = true;
            }
        }
        found
    }

    /// Failed or not started runs at the end of the history, newest back; any other ended run stops
    /// the count (a monitor's unchanged check is a working routine).
    pub fn failures_in_row(&self) -> usize {
        self.history
            .iter()
            .rev()
            .filter(|r| r.outcome != Outcome::Running)
            .take_while(|r| matches!(r.outcome, Outcome::Failed | Outcome::NotStarted))
            .count()
    }

    /// The card invites to pause after [`PAUSE_AFTER`] failures in a row, while the routine runs.
    pub fn suggest_pause(&self) -> bool {
        self.enabled && self.failures_in_row() >= PAUSE_AFTER
    }

    /// The last run did not start only because Earendel was not open: queue it once more, later.
    /// Any other failure waits for the next scheduled time (nothing is retried in a loop).
    pub fn retry_if_app_not_open(&mut self, now: i64) -> bool {
        let Some(last) = &self.last_run else { return false };
        let retry = last.outcome == Outcome::NotStarted && last.detail.as_deref() == Some("app_not_open") && !last.retry;
        if retry && self.pending.is_none() {
            self.pending = Some(Pending { due: now + RETRY_DELAY, manual: last.manual, retry: true });
            return true;
        }
        false
    }

    pub fn running_session(&self) -> Option<&str> {
        self.last_run.as_ref().filter(|r| r.outcome == Outcome::Running).and_then(|r| r.session.as_deref())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "request": self.request,
            "project_id": self.project,
            "schedule": self.schedule.to_json(),
            "schedule_text": self.schedule.describe(),
            "enabled": self.enabled,
            "created": self.created,
            "next_run": self.next_run,
            "last_run": self.last_run.as_ref().map(run_json),
            "history": self.history.iter().map(run_json).collect::<Vec<_>>(),
            "pending": self.pending.map(|p| json!({"due": p.due, "manual": p.manual, "retry": p.retry})),
            "notes": self.notes,
            "monitor": self.monitor.as_ref().map(|m| json!({"command": m.command, "hash": m.hash, "output": m.output, "previous": m.previous})),
            "failures_in_row": self.failures_in_row(),
            "suggest_pause": self.suggest_pause(),
        })
    }

    pub fn from_json(value: &Value) -> Result<Routine, String> {
        let text = |key: &str| value[key].as_str().map(str::to_string).ok_or_else(|| format!("routine without {key}"));
        Ok(Routine {
            id: text("id")?,
            name: text("name")?,
            request: text("request")?,
            project: text("project_id")?,
            schedule: Schedule::from_json(&value["schedule"]).map_err(str::to_string)?,
            enabled: value["enabled"].as_bool().unwrap_or(true),
            created: time(&value["created"], "created")?.ok_or("routine without created")?,
            next_run: time(&value["next_run"], "next_run")?,
            last_run: match &value["last_run"] {
                Value::Null => None,
                run => Some(run_from_json(run)?),
            },
            history: value["history"].as_array().map(|a| a.iter().map(run_from_json).collect()).transpose()?.unwrap_or_default(),
            pending: time(&value["pending"]["due"], "pending")?.map(|due| Pending {
                due,
                manual: value["pending"]["manual"].as_bool().unwrap_or(false),
                retry: value["pending"]["retry"].as_bool().unwrap_or(false),
            }),
            recent_events: match value.get("recent_events") {
                None => Vec::new(),
                Some(Value::Array(events)) if events.len() <= 64 => events.iter().map(|event| {
                    event.as_str().filter(|v| v.len()==64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
                        .map(str::to_owned).ok_or("damaged event digest")
                }).collect::<Result<Vec<_>, _>>()?,
                _ => return Err("damaged event history".into()),
            },
            notes: value["notes"].as_str().unwrap_or("").chars().take(NOTES_LIMIT).collect(),
            monitor: match &value["monitor"] {
                Value::Null => None,
                m => Some(Monitor {
                    command: m["command"].as_str().filter(|c| !c.trim().is_empty()).ok_or("monitor without command")?.to_string(),
                    hash: m["hash"].as_str().map(str::to_string),
                    output: m["output"].as_str().unwrap_or("").chars().take(MONITOR_OUTPUT).collect(),
                    previous: m["previous"].as_str().unwrap_or("").chars().take(MONITOR_OUTPUT).collect(),
                }),
            },
        })
    }
}

fn run_json(run: &Run) -> Value {
    json!({
        "due": run.due, "started": run.started, "manual": run.manual, "late": run.late,
        "session_id": run.session, "outcome": run.outcome.as_str(), "finished": run.finished, "detail": run.detail, "retry": run.retry,
    })
}

fn run_from_json(value: &Value) -> Result<Run, String> {
    Ok(Run {
        due: time(&value["due"], "due")?.ok_or("run without due")?,
        started: time(&value["started"], "started")?.ok_or("run without started")?,
        manual: value["manual"].as_bool().unwrap_or(false),
        late: value["late"].as_bool().unwrap_or(false),
        session: value["session_id"].as_str().map(str::to_string),
        outcome: value["outcome"].as_str().and_then(Outcome::parse).ok_or("run without outcome")?,
        finished: time(&value["finished"], "finished")?,
        detail: value["detail"].as_str().map(str::to_string),
        retry: value["retry"].as_bool().unwrap_or(false),
    })
}

/// What starts a run: the host's normal request path.
pub trait Runner {
    /// A model job (or a routine run) is running: start nothing.
    fn busy(&self) -> bool;
    /// Starts the routine's request; the session id, or why it could not start.
    fn start(&self, routine: &Routine, late: bool) -> Result<String, String>;
    /// Runs a monitor's command in the routine's project: what it printed (exit code included), or
    /// why it could not run.
    fn probe(&self, _routine: &Routine, _command: &str) -> Result<String, String> {
        Err("monitor_unavailable".into())
    }
}

/// Decides what runs when. The queue is the routines' own `pending` runs, oldest first.
pub struct Scheduler<R, Z> {
    runner: R,
    zone: Z,
}

impl<R: Runner, Z: Zone> Scheduler<R, Z> {
    pub fn new(runner: R, zone: Z) -> Self {
        Scheduler { runner, zone }
    }

    pub fn zone(&self) -> &Z {
        &self.zone
    }

    pub fn runner(&self) -> &R {
        &self.runner
    }

    /// The waiting routines' ids, in the order they will run.
    pub fn queued(routines: &[Routine]) -> Vec<String> {
        let mut waiting: Vec<&Routine> = routines.iter().filter(|r| r.pending.is_some()).collect();
        waiting.sort_by_key(|r| (r.pending.map(|p| p.due), r.id.clone()));
        waiting.into_iter().map(|r| r.id.clone()).collect()
    }

    /// Queues what is due (a missed series counts once, at its latest time) and starts the
    /// first queued run when nothing else runs. True when a routine changed.
    pub fn tick(&mut self, routines: &mut [Routine], now: i64) -> bool {
        let mut changed = false;
        for routine in routines.iter_mut().filter(|r| r.enabled) {
            let Some(mut due) = routine.next_run.filter(|&t| t <= now) else { continue };
            for _ in 0..100_000 {
                let next = routine.schedule.next_after(due, routine.created, &self.zone);
                if next > now {
                    break;
                }
                due = next;
            }
            routine.next_run = Some(routine.schedule.next_after(now, routine.created, &self.zone));
            if routine.pending.is_none() {
                routine.pending = Some(Pending { due, manual: false, retry: false });
            }
            changed = true;
        }
        for id in Self::queued(routines) {
            if self.runner.busy() {
                break;
            }
            let Some(routine) = routines.iter_mut().find(|r| r.id == id) else { continue };
            // A retry waits for its time.
            if routine.pending.is_some_and(|p| p.due > now) {
                continue;
            }
            let Some(pending) = routine.pending.take() else { continue };
            let late = !pending.manual && !pending.retry && now - pending.due > GRACE;
            let run = |session, outcome, detail| Run {
                due: pending.due, started: now, manual: pending.manual, late, session, outcome, finished: None, detail, retry: pending.retry,
            };
            changed = true;
            // Monitor mode: the command first; the model only when its output changed.
            if let Some(monitor) = routine.monitor.clone() {
                match self.runner.probe(routine, &monitor.command) {
                    Ok(output) => {
                        let hash = pycompat::text::sha256_hex(output.as_bytes());
                        let first = monitor.hash.is_none();
                        let same = monitor.hash.as_deref() == Some(hash.as_str());
                        if let Some(m) = routine.monitor.as_mut() {
                            m.previous = std::mem::take(&mut m.output);
                            m.hash = Some(hash);
                            m.output = output.chars().take(MONITOR_OUTPUT).collect();
                        }
                        if first || same {
                            let mut quiet = run(None, Outcome::Unchanged, Some(if first { "baseline".into() } else { "unchanged".into() }));
                            quiet.finished = Some(now);
                            routine.record(quiet);
                            continue;
                        }
                    }
                    Err(reason) => {
                        let mut failed = run(None, Outcome::NotStarted, Some(format!("monitor_failed: {reason}")));
                        failed.finished = Some(now);
                        routine.record(failed);
                        continue;
                    }
                }
            }
            match self.runner.start(routine, late) {
                Ok(session) => {
                    routine.record(run(Some(session), Outcome::Running, None));
                    break;
                }
                Err(reason) => {
                    let mut failed = run(None, Outcome::NotStarted, Some(reason));
                    failed.finished = Some(now);
                    routine.record(failed);
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests;
