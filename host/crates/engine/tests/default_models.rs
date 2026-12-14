//! The default models per memory size (founder, 2026-11-29; output/ragionamento-2026-11-29/TABELLA.md):
//! Light Gemma 4 E4B, Medium Qwen3.8 27B, Heavy Inkling 2 Mini; Qwen3.6 35B-A3B, Gemma 4 26B-A4B and
//! Gemma 4 12B are alternatives. Since 2026-12-05 (founder) Qwen4 35B-A3B ranks first and is Heavy (the
//! working model from 64 GB up), Inkling 2 Mini is Medium and Qwen3.8 27B an alternative. Capability first, speed never decides: the working model is the most
//! capable in the catalog's rank (Qwen4 35B-A3B, Inkling 2 Mini, Qwen3.8 27B, Qwen3.6 35B-A3B, Gemma 4
//! 26B-A4B, Gemma 4 12B, Gemma 4 E4B) whose cost at a job window of at least 64K, plus 5 GB, fits the budget; Gemma 4 E4B
//! runs beside it where both fit. These tests read the engine's own plan ([`Catalog::for_budget`],
//! [`Plan::with_mode`], [`MemoryMode::Auto`], [`download_order`]): no table of sizes sits on top of it.

use earendel_engine::catalog::{entry_memory_gb, Catalog, Role};
use earendel_engine::plan::{budget_gb, download_order, MemoryMode, Plan};

fn gib(n: u64) -> u64 {
    n * 1024 * 1024 * 1024
}

/// Arc's catalog as the engine starts it on a Mac of `ram` GiB (earendel-engine.rs `own_catalog`): Heavy
/// may get up to three slots, as many as the two-model plan leaves beside Light.
fn catalog_for(ram: u64) -> Catalog {
    let mut c = Catalog::pinned().for_budget(budget_gb(gib(ram), None));
    for e in &mut c.entries {
        if e.role == Role::Heavy {
            e.slots = 3;
        }
    }
    let plan = Plan::new(budget_gb(gib(ram), None), &c.entries);
    for e in &mut c.entries {
        if !e.embedding {
            e.slots = plan.slots_for(e.role).unwrap_or(1);
        }
    }
    c
}

fn catalog() -> Catalog {
    catalog_for(64)
}

fn title(c: &Catalog, role: Role) -> String {
    c.entries.iter().find(|e| e.role == role).map(|e| e.title()).unwrap_or_default()
}

