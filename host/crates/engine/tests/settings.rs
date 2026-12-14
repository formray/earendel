//! Which engine runs the models: `embedded` (the bundled llama.cpp, the default) or `ollama`, only
//! when chosen by name.

mod common;

use common::scratch;
use earendel_engine::settings::{choose, Choice, Settings};

#[test]
fn embedded_unless_ollama_is_chosen_by_name() {
    let dir = scratch("settings");
    let file = dir.join("model-engine.json");
    assert_eq!(choose(&file, None), Choice::Embedded);
    // Live 2026-11-02: «Torna al modello di Arc» left {"roles": {}}; the file without "engine" chose
    // Ollama and the preparation opened the Ollama app.
    std::fs::write(&file, r#"{"roles": {}}"#).unwrap();
    assert_eq!(choose(&file, None), Choice::Embedded);
    std::fs::write(&file, r#"{"engine": "ollama"}"#).unwrap();
    assert_eq!(choose(&file, None), Choice::Ollama);
    // The environment wins (one launch with the other engine, as EARENDEL_HOST does for the host).
    assert_eq!(choose(&file, Some("embedded")), Choice::Embedded);
    std::fs::write(&file, r#"{"engine": "mlx"}"#).unwrap();
    assert_eq!(choose(&file, None), Choice::Embedded);
    std::fs::write(&file, "not json").unwrap();
    assert_eq!(choose(&file, Some("ollama")), Choice::Ollama);
    assert_eq!(choose(&file, None), Choice::Embedded);
}

#[test]
fn settings_carry_slots_margin_and_context_overrides() {
    let dir = scratch("settings2");
    let file = dir.join("model-engine.json");
    std::fs::write(&file, r#"{"engine": "embedded", "models_max": 3, "memory_margin_mib": 4096, "ctx": {"qwen3.8:27b": 32768}, "keep_alive": "10m"}"#).unwrap();
    let s = Settings::read(&file);
    assert_eq!(s.models_max, Some(3));
    assert_eq!(s.memory_margin_mib, Some(4096));
    assert_eq!(s.ctx.get("qwen3.8:27b"), Some(&32768));
    assert_eq!(s.keep_alive.as_deref(), Some("10m"));
    let empty = Settings::read(&dir.join("absent.json"));
    assert_eq!(empty.models_max, None);
}

#[test]
fn kv_cache_type_for_every_chat_model_or_per_model() {
    let dir = scratch("settings3");
    let file = dir.join("model-engine.json");
    std::fs::write(&file, r#"{"kv_cache": "q8_0"}"#).unwrap();
    let s = Settings::read(&file);
    assert_eq!(s.kv_cache_for("qwen3.6:35b-coding", false), Some("q8_0".into()));
    // The embedding model keeps f16 unless it is named: its context is small.
    assert_eq!(s.kv_cache_for("qwen3-embedding:4b", true), None);
    std::fs::write(&file, r#"{"kv_cache": {"*": "q8_0", "qwen3.6:35b-coding": "f16", "qwen3.5:9b": "q3_x"}}"#).unwrap();
    let s = Settings::read(&file);
    assert_eq!(s.kv_cache_for("qwen3.6:35b-coding", false), Some("f16".into()));
    assert_eq!(s.kv_cache_for("qwen3.8:27b", false), Some("q8_0".into()));
    // An unknown type is ignored, never passed to llama-server (which would refuse to load).
    assert_eq!(s.kv_cache_for("qwen3.5:9b", false), Some("q8_0".into()));
    // Unset: q8_0 for chat models, so Heavy and Light fit together at 262144 with the embedding
    // model (34.1 GiB + 8.0 against 49.8 GiB of Metal); "f16" restores llama-server's default.
    let none = Settings::read(&dir.join("absent.json"));
    assert_eq!(none.kv_cache_for("qwen3.5:9b", false), Some("q8_0".into()));
    assert_eq!(none.kv_cache_for("qwen3-embedding:4b", true), None);
}

#[test]
fn defaults_keep_heavy_light_and_embedding_loaded_and_download_what_is_missing() {
    let dir = scratch("settings4");
    let none = Settings::read(&dir.join("absent.json"));
    // The host's memory plan decides what unloads; the router never evicts by count (0 = no limit).
    assert_eq!(none.models_max(), 0);
    assert_eq!(none.memory_reserve_gb, None);
    assert!(none.mlock_light, "Light's weights are kept out of swap unless turned off");
    assert_eq!(none.keep_alive_default(), None, "forever");
    assert!(none.allow_pull, "first start downloads what is missing");
    let file = dir.join("model-engine.json");
    std::fs::write(&file, r#"{"models_max": 2, "keep_alive": "5m", "allow_pull": false, "memory_reserve_gb": 20, "mlock_light": false}"#).unwrap();
    let s = Settings::read(&file);
    assert_eq!(s.models_max(), 2);
    assert_eq!(s.memory_reserve_gb, Some(20.0));
    assert!(!s.mlock_light);
    assert_eq!(s.keep_alive_default(), Some(std::time::Duration::from_secs(300)));
    assert!(!s.allow_pull);
}

#[test]
fn slots_come_from_the_override_and_stay_between_one_and_four() {
    use earendel_engine::catalog::{slots_from, Role};
    assert_eq!(slots_from("heavy=2,light=3", Role::Heavy), Some(2));
    assert_eq!(slots_from("heavy=2, light = 3", Role::Light), Some(3));
    assert_eq!(slots_from("heavy=2", Role::Medium), None);
    assert_eq!(slots_from("heavy=9", Role::Heavy), None);
    assert_eq!(slots_from("heavy=x", Role::Heavy), None);
}

#[test]
fn heavy_gets_the_slots_left_after_light_within_one_budget_for_all_models() {
    use earendel_engine::catalog::{memory_gb, models_budget_gb, slots_for_memory, Role};
    let gib = |n: u64| n << 30;
    // The 64 GB M2 Max (53.5 GB budget since 2026-12-11: the 55.66 GB macOS gives the GPU less the router's 2 GiB):
    // `memory_gb`'s Heavy (the registry Heavy's 38.82 GB, 4.7 per more slot) beside Light (10.0 with its host part,
    // measured 2026-12-11) takes one slot (48.82); two would be 53.52, 0.005 over. Qwen4 35B-A3B's own plan has no
    // Light beside it on 64 GB (default_models.rs).
    let budget = models_budget_gb(gib(64));
    assert!(memory_gb(Role::Light, 1) + memory_gb(Role::Heavy, 1) <= budget && memory_gb(Role::Light, 1) + memory_gb(Role::Heavy, 2) > budget, "{budget}");
    assert_eq!(slots_for_memory(Role::Heavy, gib(64)), 1);
    assert_eq!(slots_for_memory(Role::Heavy, gib(32)), 1);
    // 128 GB: three slots beside Light, and never more.
    assert_eq!(slots_for_memory(Role::Heavy, gib(128)), 3);
    assert!(memory_gb(Role::Light, 1) + memory_gb(Role::Heavy, 3) <= models_budget_gb(gib(128)));
    // The models never get more than macOS gives the GPU less the router's margin; the rest of the RAM stays
    // macOS's and the apps' (the 32.5 % reserve and its 8 GB floor until 2026-12-11).
    use earendel_engine::plan::{known_ceiling_bytes, ROUTER_MARGIN_MIB};
    for n in [16, 32, 64, 128, 192] {
        let ceiling = known_ceiling_bytes(gib(n)) as f64 / 1e9;
        let budget = models_budget_gb(gib(n));
        assert!((budget - (ceiling - f64::from(ROUTER_MARGIN_MIB) * 1_048_576.0 / 1e9)).abs() < 1e-9 && ceiling < gib(n) as f64 / 1e9, "{n} GiB");
    }
    assert_eq!(models_budget_gb(0), 0.0);
    assert_eq!(slots_for_memory(Role::Heavy, 0), 1);
    for role in [Role::Light, Role::Medium] {
        assert_eq!(slots_for_memory(role, gib(128)), 1);
    }
}

#[test]
fn documents_are_embedded_at_a_context_sized_for_the_chats_chunks() {
    use earendel_engine::catalog::{memory_gb, Catalog, Role, EMBEDDING_CTX};
    use earendel_engine::preset::preset_ini;
    // Open WebUI cuts documents into chunks of at most 1000 characters: even at one token per
    // character a chunk fits four times, and the model takes 3.77 GB instead of 18.35 at 40960.
    assert!(EMBEDDING_CTX >= 4 * 1000);
    assert!(memory_gb(Role::Embedding, 1) < 4.0);
    let e = Catalog::pinned().entries.into_iter().find(|e| e.role == Role::Embedding).unwrap();
    assert_eq!(e.ctx, EMBEDDING_CTX);
    let r = earendel_engine::store::Resolved {
        entry: e,
        model: "/m/emb.gguf".into(),
        model_hex: String::new(),
        projector: None,
        params: Default::default(),
        origin: earendel_engine::store::Origin::Own,
        size: 0,
        draft: None,
    };
    let ini = preset_ini(&[r]);
    assert!(ini.contains("ctx-size = 4096\n") && ini.contains("batch-size = 4096\nubatch-size = 4096\n"), "{ini}");
    assert!(ini.contains("n-gpu-layers = 0\n"), "on the CPU: {ini}");
    // final25: on every performance core it starved Heavy while embedding a document.
    assert!(ini.contains("threads = 4\nthreads-batch = 4\n"), "half the threads: {ini}");
}

#[test]
fn heavy_gets_two_slots_only_when_the_memory_macos_has_now_holds_them() {
    use earendel_engine::catalog::{heavy_slots_available, memory_gb, Role, AVAILABLE_MARGIN_GB};
    let two = memory_gb(Role::Heavy, 2) + AVAILABLE_MARGIN_GB;
    // Plenty (Docker closed): two slots, never past the cap the Mac's size allows.
    assert_eq!(heavy_slots_available(2, 50.0, 0.0), 2);
    assert_eq!(heavy_slots_available(3, 80.0, 0.0), 3);
    assert_eq!(heavy_slots_available(2, 80.0, 0.0), 2);
    // At the limit: two slots fit exactly, a little less and helpers wait in turn.
    assert_eq!(heavy_slots_available(2, two, 0.0), 2);
    assert_eq!(heavy_slots_available(2, two - 0.1, 0.0), 1);
    // A kept model still to load (Light) counts before Heavy.
    assert_eq!(heavy_slots_available(2, two, memory_gb(Role::Light, 1)), 1);
    // Scarce (Docker's VM at 22 GB, the apps open): one slot, still 256K, never zero.
    assert_eq!(heavy_slots_available(2, 10.0, 0.0), 1);
    assert_eq!(heavy_slots_available(2, 0.0, 30.0), 1);
}

#[test]
fn available_memory_is_free_inactive_speculative_and_purgeable_pages() {
    use earendel_engine::memory::available_gb_in;
    let text = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                                     4090.\nPages active:                                 606965.\nPages inactive:                               604902.\nPages speculative:                               765.\nPages throttled:                                   0.\nPages wired down:                            2507379.\nPages purgeable:                                2097.\n";
    let gb = available_gb_in(text).unwrap();
    let want = (4090 + 604902 + 765 + 2097) as f64 * 16384.0 / 1e9;
    assert!((gb - want).abs() < 1e-9, "{gb} {want}");
    assert_eq!(available_gb_in("no numbers here"), None);
}

#[test]
fn available_memory_is_macos_own_estimate_when_it_gives_one() {
    use earendel_engine::memory::available_gb_from;
    let vm = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                                   172369.\nPages inactive:                               432927.\nPages speculative:                              1223.\nPages purgeable:                                2034.\n";
    // 2026-11-01 with an rsync's file cache: vm_stat's free + inactive said 10 GB, macOS 25 % (17.2 GB).
    let both = available_gb_from(Some("25\n"), 68_719_476_736, Some(vm)).unwrap();
    assert!((both - 0.25 * 68_719_476_736.0 / 1e9).abs() < 1e-9, "{both}");
    // The larger of the two counts: macOS's level is coarse (one per cent is 0.69 GB).
    let low = available_gb_from(Some("1"), 68_719_476_736, Some(vm)).unwrap();
    assert!(low > 9.9 && low < 10.1, "{low}");
    assert!(available_gb_from(None, 68_719_476_736, Some(vm)).is_some_and(|g| g > 9.9));
    assert!(available_gb_from(Some("x"), 0, None).is_none());
}

/// final26, «Questo Mac»: 8.2 GB «libera» while vm_stat's free + inactive + speculative said 3.9 and
/// swap held 35 993 of 36 864 MiB. With swap almost full macOS cannot move more out of memory, so
/// its level (which counts the file cache, the models' own mapped weights included) is not free:
/// only vm_stat's pages count, for the engine's budget and the page alike.
#[test]
fn available_memory_is_vm_stat_pages_alone_when_swap_is_almost_full() {
    use earendel_engine::memory::{available_gb_with, swap_almost_full, swap_gb_in};
    let swap = swap_gb_in("total = 36864.00M  used = 35993.25M  free = 870.75M  (encrypted)\n").unwrap();
    assert!((swap.0 - 35993.25 * 1048576.0 / 1e9).abs() < 1e-6 && (swap.1 - 36864.0 * 1048576.0 / 1e9).abs() < 1e-6, "{swap:?}");
    assert!(swap_almost_full(Some(swap)));
    assert!(!swap_almost_full(swap_gb_in("total = 4096.00M  used = 1024.00M  free = 3072.00M  (encrypted)")));
    assert!(!swap_almost_full(swap_gb_in("total = 0.00M  used = 0.00M  free = 0.00M  ")), "no swap file yet: nothing to warn about");
    assert_eq!(swap_gb_in("total = 2.00G  used = 1.00G  free = 1.00G"), Some((1073741824.0 / 1e9, 2147483648.0 / 1e9)));
    assert_eq!(swap_gb_in("nothing"), None);
    // 3.9 GB of pages (16 KiB each), macOS's level at 12 % of 64 GiB (8.2 GB).
    let pages = (3.9e9 / 16384.0) as u64;
    let vm = format!("Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                                   {}.\nPages inactive:                               {}.\nPages speculative:                                 0.\nPages purgeable:                                   0.\n", pages / 2, pages - pages / 2);
    let full = available_gb_with(Some("12"), 68_719_476_736, Some(&vm), Some(swap)).unwrap();
    assert!((full - 3.9).abs() < 0.01, "swap almost full: vm_stat's pages, not the level: {full}");
    let roomy = available_gb_with(Some("12"), 68_719_476_736, Some(&vm), Some((1.0, 4.0))).unwrap();
    assert!((roomy - 0.12 * 68_719_476_736.0 / 1e9).abs() < 1e-9, "swap with room: the larger of the two, as before: {roomy}");
    assert!((available_gb_with(Some("12"), 68_719_476_736, None, Some(swap)).unwrap() - 8.25).abs() < 0.01, "no vm_stat: the level is all there is");
}

/// final26, «Questo Mac»: «Libera adesso 48,8 GB» beside «In uso dai modelli 36,4 GB» on a 68.7 GB
/// Mac. macOS had paged the loaded models out, so their mapped files counted as free; the models
/// take that memory back at their next request. What is free beside the loaded models never makes,
/// with them, more than the Mac has.
#[test]
fn free_memory_beside_the_loaded_models_never_exceeds_the_mac() {
    use earendel_engine::memory::free_beside_models;
    let free = free_beside_models(Some(48.8), Some(68.72), 36.4).unwrap();
    assert!((free - 32.32).abs() < 1e-9, "{free}");
    assert_eq!(free_beside_models(Some(3.9), Some(68.72), 36.4), Some(3.9), "a smaller reading stays");
    assert_eq!(free_beside_models(Some(10.0), None, 36.4), Some(10.0), "the Mac's size unknown: the reading");
    assert_eq!(free_beside_models(None, Some(68.72), 36.4), None);
    assert_eq!(free_beside_models(Some(5.0), Some(30.0), 40.0), Some(0.0), "never below zero");
}

/// final27g, only Light loaded: vm_stat free 0.1 GB, active 21.7, inactive 21.6, wired 20.4,
/// compressor 4.0; memory_pressure «free 64 %»; swap 18.5 of 20.5 GB. The pages formula (free +
/// inactive + speculative + purgeable, 22.1 GB) kept Heavy (30.4 GB with the margin) out for good.
/// File-backed pages can be dropped without swap, whatever list they sit on (a good part is Heavy's
/// own GGUF from its previous load): with swap almost full the figure is free + file-backed +
/// purgeable. The loaded models' own weights are subtracted by the engine (facade), not here.
#[test]
fn with_swap_almost_full_file_backed_pages_count_as_reclaimable() {
    use earendel_engine::memory::{available_gb_with, reclaimable_gb_in};
    let page = 16384.0;
    let pages = |gb: f64| (gb * 1e9 / page) as u64;
    let vm = format!(
        "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                                   {}.\nPages active:                                 {}.\nPages inactive:                               {}.\nPages speculative:                              {}.\nPages throttled:                                   0.\nPages wired down:                             {}.\nPages purgeable:                                {}.\nFile-backed pages:                            {}.\nAnonymous pages:                              {}.\nPages occupied by compressor:                 {}.\n",
        pages(0.1), pages(21.7), pages(21.6), pages(0.3), pages(20.4), pages(0.1), pages(37.5), pages(5.8), pages(4.0)
    );
    let reclaimable = reclaimable_gb_in(&vm).unwrap();
    assert!((reclaimable - 37.7).abs() < 0.01, "{reclaimable}");
    let swap = (18.5, 20.5);
    let got = available_gb_with(Some("64"), 68_719_476_736, Some(&vm), Some(swap)).unwrap();
    assert!((got - 37.7).abs() < 0.01, "file-backed pages count with swap almost full: {got}");
    // Without the File-backed line (an older vm_stat), the pages formula stays.
    let old = vm.lines().filter(|l| !l.starts_with("File-backed")).collect::<Vec<_>>().join("\n");
    assert_eq!(reclaimable_gb_in(&old), None);
    let got = available_gb_with(Some("64"), 68_719_476_736, Some(&old), Some(swap)).unwrap();
    assert!((got - 22.1).abs() < 0.01, "{got}");
}

/// The loaded models' mapped weights are file-backed too, but in use: they are not free.
#[test]
fn the_loaded_models_weights_are_not_free_memory() {
    use earendel_engine::memory::beside_loaded_weights;
    assert!((beside_loaded_weights(37.7, 6.55) - 31.15).abs() < 1e-9);
    assert_eq!(beside_loaded_weights(3.0, 6.55), 0.0);
}

/// final27m, Verifica › «Avvia verifica»: «libera adesso 0,0 GB, ne servono 2,1; lo swap è quasi
/// pieno» with Heavy resident and answering, memory_pressure about 65 % free, swap 15.5 of 16.4 GB
/// used and not growing (old swap). The strict reading (file pages less Heavy's weights) said 0,0;
/// macOS's own estimate said 44. A full swap that does not grow is not a stop: macOS still has room
/// by its own count. Swap growing now is, whatever either reading says.
#[test]
fn a_full_but_steady_swap_does_not_stop_a_small_start_and_a_growing_one_does() {
    use earendel_engine::memory::room_for;
    let need = 2.0 * 1024.0 * 1024.0 * 1024.0 / 1e9;
    let swap = Some((15.5, 16.4));
    let steady = room_for(need, Some(0.0), Some(44.6), swap, None);
    assert!(steady.allowed, "{steady:?}");
    assert_eq!(steady.free_gb, Some(44.6), "the larger of the two readings is what is free");
    assert!(steady.swap_almost_full, "still said, never a reason to refuse");
    let growing = room_for(need, Some(0.0), Some(44.6), swap, Some(1.2));
    assert!(!growing.allowed);
    assert_eq!(growing.reason, "lo swap è cresciuto di 1,2 GB nell'ultimo minuto: il Mac sta già spostando memoria su disco");
    let low = room_for(need, Some(1.2), Some(0.8), swap, None);
    assert!(!low.allowed);
    assert_eq!(low.reason, "libera adesso 1,2 GB, ne servono 2,1");
    assert!(room_for(need, None, Some(44.6), swap, None).allowed, "macOS's estimate alone is enough");
    assert!(!room_for(need, None, None, None, None).allowed, "fail closed");
}

/// An install from before 2026-12-11 whose `model-engine.json` still names the images model (its role, its
/// window, its KV type): the file is read as before, the three levels' choices kept, the images role ignored
/// (there is no such level any more), nothing refused.
#[test]
fn a_settings_file_naming_the_old_images_model_still_reads() {
    let dir = scratch("settings-rc18-vision");
    let file = dir.join("model-engine.json");
    let light = dir.join("light.gguf");
    let old = dir.join("qwen3-vl.gguf");
    let body = serde_json::json!({
        "engine": "embedded",
        "memory_reserve_gb": 20.5,
        "ctx": {"qwen3-vl:8b": 32768, "qwen3.6:35b-coding": 262144},
        "kv_cache": {"qwen3-vl:8b": "q8_0"},
        "roles": {"vision": {"gguf": old.to_str().unwrap()}, "light": {"gguf": light.to_str().unwrap()}},
    });
    std::fs::write(&file, body.to_string()).unwrap();
    let s = Settings::read(&file);
    assert_eq!(s.memory_reserve_gb, Some(20.5));
    assert_eq!(s.ctx.get("qwen3.6:35b-coding"), Some(&262144));
    assert_eq!(s.roles.len(), 1, "only the light level's choice: {:?}", s.roles);
    assert_eq!(s.roles[0].1.gguf, light);
}
