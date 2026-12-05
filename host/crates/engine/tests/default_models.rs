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
/// plan. The engine's cost of each model (llama-server's own measure, output/ragionamento-2026-11-29/tiers):
/// Gemma 4 E4B 6.0 GB at 32K, Gemma 4 26B-A4B 32.67 GB at 256K, Inkling 2 Mini 38.82 GB at 256K (+4.7 per
/// more slot). A level is the working model when its cost plus 5 GB fits the budget.
///
/// 32 and 48 GB: Inkling 2 Mini (33.2 GB at 128K), Qwen3.8 27B (32.7 at 128K), Qwen3.6 35B-A3B and Gemma 4
/// 26B-A4B (32.67 at 256K; smaller windows not measured) do not fit with the margin; Gemma 4 12B (16.1 GB at
/// 256K) does. On 48 GB Gemma 4 E4B fits beside it (6.0 + 16.1 + their margins in 33.8).
#[test]
fn the_working_model_and_its_window_per_memory_size() {
    let expected: [(u64, &str, u32, bool, bool); 9] = [
        // (GiB, working model, its window, one model, Light resident beside it)
        (16, "Gemma 4 E4B", 32_768, true, false),
        (18, "Gemma 4 E4B", 32_768, true, false),
        (24, "Gemma 4 E4B", 32_768, true, false),
        (32, "Gemma 4 12B", 262_144, true, false),
        (36, "Gemma 4 12B", 262_144, false, true),
        (48, "Gemma 4 12B", 262_144, false, true),
        // Qwen4 35B-A3B since 2026-12-05 (41.38 GB at 256K + 5 in the 46.4 GB budget of 64 GiB); Inkling 2 Mini before.
        (64, "Qwen4 35B-A3B", 262_144, true, false),
        (96, "Qwen4 35B-A3B", 262_144, false, true),
        (128, "Qwen4 35B-A3B", 262_144, false, true),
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
        // Heavy gets three slots where Gemma 4 E4B fits beside them (6.0 + 41.38 + 2 × 3.64 = 54.7).
        let slots = plan.slots_for(working).unwrap_or(0);
        assert_eq!(slots, if ram >= 96 { 3 } else { 1 }, "{ram} GB: slots of {model}");
        // The documents model stays loaded beside it from 18 GB (on 16 GB, 6.0 + 3.8 > 9.2); on 36 GB too since the
        // 32.5 % reserve of 2026-12-05 (26.1 GB; with 34.5 %, 25.3, it did not).
        assert_eq!(plan.resident.iter().any(|r| r.role == Role::Embedding), ram >= 18, "{ram} GB: {:?}", plan.resident);
        // A working Medium or Heavy fits with the margin every load needs beside the apps; Light is the
        // working model where none does (plan.rs).
        assert!(working == Role::Light || entry_memory_gb(e, 1) + earendel_engine::catalog::AVAILABLE_MARGIN_GB <= b + 1e-9, "{ram} GB: {model}");
    }
    // Medium where it is not the working model: Inkling 2 Mini since 2026-12-05 (Qwen3.8 27B before).
    for ram in [16, 24, 64, 96, 128] {
        assert_eq!(title(&catalog_for(ram), Role::Medium), "Inkling 2 Mini", "{ram} GB");
    }
    for ram in [32, 36, 48] {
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
        (24, vec![Role::Light]),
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
               (serde_json::json!(true), serde_json::json!(true), serde_json::json!(262_144), serde_json::json!(false), serde_json::json!("Q8_0")));
    let ink = row(&at64, "Inkling 2 Mini");
    assert_eq!((ink["fits"].clone(), ink["default"].clone(), ink["window"].clone()), (serde_json::json!(true), serde_json::json!(false), serde_json::json!(262_144)), "a choice");
    assert_eq!(ink["disk_bytes"], 27_820_099_264u64);
    assert_eq!(row(&at64, "Qwen3.6 35B-A3B MTP")["fits"], false, "42.11 + 5 > 46.4: needs a larger Mac");
    assert_eq!(row(&at64, "Qwen3.8 27B")["default"], false);
    assert_eq!(row(&at64, "Gemma 4 E4B")["window"], 32_768);
    let at48 = c.choices(Some(budget_gb(gib(48), None)));
    let g12 = row(&at48, "Gemma 4 12B");
    assert_eq!((g12["fits"].clone(), g12["default"].clone(), g12["light_beside"].clone()), (serde_json::json!(true), serde_json::json!(true), serde_json::json!(true)));
    assert_eq!(row(&at48, "Inkling 2 Mini")["fits"], false);
}