#[test]
fn the_levels_are_the_decided_models_under_the_names_callers_use() {
    let c = Catalog::pinned();
    let names: Vec<(&str, String)> = [Role::Light, Role::Medium, Role::Heavy].iter().map(|r| {
        let e = c.entries.iter().find(|e| e.role == *r).unwrap();
        (e.name.as_str(), e.title())
    }).collect();
    assert_eq!(names, [
        ("qwen3.5:9b", "Gemma 4 E4B".to_string()),
        ("qwen3.8:27b", "Inkling 2 Mini".to_string()),
        ("qwen3.6:35b-coding", "Qwen4 35B-A3B".to_string()),
    ]);
    // Each pinned to a Hugging Face repository, revision and SHA-256 (output/ragionamento-2026-11-29/downloads.log).
    let hf = |r: Role| c.entries.iter().find(|e| e.role == r).and_then(|e| e.hf.clone()).expect("a Hugging Face file");
    let light = hf(Role::Light);
    assert_eq!((light.repo.as_str(), light.revision.as_str(), light.file.as_str(), light.size), ("ggml-org/gemma-4-E4B-it-GGUF", "8903cb408c7df39cde2ed15fac397e6d7be92951", "gemma-4-E4B-it-Q8_0.gguf", 8_031_237_344));
    assert_eq!(light.sha256, "49008e7cc7edadf154c8748904a89ee86eb6905d220aac568f6b7b92ca6aa0c6");
    // Medium since 2026-12-05 (founder): Inkling 2 Mini, the very file it had as Heavy, so an install that has
    // it downloads nothing (files are found by repository and file name, not by the level's name).
    let medium = hf(Role::Medium);
    assert_eq!((medium.repo.as_str(), medium.revision.as_str(), medium.file.as_str(), medium.size), ("ggml-org/Inkling-2-Mini-GGUF", "0bdc580634ceac4c4d921f452777bf44228de9af", "Inkling-2-Mini-Q8_0.gguf", 27_820_099_264));
    assert_eq!(medium.sha256, "d57542f8aea5d7639beba5fc4ae7f584754916f63ac5d5a69328c27f652f45da");
    let dir = std::path::Path::new("/m");
    let before = earendel_engine::catalog::HfFile::new("ggml-org/Inkling-2-Mini-GGUF", "0bdc580634ceac4c4d921f452777bf44228de9af", "Inkling-2-Mini-Q8_0.gguf", 27_820_099_264, "d57542f8aea5d7639beba5fc4ae7f584754916f63ac5d5a69328c27f652f45da");
    assert_eq!(medium.path(dir), before.path(dir), "the same path on disk as when it was Heavy");
    // Heavy since 2026-12-05: Qwen4 35B-A3B (its files: qwen4_is_in_the_catalog_with_its_files_sampling_and_measured_cost).
    assert_eq!(hf(Role::Heavy).repo, "ggml-org/Qwen4-35B-A3B-GGUF");
    // E4B with its own MTP head; Inkling 2 Mini has none.
    let e4b = c.entries.iter().find(|e| e.role == Role::Light).unwrap();
    assert_eq!(e4b.draft.as_ref().map(|d| (d.file.as_str(), d.sha256.as_str())), Some(("mtp-gemma-4-E4B-it-Q8_0.gguf", "f38ae62962657c7a6303c49bbb147e9ae23634e911cfa532fac0818c2e18b665")));
    let ink = c.entries.iter().find(|e| e.role == Role::Medium).unwrap();
    assert!(ink.draft.is_none() && !ink.mtp);
    // Qwen3.8 27B, Medium until 2026-12-05, stays an alternative under Medium's name.
    let q38e = c.alternatives.iter().find(|e| e.title() == "Qwen3.8 27B").unwrap();
    assert_eq!((q38e.name.as_str(), q38e.role), ("qwen3.8:27b", Role::Medium));
    let q38 = q38e.hf.clone().unwrap();
    assert_eq!((q38.repo.as_str(), q38.revision.as_str(), q38.file.as_str(), q38.size), ("unsloth/Qwen3.8-27B-GGUF", "4af51b3542f775b0a8e4b310bfb3f17e01c306c9", "Qwen3.8-27B-Q8_0.gguf", 29_047_086_048));
    assert_eq!(q38.sha256, "a680f44a06920e5d689774823782006aa3acc8db95750323373b24139b67e348");
    // The capability rank is data on each model, most capable first.
    let mut all: Vec<&earendel_engine::catalog::Entry> = c.entries.iter().chain(c.alternatives.iter()).filter(|e| e.rank > 0).collect();
    all.sort_by_key(|e| std::cmp::Reverse(e.rank));
    let order: Vec<String> = all.iter().map(|e| e.title()).collect();
    assert_eq!(order, ["Qwen4 35B-A3B", "Inkling 2 Mini", "Qwen3.8 27B", "Qwen3.6 35B-A3B MTP", "Gemma 4 26B-A4B", "Gemma 4 12B", "Gemma 4 E4B"]);
    // The sampling the measurements used: Gemma temperature 1, top-k 64, top-p 0.95; Inkling temperature 1,
    // top-k off, top-p 1 (results.jsonl rows 90, 112-114).
    let get = |e: &earendel_engine::catalog::Entry, k: &str| e.defaults.iter().find(|(n, _)| n == k).map(|(_, v)| *v);
    assert_eq!((get(e4b, "temperature"), get(e4b, "top_k"), get(e4b, "top_p")), (Some(1.0), Some(64.0), Some(0.95)));
    assert_eq!((get(ink, "temperature"), get(ink, "top_k"), get(ink, "top_p")), (Some(1.0), Some(0.0), Some(1.0)));
}

