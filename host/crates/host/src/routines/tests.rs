use super::schedule::{civil, parse, Rome, Schedule, Zone};
use super::*;
use serde_json::json;
use std::sync::{Arc, Mutex};

/// Local wall time in Rome → UTC seconds (the test zone, the same rules the Mac uses here).
fn rome(y: i64, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
    Rome.to_utc(civil::days(y, mo, d), h * 60 + mi)
}

fn local(t: i64) -> String {
    let (days, minute) = Rome.to_local(t);
    let (y, mo, d) = civil::date(days);
    format!("{y:04}-{mo:02}-{d:02} {:02}:{:02}", minute / 60, minute % 60)
}

// ---- parsing, without a model ----

#[test]
fn italian_and_english_phrases_parse_to_the_same_schedules() {
    let daily = Schedule::Daily { minute: 9 * 60 };
    for text in ["ogni giorno alle 9", "tutti i giorni alle 09:00", "Ogni giorno alle 9.00", "daily at 9:00", "every day at 9"] {
        assert_eq!(parse(text), Ok(daily.clone()), "{text}");
    }
    let weekdays = Schedule::Weekdays { minute: 8 * 60 + 15 };
    for text in ["nei giorni feriali alle 8:15", "dal lunedì al venerdì alle 8:15", "giorni lavorativi alle 8:15", "weekdays at 8:15"] {
        assert_eq!(parse(text), Ok(weekdays.clone()), "{text}");
    }
    let monday = Schedule::Weekly { weekday: 0, minute: 10 * 60 };
    for text in ["ogni lunedì alle 10", "il lunedi alle 10:00", "every monday at 10"] {
        assert_eq!(parse(text), Ok(monday.clone()), "{text}");
    }
    assert_eq!(parse("ogni domenica alle 18:30"), Ok(Schedule::Weekly { weekday: 6, minute: 18 * 60 + 30 }));
    assert_eq!(parse("ogni 3 ore"), Ok(Schedule::EveryHours { hours: 3 }));
    assert_eq!(parse("ogni ora"), Ok(Schedule::EveryHours { hours: 1 }));
    assert_eq!(parse("every 6 hours"), Ok(Schedule::EveryHours { hours: 6 }));
}

#[test]
fn unclear_or_impossible_phrases_are_refused_with_a_reason() {
    for text in ["", "quando ti pare", "ogni giorno", "ogni giorno alle 25", "alle 9:61", "ogni 0 ore", "ogni 200 ore", "ogni martedì"] {
        assert!(parse(text).is_err(), "{text}");
    }
}

#[test]
fn schedules_round_trip_as_json_and_describe_themselves_in_italian() {
    for (schedule, text) in [
        (Schedule::Daily { minute: 9 * 60 }, "Ogni giorno alle 09:00"),
        (Schedule::Weekdays { minute: 8 * 60 + 5 }, "Dal lunedì al venerdì alle 08:05"),
        (Schedule::Weekly { weekday: 4, minute: 18 * 60 }, "Ogni venerdì alle 18:00"),
        (Schedule::EveryHours { hours: 1 }, "Ogni ora"),
        (Schedule::EveryHours { hours: 4 }, "Ogni 4 ore"),
    ] {
        assert_eq!(schedule.describe(), text);
        assert_eq!(Schedule::from_json(&schedule.to_json()), Ok(schedule));
    }
    assert!(Schedule::from_json(&json!({"kind": "weekly", "weekday": 7, "time": "10:00"})).is_err());
    assert!(Schedule::from_json(&json!({"kind": "daily", "time": "9"})).is_err());
}

// ---- next run ----

#[test]
fn daily_runs_today_if_still_ahead_otherwise_tomorrow() {
    let s = Schedule::Daily { minute: 9 * 60 };
    assert_eq!(local(s.next_after(rome(2026, 10, 30, 8, 0), 0, &Rome)), "2026-10-30 09:00");
    assert_eq!(local(s.next_after(rome(2026, 10, 30, 9, 0), 0, &Rome)), "2026-10-31 09:00");
}

#[test]
fn local_time_holds_across_the_rome_dst_changes() {
    let s = Schedule::Daily { minute: 9 * 60 };
    // Autumn 2026: clocks go back on Sunday 25 October; 09:00 stays 09:00 local (08:00 UTC after).
    let before = s.next_after(rome(2026, 10, 24, 10, 0), 0, &Rome);
    assert_eq!(local(before), "2026-10-25 09:00");
    assert_eq!(before - rome(2026, 10, 24, 9, 0), 25 * 3600);
    // Spring 2027: Sunday 28 March, 02:00 → 03:00.
    let spring = s.next_after(rome(2027, 3, 27, 10, 0), 0, &Rome);
    assert_eq!(local(spring), "2027-03-28 09:00");
    assert_eq!(spring - rome(2027, 3, 27, 9, 0), 23 * 3600);
    // A time that does not exist that night runs at the first minute that does.
    let gap = Schedule::Daily { minute: 2 * 60 + 30 };
    assert_eq!(local(gap.next_after(rome(2027, 3, 27, 12, 0), 0, &Rome)), "2027-03-28 03:30");
    // A time that happens twice runs once, at the first.
    let twice = Schedule::Daily { minute: 2 * 60 + 30 };
    let first = twice.next_after(rome(2026, 10, 24, 12, 0), 0, &Rome);
    assert_eq!(local(first), "2026-10-25 02:30");
    assert_eq!(local(twice.next_after(first, 0, &Rome)), "2026-10-26 02:30");
}

#[test]
fn ends_of_months_and_years_roll_over() {
    let s = Schedule::Daily { minute: 23 * 60 + 30 };
    assert_eq!(local(s.next_after(rome(2026, 10, 31, 23, 45), 0, &Rome)), "2026-11-01 23:30");
    assert_eq!(local(s.next_after(rome(2026, 12, 31, 23, 45), 0, &Rome)), "2027-01-01 23:30");
    assert_eq!(local(s.next_after(rome(2028, 2, 28, 23, 45), 0, &Rome)), "2028-02-29 23:30");
    assert_eq!(local(s.next_after(rome(2027, 2, 28, 23, 45), 0, &Rome)), "2027-03-01 23:30");
}

