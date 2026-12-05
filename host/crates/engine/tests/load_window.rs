//! A working model loads at a smaller measured window rather than wait (live use 2026-11-29: Inkling 2
//! Mini as Arc Heavy at 256K, 38.82 GB, needed 38.82 + the 5 GB planning margin = 43.82 GB free; macOS
//! had 43.78, so Heavy waited about ten minutes and Arc Light answered). At load time the engine asks
//! for the model's measured cost plus [`LOAD_HEADROOM_GB`], what a load really needs beside it; when
//! that does not fit at the planned window it loads at the largest measured window of at least
//! [`JOB_MIN_CTX`] that does, and says so; only when none fits does it wait, naming the model, what it
//! waits for and what the person can do. The same rule for every level and model.

use std::time::{Duration, Instant};

use earendel_engine::catalog::{Role, AVAILABLE_MARGIN_GB, JOB_MIN_CTX, LOAD_HEADROOM_GB};
use earendel_engine::policy::{Action, Decision, Model, Policy, Reading, View};

const K256: u32 = 262_144;
const K128: u32 = 131_072;

/// Inkling 2 Mini as Arc Heavy: 38.82 GB at 256K, 33.2 at 128K (catalog.rs, llama-server's measure).
fn inkling(loaded: bool) -> Model {
    Model {
        id: "heavy".into(),
        name: "Inkling 2 Mini".into(),
        role: Role::Heavy,
        gb: 38.82,
        ctx: K256,
        windows: vec![(K128, 33.2)],
        cpu_gb: 0.0,
        loaded,
        busy: false,
        resident: true,
        kept: true,
        projector: false,
        last_used: None,
    }
}

fn light(loaded: bool) -> Model {
    Model { id: "light".into(), name: "Gemma 4 E4B".into(), role: Role::Light, gb: 6.0, ctx: 32_768, windows: vec![], cpu_gb: 0.0, loaded, busy: false, resident: false, kept: false, projector: false, last_used: None }
}

/// The 64 GB Mac in «one»: a 45.0 GB budget, macOS with `free` GB.
fn mac(free: f64, heavy_loaded: bool, light_loaded: bool) -> View {
    View {
        budget_gb: Some(45.0),
        models: vec![inkling(heavy_loaded), light(light_loaded)],
        reading: Reading { strict_gb: Some(free), macos_gb: Some(free), swap_growth_gb: None },
        light_held: false,
    }
}

fn one() -> Policy {
    Policy::with_mode(Duration::from_secs(600), true)
}

#[test]
fn the_load_figure_is_the_measured_overhead_with_a_small_safety_not_the_planning_margin() {
    // Measured: 0.3-1.5 GB between the Mac's wired memory and a model's Metal cost (plan::NEED_MARGIN_GB).
    assert!(LOAD_HEADROOM_GB >= earendel_engine::plan::NEED_MARGIN_GB && LOAD_HEADROOM_GB <= 2.5, "{LOAD_HEADROOM_GB}");
    assert!(LOAD_HEADROOM_GB < AVAILABLE_MARGIN_GB, "planning keeps its larger margin");
    assert_eq!(JOB_MIN_CTX, 65_536);
}

/// Today's live numbers: 43.78 GB free. With the load figure Inkling fits at 256K and loads at once.
#[test]
fn the_live_case_loads_the_planned_window() {
    let mut p = one();
    let v = mac(43.78, false, false);
    assert!(matches!(p.admit_level(&v, "heavy", true, false, false, Instant::now()), Decision::Use { ref id, .. } if id == "heavy"));
    assert!(p.window("heavy").is_none(), "{:?}", p.window("heavy"));
}

/// Free memory just above the model's cost plus the load figure: the planned window.
#[test]
fn free_memory_just_above_the_cost_and_the_load_figure_loads_the_planned_window() {
    let free = 38.82 + LOAD_HEADROOM_GB + 0.01;
    let mut p = one();
    assert_eq!(p.tick(&mac(free, false, false), Instant::now()), Some(Action::Load { id: "heavy".into(), unload: vec![] }));
    assert!(p.window("heavy").is_none());
    let mut p = one();
    assert!(matches!(p.admit_level(&mac(free, false, false), "heavy", true, false, false, Instant::now()), Decision::Use { ref id, note: None, .. } if id == "heavy"));
    assert!(p.window("heavy").is_none());
}