/// The working model, its window and whether Light stays beside it, per memory size, from the engine's own
/// plan. The budget is the GPU memory macOS declares (Metal's `recommendedMaxWorkingSetSize`) less the
/// router's margin: measured on the 64 GiB M2 Max (55.66 GB), a FIXTURE of 3/4 of the RAM for the other
/// sizes (plan.rs `FIXTURE_CEILING_SHARE`). Since 2026-12-11 a level is the working model when its own cost
/// (llama-server's measure with the picture projector) fits the budget: the fixed 5 GB margin left the choice.
///
/// Costs with the projector, the MTP head and Light's host part (2026-12-11; Gemma 4 E4B 10.0 GB, measured in a real
/// load). 24, 32 and 36 GB (17.2, 23.6, 26.8): Gemma 4 12B (17.12 at 256K) alone (36 GB: 17.12 + 10.0 > 26.84).
/// 48 GB (36.5): Inkling 2 Mini at 128K (34.79) alone. 64 GB (53.5): Qwen4 35B-A3B at 256K (45.13) alone (with
/// Light, 55.13: the plan of 52.00 that counted Light at 6.87 swapped 7.5 GB live). Light beside from 96 GB.
#[test]
fn the_working_model_and_its_window_per_memory_size() {
    let expected: [(u64, &str, u32, bool, bool); 10] = [
        // (GiB, working model, its window, one model, Light resident beside it)
        (16, "Gemma 4 E4B", 32_768, true, false),
        (18, "Gemma 4 E4B", 32_768, true, false),
        (24, "Gemma 4 12B", 262_144, true, false),
        (32, "Gemma 4 12B", 262_144, true, false),
        (36, "Gemma 4 12B", 262_144, true, false),
        (48, "Inkling 2 Mini", 131_072, true, false),
        // Qwen4 35B-A3B at 256K alone since 2026-12-11 (at 192K in the 46.4 GB budget of the 32.5 % reserve before).
        (64, "Qwen4 35B-A3B", 262_144, true, false),
        (96, "Qwen4 35B-A3B", 262_144, false, true),
        (128, "Qwen4 35B-A3B", 262_144, false, true),
        (192, "Qwen4 35B-A3B", 262_144, false, true),
    ];
    for (ram, model, window, one, light_beside) in expected {
        let c = catalog_for(ram);
        let b = budget_gb(gib(ram), None);
        let one_model = MemoryMode::Auto.one_model(b, &c.entries);
        let plan = Plan::with_mode(b, &c.entries, one_model);
        let working = plan.working_level().expect("a working level");
        let e = c.entries.iter().find(|e| e.role == working).unwrap();
        assert_eq!((e.title().as_str(), e.ctx, one_model), (model, window, one), "{ram} GB (budget {b:.1}): {:?}", plan.resident);
        let light = working != Role::Light && plan.resident.iter().any(|r| r.role == Role::Light);
        assert_eq!(light, light_beside, "{ram} GB: Light beside the working model: {:?}", plan.resident);
        // `catalog_for` takes Heavy's slots from `Plan::new`, which plans Light beside it: one below 96 GB, three from
        // 96 GB. On 64 GB the app's own cap is `slots_for_memory` (1, settings.rs), the slot engine.log showed live
        // (2026-12-11); with a cap of three, Qwen4 alone would plan three (45.13 + 2 × 3.64 = 52.41 in 53.52).
        let slots = plan.slots_for(working).unwrap_or(0);
        assert_eq!(slots, if ram >= 96 { 3 } else { 1 }, "{ram} GB: slots of {model}");
        // The documents model stays loaded beside it from 18 GB (on 16 GB, 6.0 + 3.8 > 9.2); on 36 GB too since the
        // 32.5 % reserve of 2026-12-05 (26.1 GB; with 34.5 %, 25.3, it did not).
        // 32 GB: beside Gemma 4 12B alone (17.12 + 3.77 in 23.6), since Light no longer fits beside it (2026-12-11).
        // The documents model is planned where it still fits beside the chat levels (3.77 GB); elsewhere it
        // loads when a document comes, on the GPU when it fits, else on the CPU.
        // 16 and 18 GB: Light (10.0) leaves no room for it (3.77) since its real cost (2026-12-11).
        assert_eq!(plan.resident.iter().any(|r| r.role == Role::Embedding), matches!(ram, 32 | 36 | 64 | 96 | 128 | 192), "{ram} GB: {:?}", plan.resident);
        // A working Medium or Heavy fits the budget by its own cost; Light is the working model where none does
        // (plan.rs).
        assert!(working == Role::Light || entry_memory_gb(e, 1) <= b + 1e-9, "{ram} GB: {model}");
    }
    // Medium where it is not the working model: Inkling 2 Mini since 2026-12-05 (Qwen3.8 27B before); on 48 GB
    // it works, at 128K.
    for ram in [16, 48, 64, 96, 128] {
        assert_eq!(title(&catalog_for(ram), Role::Medium), "Inkling 2 Mini", "{ram} GB");
    }
    for ram in [24, 32, 36] {
        assert_eq!(title(&catalog_for(ram), Role::Medium), "Gemma 4 12B", "{ram} GB: the working Medium");
    }
}