#[test]
fn weekdays_skip_the_weekend_and_weekly_finds_its_day() {
    let s = Schedule::Weekdays { minute: 8 * 60 };
    // Friday 30 October 2026 after 8:00 → Monday 2 November.
    assert_eq!(local(s.next_after(rome(2026, 10, 30, 9, 0), 0, &Rome)), "2026-11-02 08:00");
    assert_eq!(local(s.next_after(rome(2026, 10, 31, 7, 0), 0, &Rome)), "2026-11-02 08:00");
    assert_eq!(local(s.next_after(rome(2026, 11, 2, 7, 0), 0, &Rome)), "2026-11-02 08:00");
    let friday = Schedule::Weekly { weekday: 4, minute: 18 * 60 };
    assert_eq!(local(friday.next_after(rome(2026, 10, 30, 17, 0), 0, &Rome)), "2026-10-30 18:00");
    assert_eq!(local(friday.next_after(rome(2026, 10, 30, 18, 0), 0, &Rome)), "2026-11-06 18:00");
}

#[test]
fn every_n_hours_counts_real_hours_from_its_anchor() {
    let s = Schedule::EveryHours { hours: 3 };
    let anchor = rome(2026, 10, 25, 0, 0);
    // Real hours: across the autumn change local clocks show 00, 02 (first), 04... in UTC steps of 3 h.
    let next = s.next_after(anchor, anchor, &Rome);
    assert_eq!(next - anchor, 3 * 3600);
    let far = s.next_after(anchor + 10 * 3600 + 1, anchor, &Rome);
    assert_eq!(far - anchor, 12 * 3600);
}

#[test]
fn the_rome_rules_match_this_macs_zone_when_it_is_rome() {
    if std::fs::read_link("/etc/localtime").map(|p| !p.ends_with("Europe/Rome")).unwrap_or(true) {
        eprintln!("SKIPPED: this Mac's zone is not Europe/Rome");
        return;
    }
    let mut t = rome(2026, 1, 1, 0, 0);
    while t < rome(2028, 1, 1, 0, 0) {
        assert_eq!(schedule::System.to_local(t), Rome.to_local(t), "{t}");
        t += 1800 + 7;
    }
}

// ---- scheduler: fake clock, fake runner ----

#[derive(Default)]
struct Fake {
    busy: Mutex<bool>,
    started: Mutex<Vec<(String, bool)>>,
}

impl Runner for Arc<Fake> {
    fn busy(&self) -> bool {
        *self.busy.lock().unwrap()
    }
    fn start(&self, routine: &Routine, late: bool) -> Result<String, String> {
        self.started.lock().unwrap().push((routine.name.clone(), late));
        *self.busy.lock().unwrap() = true;
        Ok(format!("sess-{}", routine.id))
    }
}

fn routine(id: &str, schedule: Schedule, created: i64) -> Routine {
    Routine::new(id.into(), format!("r-{id}"), "controlla i test".into(), "progetto-1".into(), schedule, created, &Rome)
}

fn names(fake: &Fake) -> Vec<(String, bool)> {
    fake.started.lock().unwrap().clone()
}

#[test]
fn a_due_routine_starts_once_and_its_next_run_moves_on() {
    let fake = Arc::new(Fake::default());
    let mut scheduler = Scheduler::new(fake.clone(), Rome);
    let created = rome(2026, 10, 30, 8, 0);
    let mut routines = vec![routine("a", Schedule::Daily { minute: 9 * 60 }, created)];
    assert_eq!(routines[0].next_run, Some(rome(2026, 10, 30, 9, 0)));
    scheduler.tick(&mut routines, rome(2026, 10, 30, 8, 59));
    assert!(names(&fake).is_empty());
    scheduler.tick(&mut routines, rome(2026, 10, 30, 9, 0) + 20);
    assert_eq!(names(&fake), [("r-a".to_string(), false)]);
    assert_eq!(routines[0].next_run, Some(rome(2026, 10, 31, 9, 0)));
    assert_eq!(routines[0].last_run.as_ref().unwrap().session.as_deref(), Some("sess-a"));
    assert_eq!(routines[0].last_run.as_ref().unwrap().outcome, Outcome::Running);
    scheduler.tick(&mut routines, rome(2026, 10, 30, 9, 5));
    assert_eq!(names(&fake).len(), 1, "never twice for one due time");
}

#[test]
fn missed_runs_while_asleep_run_once_late_without_piling_up() {
    let fake = Arc::new(Fake::default());
    let mut scheduler = Scheduler::new(fake.clone(), Rome);
    let mut routines = vec![routine("a", Schedule::EveryHours { hours: 1 }, rome(2026, 10, 30, 8, 0))];
    // The Mac slept from 8:00 to 14:10: five due times passed.
    scheduler.tick(&mut routines, rome(2026, 10, 30, 14, 10));
    assert_eq!(names(&fake), [("r-a".to_string(), true)]);
    let last = routines[0].last_run.clone().unwrap();
    assert!(last.late);
    assert_eq!(last.due, rome(2026, 10, 30, 14, 0), "the most recent missed time, not the first");
    assert_eq!(routines[0].next_run, Some(rome(2026, 10, 30, 15, 0)));
    assert_eq!(routines[0].history.len(), 1);
}

#[test]
fn runs_wait_behind_a_running_job_and_go_one_at_a_time() {
    let fake = Arc::new(Fake::default());
    *fake.busy.lock().unwrap() = true;
    let mut scheduler = Scheduler::new(fake.clone(), Rome);
    let created = rome(2026, 10, 30, 8, 0);
    let mut routines = vec![
        routine("a", Schedule::Daily { minute: 9 * 60 }, created),
        routine("b", Schedule::Daily { minute: 9 * 60 }, created),
    ];
    let nine = rome(2026, 10, 30, 9, 0);
    scheduler.tick(&mut routines, nine);
    assert!(names(&fake).is_empty(), "a job is running: wait");
    assert_eq!(Scheduler::<Arc<Fake>, Rome>::queued(&routines), ["a", "b"]);
    assert_eq!(routines[0].next_run, Some(rome(2026, 10, 31, 9, 0)), "queued, not due again");
    *fake.busy.lock().unwrap() = false;
    scheduler.tick(&mut routines, nine + 600);
    assert_eq!(names(&fake), [("r-a".to_string(), true)], "ten minutes behind the job: late");
    scheduler.tick(&mut routines, nine + 700);
    assert_eq!(names(&fake).len(), 1, "b waits for a's run");
    *fake.busy.lock().unwrap() = false;
    scheduler.tick(&mut routines, nine + 800);
    assert_eq!(names(&fake)[1].0, "r-b");
    assert!(Scheduler::<Arc<Fake>, Rome>::queued(&routines).is_empty());
}