/// Live test 2026-11-29: Qwen3.6 35B-A3B, on disk and Heavy here for weeks, was «Needs a larger Mac» on 64 GB.
/// The rule: a model that fits at a measured window of 64K or more is offered at the largest such window,
/// shown; «needs a larger Mac» only when no window of 64K or more fits. Qwen3.6 has only its 256K measure
/// (42.11 + 5 > 46.4), so with today's data it stays unfit; given a measured smaller cost that fits, it is offered.
#[test]
fn a_model_is_offered_at_the_largest_measured_window_of_64k_or_more_that_fits() {
    let mut c = Catalog::pinned();
    let row = |rows: &[serde_json::Value], title: &str| rows.iter().find(|r| r["title"] == title).cloned().unwrap();
    let q36 = c.alternatives.iter_mut().find(|e| e.title() == "Qwen3.6 35B-A3B MTP").unwrap();
    q36.costs = vec![(262_144, 42.11, Some(128)), (131_072, 41.8, Some(128)), (65_536, 40.8, Some(128)), (32_768, 38.9, Some(128))];
    let at64 = c.choices(Some(budget_gb(gib(64), None)));
    let r = row(&at64, "Qwen3.6 35B-A3B MTP");
    assert_eq!((r["fits"].clone(), r["window"].clone(), r["gb"].clone()), (serde_json::json!(true), serde_json::json!(65_536), serde_json::json!(40.8)));
    // Only a window under 64K fits: a larger Mac.
    let q36 = c.alternatives.iter_mut().find(|e| e.title() == "Qwen3.6 35B-A3B MTP").unwrap();
    q36.costs = vec![(262_144, 42.11, Some(128)), (65_536, 41.8, Some(128)), (32_768, 38.9, Some(128))];
    assert_eq!(row(&c.choices(Some(budget_gb(gib(64), None))), "Qwen3.6 35B-A3B MTP")["fits"], false);
}

/// Qwen4-35B-A3B Q8_0 (2026-12-05, founder: «qwen4 si aggiunge al catalogo già dalla 0.5»): ggml-org's three
/// parts and MTP head at 06c1bf24, the sampling its file declares (temperature 1, top-k 20, top-p 0.95), and
/// llama-server b12977's dry measure with ubatch 128 and its head: 41.38 GB at 256K (36.93 weights, 3.64 cache,
/// 0.80 compute; the per-layer table's 12.06 GB stay on the host), 40.29 at 192K, 39.21 at 128K, 3.64 per more
/// slot. On 64 GB 41.38 + 5 fits the 46.4 GB budget of the 32.5 % reserve (founder, 2026-12-05).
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
    ]);
    assert!(q4.hf_files().iter().all(|f| f.repo == "ggml-org/Qwen4-35B-A3B-GGUF" && f.revision == "06c1bf24df22f0045948928730f4ac8169a81f30"));
    assert!(q4.mtp && q4.draft.is_some());
    let get = |k: &str| q4.defaults.iter().find(|(n, _)| n == k).map(|(_, v)| *v);
    assert_eq!((get("temperature"), get("top_k"), get("top_p"), get("min_p")), (Some(1.0), Some(20.0), Some(0.95), Some(0.0)));
    assert_eq!(q4.costs, vec![(262_144, 41.38, Some(128)), (196_608, 40.29, Some(128)), (131_072, 39.21, Some(128))], "only measured windows");
    assert_eq!(q4.memory_gb, Some((41.38, 3.64)));
    let row = |rows: Vec<serde_json::Value>| rows.into_iter().find(|r| r["title"] == "Qwen4 35B-A3B").unwrap();
    assert_eq!(row(c.choices(Some(budget_gb(gib(64), None))))["window"], 262_144, "41.38 + 5 <= 46.4");
    assert_eq!(row(c.choices(Some(budget_gb(gib(48), None))))["fits"], false, "39.21 + 5 > 34.8");
    assert_eq!(row(c.choices(Some(budget_gb(gib(96), None))))["fits"], true);
    assert_eq!(row(c.choices(Some(budget_gb(gib(96), None))))["disk_bytes"], 51_010_772_032u64);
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