/// The background downloads Light, the working model, the documents and images models, and another level
/// only when the plan keeps it loaded: the others download when the person chooses them. On 64 GB the
/// first start brings Gemma 4 E4B (8.1 GB) and Inkling 2 Mini (27.8 GB) where it brought Qwen3.5 4B (5.3)
/// and Gemma 4 26B-A4B (27.3): about 3.3 GB more, not Medium's 27.3 on top.
#[test]
fn the_first_start_downloads_only_the_levels_the_plan_uses() {
    let c = catalog();
    for (ram, levels) in [
        (16, vec![Role::Light]),
        (24, vec![Role::Light, Role::Medium]),
        (32, vec![Role::Light, Role::Medium]),
        (48, vec![Role::Light, Role::Medium]),
        (64, vec![Role::Light, Role::Heavy]),
        (96, vec![Role::Light, Role::Heavy]),
        (128, vec![Role::Light, Role::Heavy]),
    ] {
        let c = catalog_for(ram);
        let b = budget_gb(gib(ram), None);
        let one = MemoryMode::Auto.one_model(b, &c.entries);
        let order = download_order(b, &c.entries, one);
        let chat: Vec<Role> = order.iter().filter_map(|n| c.entries.iter().find(|e| &e.name == n)).map(|e| e.role).filter(|r| r.chat()).collect();
        assert_eq!(chat, levels, "{ram} GB: {order:?}");
    }
    let file_gb = |r: Role| {
        let e = c.entries.iter().find(|e| e.role == r).unwrap();
        (e.hf.as_ref().map_or(0, |f| f.size) + e.draft.as_ref().map_or(0, |f| f.size)) as f64 / 1e9
    };
    let chat_now = file_gb(Role::Light) + file_gb(Role::Heavy);
    // Before: Qwen3.5 4B + head 5.30 GB, Gemma 4 26B-A4B + head 27.32 GB.
    assert!(chat_now - (5.297 + 27.322) < 10.0, "64 GB downloads {chat_now:.1} GB of chat models");
}