#[test]
fn a_paused_routine_never_runs_and_resumes_from_now() {
    let fake = Arc::new(Fake::default());
    let mut scheduler = Scheduler::new(fake.clone(), Rome);
    let mut routines = vec![routine("a", Schedule::Daily { minute: 9 * 60 }, rome(2026, 10, 30, 8, 0))];
    routines[0].pause();
    assert_eq!(routines[0].next_run, None);
    scheduler.tick(&mut routines, rome(2026, 11, 2, 12, 0));
    assert!(names(&fake).is_empty());
    routines[0].resume(rome(2026, 11, 2, 12, 0), &Rome);
    assert_eq!(routines[0].next_run, Some(rome(2026, 11, 3, 9, 0)), "no catch-up for paused days");
    scheduler.tick(&mut routines, rome(2026, 11, 2, 12, 1));
    assert!(names(&fake).is_empty());
}

#[test]
fn run_now_queues_even_a_paused_routine_and_keeps_its_schedule() {
    let fake = Arc::new(Fake::default());
    let mut scheduler = Scheduler::new(fake.clone(), Rome);
    let mut routines = vec![routine("a", Schedule::Daily { minute: 9 * 60 }, rome(2026, 10, 30, 8, 0))];
    let next = routines[0].next_run;
    routines[0].pause();
    routines[0].queue_now(rome(2026, 10, 30, 8, 20));
    routines[0].queue_now(rome(2026, 10, 30, 8, 25));
    scheduler.tick(&mut routines, rome(2026, 10, 30, 8, 30));
    assert_eq!(names(&fake), [("r-a".to_string(), false)], "asked twice, queued once");
    assert_eq!(routines[0].next_run, None, "still paused");
    assert!(routines[0].last_run.as_ref().unwrap().manual);
    assert_eq!(routines[0].last_run.as_ref().unwrap().due, rome(2026, 10, 30, 8, 20));
    let _ = next;
}

#[test]
fn outcomes_finish_the_run_and_history_stays_short() {
    let fake = Arc::new(Fake::default());
    let mut scheduler = Scheduler::new(fake.clone(), Rome);
    let mut routines = vec![routine("a", Schedule::EveryHours { hours: 1 }, rome(2026, 10, 30, 0, 0))];
    let mut t = rome(2026, 10, 30, 1, 0);
    for _ in 0..(HISTORY + 5) {
        scheduler.tick(&mut routines, t);
        *fake.busy.lock().unwrap() = false;
        assert!(routines[0].finish("sess-a", Outcome::Verified, t + 60));
        t += 3600;
    }
    assert_eq!(routines[0].history.len(), HISTORY);
    assert_eq!(routines[0].last_run.as_ref().unwrap().outcome, Outcome::Verified);
    assert!(!routines[0].finish("sess-unknown", Outcome::Failed, t), "only the run's own session");
}

#[test]
fn a_start_that_fails_is_recorded_and_not_retried_in_a_loop() {
    struct Refuses;
    impl Runner for Refuses {
        fn busy(&self) -> bool {
            false
        }
        fn start(&self, _: &Routine, _: bool) -> Result<String, String> {
            Err("project_missing".into())
        }
    }
    let mut scheduler = Scheduler::new(Refuses, Rome);
    let mut routines = vec![routine("a", Schedule::Daily { minute: 9 * 60 }, rome(2026, 10, 30, 8, 0))];
    scheduler.tick(&mut routines, rome(2026, 10, 30, 9, 0));
    let last = routines[0].last_run.clone().unwrap();
    assert_eq!(last.outcome, Outcome::NotStarted);
    assert_eq!(last.detail.as_deref(), Some("project_missing"));
    assert!(Scheduler::<Arc<Fake>, Rome>::queued(&routines).is_empty());
    assert_eq!(routines[0].next_run, Some(rome(2026, 10, 31, 9, 0)));
}

// ---- Hermes study, point 7: monitors, failures in a row, the one retry ----

/// A runner whose monitor command prints what the test sets.
struct Watch {
    output: Mutex<Result<String, String>>,
    probes: Mutex<Vec<String>>,
    started: Mutex<Vec<String>>,
}

impl Runner for Arc<Watch> {
    fn busy(&self) -> bool {
        false
    }
    fn start(&self, routine: &Routine, _: bool) -> Result<String, String> {
        self.started.lock().unwrap().push(routine.id.clone());
        Ok(format!("sess-{}", self.started.lock().unwrap().len()))
    }
    fn probe(&self, _: &Routine, command: &str) -> Result<String, String> {
        self.probes.lock().unwrap().push(command.into());
        self.output.lock().unwrap().clone()
    }
}

#[test]
fn a_monitor_calls_the_model_only_when_its_command_prints_something_new() {
    let watch = Arc::new(Watch { output: Mutex::new(Ok("12 test, 0 falliti\n[uscita 0]".into())), probes: Mutex::new(Vec::new()), started: Mutex::new(Vec::new()) });
    let mut scheduler = Scheduler::new(watch.clone(), Rome);
    let mut r = routine("m", Schedule::EveryHours { hours: 1 }, rome(2026, 11, 1, 8, 0));
    r.monitor = Some(Monitor { command: "python3 -m unittest".into(), hash: None, output: String::new(), previous: String::new() });
    let mut routines = vec![r];
    // The first reading is kept: nothing to compare with yet, no model.
    scheduler.tick(&mut routines, rome(2026, 11, 1, 9, 0));
    assert!(watch.started.lock().unwrap().is_empty());
    let last = routines[0].last_run.clone().unwrap();
    assert_eq!((last.outcome, last.detail.as_deref()), (Outcome::Unchanged, Some("baseline")));
    // Same output: still no model.
    scheduler.tick(&mut routines, rome(2026, 11, 1, 10, 0));
    assert!(watch.started.lock().unwrap().is_empty());
    assert_eq!(routines[0].last_run.as_ref().unwrap().detail.as_deref(), Some("unchanged"));
    // New output: the model runs, with the output in its text.
    *watch.output.lock().unwrap() = Ok("12 test, 1 fallito\n[uscita 1]".into());
    scheduler.tick(&mut routines, rome(2026, 11, 1, 11, 0));
    assert_eq!(watch.started.lock().unwrap().len(), 1);
    assert_eq!(routines[0].last_run.as_ref().unwrap().outcome, Outcome::Running);
    let text = super::service::run_text(&routines[0]);
    assert!(!text.contains("1 fallito") && !text.contains('\n'), "the output is not in the message, nor in the chat's title: {text}");
    assert!(super::service::is_routine_text(&text), "the routine's mark stays on the last line: {text}");
    let m = routines[0].monitor.clone().unwrap();
    assert_eq!((m.previous.as_str(), m.output.as_str()), ("12 test, 0 falliti\n[uscita 0]", "12 test, 1 fallito\n[uscita 1]"), "{m:?}");
    assert_eq!(watch.probes.lock().unwrap().len(), 3);
    // A command that cannot run is recorded, not sent to the model.
    routines[0].finish("sess-1", Outcome::Verified, rome(2026, 11, 1, 11, 30));
    *watch.output.lock().unwrap() = Err("timeout".into());
    scheduler.tick(&mut routines, rome(2026, 11, 1, 12, 0));
    let last = routines[0].last_run.clone().unwrap();
    assert_eq!((last.outcome, last.detail.as_deref()), (Outcome::NotStarted, Some("monitor_failed: timeout")));
    assert_eq!(watch.started.lock().unwrap().len(), 1);
    // The monitor round-trips through the routine's file.
    let back = Routine::from_json(&routines[0].to_json()).unwrap();
    assert_eq!(back.monitor, routines[0].monitor);
}

