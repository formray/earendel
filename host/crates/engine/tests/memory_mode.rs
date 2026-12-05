//! `memory_mode` in model-engine.json (output/memoria-modelli, 2026-11-23): «two» keeps Light loaded beside
//! the level that works (today's default); «one» keeps only that level, so it gets the whole budget and
//! a lighter compression (Inkling 2 Mini Q8_0: 38.82 GB at 256K, llama-server's measure); «auto» is
//! «one» when Light does not fit beside the largest level.

use std::time::{Duration, Instant};

use earendel_engine::catalog::{memory_gb, Catalog, Role};
use earendel_engine::plan::{budget_gb, MemoryMode, Plan};
use earendel_engine::policy::{Action, Decision, Model, Policy, Reading, View};
use earendel_engine::role_files;
use earendel_engine::settings::Settings;

fn gib(n: u64) -> u64 {
    n * 1024 * 1024 * 1024
}

#[test]
fn the_setting_reads_two_one_and_auto_and_defaults_to_auto() {
    let dir = std::env::temp_dir().join(format!("earendel-memory-mode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("model-engine.json");
    for (text, mode) in [(r#"{"memory_mode": "one"}"#, MemoryMode::One), (r#"{"memory_mode": "auto"}"#, MemoryMode::Auto),
                         (r#"{"memory_mode": "two"}"#, MemoryMode::Two), (r#"{"memory_mode": "tre"}"#, MemoryMode::Auto), ("{}", MemoryMode::Auto)] {
        std::fs::write(&file, text).unwrap();
        assert_eq!(Settings::read(&file).memory_mode, mode, "{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(Settings::default().memory_mode, MemoryMode::Auto, "by the Mac's memory (2026-11-25)");
}

#[test]
fn auto_is_one_only_when_light_does_not_fit_beside_the_largest_level() {
    let budget = budget_gb(gib(64), None);
    // Arc's own Q8_0 levels (2026-11-25): Light 6.5 + Heavy 42.11, each with 1.5 GB (51.6), do not fit 45.01.
    assert!(MemoryMode::Auto.one_model(budget, &Catalog::pinned().entries));
    // The Q4_K_M levels of before: Light 11.09 + Heavy 25.35 (Medium 26.56), with margins 40.65, fit.
    let mut c = Catalog::pinned();
    for e in &mut c.entries {
        e.memory_gb = match e.role {
            Role::Light => Some((11.09, 0.0)),
            Role::Medium => Some((26.56, 0.0)),
            Role::Heavy => Some((25.35, 3.61)),
            _ => e.memory_gb,
        };
    }
    assert!(!MemoryMode::Auto.one_model(budget, &c.entries));
    // Inkling 2 Mini Q8_0 as Heavy: 38.82 + 11.09 do not fit.
    c.entries.iter_mut().find(|e| e.role == Role::Heavy).unwrap().memory_gb = Some((38.82, 0.0));
    assert!(MemoryMode::Auto.one_model(budget, &c.entries));
    assert!(MemoryMode::One.one_model(budget, &Catalog::pinned().entries));
    assert!(!MemoryMode::Two.one_model(budget, &c.entries));
    // 128 GB: everything fits beside Light.
    assert!(!MemoryMode::Auto.one_model(budget_gb(gib(128), None), &c.entries));
}

#[test]
fn with_one_model_light_is_not_resident_and_heavy_has_the_whole_budget() {
    let budget = budget_gb(gib(64), None);
    let mut c = Catalog::pinned();
    c.entries.iter_mut().find(|e| e.role == Role::Heavy).unwrap().memory_gb = Some((38.82, 0.0));
    let plan = Plan::with_mode(budget, &c.entries, true);
    let roles: Vec<Role> = plan.resident.iter().map(|r| r.role).collect();
    assert_eq!(roles, vec![Role::Heavy, Role::Embedding], "no Light; the documents model (3.77) fits beside 38.8 GB in 45.0");
    let two = Plan::with_mode(budget, &c.entries, false);
    assert_eq!(two.resident.first().map(|r| r.role), Some(Role::Light), "two keeps today's plan");
}

#[test]
fn use_for_measures_a_level_without_light_in_one_model_mode() {
    let m = gib(64);
    assert!((role_files::room_gb_for(Role::Heavy, m, true) - budget_gb(m, None)).abs() < 1e-9);
    assert!((role_files::room_gb_for(Role::Heavy, m, false) - (budget_gb(m, None) - memory_gb(Role::Light, 1))).abs() < 1e-9);
    // Light (Gemma 4 E4B, 6.0 GB) beside it leaves 39.0 of the 45.0.
    assert!(role_files::fits_for(Role::Heavy, 42.0, m, true) && !role_files::fits_for(Role::Heavy, 42.0, m, false));
}

fn model(id: &str, role: Role, gb: f64, loaded: bool, resident: bool) -> Model {
    Model { id: id.into(), name: String::new(), role, gb, ctx: 262_144, windows: vec![], cpu_gb: 0.0, loaded, busy: false, resident, kept: resident, projector: false, last_used: None }
}

fn view(light_loaded: bool, heavy_loaded: bool) -> View {
    View {
        budget_gb: Some(41.23),
        models: vec![model("light", Role::Light, 11.09, light_loaded, false), model("heavy", Role::Heavy, 38.82, heavy_loaded, true)],
        reading: Reading { strict_gb: Some(60.0), macos_gb: Some(60.0), swap_growth_gb: None },
        light_held: false,
    }
}

#[test]
fn with_one_model_light_s_requests_go_to_the_loaded_level_and_light_never_comes_back() {
    let now = Instant::now();
    let mut p = Policy::with_mode(Duration::from_secs(300), true);
    assert!(p.light_yields(), "Light yields from the start");
    // The classifier asks Light: the loaded Heavy answers, nothing loads or leaves.
    match p.admit(&view(false, true), "light", false, false, now) {
        Decision::Use { id, unload, .. } => assert_eq!((id.as_str(), unload.len()), ("heavy", 0)),
        d => panic!("{d:?}"),
    }
    // Nothing loaded yet: Heavy loads for it, not Light.
    match p.admit(&view(false, false), "light", false, false, now) {
        Decision::Use { id, .. } => assert_eq!(id, "heavy"),
        d => panic!("{d:?}"),
    }
    // A preload of Light waits for ever, and the reaper never brings Light back beside Heavy.
    assert!(matches!(p.admit(&view(false, true), "light", true, true, now), Decision::Defer(None)));
    let later = now + Duration::from_secs(3600);
    assert_eq!(p.tick(&view(false, true), later), None);
    assert!(!matches!(p.tick(&view(false, false), later), Some(Action::Load { ref id, .. }) if id == "light"));
    // Two keeps today's behaviour: Light is not yielding before anything happened.
    assert!(!Policy::with_mode(Duration::from_secs(300), false).light_yields());
}

/// 2026-11-24: this Mac's `memory_reserve_gb` 23.719 gives a 45 GB budget, which «Usa per» lets a
/// 42.1 GB Heavy file use. Founder, 2026-11-26 15:40: on 64 GB the level the app keeps is Medium; a
/// level is planned only when its cost and the 5 GB load margin fit the budget (42.1 + 5 = 47.1 > 45.0).
/// «Raising the limit» is the reserve: 21.6 GB or less (budget 47.1) plans this Heavy again.
#[test]
fn a_configured_reserve_plans_a_heavy_file_the_default_would_refuse() {
    let budget = budget_gb(gib(64), Some(23.719));
    assert!((budget - 45.0).abs() < 0.01, "{budget}");
    let mut c = Catalog::pinned();
    c.entries.iter_mut().find(|e| e.role == Role::Heavy).unwrap().memory_gb = Some((42.1, 4.7));
    let plan = Plan::with_mode(budget, &c.entries, true);
    assert_eq!(plan.working_level(), Some(Role::Medium), "45.0: Medium is kept, Heavy is the person's pick");
    let raised = Plan::with_mode(budget_gb(gib(64), Some(21.6)), &c.entries, true);
    let heavy = raised.resident.iter().find(|r| r.role == Role::Heavy).expect("Heavy resident with the limit raised");
    assert_eq!((heavy.slots, (heavy.gb * 10.0).round() / 10.0), (1, 42.1));
    assert!(role_files::fits_in(Role::Heavy, 42.1, budget, true));
    assert!(role_files::fits_in(Role::Heavy, 42.1, budget_gb(gib(64), None), true), "the default 45.0 holds it");
    assert!(!role_files::fits_in(Role::Heavy, 42.1, budget_gb(gib(64), Some(27.49)), true), "the old 41.2 refused it");
}

/// 2026-11-24, lavori-veloci «trottola» (output/lavori-veloci-live/qwen38-trottola-engine.log): in
/// «one» a level kept loaded answered for the level asked. Here the other way: Medium (the person's
/// file, kept, 38.0 GB) is loaded and idle and a request names Heavy, the resident. In «one» only one
/// level is in memory, so the asked one replaces the idle one; before, Medium answered as Heavy.
#[test]
fn with_one_model_the_asked_level_replaces_an_idle_kept_level() {
    let mut medium = model("medium", Role::Medium, 38.0, true, false);
    medium.kept = true;
    let v = View {
        budget_gb: Some(45.0),
        models: vec![model("heavy", Role::Heavy, 25.4, false, true), medium],
        reading: Reading { strict_gb: Some(2.0), macos_gb: Some(10.0), swap_growth_gb: None },
        light_held: true,
    };
    let mut p = Policy::with_mode(Duration::from_secs(60), true);
    let d = p.admit(&v, "heavy", false, false, Instant::now());
    assert_eq!(d, Decision::Use { id: "heavy".into(), unload: vec!["medium".into()], note: None });
    // «two» too since collaudo-app build 20: the level asked gets its model, the idle previous one leaves.
    let d = Policy::with_mode(Duration::from_secs(60), false).admit(&v, "heavy", false, false, Instant::now());
    assert_eq!(d, Decision::Use { id: "heavy".into(), unload: vec!["medium".into()], note: None });
}

/// The trottola's own case: Heavy resident with 3 slots (32.6 GB), loaded and idle, and the job names
/// Medium (38.0 GB). With room once Heavy leaves, Heavy leaves and Medium loads, also when the caller
/// did not mark the request as the person's choice.
#[test]
fn with_one_model_an_idle_resident_level_leaves_for_the_asked_one() {
    let v = View {
        budget_gb: Some(45.0),
        models: vec![model("heavy", Role::Heavy, 32.6, true, true), model("medium", Role::Medium, 38.0, false, false)],
        reading: Reading { strict_gb: Some(2.0), macos_gb: Some(11.0), swap_growth_gb: None },
        light_held: true,
    };
    let mut p = Policy::with_mode(Duration::from_secs(60), true);
    for explicit in [true, false] {
        let d = p.admit(&v, "medium", explicit, false, Instant::now());
        assert_eq!(d, Decision::Use { id: "medium".into(), unload: vec!["heavy".into()], note: None }, "explicit {explicit}");
        assert_eq!(p.room_for(&v, "medium", explicit), vec!["heavy".to_string()], "explicit {explicit}");
    }
    // macOS reads 7.0 beside Heavy, so 7.0 + 32.6 = 39.6 GB once it leaves, short of 38.0 + the load
    // figure (2.0). The asked level does not fit even alone: the resident was not what kept it out, the
    // reading was. Heavy answers, and the note says so. (The trottola read 10.3, short of 38.0 + the 5 GB
    // planning margin then asked at load time, «37.9 left»: that margin at load time was the bug.)
    let short = View { reading: Reading { strict_gb: Some(2.0), macos_gb: Some(7.0), swap_growth_gb: None }, ..v.clone() };
    let d = p.admit(&short, "medium", true, false, Instant::now());
    assert!(matches!(&d, Decision::Use { id, unload, note: Some(n) } if id == "heavy" && unload.is_empty() && (n.left_gb - 37.6).abs() < 1e-6), "{d:?}");
}

/// collaudo-app build 8 (2026-11-24): in «one» Light loaded for the classifier at the start
/// («qwen3.5-9b loads for a request (11.1 GB …)») while Heavy waited for memory: Light is outside the
/// plan, so its request took the path of a model the person chose and loaded beside nothing. In
/// «one» Light never loads: its request is Heavy's, which waits or is refused with Heavy's numbers.
#[test]
fn with_one_model_light_never_loads_even_when_heavy_does_not_fit_yet() {
    let now = Instant::now();
    let mut v = view(false, false);
    // Heavy (38.8 GB) does not fit in what macOS has free now; Light (11.1) would.
    v.reading = Reading { strict_gb: Some(20.0), macos_gb: Some(20.0), swap_growth_gb: None };
    let mut one = Policy::with_mode(Duration::from_secs(600), true);
    for explicit in [true, false] {
        match one.admit(&v, "light", explicit, false, now) {
            Decision::Use { id, .. } => assert_ne!(id, "light", "explicit {explicit}: Light loaded in «one»"),
            Decision::Refuse(n) => assert_eq!(n.asked, Role::Heavy, "the refusal is Heavy's: {n:?}"),
            Decision::Defer(_) => {}
        }
    }
    // «two» is unchanged: Light loads for its request.
    let mut two = Policy::with_mode(Duration::from_secs(600), false);
    assert!(matches!(two.admit(&v, "light", true, false, now), Decision::Use { ref id, .. } if id == "light"));
}

/// 2026-11-25, founder: the three levels are three models the person chooses, one at a time on 64 GB.
/// In «one» the person's own chat on Light (`chosen`) takes the place of the idle level loaded, as
/// Medium and Heavy do; the classifier's calls (not chosen) and a preload never load Light, and while a
/// job holds Light out its requests go to the level loaded.
#[test]
fn with_one_model_a_chosen_light_replaces_the_idle_level_and_the_classifier_does_not() {
    let now = Instant::now();
    let mut p = Policy::with_mode(Duration::from_secs(300), true);
    let v = view(false, true);
    let d = p.admit_level(&v, "light", true, true, false, now);
    assert_eq!(d, Decision::Use { id: "light".into(), unload: vec!["heavy".into()], note: None });
    assert!(p.take_log().iter().any(|l| l.contains("light chosen by the person: it takes the place of the level loaded")));
    // The classifier's call: the loaded Heavy answers, nothing leaves.
    match p.admit_level(&v, "light", false, true, false, now) {
        Decision::Use { id, unload, .. } => assert_eq!((id.as_str(), unload.len()), ("heavy", 0)),
        d => panic!("{d:?}"),
    }
    // A preload of Light waits for ever (collaudo-app build 8: Light at the start).
    assert!(matches!(p.admit_level(&v, "light", true, true, true, now), Decision::Defer(None)));
    // A job holds Light out: the person's message goes to the loaded Heavy.
    let job = View { light_held: true, ..v.clone() };
    assert!(matches!(p.admit_level(&job, "light", true, true, false, now), Decision::Use { ref id, .. } if id == "heavy"));
    // A busy Heavy never leaves: the loaded level answers.
    let mut busy = v.clone();
    busy.models[1].busy = true;
    assert!(matches!(p.admit_level(&busy, "light", true, true, false, now), Decision::Use { ref id, ref unload, .. } if id == "heavy" && unload.is_empty()));
    // Nothing loaded: the chosen Light loads, not Heavy.
    assert_eq!(p.admit_level(&view(false, false), "light", true, true, false, now), Decision::Use { id: "light".into(), unload: vec![], note: None });
    // «two» is unchanged: `chosen` does not move a loaded Heavy for Light.
    let mut two = Policy::with_mode(Duration::from_secs(300), false);
    assert_eq!(two.admit_level(&v, "light", true, true, false, now), two.admit(&v, "light", true, false, now));
}

/// After the person switched to Medium or Light in «one», nothing brings Heavy (the resident) back
/// beside it, even with room for both: one level at a time, no preload of the others.
#[test]
fn with_one_model_no_other_level_comes_back_beside_the_chosen_one() {
    let later = Instant::now() + Duration::from_secs(7200);
    for (id, role, gb) in [("medium", Role::Medium, 32.7), ("light", Role::Light, 6.5)] {
        let v = View {
            budget_gb: Some(200.0),
            models: vec![model(id, role, gb, true, false), model("heavy", Role::Heavy, 42.1, false, true)],
            reading: Reading { strict_gb: Some(150.0), macos_gb: Some(150.0), swap_growth_gb: None },
            light_held: false,
        };
        let mut p = Policy::with_mode(Duration::from_secs(60), true);
        assert_eq!(p.tick(&v, later), None, "{id} loaded: Heavy stays out");
        // «two» on the same Mac: Heavy comes back beside it, as today.
        let mut two = Policy::with_mode(Duration::from_secs(60), false);
        assert!(matches!(two.tick(&v, later), Some(Action::Load { ref id, .. }) if id == "heavy"), "{id}: «two»");
        // With no level loaded Heavy, the resident, loads again in «one».
        let empty = View { models: vec![model(id, role, gb, false, false), model("heavy", Role::Heavy, 42.1, false, true)], ..v.clone() };
        assert!(matches!(p.tick(&empty, later), Some(Action::Load { ref id, .. }) if id == "heavy"));
    }
}

/// One level at a time also with room for two: a request for Medium in «one» sends the idle Heavy away
/// even when both would fit (a 128 GB Mac set to «one»).
#[test]
fn with_one_model_a_level_that_loads_sends_the_idle_one_away_even_with_room() {
    let v = View {
        budget_gb: Some(90.0),
        models: vec![model("heavy", Role::Heavy, 42.1, true, true), model("medium", Role::Medium, 32.7, false, false)],
        reading: Reading { strict_gb: Some(80.0), macos_gb: Some(80.0), swap_growth_gb: None },
        light_held: false,
    };
    let mut p = Policy::with_mode(Duration::from_secs(60), true);
    assert_eq!(p.admit(&v, "medium", true, false, Instant::now()), Decision::Use { id: "medium".into(), unload: vec!["heavy".into()], note: None });
    let mut two = Policy::with_mode(Duration::from_secs(60), false);
    assert_eq!(two.admit(&v, "medium", true, false, Instant::now()), Decision::Use { id: "medium".into(), unload: vec![], note: None }, "«two»: beside it");
}

/// collaudo-app build 20, default setup («two», roles {}), 02:45 (output/collaudo-app/out/b20a-0241-engine.log):
/// the person chatted on Medium (Heavy «unloaded explicitly to make room for qwen3.8-27b»), then asked
/// Heavy for a job. The job held Light out; Medium (26.6 GB, kept) stayed loaded and Heavy «is waiting
/// for the Mac to free memory (it needs 30.4 GB including the margin, macOS has 20.0 free);
/// qwen3.8-27b answers», five times, and the job ended local_model_invalid in 46 s. The level asked gets
/// its model: the idle previous level leaves for it.
#[test]
fn the_level_asked_replaces_the_idle_previous_level_in_two_as_in_one() {
    let mut medium = model("qwen3.8-27b", Role::Medium, 26.6, true, false);
    medium.kept = true;
    let v = View {
        budget_gb: Some(45.0),
        models: vec![model("qwen3.5-9b", Role::Light, 11.1, false, true), model("qwen3.6-35b-coding", Role::Heavy, 25.4, false, true), medium],
        reading: Reading { strict_gb: Some(0.0), macos_gb: Some(20.0), swap_growth_gb: None },
        light_held: true,
    };
    let mut two = Policy::with_mode(Duration::from_secs(600), false);
    let d = two.admit(&v, "qwen3.6-35b-coding", false, false, Instant::now());
    assert_eq!(d, Decision::Use { id: "qwen3.6-35b-coding".into(), unload: vec!["qwen3.8-27b".into()], note: None });
}

/// A job's level that cannot load even once the idle levels left is refused with the reason, never
/// answered by another level: a job run by a model it did not ask for fails without saying why.
#[test]
fn a_job_s_level_that_cannot_load_is_refused_not_answered_by_another_level() {
    let mut medium = model("qwen3.8-27b", Role::Medium, 26.6, true, false);
    medium.busy = true;
    let v = View {
        budget_gb: Some(45.0),
        models: vec![model("qwen3.5-9b", Role::Light, 11.1, false, true), model("qwen3.6-35b-coding", Role::Heavy, 25.4, false, true), medium],
        reading: Reading { strict_gb: Some(0.0), macos_gb: Some(20.0), swap_growth_gb: None },
        light_held: true,
    };
    let mut two = Policy::with_mode(Duration::from_secs(600), false);
    match two.admit(&v, "qwen3.6-35b-coding", false, false, Instant::now()) {
        Decision::Refuse(n) => assert_eq!(n.asked, Role::Heavy),
        d => panic!("another level answered the job: {d:?}"),
    }
}

/// The RAM rule measured by classifica-modelli (output/classifica-modelli/RAPPORTO.md, «Regola della
/// RAM»): need = Metal cost with MTP + 1.5 GB, budget = RAM − 32.5 % since 2026-12-05 (34.5 % before; at least 8 GB); two models only
/// when Light and the largest level fit together. Measured on this Mac at 256K, q8_0 KV: Heavy Qwen3.6
/// 35B-A3B Q8_0 + MTP 42.11 GB, Medium Gemma 4 26B-A4B Q8_0 + MTP 32.67; Light Qwen3.5 4B Q8_0 + MTP
/// 6.5 at 32K (the context it is measured at).
#[test]
fn auto_follows_the_measured_ram_rule_from_16_to_128_gb() {
    let mut c = Catalog::pinned();
    for e in &mut c.entries {
        e.memory_gb = match e.role {
            Role::Light => Some((6.5, 0.0)),
            Role::Medium => Some((32.67, 0.0)),
            Role::Heavy => Some((42.11, 2.9)),
            _ => e.memory_gb,
        };
    }
    // Since 2026-11-29 Light is weighed beside the level that works, not the largest (founder: if two fit,
    // two run): with this lineup 64 GB works on Medium, and Light fits beside it (6.5 + 32.67 + 2 × 1.5 =
    // 42.2 in 46.4), so two; it was one while Heavy, which cannot work there, kept Light out.
    for (gib_ram, budget, one) in [(16, 9.18, true), (32, 23.19, true), (64, 46.39, false), (128, 92.77, false)] {
        let b = budget_gb(gib(gib_ram), None);
        assert!((b - budget).abs() < 0.01, "{gib_ram} GB: budget {b}");
        assert_eq!(MemoryMode::Auto.one_model(b, &c.entries), one, "{gib_ram} GB");
    }
    // 64 GB: Heavy alone (43.6 with its margin) fits the budget, but not with the 5 GB every load needs
    // beside the apps (47.1 > 46.4): the level kept is Medium (founder, 2026-11-26 15:40).
    let b = budget_gb(gib(64), None);
    let plan = Plan::with_mode(b, &c.entries, true);
    assert_eq!(plan.working_level(), Some(Role::Medium));
    assert!(plan.resident.iter().all(|r| r.role != Role::Heavy), "{:?}", plan.resident);
    // 128 GB: Light, Heavy and Medium stay loaded together, each with its margin.
    let plan = Plan::with_mode(budget_gb(gib(128), None), &c.entries, false);
    let roles: Vec<Role> = plan.resident.iter().map(|r| r.role).collect();
    assert!(roles.contains(&Role::Light) && roles.contains(&Role::Heavy) && roles.contains(&Role::Medium), "{roles:?}");
}

/// 2026-11-26 00:43 (~/Library/Logs/Earendel/Setup/20261126-004353-9b52e7f4): «one» on 64 GB, Heavy
/// (Qwen3.6 35B-A3B Q8, 40.2 GB) planned and on disk, macOS with 44.7 GB free: Heavy needs 45.2 with
/// the margin. Light (Qwen3.5 4B) and Medium (Gemma 4 26B-A4B) were on disk and would fit, but the
/// engine refused every request with Heavy's numbers and the setup stopped with no chat. Today's
/// requirement (founder, 2026-11-26) narrows the rule of 2026-11-24 (Light never loads in «one»): no
/// request loads another level, but the engine itself loads the largest level that fits while the
/// planned one waits, says so, and gives its place to the planned level once memory frees.
fn first_start(light: bool, medium: bool, free: f64) -> View {
    let mut models = vec![model("heavy", Role::Heavy, 40.2, false, true)];
    if light {
        models.push(model("light", Role::Light, 6.5, false, false));
    }
    if medium {
        models.push(model("medium", Role::Medium, 32.67, false, false));
    }
    View { budget_gb: Some(45.0), models, reading: Reading { strict_gb: Some(free), macos_gb: Some(free), swap_growth_gb: None }, light_held: false }
}

/// Since 2026-11-29 a load asks for its cost plus the load figure (2.0 GB), not the 5 GB planning margin:
/// with 44.7 GB free that Heavy (40.2 + 2.0) loads, so these tests take 41.0 GB free for the same state
/// (Heavy waits, Medium fits); a Heavy with smaller measured windows loads at one of them
/// (tests/load_window.rs).
#[test]
fn with_one_model_the_largest_level_that_fits_stands_in_while_the_planned_one_waits() {
    let now = Instant::now();
    // Medium fits (32.67 + 2.0 in 41.0), Heavy does not (40.2 + 2.0): Medium stands in, not Light.
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    assert_eq!(p.tick(&first_start(true, true, 41.0), now), Some(Action::Load { id: "medium".into(), unload: vec![] }));
    assert_eq!(p.standing_in(), Some("medium"));
    assert!(p.take_log().iter().any(|l| l.contains("medium stands in for heavy")), "engine.log says which level and why");
    // Only Light on disk (the first start): Light stands in.
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    assert_eq!(p.tick(&first_start(true, false, 41.0), now), Some(Action::Load { id: "light".into(), unload: vec![] }));
    // Medium does not fit now (30 free), Light does.
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    assert_eq!(p.tick(&first_start(true, true, 30.0), now), Some(Action::Load { id: "light".into(), unload: vec![] }));
    // Nothing fits (Light needs 8.5 with the load figure): nothing loads, the refusal keeps its reason.
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    assert_eq!(p.tick(&first_start(true, true, 8.0), now), None);
    assert_eq!(p.standing_in(), None);
    // Heavy fits: Heavy loads, nobody stands in.
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    assert_eq!(p.tick(&first_start(true, true, 50.0), now), Some(Action::Load { id: "heavy".into(), unload: vec![] }));
    assert_eq!(p.standing_in(), None);
}

#[test]
fn with_one_model_the_planned_level_takes_the_stand_in_s_place_once_memory_frees() {
    let now = Instant::now();
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    assert!(matches!(p.tick(&first_start(true, true, 41.0), now), Some(Action::Load { ref id, .. }) if id == "medium"));
    // Medium loaded, 9 GB left beside it: Heavy still does not fit once Medium leaves (41.67 < 42.2).
    let mut v = first_start(true, true, 9.0);
    v.models[2].loaded = true;
    assert_eq!(p.tick(&v, now + Duration::from_secs(10)), None, "the stand-in stays while Heavy does not fit");
    // While it stands in, the classifier's and the person's requests go to it, with Heavy's reason.
    match p.admit_level(&v, "heavy", true, false, false, now) {
        Decision::Use { id, unload, note: Some(n) } => assert_eq!((id.as_str(), unload.len(), n.asked), ("medium", 0, Role::Heavy)),
        d => panic!("{d:?}"),
    }
    assert!(matches!(p.admit(&v, "light", false, false, now), Decision::Use { ref id, .. } if id == "medium"));
    // The browser closed: 20 GB beside Medium, 52.67 once it leaves.
    let mut freed = v.clone();
    freed.reading = Reading { strict_gb: Some(20.0), macos_gb: Some(20.0), swap_growth_gb: None };
    assert_eq!(p.tick(&freed, now + Duration::from_secs(20)), Some(Action::Load { id: "heavy".into(), unload: vec!["medium".into()] }));
    // Until Medium is gone the swap is the plan (a caller that dropped the load gets it again).
    assert_eq!(p.tick(&freed, now + Duration::from_secs(25)), Some(Action::Load { id: "heavy".into(), unload: vec!["medium".into()] }));
    let mut swapped = freed.clone();
    swapped.models[2].loaded = false;
    swapped.models[0].loaded = true;
    let _ = p.tick(&swapped, now + Duration::from_secs(30));
    assert_eq!(p.standing_in(), None);
    // A busy stand-in never leaves mid-answer.
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    let _ = p.tick(&first_start(true, true, 41.0), now);
    let mut busy = freed.clone();
    busy.models[2].busy = true;
    assert_eq!(p.tick(&busy, now), None);
}

#[test]
fn with_one_model_a_stand_in_the_person_chose_stays() {
    let now = Instant::now();
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    let _ = p.tick(&first_start(true, true, 41.0), now);
    let mut v = first_start(true, true, 20.0);
    v.models[2].loaded = true;
    // The person's own chat on Medium: Medium is their level now, not a stand-in.
    assert!(matches!(p.admit_level(&v, "medium", true, true, false, now), Decision::Use { ref id, .. } if id == "medium"));
    assert_eq!(p.standing_in(), None);
    assert_eq!(p.tick(&v, now + Duration::from_secs(60)), None, "Heavy does not replace the level the person chose");
}

#[test]
fn with_one_model_a_level_loaded_for_the_classifier_while_heavy_is_missing_stands_in() {
    // The first start: Heavy still downloading (not in the view), the classifier's call loads Light.
    // Once Heavy is on disk the engine loads it in Light's place, without a request naming it.
    let now = Instant::now();
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    let missing = View { models: vec![model("light", Role::Light, 6.5, false, false)], ..first_start(true, false, 44.7) };
    assert!(matches!(p.admit(&missing, "light", false, false, now), Decision::Use { ref id, .. } if id == "light"));
    assert_eq!(p.standing_in(), Some("light"));
    let mut v = first_start(true, false, 46.0);
    v.models[1].loaded = true;
    assert_eq!(p.tick(&v, now), Some(Action::Load { id: "heavy".into(), unload: vec!["light".into()] }));
}

/// The level that works is the largest whose measured cost plus the margin every load needs
/// (AVAILABLE_MARGIN_GB, 5 GB beside the apps) fits the budget, from the engine's own numbers. Founder,
/// 2026-11-26 15:40: no Q4, ever; on a 64 GB Mac the app works on Medium (Gemma 4 26B-A4B Q8_0, 32.67 + 5
/// in 45.0), Heavy (Qwen3.6 35B-A3B Q8_0, 42.11 + 5 = 47.1 > 45.0) is for Macs with more memory, or the
/// person's pick. Measured that morning: Heavy needed 45.2 with the margin, macOS had 44.7 with ordinary
/// apps open, and the planned Heavy never loaded. 48 GB (33.8): Medium needs 37.7, so Light, as on 32
/// and 16 GB (9.2: Light is the only level, loaded when the reading allows). 96 and 128 GB: Heavy.
/// Downloads follow: Light, the planned level, then the documents and images models; another level only
/// where the plan keeps it loaded (2026-11-28: a 64 GB Mac's first start downloaded Heavy's 42 GB for a
/// level it does not work on; there it downloads when the person chooses it). Since 2026-11-29 Heavy is
/// Inkling 2 Mini (38.82 + 5 = 43.8 in 45.0): the 64 GB Mac works on it, and Medium is not downloaded there.
#[test]
fn with_one_model_the_planned_level_is_the_largest_that_fits_the_budget() {
    let c = Catalog::pinned();
    for (ram, level) in [(16, Role::Light), (32, Role::Light), (48, Role::Light), (64, Role::Heavy), (96, Role::Heavy), (128, Role::Heavy)] {
        let b = budget_gb(gib(ram), None);
        let one = MemoryMode::Auto.one_model(b, &c.entries);
        let plan = Plan::with_mode(b, &c.entries, one);
        assert_eq!(plan.working_level(), Some(level), "{ram} GB (budget {b:.1}): {:?}", plan.resident);
        let chat: Vec<Role> = plan.resident.iter().map(|r| r.role).filter(|r| r.chat()).collect();
        assert!(chat.len() <= 1 || !one, "{ram} GB: one level in «one»");
        let order = earendel_engine::plan::download_order(b, &c.entries, one);
        let roles: Vec<Role> = order.iter().filter_map(|n| c.entries.iter().find(|e| &e.name == n)).map(|e| e.role).collect();
        assert_eq!(roles.first(), Some(&Role::Light), "{ram} GB: Light first, the chat starts on it");
        if level != Role::Light {
            assert_eq!(roles.get(1), Some(&level), "{ram} GB: the planned level second: {roles:?}");
        }
        for r in &roles {
            assert!(crate_fits(&c, *r, b), "{ram} GB: {r:?} downloaded though it can never load: {roles:?}");
        }
        assert_eq!(roles.contains(&Role::Heavy), level == Role::Heavy, "{ram} GB: Heavy (42.1 GB) only where it is the working level: {roles:?}");
        let medium_resident = plan.resident.iter().any(|r| r.role == Role::Medium);
        assert_eq!(roles.contains(&Role::Medium), medium_resident, "{ram} GB: Medium (32.7 GB) only where the plan keeps it: {roles:?}");
    }
}

fn crate_fits(c: &Catalog, r: Role, budget: f64) -> bool {
    c.entries.iter().find(|e| e.role == r).is_some_and(|e| earendel_engine::catalog::entry_memory_gb(e, 1) <= budget + 1e-9)
}

/// An explicit preload of Medium (Settings, Verifica: the person's pick) is not a stand-in: Heavy,
/// unloaded for it and still kept, does not come back over it.
#[test]
fn with_one_model_an_explicit_preload_of_a_level_is_the_person_s_pick() {
    let now = Instant::now();
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    let mut v = first_start(true, true, 20.0);
    v.models[0].loaded = true;
    let d = p.admit_level(&v, "medium", false, true, true, now);
    assert!(matches!(&d, Decision::Use { id, unload, .. } if id == "medium" && unload == &vec!["heavy".to_string()]), "{d:?}");
    assert_eq!(p.standing_in(), None);
    let mut after = first_start(true, true, 60.0);
    after.models[2].loaded = true;
    assert_eq!(p.tick(&after, now + Duration::from_secs(60)), None);
}

/// The 64 GB default (2026-11-26): 45.0 GB for the models, Medium (32.67) planned and kept, Light
/// on disk, the images model (26.73) outside the plan. `medium`/`vision`: which is loaded.
fn photo_view(medium: bool, vision: bool) -> View {
    View {
        budget_gb: Some(45.0),
        models: vec![
            model("light", Role::Light, 6.5, false, false),
            model("medium", Role::Medium, 32.67, medium, true),
            model("vision", Role::Vision, 26.73, vision, false),
        ],
        reading: Reading { strict_gb: Some(60.0), macos_gb: Some(60.0), swap_growth_gb: None },
        light_held: false,
    }
}

/// Audit 2026-11-29: on the 64 GB default every attached photo was refused. The images model does
/// not fit beside the kept level (32.67 + 26.73 > 45.0), the level has no projector to read the
/// photo itself, and a resident never left for it: «Riprova tra qualche minuto» could never help.
/// With one model in memory the idle level leaves for the photo, as levels leave for each other.
#[test]
fn with_one_model_the_idle_level_leaves_for_a_photo() {
    let now = Instant::now();
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    let d = p.admit(&photo_view(true, false), "vision", false, false, now);
    assert!(matches!(&d, Decision::Use { id, unload, note: None } if id == "vision" && unload == &vec!["medium".to_string()]), "{d:?}");
    assert_eq!(p.room_for(&photo_view(true, false), "vision", false), vec!["medium".to_string()], "the facade's own check agrees");
    // With room for both (a larger Mac) nothing leaves.
    let mut roomy = photo_view(true, false);
    roomy.budget_gb = Some(70.0);
    let d = p.admit(&roomy, "vision", false, false, now);
    assert!(matches!(&d, Decision::Use { id, unload, .. } if id == "vision" && unload.is_empty()), "{d:?}");
}

/// A level at work stays: one answering now, and one a developer job has open between its turns
/// (it looks idle then). The photo is refused with the numbers; nothing is unloaded.
#[test]
fn with_one_model_a_level_at_work_does_not_leave_for_a_photo() {
    let now = Instant::now();
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    let mut busy = photo_view(true, false);
    busy.models[1].busy = true;
    assert!(matches!(p.admit(&busy, "vision", false, false, now), Decision::Refuse(_)));
    let mut job = photo_view(true, false);
    job.light_held = true;
    assert!(matches!(p.admit(&job, "vision", false, false, now), Decision::Refuse(_)));
    assert!(p.room_for(&job, "vision", false).is_empty());
    // Two models in memory: as before, a resident does not leave for the images model.
    let mut two = Policy::with_mode(Duration::from_secs(600), false);
    assert!(matches!(two.admit(&photo_view(true, false), "vision", false, false, now), Decision::Refuse(_)));
}

/// After the photo: while the images model is still loaded no other level loads beside it in the
/// planned level's place (Light fits there, and would be one more load to undo); the next chat on
/// the level sends the idle images model away; and once that is gone the level comes back by itself.
#[test]
fn with_one_model_the_level_comes_back_after_a_photo() {
    let now = Instant::now();
    let mut p = Policy::with_mode(Duration::from_secs(600), true);
    assert_eq!(p.tick(&photo_view(false, true), now), None, "nothing loads beside the images model");
    assert_eq!(p.standing_in(), None);
    let d = p.admit_level(&photo_view(false, true), "medium", true, false, false, now);
    assert!(matches!(&d, Decision::Use { id, unload, note: None } if id == "medium" && unload == &vec!["vision".to_string()]), "{d:?}");
    let later = now + Duration::from_secs(130);
    assert_eq!(p.tick(&photo_view(false, false), later), Some(Action::Load { id: "medium".into(), unload: vec![] }));
}