/// Settings › Models (founder, 2026-11-29): every catalog model, most capable first, with what it would get on
/// this Mac: quantisation, window, memory, disk and whether Light fits beside it; those that do not fit stay
/// listed, marked as needing a larger Mac. The default is the first that fits as the working model.
#[test]
fn the_choices_for_a_mac_list_every_model_most_capable_first() {
    let c = Catalog::pinned();
    let row = |rows: &[serde_json::Value], title: &str| rows.iter().find(|r| r["title"] == title).cloned().unwrap();
    let at64 = c.choices(Some(budget_gb(gib(64), None)));
    let titles: Vec<&str> = at64.iter().map(|r| r["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Qwen4 35B-A3B", "Inkling 2 Mini", "Qwen3.8 27B", "Qwen3.6 35B-A3B MTP", "Gemma 4 26B-A4B", "Gemma 4 12B", "Gemma 4 E4B"]);
    let q4 = row(&at64, "Qwen4 35B-A3B");
    assert_eq!((q4["fits"].clone(), q4["default"].clone(), q4["window"].clone(), q4["light_beside"].clone(), q4["quant"].clone()),
               (serde_json::json!(true), serde_json::json!(true), serde_json::json!(262_144), serde_json::json!(false), serde_json::json!("Q8_0")), "45.13 + Light's 10.0 > 53.52");
    let ink = row(&at64, "Inkling 2 Mini");
    assert_eq!((ink["fits"].clone(), ink["default"].clone(), ink["window"].clone()), (serde_json::json!(true), serde_json::json!(false), serde_json::json!(262_144)), "a choice");
    assert_eq!(ink["disk_bytes"], 27_820_099_264u64 + 345_910_944, "the model and its picture projector");
    assert_eq!(row(&at64, "Qwen3.6 35B-A3B MTP")["fits"], true, "42.11 <= 53.5 since 2026-12-11 (42.11 + 5 > 46.4 before)");
    assert_eq!(row(&at64, "Qwen3.8 27B")["default"], false);
    assert_eq!(row(&at64, "Gemma 4 E4B")["window"], 32_768);
    let at48 = c.choices(Some(budget_gb(gib(48), None)));
    let g12 = row(&at48, "Gemma 4 12B");
    assert_eq!((g12["fits"].clone(), g12["default"].clone(), g12["light_beside"].clone()), (serde_json::json!(true), serde_json::json!(false), serde_json::json!(true)));
    let ink48 = row(&at48, "Inkling 2 Mini");
    assert_eq!((ink48["fits"].clone(), ink48["default"].clone(), ink48["window"].clone()), (serde_json::json!(true), serde_json::json!(true), serde_json::json!(131_072)), "the working model at 128K");
}

/// Live test 2026-11-29: Qwen3.6 35B-A3B, on disk and Heavy here for weeks, was «Needs a larger Mac» on 64 GB.
/// The rule: a model that fits at a measured window of 64K or more is offered at the largest such window,
/// shown; «needs a larger Mac» only when no window of 64K or more fits. The costs here are made up so that on
/// 64 GB (53.5) only the 64K window fits.
#[test]
fn a_model_is_offered_at_the_largest_measured_window_of_64k_or_more_that_fits() {
    let mut c = Catalog::pinned();
    let row = |rows: &[serde_json::Value], title: &str| rows.iter().find(|r| r["title"] == title).cloned().unwrap();
    let q36 = c.alternatives.iter_mut().find(|e| e.title() == "Qwen3.6 35B-A3B MTP").unwrap();
    q36.costs = vec![(262_144, 56.0, Some(128)), (131_072, 54.0, Some(128)), (65_536, 52.0, Some(128)), (32_768, 50.0, Some(128))];
    q36.memory_gb = Some((56.0, 0.0));
    let at64 = c.choices(Some(budget_gb(gib(64), None)));
    let r = row(&at64, "Qwen3.6 35B-A3B MTP");
    assert_eq!((r["fits"].clone(), r["window"].clone(), r["gb"].clone()), (serde_json::json!(true), serde_json::json!(65_536), serde_json::json!(52.0)));
    // Only a window under 64K fits: a larger Mac.
    let q36 = c.alternatives.iter_mut().find(|e| e.title() == "Qwen3.6 35B-A3B MTP").unwrap();
    q36.costs = vec![(262_144, 56.0, Some(128)), (65_536, 54.0, Some(128)), (32_768, 50.0, Some(128))];
    assert_eq!(row(&c.choices(Some(budget_gb(gib(64), None))), "Qwen3.6 35B-A3B MTP")["fits"], false);
}