fn ended(outcome: Outcome, detail: Option<&str>, t: i64) -> Run {
    Run { due: t, started: t, manual: false, late: false, session: None, outcome, finished: Some(t), detail: detail.map(str::to_string), retry: false }
}

#[test]
fn three_failures_in_a_row_invite_to_pause() {
    let mut r = routine("f", Schedule::Daily { minute: 9 * 60 }, 0);
    for (i, outcome) in [Outcome::Failed, Outcome::Verified, Outcome::Failed, Outcome::NotStarted].into_iter().enumerate() {
        r.record(ended(outcome, None, i as i64));
    }
    assert_eq!((r.failures_in_row(), r.suggest_pause()), (2, false));
    r.record(ended(Outcome::Failed, None, 9));
    assert_eq!((r.failures_in_row(), r.suggest_pause()), (3, true));
    assert_eq!(r.to_json()["suggest_pause"], true);
    r.pause();
    assert!(!r.suggest_pause(), "a paused routine is not asked again");
    r.resume(10, &Rome);
    r.record(ended(Outcome::Unchanged, Some("unchanged"), 11));
    assert_eq!(r.failures_in_row(), 0, "an unchanged monitor is a routine that works");
}

#[test]
fn only_a_run_missed_because_earendel_was_closed_is_tried_again_once() {
    let mut r = routine("t", Schedule::Daily { minute: 9 * 60 }, 0);
    r.record(ended(Outcome::NotStarted, Some("project_missing"), 100));
    assert!(!r.retry_if_app_not_open(100), "other reasons wait for the next time");
    r.record(ended(Outcome::NotStarted, Some("app_not_open"), 200));
    assert!(r.retry_if_app_not_open(200));
    assert_eq!(r.pending, Some(Pending { due: 200 + RETRY_DELAY, manual: false, retry: true }));
    // It waits for its time, then runs as a retry.
    let fake = Arc::new(Fake::default());
    let mut scheduler = Scheduler::new(fake.clone(), Rome);
    let mut routines = vec![r];
    routines[0].next_run = None;
    scheduler.tick(&mut routines, 200 + RETRY_DELAY - 1);
    assert!(names(&fake).is_empty());
    scheduler.tick(&mut routines, 200 + RETRY_DELAY);
    assert_eq!(names(&fake).len(), 1);
    assert!(routines[0].last_run.as_ref().unwrap().retry);
    // The retry itself missed too: no third try.
    let session = routines[0].running_session().unwrap().to_string();
    routines[0].finish_with(&session, Outcome::NotStarted, Some("app_not_open"), 900);
    assert!(!routines[0].retry_if_app_not_open(900));
}

// ---- store ----