/// Free memory just under the planned need: it loads at 128K, at once, by the reaper or by a request.
#[test]
fn free_memory_just_under_the_planned_need_loads_at_the_smaller_window() {
    let free = 38.82 + LOAD_HEADROOM_GB - 0.01;
    let mut p = one();
    assert_eq!(p.tick(&mac(free, false, false), Instant::now()), Some(Action::Load { id: "heavy".into(), unload: vec![] }));
    let w = p.window("heavy").expect("a smaller window").clone();
    assert_eq!((w.ctx, w.planned_ctx), (K128, K256));
    assert!((w.gb - 33.2).abs() < 1e-9);
    assert_eq!(p.standing_in(), None, "no other level stands in");
    let mut p = one();
    let d = p.admit_level(&mac(free, false, false), "heavy", true, false, false, Instant::now());
    assert!(matches!(&d, Decision::Use { id, note: None, .. } if id == "heavy"), "{d:?}");
    assert_eq!(p.window("heavy").map(|w| w.ctx), Some(K128));
    // Light's requests (the classifier) go to Heavy at 128K too, never to Light.
    let mut p = one();
    assert!(matches!(p.admit(&mac(free, false, false), "light", false, false, Instant::now()), Decision::Use { ref id, .. } if id == "heavy"));
    assert_eq!(p.window("heavy").map(|w| w.ctx), Some(K128));
}

/// The window is never changed under a loaded model; it goes back to the planned one at the next load.
#[test]
fn the_window_comes_back_at_the_next_load_not_under_a_running_model() {
    let now = Instant::now();
    let mut p = one();
    let _ = p.tick(&mac(40.0, false, false), now);
    assert_eq!(p.window("heavy").map(|w| w.ctx), Some(K128));
    // Loaded at 128K, memory frees: nothing reloads it, a request uses it as it is.
    let mut loaded = mac(60.0, true, false);
    loaded.models[0].gb = 33.2;
    assert_eq!(p.tick(&loaded, now + Duration::from_secs(60)), None);
    assert!(matches!(p.admit_level(&loaded, "heavy", true, false, false, now), Decision::Use { ref id, ref unload, note: None } if id == "heavy" && unload.is_empty()));
    // Unloaded, with room: the next load is at 256K.
    let mut p2 = p.clone();
    assert_eq!(p2.tick(&mac(60.0, false, false), now + Duration::from_secs(120)), Some(Action::Load { id: "heavy".into(), unload: vec![] }));
    assert!(p2.window("heavy").is_none());
    assert!(matches!(p.admit_level(&mac(60.0, false, false), "heavy", true, false, false, now), Decision::Use { ref id, .. } if id == "heavy"));
    assert!(p.window("heavy").is_none());
}

/// A stand-in loaded while nothing fitted gives its place to the planned model at a smaller window
/// once that fits.
#[test]
fn a_stand_in_gives_its_place_to_the_planned_model_at_a_smaller_window() {
    let now = Instant::now();
    let mut p = one();
    // 20 GB free: nothing of Heavy fits, Light stands in.
    assert_eq!(p.tick(&mac(20.0, false, false), now), Some(Action::Load { id: "light".into(), unload: vec![] }));
    assert_eq!(p.standing_in(), Some("light"));
    // Light loaded, 30 GB beside it: 36 once it leaves, 128K fits (35.2), 256K does not.
    let v = mac(30.0, false, true);
    assert_eq!(p.tick(&v, now + Duration::from_secs(30)), Some(Action::Load { id: "heavy".into(), unload: vec!["light".into()] }));
    assert_eq!(p.window("heavy").map(|w| w.ctx), Some(K128));
}