/// Qwen4-35B-A3B Q8_0 (2026-12-05, founder: «qwen4 si aggiunge al catalogo già dalla 0.5»): ggml-org's three
/// parts and MTP head at 06c1bf24, the sampling its file declares (temperature 1, top-k 20, top-p 0.95), and
/// llama-server b12977's dry measure with ubatch 128 and its head: 41.38 GB at 256K (36.93 weights, 3.64 cache,
/// 0.80 compute; the per-layer table's 12.06 GB stay on the host), 40.29 at 192K, 39.21 at 128K, 3.64 per more
/// slot. On 64 GB 41.38 and its projector (0.90) fit the 53.5 GB budget of what macOS gives the GPU (2026-12-11).
#[test]
fn qwen4_is_in_the_catalog_with_its_files_sampling_and_measured_cost() {
    let c = Catalog::pinned();
    let q4 = c.entries.iter().find(|e| e.title() == "Qwen4 35B-A3B").expect("Qwen4 is a level");
    assert_eq!((q4.name.as_str(), q4.role), ("qwen3.6:35b-coding", Role::Heavy), "Heavy, under Heavy's name");
    let files: Vec<(&str, u64, &str)> = q4.hf_files().iter().map(|f| (f.file.as_str(), f.size, f.sha256.as_str())).collect();
    assert_eq!(files, [
        ("Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf", 10_948_032, "b03df4acf9c15005f646f0fe5800e08f6612d8e91542037c5efec740752afe97"),
        ("Qwen4-35B-A3B-Q8_0-00002-of-00003.gguf", 42_619_392_576, "3c4409015f3c39342f41797094ba5d0789c4001c8cf5ad0162292f9737146ff7"),
        ("Qwen4-35B-A3B-Q8_0-00003-of-00003.gguf", 6_373_625_248, "1711040e2f336c3772a028c25efd184327278ee07461ae4f2e913da883f15a8d"),
        ("mtp-Qwen4-35B-A3B-Q8_0.gguf", 2_006_806_176, "665a2bdff3350c3fece326cb27c93d181ef1a24eeaf7490cc07b9127714ab0e4"),
        // Its picture projector, same repository and revision (2026-12-11: every chat model reads pictures itself).
        ("mmproj-Qwen4-35B-A3B-Q8_0.gguf", 614_194_208, "a9a7a9f782a7865bf7df063814d0c7914d4c726979c397f9bcad7bd8a79cc491"),
    ]);
    assert!(q4.hf_files().iter().all(|f| f.repo == "ggml-org/Qwen4-35B-A3B-GGUF" && f.revision == "06c1bf24df22f0045948928730f4ac8169a81f30"));
    assert!(q4.mtp && q4.draft.is_some());
    let get = |k: &str| q4.defaults.iter().find(|(n, _)| n == k).map(|(_, v)| *v);
    assert_eq!((get("temperature"), get("top_k"), get("top_p"), get("min_p")), (Some(1.0), Some(20.0), Some(0.95), Some(0.0)));
    // llama-server's dry measure leaves the projector and the MTP head out: each window carries the projector's
    // 0.90 GB (llama.cpp's estimate) and the head's 2.85 (a real load), 2026-12-11.
    let measured = [(262_144, 41.38), (196_608, 40.29), (131_072, 39.21), (98_304, 38.66), (65_536, 38.12)];
    assert_eq!(q4.costs.len(), measured.len(), "only measured windows");
    for ((ctx, gb, ub), (m_ctx, m_gb)) in q4.costs.iter().zip(measured) {
        assert!(*ctx == m_ctx && (gb - (m_gb + 0.90 + 2.85)).abs() < 1e-9 && *ub == Some(128), "{ctx} {gb}");
    }
    assert!(q4.memory_gb.is_some_and(|(one, slot)| (one - (41.38 + 0.90 + 2.85)).abs() < 1e-9 && slot == 3.64), "{:?}", q4.memory_gb);
    let row = |rows: Vec<serde_json::Value>| rows.into_iter().find(|r| r["title"] == "Qwen4 35B-A3B").unwrap();
    assert_eq!(row(c.choices(Some(budget_gb(gib(64), None))))["window"], 262_144, "41.38 + 0.90 + 2.85 <= 53.5");
    assert_eq!(row(c.choices(Some(budget_gb(gib(48), None))))["fits"], false, "39.21 + 0.90 + 2.85 > 36.5 (fixture)");
    assert_eq!(row(c.choices(Some(budget_gb(gib(96), None))))["fits"], true);
    // The three weight files, the head and the projector.
    assert_eq!(row(c.choices(Some(budget_gb(gib(96), None))))["disk_bytes"], 51_624_966_240u64);
}

/// What `/api/tags` reports for the shipped levels (audit 2026-11-29: it said Q4_K_M for all):
/// each level's quantization read from its pinned file, Q8_0 for all three.
#[test]
fn the_shipped_levels_report_q8_0() {
    let c = Catalog::pinned();
    for role in [Role::Light, Role::Medium, Role::Heavy] {
        let e = c.entries.iter().find(|e| e.role == role).unwrap();
        assert_eq!(earendel_engine::facade::quantization(&e.tag), "Q8_0", "{}", e.name);
    }
}

