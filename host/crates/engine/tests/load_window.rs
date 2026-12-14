//! A working model loads at a smaller measured window rather than wait (live use 2026-11-29: Inkling 2
//! Mini as Arc Heavy at 256K, 38.82 GB, needed 38.82 + the 5 GB planning margin = 43.82 GB free; macOS
//! had 43.78, so Heavy waited about ten minutes and Arc Light answered). At load time the engine asks
//! for the model's measured cost plus [`LOAD_HEADROOM_GB`], what a load really needs beside it; when
//! that does not fit at the planned window it loads at the largest measured window of at least
//! [`JOB_MIN_CTX`] that does, and says so; only when none fits does it wait, naming the model, what it
//! waits for and what the person can do. The same rule for every level and model.

use std::time::{Duration, Instant};

use earendel_engine::catalog::{Role, AVAILABLE_MARGIN_GB, JOB_MIN_CTX, LOAD_HEADROOM_GB};
use earendel_engine::policy::{Action, Decision, Model, Policy, Reading, Rewindow, View};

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
/// (41.38 GB, its 0.90 GB picture projector and its 2.85 GB MTP head) with measured 192K (40.29), 128K (39.21), 96K
/// (38.66) and 64K (38.12 GB) below it; 64K, `JOB_MIN_CTX`, is its smallest window (2026-12-11; 128K before).
#[test]
fn the_pinned_catalog_gives_the_working_model_a_measured_smaller_window_on_64_gb() {
    let budget = earendel_engine::plan::budget_gb(64 * 1024 * 1024 * 1024, None);
    let c = earendel_engine::catalog::Catalog::pinned().for_budget(budget);
    let heavy = c.entries.iter().find(|e| e.role == Role::Heavy).unwrap();
    assert_eq!(heavy.title(), "Qwen4 35B-A3B");
    assert_eq!(heavy.ctx, K256);
    assert!((earendel_engine::catalog::entry_memory_gb(heavy, 1) - (41.38 + 0.90 + 2.85)).abs() < 1e-9);
    assert!(heavy.costs.iter().any(|(ctx, gb, _)| *ctx == K128 && (*gb - (39.21 + 0.90 + 2.85)).abs() < 1e-9), "{:?}", heavy.costs);
    assert_eq!(heavy.costs.last().map(|c| c.0), Some(earendel_engine::catalog::JOB_MIN_CTX), "{:?}", heavy.costs);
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

/// The rc.18 gate (bug 060, 2026-12-09): Qwen4 35B-A3B loaded as Heavy (41.4 GB), the person picks Arc Medium,
/// Inkling 2 Mini Q8, in the composer. The policy judges Inkling at the catalog's ubatch-64 plan (39.05 GB at
/// 256K, 33.28 at 128K) and counts Qwen4's 41.4 GB as freed. With swap steady it loads at 256K. The gate's
/// «41.4 GB free, 256K needs 44.0» was swap growing in the last minute: the strict reading (0.0 GB with Qwen4
/// still loaded) and the planning margin (39.05 + 5.0), not another plan. Since option A the window is chosen
/// again once Qwen4 left, from a fresh reading ([`Policy::rewindow`]).
#[test]
fn arc_medium_s_inkling_replaces_qwen4_at_256k_once_qwen4_left_and_the_fresh_reading_has_room() {
    let c = earendel_engine::catalog::Catalog::pinned();
    let e = c.find("qwen3.8:27b").unwrap();
    assert_eq!(e.title(), "Inkling 2 Mini");
    let medium = Model {
        id: "medium".into(),
        name: e.title(),
        role: Role::Medium,
        gb: earendel_engine::catalog::entry_memory_gb(e, 1),
        ctx: e.ctx,
        windows: e.costs.iter().filter(|(ctx, ..)| *ctx < e.ctx && *ctx >= JOB_MIN_CTX).map(|(ctx, gb, _)| (*ctx, *gb)).collect(),
        cpu_gb: 0.0,
        loaded: false,
        busy: false,
        resident: false,
        kept: false,
        projector: false,
        last_used: None,
    };
    // With its picture projector (1.51 GB, 2026-12-11) beside the dry measure.
    // Its measured 192K, 128K, 96K and 64K below 256K (the last two and 192K measured 2026-12-11).
    assert_eq!((medium.ctx, medium.windows.iter().map(|w| w.0).collect::<Vec<_>>()), (K256, vec![196_608, K128, 98_304, 65_536]));
    assert!((medium.gb - (39.05 + 1.51)).abs() < 1e-9 && medium.windows.iter().any(|w| w.0 == K128 && (w.1 - (33.28 + 1.51)).abs() < 1e-9), "{medium:?}");
    let qwen4 = Model { id: "heavy".into(), name: "Qwen4 35B-A3B".into(), role: Role::Heavy, gb: 41.4, ctx: K256, windows: vec![], cpu_gb: 0.0, loaded: true, busy: false, resident: true, kept: true, projector: false, last_used: None };
    let view = |swap_growth_gb| View {
        budget_gb: Some(46.4),
        models: vec![qwen4.clone(), medium.clone()],
        reading: Reading { strict_gb: Some(0.0), macos_gb: Some(18.0), swap_growth_gb },
        light_held: false,
    };
    let mut p = one();
    match p.admit_level(&view(None), "medium", true, false, false, Instant::now()) {
        Decision::Use { id, unload, .. } => assert_eq!((id.as_str(), unload), ("medium", vec!["heavy".to_string()])),
        d => panic!("{d:?}"),
    }
    assert!(p.window("medium").is_none(), "256K: {:?}", p.window("medium"));
    // Swap growing: judged before Qwen4 leaves, 128K (the gate's «41.4 GB free, 256K needs 44.0»).
    let decided = || {
        let mut p = one();
        assert!(matches!(p.admit_level(&view(Some(1.0)), "medium", true, false, false, Instant::now()), Decision::Use { ref id, ref unload, .. } if id == "medium" && *unload == vec!["heavy".to_string()]));
        let w = p.window("medium").expect("a smaller window while swap grows");
        assert_eq!(w.ctx, K128);
        assert!((w.planned_need_gb - (39.05 + 1.51 + AVAILABLE_MARGIN_GB)).abs() < 0.01 && (w.free_gb - 41.4).abs() < 0.01, "{w:?}");
        p.take_log();
        p
    };
    // Option A (Giuseppe, 2026-12-09): once Qwen4 left, the window is chosen again from a fresh reading.
    let left = vec!["heavy".to_string()];
    let fresh = |strict: f64| View {
        budget_gb: Some(46.4),
        models: vec![Model { loaded: false, ..qwen4.clone() }, medium.clone()],
        reading: Reading { strict_gb: Some(strict), macos_gb: Some(strict + 10.0), swap_growth_gb: Some(1.0) },
        light_held: false,
    };
    let mut p = decided();
    // Inkling with its projector (40.56) and the planning margin while swap grows: 256K needs 45.6.
    assert_eq!(p.rewindow(&fresh(46.0), "medium", &left, 1.2), Rewindow::Planned);
    assert!(p.window("medium").is_none(), "256K once the fresh reading has room: {:?}", p.window("medium"));
    let log = p.take_log().join("\n");
    assert!(log.contains("medium after heavy left, read 1.2 s later: 46.0 GB read, 56.0 by macOS, swap grew 1.0 GB in the last minute; 256K needs 45.6 with 46.0 free: it loads at 256K"), "{log}");
    // Room for 128K only.
    let mut p = decided();
    assert_eq!(p.rewindow(&fresh(40.0), "medium", &left, 3.0), Rewindow::Smaller);
    assert_eq!(p.window("medium").map(|w| w.ctx), Some(K128));
    assert!(p.take_log().join("\n").contains("256K needs 45.6 with 40.0 free: it loads at 128K, the largest measured window that fits"));
    // Not even 128K fits the fresh reading: the decision taken before stands, with the real numbers in the log.
    let mut p = decided();
    assert_eq!(p.rewindow(&fresh(30.0), "medium", &left, 3.0), Rewindow::Kept);
    assert_eq!(p.window("medium").map(|w| w.ctx), Some(K128));
    let log = p.take_log().join("\n");
    assert!(log.contains("medium after heavy left, read 3.0 s later: 30.0 GB read, 40.0 by macOS, swap grew 1.0 GB in the last minute; 256K needs 45.6 with 30.0 free: no measured window fits this reading, so it keeps the window chosen before heavy left, which counted their memory as freed: it loads at 128K"), "{log}");
}

/// A pinned model as the 64 GB plan has it alone: its catalog cost at 256K (projector, head and host part counted) and
/// its measured smaller windows.
fn alone(title: &str) -> Model {
    let c = earendel_engine::catalog::Catalog::pinned();
    let e = c.entries.iter().find(|e| e.title() == title).unwrap_or_else(|| panic!("{title} in the catalog"));
    let mut costs: Vec<(u32, f64)> = e.costs.iter().map(|(ctx, gb, _)| (*ctx, *gb)).collect();
    costs.sort_by(|a, b| b.0.cmp(&a.0));
    let (ctx, gb) = costs[0];
    Model {
        id: "heavy".into(),
        name: title.into(),
        role: Role::Heavy,
        gb,
        ctx,
        windows: costs[1..].to_vec(),
        cpu_gb: 0.0,
        loaded: false,
        busy: false,
        resident: true,
        kept: true,
        projector: false,
        last_used: None,
    }
}

/// Founder, 2026-12-11 («A, si carica»): «Qwen4 e Inkling devono entrare sempre» wins over «mai swap». When the strict
/// figure is short but macOS's own says the model fits, it loads at its planned window and macOS moves idle apps to
/// swap; the refusal with the GB missing is only for when macOS's figure is short too. Live numbers, 64 GB M2 Max with
/// the founder's apps open: «33.4 GB read, 59.1 by macOS» (Qwen4, run-d) and «35.6 GB read, 57.0 by macOS».
#[test]
fn qwen4_and_inkling_load_on_macos_figure_when_the_strict_one_is_short_and_refuse_only_when_both_are() {
    let now = Instant::now();
    for (title, strict, macos) in [("Qwen4 35B-A3B", 33.4, 59.1), ("Inkling 2 Mini", 35.6, 57.0)] {
        let m = alone(title);
        assert_eq!(m.ctx, K256, "{title} planned at 256K");
        assert!(strict < m.gb + LOAD_HEADROOM_GB, "{title}: the strict figure alone does not hold the planned window");
        let at = |strict: f64, macos: f64| View {
            budget_gb: Some(53.52),
            models: vec![m.clone()],
            reading: Reading { strict_gb: Some(strict), macos_gb: Some(macos), swap_growth_gb: None },
            light_held: false,
        };
        let mut p = one();
        let d = p.admit_level(&at(strict, macos), "heavy", true, false, false, now);
        assert!(matches!(&d, Decision::Use { id, note: None, .. } if id == "heavy"), "{title} loads on macOS's figure: {d:?}");
        assert!(p.window("heavy").is_none(), "{title} at its planned 256K: {:?}", p.window("heavy"));
        // Both figures short of the smallest window (64K): refused, with the GB missing.
        let short = m.windows.last().unwrap().1 + LOAD_HEADROOM_GB - 0.5;
        let mut p = one();
        let d = p.admit_level(&at(short.min(strict), short), "heavy", true, false, false, now);
        let Decision::Refuse(n) = &d else { panic!("{title} with both figures short: {d:?}") };
        let text = earendel_i18n::in_english(|| n.refusal(53.52));
        assert!(text.contains(title) && text.contains("Close an app"), "{text}");
    }
}

/// Swap growing (more than 0.5 GB in the last minute) while the person's level is not loaded: the strict figure alone
/// decides, and when it is short the load is refused at once with the cause and the GB missing. The sentence promises no
/// wait (design, 2026-12-11: never wait; 2026-11-29: Arc Light answered for ten minutes under «aspetta che il Mac
/// liberi memoria»). Live readings of 2026-12-11: «33.4 GB read, 59.1 by macOS».
#[test]
fn while_swap_grows_the_persons_level_is_refused_at_once_with_the_cause_and_the_gb_missing() {
    let now = Instant::now();
    let m = alone("Qwen4 35B-A3B");
    let growing = |light_loaded: bool| View {
        budget_gb: Some(53.52),
        models: if light_loaded { vec![m.clone(), light(true)] } else { vec![m.clone()] },
        reading: Reading { strict_gb: Some(33.4), macos_gb: Some(59.1), swap_growth_gb: Some(1.2) },
        light_held: false,
    };
    // Nothing else loaded: refused.
    let mut p = one();
    let d = p.admit_level(&growing(false), "heavy", true, false, false, now);
    let Decision::Refuse(n) = &d else { panic!("{d:?}") };
    let en = earendel_i18n::in_english(|| n.refusal(53.52));
    let it = n.refusal(53.52);
    // The smallest window (64K) with the margin while swap grows, against the strict 33.4.
    let missing = format!("{:.1}", ((m.windows.last().unwrap().1 + AVAILABLE_MARGIN_GB - 33.4) * 10.0).ceil() / 10.0);
    for (text, words) in [(&en, ["Qwen4 35B-A3B", "swap is growing", &missing, "Close an app"]), (&it, ["Qwen4 35B-A3B", "lo swap sta crescendo", &missing.replace('.', ","), "Chiudi un'app"])] {
        for w in words {
            assert!(text.contains(w), "«{w}» in: {text}");
        }
        for promise in ["waiting", "by itself", "as soon as", "aspetta", "da solo", "appena", "Riprova tra"] {
            assert!(!text.contains(promise), "no wait promised («{promise}»): {text}");
        }
    }
    // A loaded level answers meanwhile, with the same sentence and no wait promised.
    let mut p = one();
    let d = p.admit_level(&growing(true), "heavy", true, false, false, now);
    let Decision::Use { id, note: Some(n), .. } = &d else { panic!("{d:?}") };
    assert_eq!(id, "light");
    let text = earendel_i18n::in_english(|| n.text(53.52, Role::Light));
    // Light's room counts as what could leave: fewer GB missing than alone.
    assert!(text.contains("swap is growing") && text.contains("GB short") && !text.contains("waiting"), "{text}");
}

/// Qwen4 35B-A3B as Arc Heavy on the 64 GB Mac (the rc.20 gate's numbers): 45.13 GB at 256K, 41.9 at 64K.
fn qwen4(loaded: bool) -> Model {
    Model {
        id: "heavy".into(),
        name: "Qwen4 35B-A3B".into(),
        role: Role::Heavy,
        gb: 45.13,
        ctx: K256,
        windows: vec![(K128, 43.5), (65_536, 41.9)],
        cpu_gb: 0.0,
        loaded,
        busy: false,
        resident: true,
        kept: true,
        projector: true,
        last_used: None,
    }
}

fn qwen4_mac(free: f64, growth: Option<f64>, loaded: bool) -> View {
    View {
        budget_gb: Some(53.52),
        models: vec![qwen4(loaded), light(false)],
        reading: Reading { strict_gb: Some(free), macos_gb: Some(free), swap_growth_gb: growth },
        light_held: false,
    }
}

/// rc.20 gate (2026-12-11, upgrade from rc.18): Qwen4 loaded, its picture projector arrived, and it loaded again
/// with it at 64K instead of 256K («47.2 GB free, 256K needs 50.1»): the swap its own first load had pushed out
/// counted as the Mac paging out, so the 5 GB margin applied. The coordinator's decision (2026-12-11): growth the
/// engine's own load or unload caused is not outside pressure; the guard's window starts when the last one ended.
#[test]
fn swap_pushed_out_by_the_engines_own_load_is_not_outside_pressure() {
    use earendel_engine::policy::swap_growth;
    const SETTLE: Duration = Duration::from_secs(60);
    let t0 = Instant::now();
    let s = |d: u64| t0 + Duration::from_secs(d);
    // Swap grew 3 GB while Qwen4 loaded (0-30 s), then held.
    let own = [(s(0), 20.0), (s(10), 21.5), (s(30), 23.0), (s(40), 23.0), (s(50), 23.05)];
    assert_eq!(swap_growth(&own, Some(s(30)), SETTLE, false), None, "the window starts when the engine's load ended");
    // The same samples with no load of the engine's: outside pressure, the guard still trips.
    assert!(swap_growth(&own, None, SETTLE, false).is_some_and(|g| (g - 3.05).abs() < 1e-9), "{:?}", swap_growth(&own, None, SETTLE, false));
    // The grace is FacadeConfig::pressure_settle (60 s, coordinator's decision): within it nothing counts, outside
    // growth included.
    let after = [(s(0), 20.0), (s(30), 23.0), (s(40), 23.8), (s(50), 24.5)];
    assert_eq!(swap_growth(&after, Some(s(30)), SETTLE, false), None);
    // Outside growth that starts inside the grace and goes on after it still trips the guard, measured from the first
    // reading after the grace (21.5 at 90 s).
    let across = [(s(30), 20.0), (s(60), 21.0), (s(90), 21.5), (s(100), 22.0), (s(110), 22.3)];
    assert!(swap_growth(&across, Some(s(30)), SETTLE, false).is_some_and(|g| (g - 0.8).abs() < 1e-9), "{:?}", swap_growth(&across, Some(s(30)), SETTLE, false));
    // A model switch: an unload (own change at 0 s), then the other model's load, which ends at 70 s (own change).
    // Swap grows through the load and the seconds after it; the grace runs from the last change, then swap holds.
    let switch = [(s(0), 20.0), (s(5), 20.4), (s(60), 21.0), (s(70), 21.9), (s(80), 22.6), (s(130), 22.6), (s(140), 22.65)];
    assert_eq!(swap_growth(&switch, Some(s(70)), SETTLE, false), None, "the switch's own swap");
    assert_eq!(swap_growth(&switch[..5], Some(s(70)), SETTLE, false), None, "still in the grace");
    // Measured from the unload alone, the load's own swap would count: the grace runs from the last own change.
    assert!(swap_growth(&switch[..5], Some(s(0)), SETTLE, false).is_some());
    // Small moves stay under the threshold.
    assert_eq!(swap_growth(&[(s(0), 20.0), (s(5), 20.3)], None, SETTLE, false), None);
    // While the engine itself is loading a model, what swap does is that load's.
    assert_eq!(swap_growth(&own, Some(s(0)), SETTLE, true), None);
    // The decision the gate saw, with the reading this gives: 47.2 GB free and swap steady, Qwen4 loads at 256K.
    let mut p = one();
    assert_eq!(p.tick(&qwen4_mac(47.2, None, false), Instant::now()), Some(Action::Load { id: "heavy".into(), unload: vec![] }));
    assert!(p.window("heavy").is_none(), "{:?}", p.window("heavy"));
}

/// A model loaded at a smaller window only because the swap guard was on goes back to the largest window that fits
/// once swap is steady and it is idle, never in the middle of an answer; a window the memory itself chose stays
/// until its next load. The chat says it with the window's note.
#[test]
fn a_window_the_guard_alone_made_smaller_grows_back_once_swap_is_steady_and_the_model_idle() {
    let now = Instant::now();
    let mut p = one();
    assert_eq!(p.tick(&qwen4_mac(47.2, Some(1.9), false), now), Some(Action::Load { id: "heavy".into(), unload: vec![] }));
    let w = p.window("heavy").cloned().expect("the gate's 64K");
    assert_eq!(w.ctx, 65_536);
    assert!(w.guard, "256K fits the same reading without the guard's margin: {w:?}");
    // Loaded at 64K: its 41.9 GB are in use now.
    let loaded = |growth: Option<f64>, busy: bool| {
        let mut v = qwen4_mac(47.2 - 41.9, growth, true);
        v.models[0].busy = busy;
        v
    };
    assert_eq!(p.widen(&loaded(Some(1.0), false), "heavy"), None, "not while swap grows");
    assert_eq!(p.widen(&loaded(None, true), "heavy"), None, "never in the middle of an answer");
    assert_eq!(p.widen(&loaded(None, false), "heavy"), Some(K256));
    // Less room now than at the load: the largest window that fits, still larger than 64K.
    let mut v = loaded(None, false);
    v.reading = Reading { strict_gb: Some(46.0 - 41.9), macos_gb: Some(46.0 - 41.9), swap_growth_gb: None };
    assert_eq!(p.widen(&v, "heavy"), Some(K128));
    // No larger window fits: nothing to do.
    v.reading = Reading { strict_gb: Some(44.0 - 41.9), macos_gb: Some(44.0 - 41.9), swap_growth_gb: None };
    assert_eq!(p.widen(&v, "heavy"), None);

    // A smaller window the memory chose (256K does not fit even without the guard): it stays.
    let mut p = one();
    assert!(p.tick(&qwen4_mac(46.95, Some(1.9), false), now).is_some());
    let w = p.window("heavy").cloned().expect("64K");
    assert!(!w.guard, "{w:?}");
    assert_eq!(p.widen(&qwen4_mac(46.95 - 41.9, None, true), "heavy"), None);

    // What the chat says once it is back at its planned window, in both languages.
    let back = earendel_engine::policy::Window { ctx: K256, gb: 45.13, guard: false, ..w };
    let it = back.note();
    let en = earendel_i18n::in_english(|| back.note());
    assert!(it.contains("Qwen4 35B-A3B") && it.contains("256K") && it.contains("di nuovo") && !it.contains("invece di"), "{it}");
    assert!(en.contains("Qwen4 35B-A3B") && en.contains("256K") && en.contains("again") && !en.contains("instead of"), "{en}");
}

/// rc.20 gate, second live upgrade from rc.18 (2026-12-11, 73c86a980): Qwen4 loaded again with its projector at 96K
/// instead of 256K. Swap read each second by `sysctl vm.swapusage` (MiB), from the moment the router said the first
/// load was ready (18:48:41) to the reload decision 16 s later: its own load kept pushing swap out for 4 s after
/// «loaded» (+0.504 GB, over the 0.5 threshold). Growth in the seconds right after the engine's own change is that
/// change's; the window is measured from the first reading after them.
#[test]
fn swap_still_pushed_out_seconds_after_the_router_says_loaded_is_the_loads_own() {
    use earendel_engine::policy::swap_growth;
    const SETTLE: Duration = Duration::from_secs(60);
    let t0 = Instant::now();
    let gb = |mib: f64| mib * 1024.0 * 1024.0 / 1e9;
    let up3: Vec<(Instant, f64)> = [(0, 25338.12), (1, 25560.00), (2, 25631.50), (3, 25788.06), (4, 25866.94), (6, 25858.94), (8, 25850.94), (11, 25834.94), (13, 25818.94), (16, 25818.94)]
        .iter()
        .map(|(s, mib)| (t0 + Duration::from_secs(*s), gb(*mib)))
        .collect();
    assert_eq!(swap_growth(&up3, Some(t0), SETTLE, false), None, "the reload decision the gate saw counted {:?}", swap_growth(&up3, Some(t0), SETTLE, false));
}