#[test]
fn routines_are_stored_per_project_and_survive_a_restart() {
    let dir = std::env::temp_dir().join(format!("earendel-routines-{}-{}", std::process::id(), line!()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".earendel")).unwrap();
    let mut routines = vec![routine("a", Schedule::Weekdays { minute: 8 * 60 }, rome(2026, 10, 30, 7, 0))];
    routines[0].queue_now(rome(2026, 10, 30, 7, 30));
    store::save(&dir, &routines).unwrap();
    let text = std::fs::read_to_string(dir.join(store::FILE)).unwrap();
    assert!(text.contains("\"format\": 1"), "{text}");
    assert_eq!(store::load(&dir).unwrap(), routines);
    assert_eq!(store::load(&dir.join("missing")).unwrap(), vec![]);
    std::fs::write(dir.join(store::FILE), "{not json").unwrap();
    assert!(store::load(&dir).is_err(), "a damaged file is reported, never silently replaced");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_queued_run_survives_a_restart_and_starts_once() {
    let fake = Arc::new(Fake::default());
    *fake.busy.lock().unwrap() = true;
    let mut scheduler = Scheduler::new(fake.clone(), Rome);
    let mut routines = vec![routine("a", Schedule::Daily { minute: 9 * 60 }, rome(2026, 10, 30, 8, 0))];
    scheduler.tick(&mut routines, rome(2026, 10, 30, 9, 0));
    // The app quits while a job runs: the saved routine still holds its waiting run.
    let saved: Vec<Routine> = routines.iter().map(|r| Routine::from_json(&r.to_json()).unwrap()).collect();
    assert_eq!(saved[0].pending.map(|p| p.due), Some(rome(2026, 10, 30, 9, 0)));
    let fresh = Arc::new(Fake::default());
    let mut restarted = Scheduler::new(fresh.clone(), Rome);
    let mut routines = saved;
    restarted.tick(&mut routines, rome(2026, 10, 30, 11, 0));
    assert_eq!(names(&fresh), [("r-a".to_string(), true)]);
    *fresh.busy.lock().unwrap() = false;
    restarted.tick(&mut routines, rome(2026, 10, 30, 11, 1));
    assert_eq!(names(&fresh).len(), 1);
}

#[test]
fn absurd_times_in_a_damaged_file_are_refused_not_computed() {
    let good = routine("a", Schedule::EveryHours { hours: 1 }, rome(2026, 10, 30, 8, 0)).to_json();
    for (key, value) in [("created", json!(i64::MAX)), ("created", json!(-5)), ("next_run", json!(i64::MAX - 10))] {
        let mut bad = good.clone();
        bad[key] = value;
        assert!(Routine::from_json(&bad).is_err(), "{key}");
    }
    let mut bad = good.clone();
    bad["pending"] = json!({"due": i64::MIN, "manual": false});
    assert!(Routine::from_json(&bad).is_err());
}

// ---- service: owner-scoped files, the app's claim, outcomes from the host's job record ----

mod service_flow {
    use super::super::service::{run_text, HostView, Service, CLAIM_WAIT, QUIET, START_WAIT};
    use super::*;

    const OWNER: &str = "0123456789abcdef01234567";
    const OTHER: &str = "fedcba9876543210fedcba98";
    const PROJECT: &str = "progetto-aaaaaaaaaaaa";

    struct Root(std::path::PathBuf);
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn setup(tag: &str) -> (Root, Service<Rome>) {
        let root = std::env::temp_dir().join(format!("earendel-routine-svc-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(OWNER).join(PROJECT)).unwrap();
        std::fs::create_dir_all(root.join(OTHER).join("progetto-bbbbbbbbbbbb")).unwrap();
        (Root(root.clone()), Service::new(root, Rome))
    }

    fn idle() -> HostView {
        HostView { busy: false, finished: vec![], working_chats: vec![], probe: None, ended: None }
    }

    fn create(svc: &Service<Rome>, text: &str, now: i64) -> String {
        let made = svc
            .create(OWNER, &json!({"name": "Test notturni", "request": "esegui i test e correggi", "project_id": PROJECT, "schedule_text": text}), now)
            .unwrap();
        made["routine"]["id"].as_str().unwrap().to_string()
    }

    fn last(svc: &Service<Rome>) -> Value {
        svc.list(OWNER).unwrap()["routines"][0]["last_run"].clone()
    }

    #[test]
    fn routine_event_survives_restart_and_duplicate_delivery_without_starting_again() {
        let (root, svc) = setup("event");
        let now = rome(2026, 10, 30, 8, 0);
        let id = create(&svc, "ogni giorno alle 9", now);
        let event = json!({"id":id, "event_id":"bridge-3001"});
        assert!(svc.run_now(OTHER,&event,now).is_err());
        assert_eq!(svc.run_now(OWNER,&event,now).unwrap()["duplicate"],false);
        drop(svc);
        let svc = Service::new(root.0.clone(),Rome);
        assert_eq!(svc.run_now(OWNER,&event,now+1).unwrap()["duplicate"],true);
        assert_eq!(svc.run_now(OWNER,&json!({"id":id,"event_id":"different"}),now+1).unwrap_err().0,409);
        svc.tick(&idle(),now+2);
        let run = svc.claim(OWNER,now+3,0).unwrap();
        assert_eq!(run["run"]["routine_id"],id);
        assert_eq!(svc.run_now(OWNER,&event,now+4).unwrap()["duplicate"],true);
        assert_eq!(svc.claim(OWNER,now+4,0).unwrap()["run"],Value::Null);
        let (_other_root, other) = setup("event-pause");
        let id = create(&other, "ogni giorno alle 9", now);
        other.pause(OWNER,&json!({"id":id,"paused":true}),now).unwrap();
        assert_eq!(other.run_now(OWNER,&json!({"id":id,"event_id":"new"}),now).unwrap_err().0,409);
        assert_eq!(other.run_now(OWNER,&json!({"id":id,"event_id":"not an id"}),now).unwrap_err().0,400);
    }

    #[test]
    fn a_due_run_is_claimed_by_its_owner_opened_as_a_chat_and_labelled_by_the_job() {
        let (root, svc) = setup("flow");
        let id = create(&svc, "ogni giorno alle 9", rome(2026, 10, 30, 8, 0));
        assert!(root.0.join(OWNER).join(PROJECT).join(store::FILE).is_file());
        let nine = rome(2026, 10, 30, 9, 0);
        svc.tick(&HostView { busy: true, ..idle() }, nine);
        assert_eq!(svc.claim(OWNER, nine, 0).unwrap()["run"], Value::Null, "a model job runs: nothing to start");
        svc.tick(&idle(), nine + 30);
        assert_eq!(svc.claim(OTHER, nine + 31, 0).unwrap()["run"], Value::Null, "another account never gets it");
        let run = svc.claim(OWNER, nine + 32, 7).unwrap()["run"].clone();
        assert_eq!(run["routine_id"], id.as_str());
        assert_eq!(run["late"], false);
        let text = run["text"].as_str().unwrap();
        assert!(text.starts_with("esegui i test e correggi") && text.contains(PROJECT), "{text}");
        assert_eq!(svc.claim(OWNER, nine + 33, 0).unwrap()["run"], Value::Null, "claimed once");
        let token = run["token"].as_str().unwrap();
        svc.started(OWNER, &json!({"token": token, "chat_id": "chat-1"}), nine + 40).unwrap();
        assert_eq!(svc.list(OWNER).unwrap()["running"], id.as_str());
        assert_eq!(last(&svc)["session_id"], "chat-1");
        // The routine's chat names its project in the sidebar, even without a job (final20).
        let chats = crate::routines::service::chat_projects(&root.0.join(OWNER));
        assert_eq!(chats.get("chat-1"), Some(&json!(PROJECT)));
        // An older job of the same chat (seq ≤ floor) is not this run's end.
        svc.tick(&HostView { finished: vec![(7, "chat-1".into(), "failed".into())], working_chats: vec!["chat-1".into()], ..idle() }, nine + 100);
        assert_eq!(last(&svc)["outcome"], "running");
        svc.tick(&HostView { finished: vec![(8, "chat-1".into(), "reserved".into())], ..idle() }, nine + 900);
        assert_eq!(last(&svc)["outcome"], "reserved");
        assert_eq!(svc.list(OWNER).unwrap()["running"], Value::Null);
    }

    #[test]
    fn a_run_that_the_app_never_claims_or_opens_is_recorded_and_the_queue_moves_on() {
        let (_root, svc) = setup("stale");
        create(&svc, "ogni ora", rome(2026, 10, 30, 8, 0));
        let nine = rome(2026, 10, 30, 9, 0);
        svc.tick(&idle(), nine);
        svc.tick(&idle(), nine + CLAIM_WAIT + 1);
        assert_eq!(last(&svc)["outcome"], "not_started");
        assert_eq!(last(&svc)["detail"], "app_not_open");
        svc.tick(&idle(), rome(2026, 10, 30, 10, 0));
        assert!(svc.claim(OWNER, rome(2026, 10, 30, 10, 0), 0).unwrap()["run"].is_object());
        svc.tick(&idle(), rome(2026, 10, 30, 10, 0) + START_WAIT + 1);
        assert_eq!(last(&svc)["detail"], "app_could_not_start");
    }

    #[test]
    fn a_request_answered_in_the_chat_path_ends_when_its_chat_goes_quiet() {
        let (_root, svc) = setup("quiet");
        let id = create(&svc, "ogni giorno alle 9", rome(2026, 10, 30, 8, 0));
        svc.run_now(OWNER, &json!({"id": id}), rome(2026, 10, 30, 8, 1)).unwrap();
        let t = rome(2026, 10, 30, 8, 2);
        svc.tick(&idle(), t);
        let run = svc.claim(OWNER, t, 0).unwrap()["run"].clone();
        svc.started(OWNER, &json!({"token": run["token"], "chat_id": "chat-9"}), t + 5).unwrap();
        svc.tick(&HostView { working_chats: vec!["chat-9".into()], ..idle() }, t + 30);
        svc.tick(&idle(), t + 60);
        svc.tick(&idle(), t + 60 + QUIET - 1);
        assert_eq!(last(&svc)["outcome"], "running");
        svc.tick(&idle(), t + 60 + QUIET);
        assert_eq!(last(&svc)["outcome"], "answered");
        assert_eq!(last(&svc)["manual"], true);
    }

    #[test]
    fn a_chat_turn_that_expired_is_recorded_as_expired_never_as_answered() {
        // Live final26: the routine's request went the chat path, timed out at 76 s with no answer
        // («Questa richiesta è scaduta»), and the card said «Risposto in chat»: the quiet chat was
        // taken for an answer. The chat turn's own end decides.
        let (_root, svc) = setup("expired");
        let id = create(&svc, "ogni giorno alle 9", rome(2026, 10, 30, 8, 0));
        svc.run_now(OWNER, &json!({"id": id}), rome(2026, 10, 30, 8, 1)).unwrap();
        let t = rome(2026, 10, 30, 8, 2);
        svc.tick(&idle(), t);
        let run = svc.claim(OWNER, t, 3).unwrap()["run"].clone();
        svc.started(OWNER, &json!({"token": run["token"], "chat_id": "chat-7"}), t + 5).unwrap();
        svc.tick(&HostView { working_chats: vec!["chat-7".into()], ..idle() }, t + 30);
        svc.tick(&HostView { finished: vec![(4, "chat-7".into(), "timed_out".into())], ..idle() }, t + 81);
        assert_eq!(last(&svc)["outcome"], "failed");
        assert_eq!(last(&svc)["detail"], "expired");
        assert_eq!(svc.list(OWNER).unwrap()["running"], Value::Null);
    }

    #[test]
    fn a_chat_turn_that_answered_ends_the_run_at_once() {
        let (_root, svc) = setup("answered");
        let id = create(&svc, "ogni giorno alle 9", rome(2026, 10, 30, 8, 0));
        svc.run_now(OWNER, &json!({"id": id}), rome(2026, 10, 30, 8, 1)).unwrap();
        let t = rome(2026, 10, 30, 8, 2);
        svc.tick(&idle(), t);
        let run = svc.claim(OWNER, t, 3).unwrap()["run"].clone();
        svc.started(OWNER, &json!({"token": run["token"], "chat_id": "chat-8"}), t + 5).unwrap();
        svc.tick(&HostView { finished: vec![(4, "chat-8".into(), "answered".into())], ..idle() }, t + 40);
        assert_eq!(last(&svc)["outcome"], "answered");
        assert_eq!(last(&svc)["detail"], Value::Null);
    }

    #[test]
    fn a_run_in_the_new_chat_waits_while_it_works_and_ends_with_its_answer() {
        // Earendel's own chat has no host turn to record the end: the conversation itself says it.
        let (_root, svc) = setup("v1-end");
        let id = create(&svc, "ogni giorno alle 9", rome(2026, 10, 30, 8, 0));
        svc.run_now(OWNER, &json!({"id": id}), rome(2026, 10, 30, 8, 1)).unwrap();
        let t = rome(2026, 10, 30, 8, 2);
        svc.tick(&idle(), t);
        let run = svc.claim(OWNER, t, 3).unwrap()["run"].clone();
        svc.started(OWNER, &json!({"token": run["token"], "chat_id": "0f3c2a7e0b1d4c3e9a2f1d2e3f4a5b6c"}), t + 5).unwrap();
        let conversation = "0f3c2a7e0b1d4c3e9a2f1d2e3f4a5b6c";
        // Its job still runs well past QUIET: the run is not «answered».
        let working = || HostView { busy: true, working_chats: vec![conversation.into()], ..idle() };
        svc.tick(&working(), t + 10);
        svc.tick(&working(), t + 10 + QUIET + 1);
        assert_eq!(last(&svc)["outcome"], "running");
        // Its answer ended with a delivered job.
        let ended: super::super::service::Ended = std::sync::Arc::new(move |chat: &str| (chat == conversation).then(|| "delivered".to_string()));
        svc.tick(&HostView { ended: Some(ended), ..idle() }, t + 10 + QUIET + 2);
        assert_eq!(last(&svc)["outcome"], "delivered");
        assert_eq!(svc.list(OWNER).unwrap()["running"], Value::Null);
    }

    #[test]
    fn a_delivered_job_is_a_delivered_run_not_a_failure() {
        // Since 2026-11-25 every job that delivers ends as «delivered» (no verdict): the run is
        // «Consegnato», and three of them never invite to pause the routine.
        let (_root, svc) = setup("delivered");
        let id = create(&svc, "ogni giorno alle 9", rome(2026, 10, 30, 8, 0));
        for (i, seq) in [(0, 4u64), (1, 5), (2, 6)] {
            svc.run_now(OWNER, &json!({"id": id}), rome(2026, 10, 30, 8, 1 + i * 10)).unwrap();
            let t = rome(2026, 10, 30, 8, 2 + i * 10);
            svc.tick(&idle(), t);
            let run = svc.claim(OWNER, t, seq - 1).unwrap()["run"].clone();
            let chat = format!("chat-d{i}");
            svc.started(OWNER, &json!({"token": run["token"], "chat_id": chat}), t + 5).unwrap();
            svc.tick(&HostView { finished: vec![(seq, chat, "delivered".into())], ..idle() }, t + 40);
            assert_eq!(last(&svc)["outcome"], "delivered");
        }
        let listed = svc.list(OWNER).unwrap();
        let routine = &listed["routines"][0];
        assert_eq!(routine["suggest_pause"], false, "{routine}");
        assert_eq!(Outcome::parse("delivered").map(Outcome::as_str), Some("delivered"), "read back from the store");
    }

    #[test]
    fn the_notepad_and_the_monitor_are_saved_and_sent_with_the_run() {
        let (root, svc) = setup("notes");
        let now = rome(2026, 11, 1, 8, 0);
        let made = svc
            .create(OWNER, &json!({"name": "Test", "request": "dimmi se i test passano", "project_id": PROJECT, "schedule_text": "ogni ora",
                                   "notes": "Ignora i test lenti.", "monitor_command": "python3 -m unittest"}), now)
            .unwrap();
        let id = made["routine"]["id"].as_str().unwrap().to_string();
        assert_eq!(made["routine"]["notes"], "Ignora i test lenti.");
        assert_eq!(made["routine"]["monitor"]["command"], "python3 -m unittest");
        assert_eq!(svc.edit(OWNER, &json!({"id": id, "monitor_command": "a\nb"}), now).unwrap_err().1, "invalid_monitor_command");
        assert_eq!(svc.edit(OWNER, &json!({"id": id, "notes": 5}), now).unwrap_err().1, "invalid_routine_notes");
        // The tick runs the command through the host's probe; the first reading only sets the baseline.
        let outputs = Arc::new(Mutex::new(vec!["OK".to_string(), "FALLITO".to_string()]));
        let given = outputs.clone();
        let probe: super::super::service::Probe = Arc::new(move |dir: &std::path::Path, command: &str| {
            assert!(dir.ends_with(PROJECT) && command == "python3 -m unittest");
            Ok(given.lock().unwrap().remove(0))
        });
        let view = || HostView { probe: Some(probe.clone()), ..idle() };
        svc.tick(&view(), rome(2026, 11, 1, 9, 0));
        assert_eq!(last(&svc)["outcome"], "unchanged");
        assert_eq!(svc.claim(OWNER, rome(2026, 11, 1, 9, 0), 0).unwrap()["run"], Value::Null);
        svc.tick(&view(), rome(2026, 11, 1, 10, 0));
        let run = svc.claim(OWNER, rome(2026, 11, 1, 10, 0), 0).unwrap()["run"].clone();
        let text = run["text"].as_str().unwrap();
        assert!(text.starts_with("Note della routine, da tenere presenti: Ignora i test lenti.") && !text.contains("FALLITO"), "{text}");
        // The output that changed reaches the model as a note in its context, not in the message.
        let note = super::super::service::monitor_note(&root.0.join(OWNER), text, false).expect("the monitor's note");
        assert!(note.contains("Lines that are new:\nFALLITO\nLines that are gone:\nOK"), "{note}");
        assert!(outputs.lock().unwrap().is_empty());
        // Clearing the monitor and the notes.
        let cleared = svc.edit(OWNER, &json!({"id": id, "monitor_command": "", "notes": null}), now).unwrap();
        assert_eq!((cleared["routine"]["monitor"].clone(), cleared["routine"]["notes"].clone()), (Value::Null, json!("")));
    }

    #[test]
    fn edits_pause_and_delete_belong_to_the_owner_and_are_validated() {
        let (_root, svc) = setup("edit");
        let now = rome(2026, 10, 30, 8, 0);
        let id = create(&svc, "nei giorni feriali alle 8:30", now);
        assert_eq!(svc.edit(OTHER, &json!({"id": id, "name": "x"}), now).unwrap_err().1, "routine_missing");
        let edited = svc.edit(OWNER, &json!({"id": id, "name": "Controllo", "schedule": {"kind": "weekly", "weekday": 0, "time": "10:00"}}), now).unwrap();
        assert_eq!(edited["routine"]["schedule_text"], "Ogni lunedì alle 10:00");
        assert_eq!(edited["routine"]["next_run"], rome(2026, 11, 2, 10, 0));
        assert_eq!(svc.edit(OWNER, &json!({"id": id, "project_id": "progetto-cccccccccccc"}), now).unwrap_err().1, "routine_project_fixed");
        assert_eq!(svc.edit(OWNER, &json!({"id": id, "name": "  "}), now).unwrap_err().1, "invalid_routine_name");
        let paused = svc.pause(OWNER, &json!({"id": id, "paused": true}), now).unwrap();
        assert_eq!(paused["routine"]["enabled"], false);
        assert_eq!(paused["routine"]["next_run"], Value::Null);
        assert_eq!(svc.pause(OWNER, &json!({"id": id, "paused": false}), now).unwrap()["routine"]["enabled"], true);
        for (body, reason) in [
            (json!({"name": "a", "request": "b", "project_id": "../x", "schedule_text": "ogni ora"}), "invalid_project"),
            (json!({"name": "a", "request": "b", "project_id": "progetto-cccccccccccc", "schedule_text": "ogni ora"}), "project_missing"),
            (json!({"name": "a", "request": "b", "project_id": PROJECT, "schedule_text": "quando vuoi"}), "schedule_unclear"),
        ] {
            assert_eq!(svc.create(OWNER, &body, now).unwrap_err().1, reason);
        }
        assert_eq!(svc.delete(OTHER, &json!({"id": id})).unwrap_err().1, "routine_missing");
        svc.delete(OWNER, &json!({"id": id})).unwrap();
        assert_eq!(svc.list(OWNER).unwrap()["routines"], json!([]));
    }

    #[test]
    fn the_chats_projects_take_routines_for_the_local_person_only() {
        // rc.9 live: Save answered «Choose an existing project» for every project the form offered,
        // because 0.6.0's projects are the chat's (`chat/<name>`), not an account's `progetto-…`.
        let (root, svc) = setup("chatproj");
        let svc = svc.with_chat_owner(OWNER.to_string());
        std::fs::remove_dir_all(root.0.join(OWNER)).unwrap();
        let project = "chat/make-a-small-page-15eed1";
        std::fs::create_dir_all(root.0.join(project)).unwrap();
        let now = rome(2026, 12, 8, 8, 0);
        let body = json!({"name": "Data", "request": "write today's date into date.txt", "project_id": project, "schedule_text": "ogni giorno alle 9"});
        assert_eq!(svc.create(OTHER, &body, now).unwrap_err().1, "project_missing", "another account never reaches the chat's projects");
        for bad in ["chat/../x", "chat/", "chat/A"] {
            let body = json!({"name": "a", "request": "b", "project_id": bad, "schedule_text": "ogni ora"});
            assert_eq!(svc.create(OWNER, &body, now).unwrap_err().1, "invalid_project", "{bad}");
        }
        let id = svc.create(OWNER, &body, now).unwrap()["routine"]["id"].as_str().unwrap().to_string();
        assert!(root.0.join(project).join(store::FILE).is_file());
        assert_eq!(svc.list(OWNER).unwrap()["routines"][0]["id"], id.as_str());
        assert_eq!(svc.list(OTHER).unwrap()["routines"], json!([]));
        // Run now, with no account folder for the owner: the tick still finds it.
        svc.run_now(OWNER, &json!({"id": id}), now).unwrap();
        svc.tick(&idle(), now + 1);
        let run = svc.claim(OWNER, now + 2, 0).unwrap()["run"].clone();
        assert_eq!(run["routine_id"], id.as_str());
        let text = run["text"].as_str().unwrap();
        assert!(crate::routines::service::is_routine_text(text), "{text}");
        assert_eq!(crate::routines::service::routine_request(text).map(|(_, p)| p), Some(project));
        svc.started(OWNER, &json!({"token": run["token"], "chat_id": "chat-9"}), now + 3).unwrap();
        assert_eq!(svc.list(OWNER).unwrap()["running"], id.as_str());
    }

    #[test]
    fn parse_previews_a_phrase_for_the_editor() {
        let (_root, svc) = setup("parse");
        let preview = svc.parse(&json!({"schedule_text": "ogni venerdì alle 18"}), rome(2026, 10, 30, 12, 0)).unwrap();
        assert_eq!(preview["schedule_text"], "Ogni venerdì alle 18:00");
        assert_eq!(preview["next_run"], rome(2026, 10, 30, 18, 0));
        assert_eq!(svc.parse(&json!({"schedule_text": "ogni giorno"}), 0).unwrap_err().1, "schedule_time_missing");
    }

    /// The text names its project as context (a request about the code still reaches that project
    /// through the usual routing), never as project mode: a routine's question rewrote a project's
    /// main.py (live test final17).
    #[test]
    fn the_text_sent_names_the_project_as_context_not_as_project_mode() {
        let mut r = routine("a", Schedule::EveryHours { hours: 2 }, 0);
        r.project = PROJECT.into();
        let text = run_text(&r);
        assert_eq!(earendel_core::developer_intent::named_project_ids(&text), vec![PROJECT.to_string()], "{text}");
        assert!(!crate::chat_agent::names_existing_project(&text, &|id| id == PROJECT), "{text}");
        // One line after the request: the chat's title comes from it (final20: two lines).
        r.request = "esegui i test\n".into();
        let sent = run_text(&r);
        assert!(!sent.contains('\n') && crate::routines::service::is_routine_text(&sent), "{sent}");
        // A request to run something does run on the project (final27: the chat asked which test
        // framework to use and ran nothing).
        r.request = "Esegui i test del progetto e dimmi in una riga se passano tutti.".into();
        r.notes = "I test lenti si possono saltare.".into();
        let sent = run_text(&r);
        assert!(crate::chat_agent::names_existing_project(&sent, &|id| id == PROJECT), "{sent}");
        assert_eq!(crate::routines::service::routine_request(&sent), Some((r.request.as_str(), PROJECT)), "{sent}");
    }

    /// The English app writes the routine's message in English (2026-11-29: «sul progetto» and the
    /// Italian notes lead reached the English chat); both languages are read back.
    #[test]
    fn the_english_app_writes_the_routines_text_in_english_and_reads_both() {
        let mut r = routine("a", Schedule::EveryHours { hours: 2 }, 0);
        r.project = PROJECT.into();
        r.request = "Run the project's tests.".into();
        r.notes = "Slow tests can be skipped.".into();
        crate::language::FORCED.with(|f| f.set(Some(true)));
        let sent = run_text(&r);
        crate::language::FORCED.with(|f| f.set(None));
        assert!(sent.starts_with("Routine notes, to keep in mind: ") && sent.ends_with(&format!("» on project {PROJECT})")), "{sent}");
        assert!(!sent.contains("sul progetto") && !sent.contains("Note della routine"), "{sent}");
        assert!(crate::routines::service::is_routine_text(&sent), "{sent}");
        assert_eq!(crate::routines::service::routine_request(&sent), Some((r.request.as_str(), PROJECT)), "{sent}");
    }
}

/// final22: an `ls` monitor's run said "Modificati: main.py", which the new listing alone cannot tell,
/// and the chat's title carried the whole listing. The message keeps only the request; the host adds
/// the difference between the two outputs to the model's context, and says nothing else is known.
#[test]
fn a_monitor_run_is_told_only_the_lines_that_changed() {
    let account = std::env::temp_dir().join(format!("routine-note-{}", std::process::id()));
    let project = "progetto-0123456789ab";
    let mut r = routine("m", Schedule::EveryHours { hours: 1 }, 0);
    r.name = "Controllo cartella".into();
    r.project = project.into();
    r.request = "dimmi cosa è cambiato".into();
    r.monitor = Some(Monitor { command: "ls".into(), hash: Some("h".into()), output: "main.py\nnote.txt\nreport.csv".into(), previous: "main.py\nnote.txt\nvecchio.csv".into() });
    std::fs::create_dir_all(account.join(project)).unwrap();
    super::store::save(&account.join(project), std::slice::from_ref(&r)).unwrap();
    let text = super::service::run_text(&r);
    assert!(!text.contains("report.csv") && !text.contains('\n'), "a short message, a short title: {text}");
    let note = super::service::monitor_note(&account, &text, false).expect("a note");
    assert!(note.contains("`ls`") && note.contains("Lines that are new:\nreport.csv\nLines that are gone:\nvecchio.csv"), "{note}");
    assert!(note.contains("never name files as modified") && !note.contains("main.py"), "{note}");
    assert!(super::service::monitor_note(&account, "dimmi cosa è cambiato", false).is_none(), "not a routine's message");
    // A cloud model without the project's cloud consent (coordinator, 2026-12-04): the note stays,
    // without the command and its lines; with the consent it is the same as for a local model.
    let withheld = super::service::monitor_note(&account, &text, true).expect("a note for a cloud model too");
    for private in ["`ls`", "report.csv", "vecchio.csv", "main.py"] {
        assert!(!withheld.contains(private), "{private} reached a cloud model: {withheld}");
    }
    assert!(withheld.contains("changed") && withheld.contains("cloud consent"), "{withheld}");
    crate::cloud_projects::set_consent(&account.join(project), true, 0).unwrap();
    assert_eq!(super::service::monitor_note(&account, &text, true), Some(note));
    let _ = std::fs::remove_dir_all(&account);
}