/// Audit 2026-11-29: the router's thinking call ran for any Light. No pinned model is marked to route
/// better when it reasons first: Gemma 4 E4B (Light) routes 65/68 without thinking and 62/68 with it
/// (output/ragionamento-2026-11-29/RAPPORTO.md); Qwen3.5 4B, which gained, is no longer pinned.
#[test]
fn no_pinned_model_is_marked_to_think_before_routing() {
    let c = Catalog::pinned();
    for e in c.entries.iter().chain(c.alternatives.iter()) {
        assert!(!e.router_thinks, "{}", e.title());
    }
}

/// The capacity shown by Settings must agree with what the automatic residency plan actually
/// keeps for work, including budgets near the transition between one and two chat models.
#[test]
fn the_working_resident_matches_settings_from_16_through_128_gib() {
    let base = Catalog::pinned();
    for ram in 16..=128 {
        let budget = budget_gb(gib(ram), None);
        let choices = base.choices(Some(budget));
        let expected = choices.iter().find(|r| r["default"] == true).unwrap();
        let c = catalog_for(ram);
        let plan = Plan::with_mode(budget, &c.entries, MemoryMode::Auto.one_model(budget, &c.entries));
        let working = plan.working_level().unwrap();
        let entry = c.entries.iter().find(|e| e.role == working).unwrap();
        assert_eq!(entry.title(), expected["title"].as_str().unwrap(), "{ram} GiB");
        assert_eq!(entry.ctx as u64, expected["window"].as_u64().unwrap(), "{ram} GiB");
        assert!(plan.resident_gb() <= budget + 1e-9, "{ram} GiB");
    }
}

/// Light's projector, MTP head and host part are counted once (2026-12-11): Gemma 4 E4B 6.0 GB at 32K, its
/// projector 0.72, its head 0.15 (an estimate: its 98.7 MB file × 1.42, the router could not measure it) and its
/// host part 3.13 (measured: a real load took 10.0 GB of wired memory), 10.0.
#[test]
fn lights_projector_and_head_are_counted_once() {
    let c = Catalog::pinned();
    let light = c.entries.iter().find(|e| e.role == Role::Light).unwrap();
    assert!((entry_memory_gb(light, 1) - 10.0).abs() < 1e-9, "{}", entry_memory_gb(light, 1));
    assert!((earendel_engine::catalog::memory_gb(Role::Light, 1) - 10.0).abs() < 1e-9);
    assert!(light.costs.iter().all(|(_, gb, _)| (gb - 10.0).abs() < 1e-9), "{:?}", light.costs);
    assert!(light.host_cost.as_ref().is_some_and(|h| h.measured && (h.gb - 3.13).abs() < 1e-9), "{:?}", light.host_cost);
    assert!(light.head_cost.as_ref().is_some_and(|h| !h.measured && h.source.starts_with("estimate")), "{:?}", light.head_cost);
}

/// Coordinator, 2026-12-11: the projector and the MTP head are per-model data with their source; every model with a
/// separate head counts it, measured where a real load was read, else its estimate, which says so.
#[test]
fn every_separate_head_and_projector_is_counted_with_its_source() {
    let c = Catalog::pinned();
    for e in c.entries.iter().chain(c.alternatives.iter()) {
        assert_eq!(e.draft.is_some(), e.head_cost.is_some(), "{}: a separate head is counted", e.title());
        assert_eq!(e.mmproj.is_some(), e.projector_cost.is_some(), "{}", e.title());
        for p in e.head_cost.iter().chain(e.projector_cost.iter()) {
            assert!(p.gb > 0.0 && p.source.contains("2026-"), "{}: {p:?}", e.title());
        }
    }
    let q4 = c.entries.iter().find(|e| e.title() == "Qwen4 35B-A3B").unwrap();
    assert!(q4.head_cost.as_ref().is_some_and(|h| h.measured && (h.gb - 2.85).abs() < 1e-9));
}