/// Nothing fits at any window of 64K or more: it waits, and the chat says so with the model's name,
/// what it waits for (the smallest window's need) and what the person can do.
#[test]
fn nothing_fits_the_engine_waits_and_says_what_for_and_what_to_do() {
    let now = Instant::now();
    let free = 33.2 + LOAD_HEADROOM_GB - 0.01;
    let mut p = one();
    // Light stands in (the reaper), and answers with the note.
    assert_eq!(p.tick(&mac(free, false, false), now), Some(Action::Load { id: "light".into(), unload: vec![] }));
    let v = mac(free - 6.0, false, true);
    let d = p.admit_level(&v, "heavy", true, false, false, now);
    let Decision::Use { id, note: Some(n), .. } = &d else { panic!("{d:?}") };
    assert_eq!(id, "light");
    assert!(p.window("heavy").is_none());
    let need = format!("{:.1}", 33.2 + LOAD_HEADROOM_GB);
    let text = earendel_i18n::in_english(|| n.text(45.0, Role::Light));
    assert!(text.contains("Inkling 2 Mini") && text.contains("Arc Heavy"), "the model's name: {text}");
    assert!(text.contains(&need) && text.contains("128K"), "what it waits for: {text}");
    assert!(text.contains("Close an app") && text.contains("lighter model"), "what the person can do: {text}");
    assert!(text.contains("Arc Light"), "who answers meanwhile: {text}");
    let it = n.text(45.0, Role::Light);
    assert!(it.contains("Inkling 2 Mini") && it.contains(&need.replace('.', ",")) && it.contains("Chiudi un'app"), "{it}");
    // With no level loaded and none fitting, the refusal says the same.
    let mut p = one();
    let bare = View { models: vec![inkling(false)], ..mac(free, false, false) };
    let d = p.admit_level(&bare, "heavy", true, false, false, now);
    let Decision::Refuse(n) = &d else { panic!("{d:?}") };
    let text = earendel_i18n::in_english(|| n.refusal(45.0));
    assert!(text.contains("Inkling 2 Mini") && text.contains(&need) && text.contains("Close an app"), "{text}");
}

/// The note given with the first answer at a smaller window names the window and why, in one sentence.
#[test]
fn the_note_names_the_window_and_why() {
    let mut p = one();
    let _ = p.tick(&mac(40.0, false, false), Instant::now());
    let w = p.window("heavy").unwrap();
    let en = earendel_i18n::in_english(|| w.note());
    assert!(en.contains("Inkling 2 Mini") && en.contains("128K") && en.contains("256K"), "{en}");
    assert!(en.contains("40.0") && en.contains(&format!("{:.1}", 38.82 + LOAD_HEADROOM_GB)), "the numbers: {en}");
    assert_eq!(en.trim().matches(". ").count(), 0, "one sentence: {en}");
    let it = w.note();
    assert!(it.contains("128K") && it.contains("40,0"), "{it}");
}

/// The same rule for any level and model: a Medium chosen by the person, outside the plan, loads at its
/// smaller measured window too; a window under 64K is never used.
#[test]
fn the_rule_is_the_same_for_every_level_and_model() {
    let medium = Model { id: "medium".into(), name: "Qwen3.8 27B".into(), role: Role::Medium, gb: 38.0, ctx: K256, windows: vec![(K128, 32.7)], cpu_gb: 0.0, loaded: false, busy: false, resident: false, kept: false, projector: false, last_used: None };
    let v = View { budget_gb: Some(45.0), models: vec![medium.clone()], reading: Reading { strict_gb: Some(36.0), macos_gb: Some(36.0), swap_growth_gb: None }, light_held: false };
    let mut p = Policy::with_mode(Duration::from_secs(600), false);
    assert!(matches!(p.admit(&v, "medium", true, false, Instant::now()), Decision::Use { ref id, .. } if id == "medium"));
    assert_eq!(p.window("medium").map(|w| w.ctx), Some(K128));
    // A window below 64K is not a working window, even when measured.
    let tiny = Model { windows: vec![(32_768, 20.0)], ..medium };
    let v = View { models: vec![tiny], ..v };
    let mut p = Policy::with_mode(Duration::from_secs(600), false);
    assert!(matches!(p.admit(&v, "medium", true, false, Instant::now()), Decision::Refuse(_)));
    assert!(p.window("medium").is_none());
}

