//! The memory plan (docs/design/memory-plan.md): budget, resident set and admission with fixed
//! numbers for the Macs Earendel runs on.

use earendel_engine::catalog::{Catalog, Role};
use earendel_engine::plan::{budget_gb, budget_within, known_ceiling_bytes, Plan, FIXTURE_CEILING_SHARE, M2_MAX_64_CEILING_BYTES};
use earendel_engine::preset::{router_args, RouterConfig};

fn gib(n: u64) -> u64 {
    n * 1024 * 1024 * 1024
}

/// The catalog with the Q4_K_M levels' measures these tests were written with (Light 11.09, Medium
/// 26.56, Heavy 25.35 + 3.61 a slot); the Q8_0 levels of 2026-11-25 are in memory_mode.rs.
fn pinned(heavy_cap: u32) -> Catalog {
    let mut c = Catalog::pinned();
    for e in &mut c.entries {
        if e.role == Role::Heavy {
            e.slots = heavy_cap;
        }
        e.memory_gb = match e.role {
            Role::Light => Some((11.09, 0.0)),
            Role::Medium => Some((26.56, 0.0)),
            Role::Heavy => Some((25.35, 3.61)),
            _ => e.memory_gb,
        };
    }
    c
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

/// A 64 GiB Mac with the reserve these tests were written for (27.49 GB: a 41.23 GB budget); the default
/// is Metal's ceiling since 2026-12-11 ([`the_budget_is_what_macos_declares_for_the_gpu_less_the_routers_margin`]).
fn mac64() -> f64 {
    budget_gb(gib(64), Some(27.49))
}

/// The router's margin (2048 MiB) in GB.
const ROUTER_GB: f64 = 2048.0 * 1_048_576.0 / 1e9;

/// Founder, 2026-12-11: the budget is what macOS declares the GPU may hold (Metal's
/// `recommendedMaxWorkingSetSize`) less the router's margin, not a fixed share of the Mac. The 64 GiB M2 Max
/// declares 55.66 GB (measured, macOS 27); every other size here is the 3/4 FIXTURE, not a measure.
#[test]
fn the_budget_is_what_macos_declares_for_the_gpu_less_the_routers_margin() {
    assert!(near(budget_gb(gib(64), None), 55.663 - ROUTER_GB), "{}", budget_gb(gib(64), None));
    assert!(near(budget_gb(gib(64), None), 53.52));
    // The Mac's own figure, when read, decides.
    assert!(near(budget_within(gib(64), Some(M2_MAX_64_CEILING_BYTES), None), 53.52));
    assert!(near(budget_within(gib(64), Some(50_000_000_000), None), 50.0 - ROUTER_GB));
    // Fixture sizes: 3/4 of the memory less the margin.
    for (n, b) in [(16u64, 10.74), (24, 17.18), (32, 23.62), (36, 26.84), (48, 36.51), (96, 75.16), (128, 100.93), (192, 152.47)] {
        assert!(near(budget_gb(gib(n), None), b), "{n} GiB: {}", budget_gb(gib(n), None));
        assert!(near(budget_gb(gib(n), None), gib(n) as f64 * FIXTURE_CEILING_SHARE / 1e9 - ROUTER_GB));
    }
    // A person's reserve: the Mac less it, never above the ceiling (where the router would evict by itself).
    assert!(near(budget_gb(gib(64), Some(20.0)), 48.72));
    assert!(near(budget_gb(gib(64), Some(5.0)), 53.52), "capped at the ceiling");
    // Unreadable memory or a reserve larger than the Mac leaves nothing, never a negative budget.
    assert_eq!(budget_gb(0, None), 0.0);
    assert_eq!(budget_gb(gib(32), Some(99.0)), 0.0);
    // A nonsense setting falls back to the ceiling.
    assert!(near(budget_gb(gib(64), Some(-3.0)), 53.52));
}

/// Founder, 2026-12-11: «qwen4 e inkling devono entrare sempre» on Macs of 64 GB and more. Each alone, Q8_0 at
/// its full 256K window with its picture projector, fits the budget: on the 64 GiB M2 Max's measured ceiling, and
/// on the 3/4 FIXTURE for 64 GB (another macOS may declare less than this one), 96, 128 and 192 GB. The plan
/// makes Qwen4 the working model there, at 256K.
#[test]
fn qwen4_and_inkling_always_fit_alone_from_64_gb() {
    use earendel_engine::catalog::entry_memory_gb;
    let c = Catalog::pinned();
    let qwen4 = c.entries.iter().find(|e| e.title() == "Qwen4 35B-A3B").unwrap();
    let inkling = c.entries.iter().chain(c.alternatives.iter()).find(|e| e.title() == "Inkling 2 Mini").unwrap();
    for e in [qwen4, inkling] {
        assert!(e.ctx == 262_144 && e.hf.as_ref().is_some_and(|f| f.file.contains("Q8_0")), "{}: Q8_0 at 256K", e.title());
        assert!(e.mmproj.is_some(), "{}: with its projector", e.title());
    }
    for n in [64u64, 96, 128, 192] {
        let fixture = (gib(n) as f64 * FIXTURE_CEILING_SHARE) as u64;
        for ceiling in [known_ceiling_bytes(gib(n)), fixture] {
            let b = budget_within(gib(n), Some(ceiling), None);
            for e in [qwen4, inkling] {
                assert!(entry_memory_gb(e, 1) <= b, "{n} GiB, ceiling {:.2} GB: {} needs {:.2} of {b:.2}", ceiling as f64 / 1e9, e.title(), entry_memory_gb(e, 1));
            }
            let heavy = c.for_budget(b).entries.into_iter().find(|e| e.role == Role::Heavy).unwrap();
            assert_eq!((heavy.title(), heavy.ctx), ("Qwen4 35B-A3B".to_string(), 262_144), "{n} GiB at {b:.2}");
        }
    }
}

#[test]
fn on_64_gb_light_and_heavy_with_two_slots_are_resident_and_the_documents_model_is_not() {
    let plan = Plan::new(mac64(), &pinned(3).entries);
    let resident: Vec<(Role, u32)> = plan.resident.iter().map(|r| (r.role, r.slots)).collect();
    assert_eq!(resident, vec![(Role::Light, 1), (Role::Heavy, 2)]);
    assert!(near(plan.resident_gb(), 40.05));
    assert!(plan.is_resident("qwen3.5-9b") && plan.is_resident("qwen3.6-35b-coding"));
    assert!(!plan.is_resident("qwen3.8-27b") && !plan.is_resident("qwen3-embedding-4b"));
    assert_eq!(plan.slots_for(Role::Heavy), Some(2));
}

#[test]
fn on_32_gb_light_and_documents_are_resident_and_heavy_is_not() {
    let plan = Plan::new(budget_gb(gib(32), Some(16.0)), &pinned(3).entries);
    let resident: Vec<(Role, u32)> = plan.resident.iter().map(|r| (r.role, r.slots)).collect();
    // Heavy (25.35) does not fit the 18.36 GB budget even alone; documents (3.77) fit beside Light.
    assert_eq!(resident, vec![(Role::Light, 1), (Role::Embedding, 1)]);
    assert_eq!(plan.slots_for(Role::Heavy), None);
}

#[test]
fn on_128_gb_or_with_a_smaller_reserve_heavy_takes_three_slots_and_documents_stay_too() {
    let plan = Plan::new(budget_gb(gib(64), Some(20.0)), &pinned(3).entries);
    let resident: Vec<(Role, u32)> = plan.resident.iter().map(|r| (r.role, r.slots)).collect();
    assert_eq!(resident, vec![(Role::Light, 1), (Role::Heavy, 3), (Role::Embedding, 1)]);
    assert!(near(plan.resident_gb(), 47.43));
    // 128 GB: Medium stays too, with its margin and the others' (the levels that fit stay together).
    let plan = Plan::new(budget_gb(gib(128), None), &pinned(3).entries);
    let resident: Vec<(Role, u32)> = plan.resident.iter().map(|r| (r.role, r.slots)).collect();
    assert_eq!(resident, vec![(Role::Light, 1), (Role::Heavy, 3), (Role::Embedding, 1), (Role::Medium, 1)]);
}

#[test]
fn heavy_never_takes_more_slots_than_its_cap() {
    let plan = Plan::new(budget_gb(gib(128), None), &pinned(1).entries);
    assert_eq!(plan.slots_for(Role::Heavy), Some(1));
}

#[test]
fn medium_fits_beside_light_alone_but_not_beside_the_residents() {
    let plan = Plan::new(mac64(), &pinned(3).entries);
    // Light + Heavy at two slots loaded: 1.18 GB left of 41.23.
    assert!(near(plan.free_gb(40.05, 0.0), 1.18));
    assert!(!plan.fits(26.56, 40.05, 0.0));
    // Light alone: 30.14 left.
    assert!(plan.fits(26.56, 11.09, 0.0));
    // An idle model (26.73) that would leave counts as freed room.
    assert!(plan.fits(26.56, 11.09 + 26.73, 26.73));
}

#[test]
fn the_note_says_in_italian_what_did_not_fit_and_who_answers() {
    let plan = Plan::new(mac64(), &pinned(3).entries);
    let note = plan.stand_in_note(Role::Medium, 26.56, 1.18, Role::Heavy);
    assert_eq!(
        note,
        "_Arc Medium non entra adesso in memoria accanto ai modelli che restano caricati (servono 26,6 GB, ne restano 1,2 dei 41,2 per i modelli): rispondo con Arc Heavy._\n\n"
    );
    let reason = plan.refusal(Role::Medium, 26.73, 1.18);
    assert_eq!(reason, "Arc Medium non entra adesso in memoria accanto ai modelli che restano caricati (servono 26,7 GB, ne restano 1,2 dei 41,2 per i modelli). Non lo carico per non mandare il Mac in swap: aspetto che un modello non residente lasci la memoria. Riprova tra qualche minuto.");
}

#[test]
fn the_router_never_evicts_by_count() {
    // `--models-max 0`: no count limit, only the host unloads (llama-server b11960: 0 = unlimited).
    let a = router_args(&RouterConfig { port: 1, preset: "/p.ini".into(), models_max: earendel_engine::settings::Settings::default().models_max(), memory_margin_mib: 2048, slot_save_path: None });
    let i = a.iter().position(|x| x == "--models-max").unwrap();
    assert_eq!(a[i + 1], "0");
}

#[test]
fn a_model_marked_for_mlock_keeps_its_weights_in_memory_and_only_that_one() {
    use earendel_engine::catalog::Entry;
    use earendel_engine::store::{Origin, Resolved};
    let resolved = |name: &str, role: Role, mlock: bool| {
        let mut entry = Entry::new(name, role, "r", "t", &"ab".repeat(32));
        entry.mlock = mlock;
        Resolved { entry, model: format!("/m/{name}").into(), model_hex: String::new(), projector: None, params: Default::default(), origin: Origin::Own, size: 0, draft: None }
    };
    let ini = earendel_engine::preset::preset_ini(&[resolved("qwen3.5:9b", Role::Light, true), resolved("qwen3.6:35b-coding", Role::Heavy, false)]);
    let light = ini.split("[qwen3.6-35b-coding]").next().unwrap();
    assert!(light.contains("[qwen3.5-9b]") && light.contains("load-mode = mmap+mlock"), "{ini}");
    assert_eq!(ini.matches("load-mode").count(), 1, "{ini}");
}

#[test]
fn a_resident_that_waits_for_memory_says_what_it_waits_for() {
    let plan = Plan::new(budget_gb(gib(64), None), &pinned(3).entries);
    let w = earendel_engine::plan::Wait { need_gb: 30.35, available_gb: 22.1, swap_growth_gb: None };
    assert_eq!(
        plan.wait_note(Role::Heavy, &w, Role::Light),
        "_Arc Heavy aspetta che il Mac liberi memoria (servono 30,4 GB compreso il margine, macOS ne ha liberi 22,1): rispondo con Arc Light._\n\n"
    );
    assert!(plan.wait_reason(Role::Heavy, &w).ends_with("Non lo carico per non mandare il Mac in swap: si carica da solo appena c'è spazio."));
    let grew = earendel_engine::plan::Wait { swap_growth_gb: Some(2.0), available_gb: 37.7, ..w };
    assert_eq!(plan.wait_why(Role::Heavy, &grew), "Arc Heavy aspetta che il Mac liberi memoria: lo swap è cresciuto di 2,0 GB di recente (servono 30,4 GB compreso il margine, macOS ne ha liberi 37,7)");
}

/// Live test 2026-11-29: «Arc Heavy is waiting for the Mac to free memory (it needs 43.8 GB including the
/// margin, macOS has 43.8 free)» for ten minutes. Inkling 2 Mini's 38.82 + the 5 GB margin (43.82) was a few
/// hundredths over what macOS had beside Light leaving (43.78): a true refusal printed as two equal numbers.
/// A refusal never shows the two equal; and a load that needs exactly what is free is not refused.
#[test]
fn a_refusal_never_prints_the_need_equal_to_what_is_free() {
    use earendel_engine::policy::{fit, Model, Note, Reading, View};
    let plan = Plan::new(45.0, &pinned(1).entries);
    let w = earendel_engine::plan::Wait { need_gb: 43.82, available_gb: 43.78, swap_growth_gb: None };
    earendel_i18n::FORCED.with(|c| c.set(Some(true)));
    let why = plan.wait_why(Role::Heavy, &w);
    let note = Note { asked: Role::Heavy, need_gb: 38.82, left_gb: 38.78, swap_growth_gb: None, resident: true, waited_long: true, model: None, min_ctx: None }.why(45.0);
    let small = Note { asked: Role::Embedding, need_gb: 3.82, left_gb: 3.78, swap_growth_gb: None, resident: false, waited_long: false, model: None, min_ctx: None }.why(45.0);
    earendel_i18n::FORCED.with(|c| c.set(None));
    assert_eq!(why, "Arc Heavy is waiting for the Mac to free memory (it needs 43.82 GB including the margin, macOS has 43.78 free)");
    // The note adds the load figure (2.0 GB) to the model's 38.82 and to the 38.78 left; until 2026-11-29 it
    // added the 5 GB planning margin («43.82»), which kept Arc Heavy waiting in the live case.
    assert!(note.contains("it needs 40.82 GB including the margin, macOS has 40.78 free"), "{note}");
    assert!(small.contains("3.82") && small.contains("3.78"), "{small}");
    // Numbers that differ at one decimal keep one decimal.
    let far = earendel_engine::plan::Wait { need_gb: 30.35, available_gb: 22.1, swap_growth_gb: None };
    assert!(plan.wait_why(Role::Heavy, &far).contains("servono 30,4 GB compreso il margine, macOS ne ha liberi 22,1"));
    // Exactly what is free (the model plus the load figure): it loads, Light leaving for it.
    let need = 38.82 + earendel_engine::catalog::LOAD_HEADROOM_GB;
    let light = Model { id: "light".into(), name: String::new(), role: Role::Light, gb: 6.0, ctx: 32_768, windows: vec![], cpu_gb: 0.0, loaded: true, busy: false, resident: false, kept: false, projector: false, last_used: None };
    let heavy = Model { id: "heavy".into(), name: String::new(), role: Role::Heavy, gb: 38.82, ctx: 262_144, windows: vec![], cpu_gb: 0.0, loaded: false, busy: false, resident: true, kept: true, projector: false, last_used: None };
    let at = |room: f64| View { budget_gb: Some(45.0), models: vec![light.clone(), heavy.clone()], reading: Reading { strict_gb: Some(room), macos_gb: None, swap_growth_gb: None }, light_held: false };
    let f = fit(&at(need - 6.0), "heavy", 38.82, false, |m: &Model| m.id == "light");
    assert!(f.ok && f.unload == ["light"], "{f:?}");
    assert!(!fit(&at(need - 0.04 - 6.0), "heavy", 38.82, false, |m: &Model| m.id == "light").ok);
}

/// final28b: engine.log read «qwen3-embedding-4b not loaded: Il modello Documenti non entra adesso in
/// memoria…» with Earendel in Italian. The chat's note follows the app's language; engine.log is read
/// by whoever debugs it beside its other lines, so its copy of the note is English in either.
#[test]
fn the_note_s_engine_log_line_is_english_in_either_language() {
    use earendel_engine::policy::Note;
    let note = Note { asked: Role::Embedding, need_gb: 3.77, left_gb: 0.0, swap_growth_gb: Some(1.3), resident: false, waited_long: false, model: None, min_ctx: None };
    earendel_i18n::FORCED.with(|c| c.set(Some(false)));
    let chat = note.why(41.23);
    let log = note.log_line(41.23);
    earendel_i18n::FORCED.with(|c| c.set(None));
    assert!(chat.starts_with("Il modello Documenti non entra adesso in memoria"), "{chat}");
    assert_eq!(log, "The model Documents does not fit in memory right now: swap grew by 1.3 GB recently (it needs 3.8 GB, 0.0 are left)");
    assert!(earendel_i18n::FORCED.with(|c| c.get()).is_none(), "the language is given back");
}

/// The Mac check before any download (mac-setup.sh, `earendel-engine fits`): Arc Light, the first
/// model every start loads, must fit the budget at all; on 8 GB it never does (budget 0.59 GB).
#[test]
fn the_mac_check_refuses_a_mac_where_light_can_never_load() {
    use earendel_engine::plan::mac_fits;
    let c = Catalog::pinned();
    let light = earendel_engine::catalog::entry_memory_gb(c.entries.iter().find(|e| e.role == Role::Light).unwrap(), 1);
    let eight = mac_fits(gib(8), None, &c.entries).unwrap();
    assert!(!eight.fits, "8 GiB: {eight:?}");
    assert!(near(eight.need_gb, light));
    assert!(eight.min_memory_gb > 8.59 && eight.min_memory_gb <= 17.18, "the minimum is above 8 GB and at most 16 GiB: {eight:?}");
    assert!(budget_gb(((eight.min_memory_gb + 0.01) * 1e9) as u64, None) >= light, "a Mac with the stated minimum fits Light");
    assert!(budget_gb(((eight.min_memory_gb - 0.1) * 1e9) as u64, None) < light, "and the minimum is the least that does");
    for ram in [16, 24, 32, 64, 128] {
        assert!(mac_fits(gib(ram), None, &c.entries).unwrap().fits, "{ram} GiB fits");
    }
    // The person's own reserve counts: 16 GiB with 12 GB kept for the apps leaves 5.18 GB.
    let reserved = mac_fits(gib(16), Some(12.0), &c.entries).unwrap();
    assert_eq!(reserved.fits, 5.18 >= light);
    assert!(near(reserved.min_memory_gb, light + 12.0));
    // No Light in the list: nothing to say.
    let others: Vec<_> = c.entries.iter().filter(|e| e.role != Role::Light).cloned().collect();
    assert!(mac_fits(gib(8), None, &others).is_none());
}

/// What `earendel-engine fits` tells setup before any download (mac-setup.sh check_memory): too
/// small names the smallest Mac sold that holds Light; one that fits but has too little free now
/// is warned; the rest goes on.
#[test]
fn the_mac_check_names_a_mac_that_is_sold_and_warns_a_tight_one() {
    use earendel_engine::plan::{mac_check, mac_fits, MacCheck, MAC_MEMORY_GIB};
    let c = Catalog::pinned();
    let light = earendel_engine::catalog::entry_memory_gb(c.entries.iter().find(|e| e.role == Role::Light).unwrap(), 1);
    let eight = mac_fits(gib(8), None, &c.entries).unwrap();
    let MacCheck::Small { smallest_mac_gib } = mac_check(&eight, None, Some(40.0)) else { panic!("8 GiB is too small") };
    assert!(MAC_MEMORY_GIB.contains(&smallest_mac_gib), "{smallest_mac_gib} GB is a size Macs are sold with");
    assert!(budget_gb(gib(u64::from(smallest_mac_gib)), None) >= light, "Light fits the named Mac");
    let below = MAC_MEMORY_GIB.iter().copied().filter(|s| *s < smallest_mac_gib).max().unwrap();
    assert!(budget_gb(gib(u64::from(below)), None) < light, "and not the size below it ({below} GB)");
    // The person's own reserve is counted for the named Mac too.
    let reserved = mac_fits(gib(16), Some(14.0), &c.entries).unwrap();
    let MacCheck::Small { smallest_mac_gib } = mac_check(&reserved, Some(14.0), None) else { panic!("{reserved:?}") };
    assert!(budget_gb(gib(u64::from(smallest_mac_gib)), Some(14.0)) >= light);
    // Fits this Mac, but macOS has less free now than Light and what a load needs beside it: warned, not stopped.
    let sixteen = mac_fits(gib(16), None, &c.entries).unwrap();
    assert!(sixteen.fits);
    match mac_check(&sixteen, None, Some(light + 1.0)) {
        MacCheck::Tight { need_gb, available_gb } => {
            assert!(near(need_gb, light + earendel_engine::catalog::LOAD_HEADROOM_GB));
            assert!(near(available_gb, light + 1.0));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(mac_check(&sixteen, None, Some(light + 10.0)), MacCheck::Fits);
    // macOS's free memory unknown: nothing to warn about.
    assert_eq!(mac_check(&sixteen, None, None), MacCheck::Fits);
}