/// The numbers above are the pinned catalog's: on a 64 GB Mac the working model is Qwen4 35B-A3B at 256K
/// (41.38 GB) with measured 192K (40.29) and 128K (39.21 GB) below it and no 64K measure, so 128K is its
/// smallest window (founder, 2026-12-05; Inkling 2 Mini before, 38.82 and 33.2).
#[test]
fn the_pinned_catalog_gives_the_working_model_a_measured_smaller_window_on_64_gb() {
    let budget = earendel_engine::plan::budget_gb(64 * 1024 * 1024 * 1024, None);
    let c = earendel_engine::catalog::Catalog::pinned().for_budget(budget);
    let heavy = c.entries.iter().find(|e| e.role == Role::Heavy).unwrap();
    assert_eq!(heavy.title(), "Qwen4 35B-A3B");
    assert_eq!(heavy.ctx, K256);
    assert!((earendel_engine::catalog::entry_memory_gb(heavy, 1) - 41.38).abs() < 1e-9);
    assert!(heavy.costs.iter().any(|(ctx, gb, _)| *ctx == K128 && (*gb - 39.21).abs() < 1e-9), "{:?}", heavy.costs);
    assert!(!heavy.costs.iter().any(|(ctx, _, _)| *ctx < K128), "{:?}", heavy.costs);
}

/// A level that loaded at a smaller window once and later stands in loads at its own planned window.
#[test]
fn a_stand_in_never_keeps_the_smaller_window_of_an_earlier_load() {
    let now = Instant::now();
    let medium = Model { id: "medium".into(), name: "Qwen3.8 27B".into(), role: Role::Medium, gb: 20.0, ctx: K256, windows: vec![(K128, 15.0)], cpu_gb: 0.0, loaded: false, busy: false, resident: false, kept: false, projector: false, last_used: None };
    let at = |free: f64| View { budget_gb: Some(45.0), models: vec![inkling(false), medium.clone()], reading: Reading { strict_gb: Some(free), macos_gb: Some(free), swap_growth_gb: None }, light_held: false };
    let mut p = one();
    // The person picks Medium with 18 GB free: 128K.
    assert!(matches!(p.admit_level(&at(18.0), "medium", true, true, false, now), Decision::Use { ref id, .. } if id == "medium"));
    assert_eq!(p.window("medium").map(|w| w.ctx), Some(K128));
    // Later, nothing loaded, 30 GB free: Heavy fits at no window, Medium stands in at 256K (22.0 fits).
    let mut p2 = one();
    p2.clone_from(&p);
    assert_eq!(p2.tick(&at(30.0), now), Some(Action::Load { id: "medium".into(), unload: vec![] }));
    assert!(p2.window("medium").is_none(), "{:?}", p2.window("medium"));
}

/// The same wait sentence for any level the person uses: a Medium picked by hand, outside the plan,
/// that fits at none of its windows names the model, what it needs and what the person can do.
#[test]
fn a_level_chosen_outside_the_plan_gets_the_same_wait_sentence() {
    let medium = Model { id: "medium".into(), name: "Qwen3.8 27B".into(), role: Role::Medium, gb: 38.0, ctx: K256, windows: vec![(K128, 32.7)], cpu_gb: 0.0, loaded: false, busy: false, resident: false, kept: false, projector: false, last_used: None };
    // Heavy loaded and busy (a running answer): it cannot leave, and nothing of Medium fits beside it.
    let heavy = Model { busy: true, ..inkling(true) };
    let v = View { budget_gb: Some(45.0), models: vec![heavy, medium], reading: Reading { strict_gb: Some(0.0), macos_gb: Some(0.0), swap_growth_gb: None }, light_held: true };
    let mut p = Policy::with_mode(Duration::from_secs(600), false);
    let d = p.admit_level(&v, "medium", true, true, false, Instant::now());
    let n = match &d {
        Decision::Use { note: Some(n), .. } | Decision::Refuse(n) => n.clone(),
        d => panic!("{d:?}"),
    };
    let text = earendel_i18n::in_english(|| n.text(45.0, Role::Heavy));
    let need = format!("{:.1}", 32.7 + LOAD_HEADROOM_GB);
    assert!(text.contains("Arc Medium") && text.contains("Qwen3.8 27B"), "{text}");
    assert!(text.contains("128K") && text.contains(&need), "what it waits for: {text}");
    assert!(text.contains("Close an app") && text.contains("lighter model"), "what to do: {text}");
    let refusal = earendel_i18n::in_english(|| n.refusal(45.0));
    assert!(refusal.contains("Qwen3.8 27B") && refusal.contains("Close an app"), "{refusal}");
}
