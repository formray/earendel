//! Model storage: the pinned catalog resolved to GGUF files by digest, from Earendel's own store
//! or read-only from Ollama's, and the router preset built from what was resolved.

mod common;

use common::{digest, scratch, tree_snapshot, write_blob, FakeOllama};
use earendel_engine::catalog::{Catalog, Entry, Role};
use earendel_engine::preset::{preset_ini, router_args, RouterConfig};
use earendel_engine::store::{verify_file, Origin, Store};
use serde_json::json;
use std::fs;

fn entry(name: &str, role: Role, repo: &str, tag: &str, manifest: &str) -> Entry {
    Entry::new(name, role, repo, tag, manifest)
}

#[test]
fn resolves_ollama_v2_and_v1_layouts_by_digest() {
    let dir = scratch("resolve");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let heavy = ollama.model_v2("qwen3.6", "35b-coding", b"GGUF-heavy", Some(b"GGUF-proj"), json!({"draft_num_predict": 2, "temperature": 0.6}));
    let light = ollama.model_v1("qwen3.5", "9b-q4_K_M", b"GGUF-light", None, json!({"temperature": 1}));
    let store = Store::new(dir.join("own"), Some(dir.join("ollama")));
    let catalog = Catalog::new(vec![
        entry("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b-coding-mtp-q4_K_M", &heavy.manifest),
        entry("qwen3.5:9b", Role::Light, "qwen3.5", "9b-q4_K_M", &light.manifest),
    ]);
    let before = tree_snapshot(&dir.join("ollama"));
    let h = store.resolve(catalog.find("qwen3.6:35b-coding").unwrap()).unwrap();
    assert_eq!(h.model, heavy.model_path);
    assert_eq!(h.projector.as_ref(), Some(&heavy.projector_path.clone().unwrap()));
    assert_eq!(h.params["draft_num_predict"], 2);
    assert_eq!(h.origin, Origin::Ollama);
    let l = store.resolve(catalog.find("qwen3.5:9b").unwrap()).unwrap();
    assert_eq!(l.model, light.model_path);
    assert!(l.projector.is_none());
    // The source name used by prepare_models maps to the same entry.
    assert_eq!(catalog.find("qwen3.5:9b-q4_K_M").unwrap().name, "qwen3.5:9b");
    // Read-only: nothing in Ollama's folder changed.
    assert_eq!(before, tree_snapshot(&dir.join("ollama")));
}

#[test]
fn a_tag_with_other_content_or_a_short_blob_is_missing() {
    let dir = scratch("mismatch");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let local = ollama.model_v2("qwen3-vl", "8b", b"GGUF-combined", None, json!({}));
    let store = Store::new(dir.join("own"), Some(dir.join("ollama")));
    // The pinned manifest is another one (the registry's, with a projector): same name, other digest.
    let pinned = entry("qwen3-vl:8b", Role::Vision, "qwen3-vl", "8b", &"ab".repeat(32));
    assert!(store.resolve(&pinned).is_err());
    // The right digest but a truncated model blob is not reused either.
    fs::write(&local.model_path, b"GGUF").unwrap();
    let same = entry("qwen3-vl:8b", Role::Vision, "qwen3-vl", "8b", &local.manifest);
    let err = store.resolve(&same).unwrap_err();
    assert!(err.contains("size"), "{err}");
}

#[test]
fn vision_requires_a_projector() {
    let dir = scratch("projector");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let m = ollama.model_v2("qwen3-vl", "8b", b"GGUF-text-only", None, json!({}));
    let store = Store::new(dir.join("own"), Some(dir.join("ollama")));
    let err = store.resolve(&entry("qwen3-vl:8b", Role::Vision, "qwen3-vl", "8b", &m.manifest)).unwrap_err();
    assert!(err.contains("projector"), "{err}");
}

#[test]
fn own_store_wins_and_aliases_never_delete_files() {
    let dir = scratch("own");
    let own = FakeOllama::own_store(&dir.join("own"));
    let m = own.model_own("qwen3.5", "9b-q4_K_M", b"GGUF-own", None, json!({}));
    let store = Store::new(dir.join("own"), Some(dir.join("missing-ollama")));
    let catalog = Catalog::new(vec![entry("qwen3.5:9b", Role::Light, "qwen3.5", "9b-q4_K_M", &m.manifest)]);
    let r = store.resolve(catalog.find("qwen3.5:9b").unwrap()).unwrap();
    assert_eq!(r.origin, Origin::Own);
    store.copy("qwen3.5:9b", "arc-light:latest", &catalog).unwrap();
    assert_eq!(store.canonical("arc-light:latest", &catalog).unwrap().name, "qwen3.5:9b");
    store.delete("arc-light:latest", &catalog).unwrap();
    assert!(store.canonical("arc-light:latest", &catalog).is_none());
    // A catalog name is refused: the engine never deletes model files.
    assert!(store.delete("qwen3.5:9b", &catalog).is_err());
    assert!(m.model_path.exists());
    // Deleting the source name after `copy` (what prepare_models does) succeeds and keeps the files.
    store.delete("qwen3.5:9b-q4_K_M", &catalog).unwrap();
    assert!(m.model_path.exists());
    assert!(store.canonical("qwen3.5:9b", &catalog).is_some());
}

#[test]
fn verify_file_checks_the_whole_content() {
    let dir = scratch("verify");
    let (path, hex) = write_blob(&dir, b"some weights");
    assert!(verify_file(&path, &hex).unwrap());
    fs::write(&path, b"some weightz").unwrap();
    assert!(!verify_file(&path, &hex).unwrap());
    assert_eq!(digest(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

#[test]
fn preset_serves_every_role_at_its_context_with_mtp_for_heavy() {
    let dir = scratch("preset");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let heavy = ollama.model_v2("qwen3.6", "35b-coding", b"H", Some(b"HP"), json!({"draft_num_predict": 2}));
    let medium = ollama.model_v2("qwen3.8", "27b", b"M", Some(b"MP"), json!({}));
    let vision = ollama.model_v2("qwen3-vl", "8b", b"V", Some(b"VP"), json!({}));
    let emb = ollama.model_v2("qwen3-embedding", "4b", b"E", None, json!({}));
    let store = Store::new(dir.join("own"), Some(dir.join("ollama")));
    let catalog = Catalog::new(vec![
        entry("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "x", &heavy.manifest),
        entry("qwen3.8:27b", Role::Medium, "qwen3.8", "y", &medium.manifest),
        entry("qwen3-vl:8b", Role::Vision, "qwen3-vl", "8b", &vision.manifest),
        entry("qwen3-embedding:4b", Role::Embedding, "qwen3-embedding", "4b", &emb.manifest),
    ]);
    let resolved: Vec<_> = catalog.entries.iter().map(|e| store.resolve(e).unwrap()).collect();
    let ini = preset_ini(&resolved);
    let section = |name: &str| -> String {
        let start = ini.find(&format!("[{name}]")).unwrap_or_else(|| panic!("no section {name}:\n{ini}"));
        let rest = &ini[start + 1..];
        rest[..rest.find("\n[").unwrap_or(rest.len())].to_string()
    };
    assert!(ini.starts_with("version = 1\n"), "{ini}");
    let global = section("*");
    for line in ["jinja = true", "reasoning-format = deepseek", "flash-attn = auto", "parallel = 1", "load-on-startup = false"] {
        assert!(global.contains(line), "global lacks {line}:\n{global}");
    }
    let h = section("qwen3.6-35b-coding");
    assert!(h.contains(&format!("model = {}", heavy.model_path.display())));
    assert!(h.contains(&format!("mmproj = {}", heavy.projector_path.as_ref().unwrap().display())));
    assert!(h.contains("ctx-size = 262144"));
    assert!(h.contains("spec-type = draft-mtp"));
    assert!(h.contains("spec-draft-n-max = 2"), "draft depth from the model's params:\n{h}");
    let m = section("qwen3.8-27b");
    assert!(m.contains("ctx-size = 262144"));
    assert!(!m.contains("spec-type"), "Medium has no draft setting in its Modelfile today");
    let v = section("qwen3-vl-8b");
    assert!(v.contains("ctx-size = 262144"), "{v}");
    assert!(!h.contains("cache-type"), "f16 unless a KV type is set:\n{h}");
    let e = section("qwen3-embedding-4b");
    assert!(e.contains("embeddings = true"));
    assert!(!e.contains("jinja"));
    let args = router_args(&RouterConfig { port: 47399, preset: dir.join("p.ini"), models_max: 2, memory_margin_mib: 2048, slot_save_path: Some(dir.join("slots")) });
    let joined = args.join(" ");
    assert!(joined.contains("--host 127.0.0.1 --port 47399"));
    assert!(joined.contains("--models-max 2"));
    assert!(joined.contains("--models-memory-margin 2048"));
    assert!(joined.contains("--offline"));
    assert!(joined.contains("--no-webui"));
    assert!(!joined.contains("--model "), "router mode starts without a model");
    assert!(joined.contains(&format!("--slot-save-path {}/", dir.join("slots").display())), "chats' slots are saved: {joined}");
}

#[test]
fn pinned_catalog_has_the_four_roles_and_embedding() {
    let c = Catalog::pinned();
    for (name, role) in [("qwen3.5:9b", Role::Light), ("qwen3.8:27b", Role::Medium), ("qwen3.6:35b-coding", Role::Heavy), ("qwen3-vl:8b", Role::Vision), ("qwen3-embedding:4b", Role::Embedding)] {
        let e = c.find(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(e.role, role);
        assert_eq!(e.manifest_digest.len(), 64);
    }
    assert_eq!(c.find("qwen3.6:35b-a3b-coding-mtp-q4_K_M").unwrap().name, "qwen3.6:35b-coding", "the old Q4 source is still Heavy");
    assert_eq!(c.find("qwen3.6:35b-a3b-mtp-q8_0").unwrap().name, "qwen3.6:35b-coding");
    assert_eq!(c.find("qwen3.8:27b-q4_K_M").unwrap().title(), "Inkling 2 Mini", "the old Medium source is still Medium, Inkling since 2026-12-05");
    assert_eq!(c.find("qwen3.6:35b-coding").unwrap().ctx, 262144);
    // llama.cpp rewrites the tag after a colon in preset names (`:9b` → `:9B`): ids have none.
    assert_eq!(c.find("qwen3.6:35b-coding").unwrap().router_id(), "qwen3.6-35b-coding");
}

/// final28l: Heavy's llama-server held 7.6 GiB of `Malloc Large` (6.5 swapped, `vmmap --summary`)
/// beside the 25.35 GB the plan counts: llama-server b11960's RAM prompt cache (`--cache-ram`,
/// 8192 MiB by default) and 32 context checkpoints per slot (62.8 MiB each for Heavy). The engine
/// keeps chats on disk itself (slots.rs), so the RAM copy is off and the checkpoints are few.
#[test]
fn preset_turns_off_llama_server_s_ram_prompt_cache_and_bounds_the_checkpoints() {
    let dir = scratch("preset-host-memory");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let heavy = ollama.model_v2("qwen3.6", "35b-coding", b"H", Some(b"HP"), json!({}));
    let store = Store::new(dir.join("own"), Some(dir.join("ollama")));
    let ini = preset_ini(&[store.resolve(&entry("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "x", &heavy.manifest)).unwrap()]);
    let global = &ini[ini.find("[*]").unwrap()..ini.find("\n[qwen").unwrap()];
    assert!(global.contains("cache-ram = 0\n"), "the RAM prompt cache is off for every model:\n{global}");
    assert!(global.contains("ctx-checkpoints = 8\n"), "at most 8 checkpoints per slot:\n{global}");
}

#[test]
fn preset_sets_the_kv_cache_type_per_model() {
    let dir = scratch("preset-kv");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let light = ollama.model_v2("qwen3.5", "9b", b"L", None, json!({}));
    let store = Store::new(dir.join("own"), Some(dir.join("ollama")));
    let mut e = entry("qwen3.5:9b", Role::Light, "qwen3.5", "9b", &light.manifest);
    e.kv_cache = Some("q8_0".into());
    let ini = preset_ini(&[store.resolve(&e).unwrap()]);
    assert!(ini.contains("cache-type-k = q8_0\ncache-type-v = q8_0\n"), "{ini}");
}

/// A level's own file may need a smaller ubatch to keep its context (role_files::check_measured):
/// only its section says so; the others keep the global 512.
#[test]
fn preset_sets_a_model_s_own_ubatch_only_where_it_has_one() {
    let dir = scratch("preset-ubatch");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let light = ollama.model_v2("qwen3.5", "9b", b"L", None, json!({}));
    let heavy = ollama.model_v2("qwen3.6", "35b", b"H", None, json!({}));
    let store = Store::new(dir.join("own"), Some(dir.join("ollama")));
    let l = entry("qwen3.5:9b", Role::Light, "qwen3.5", "9b", &light.manifest);
    let mut h = entry("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b", &heavy.manifest);
    h.ubatch = Some(128);
    let ini = preset_ini(&[store.resolve(&l).unwrap(), store.resolve(&h).unwrap()]);
    let (light_part, heavy_part) = ini.split_at(ini.find("[qwen3.6").unwrap());
    assert!(heavy_part.contains("ubatch-size = 128\n"), "{ini}");
    assert_eq!(light_part.matches("ubatch-size").count(), 1, "only the global 512 before Heavy:\n{ini}");
}

#[test]
fn preset_gives_every_qwen_vl_projector_at_least_1024_image_tokens() {
    // llama.cpp b11960 (tools/mtmd/clip.cpp) warns that Qwen-VL projectors need at least 1024
    // image tokens; below that small text in a picture comes out invented.
    let dir = scratch("preset-image-tokens");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let vision = ollama.model_v2("qwen3-vl", "8b", b"V", Some(b"VP"), json!({}));
    let heavy = ollama.model_v2("qwen3.6", "35b-coding", b"H", Some(b"HP"), json!({}));
    let text_only = ollama.model_v2("qwen3.5", "9b", b"L", None, json!({}));
    let store = Store::new(dir.join("own"), Some(dir.join("ollama")));
    let resolved: Vec<_> = [
        entry("qwen3-vl:8b", Role::Vision, "qwen3-vl", "8b", &vision.manifest),
        entry("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "x", &heavy.manifest),
        entry("qwen3.5:9b", Role::Light, "qwen3.5", "9b", &text_only.manifest),
    ]
    .iter()
    .map(|e| store.resolve(e).unwrap())
    .collect();
    let ini = preset_ini(&resolved);
    let section = |name: &str| {
        let rest = &ini[ini.find(&format!("[{name}]")).unwrap() + 1..];
        rest[..rest.find("\n[").unwrap_or(rest.len())].to_string()
    };
    for name in ["qwen3-vl-8b", "qwen3.6-35b-coding"] {
        assert!(section(name).contains("\nimage-min-tokens = 1024\n"), "{name}:\n{ini}");
    }
    assert!(!section("qwen3.5-9b").contains("image-min-tokens"), "no projector, no image setting:\n{ini}");
}

#[test]
fn models_folder_is_earendels_own_unless_configured() {
    use earendel_engine::settings::Settings;
    let dir = scratch("store-paths");
    let support = dir.join("support");
    let none = |_: &str| None;
    // Default: Earendel's folder only; Ollama's store is not read.
    let s = Store::for_settings(&Settings::default(), &support, &none);
    assert_eq!(s.own, support.join("models"));
    assert_eq!(s.ollama, None);
    // model-engine.json: another folder (an empty one for a first-start test), and Ollama's
    // store reused read-only only when asked.
    let file = dir.join("model-engine.json");
    fs::write(&file, format!(r#"{{"models_dir": "{}", "ollama_models": "{}"}}"#, dir.join("empty").display(), dir.join("ollama").display())).unwrap();
    let s = Store::for_settings(&Settings::read(&file), &support, &none);
    assert_eq!(s.own, dir.join("empty"));
    assert_eq!(s.ollama, Some(dir.join("ollama")));
    fs::write(&file, r#"{"ollama_models": true}"#).unwrap();
    let home = |k: &str| (k == "HOME").then(|| "/Users/x".to_string());
    assert_eq!(Store::for_settings(&Settings::read(&file), &support, &home).ollama, Some(std::path::PathBuf::from("/Users/x/.ollama/models")));
    // The environment wins for one launch.
    let env = |k: &str| match k {
        "EARENDEL_MODELS_DIR" => Some("/tmp/m".to_string()),
        "OLLAMA_MODELS" => Some("/tmp/o".to_string()),
        _ => None,
    };
    let s = Store::for_settings(&Settings::default(), &support, &env);
    assert_eq!((s.own, s.ollama), (std::path::PathBuf::from("/tmp/m"), Some(std::path::PathBuf::from("/tmp/o"))));
}

/// A model with more than one slot (builder subagents working at the same time): llama-server
/// splits `ctx-size` across its slots, so the section asks for every slot's full 256K.
#[test]
fn a_model_with_two_slots_asks_for_256k_per_slot() {
    let dir = scratch("preset-slots");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let heavy = ollama.model_v2("qwen3.6", "35b-coding", b"H", Some(b"HP"), json!({}));
    let light = ollama.model_v2("qwen3.5", "9b", b"L", Some(b"LP"), json!({}));
    let store = Store::new(dir.join("own"), Some(dir.join("ollama")));
    let mut two = entry("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "x", &heavy.manifest);
    two.slots = 2;
    let one = entry("qwen3.5:9b", Role::Light, "qwen3.5", "y", &light.manifest);
    let ini = preset_ini(&[store.resolve(&two).unwrap(), store.resolve(&one).unwrap()]);
    let h = &ini[ini.find("[qwen3.6-35b-coding]").unwrap()..ini.find("[qwen3.5-9b]").unwrap()];
    assert!(h.contains("parallel = 2") && h.contains("ctx-size = 524288"), "{h}");
    let l = &ini[ini.find("[qwen3.5-9b]").unwrap()..];
    assert!(!l.contains("parallel =") && l.contains("ctx-size = 262144"), "one slot: the global parallel = 1 holds:\n{l}");
}

/// 2026-11-25: Light and Medium are Hugging Face GGUFs with a separate MTP head, kept where the offers'
/// downloads keep them (`<models>/offers/<repo>/`), each counted once its size and SHA-256 marker match;
/// the preset gives the head to llama-server (`spec-draft-model`) with MTP decoding.
#[test]
fn a_hugging_face_level_resolves_with_its_mtp_head_and_the_preset_uses_it() {
    let dir = scratch("hf-level");
    let c = Catalog::pinned();
    let light = c.find("qwen3.5:9b").unwrap().clone();
    assert_eq!((light.title(), light.mtp), ("Gemma 4 E4B".to_string(), true));
    let h = light.hf.clone().unwrap();
    let d = light.draft.clone().unwrap();
    let store = Store::new(dir.join("models"), None);
    assert!(store.resolve(&light).unwrap_err().contains("not on this Mac"));
    // Small stand-ins with the pinned sizes' place taken by a test entry of their own sizes.
    let mut e = light.clone();
    let model = earendel_engine::catalog::HfFile::new(&h.repo, &h.revision, &h.file, 5, "aa".repeat(32).as_str());
    let head = earendel_engine::catalog::HfFile::new(&d.repo, &d.revision, &d.file, 3, "bb".repeat(32).as_str());
    for (f, bytes) in [(&model, b"model".as_slice()), (&head, b"mtp".as_slice())] {
        let p = f.path(&dir.join("models"));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
    }
    e.hf = Some(model.clone());
    e.draft = Some(head.clone());
    assert!(store.resolve(&e).is_err(), "no SHA-256 marker yet: not counted");
    for f in [&model, &head] {
        std::fs::write(f.path(&dir.join("models")).with_extension("gguf.sha256"), &f.sha256).unwrap();
    }
    let r = store.resolve(&e).unwrap();
    assert_eq!(r.draft.as_deref(), Some(head.path(&dir.join("models")).as_path()));
    let ini = preset_ini(&[r]);
    assert!(ini.contains(&format!("spec-draft-model = {}", head.path(&dir.join("models")).display())), "{ini}");
    assert!(ini.contains("spec-type = draft-mtp"), "{ini}");
    // Light is served at 32K (2026-11-25), where it was measured.
    assert!(ini.contains("ctx-size = 32768\n") && !ini.contains("ctx-size = 262144"), "{ini}");
    assert_eq!(model.url("https://huggingface.co"), format!("https://huggingface.co/ggml-org/gemma-4-E4B-it-GGUF/resolve/{}/gemma-4-E4B-it-Q8_0.gguf", h.revision));
}

/// The Q8_0 levels load at the ubatch their memory was measured at (128 for Medium and Heavy, the
/// preset's 512 for Light: Gemma 4 E4B's 6.0 GB at 32K), and a Hugging Face level carries the producer's
/// sampling, as a registry model's Modelfile does.
#[test]
fn the_q8_levels_load_at_their_measured_ubatch_with_the_producers_sampling() {
    let c = Catalog::pinned();
    // Heavy Qwen4 35B-A3B (41.38 GB) and Medium Inkling 2 Mini (38.82) at 128; Light Gemma 4 E4B (6.0) and
    // Qwen3.8 27B (38.0, an alternative since 2026-12-05) were measured at the preset's 512.
    assert_eq!(c.find("qwen3.6:35b-coding").unwrap().ubatch, Some(128));
    assert_eq!(c.find("qwen3.8:27b").unwrap().ubatch, Some(128));
    assert_eq!(c.find("qwen3.5:9b").unwrap().ubatch, None);
    assert_eq!(c.alternatives.iter().find(|e| e.title() == "Qwen3.8 27B").unwrap().ubatch, None);
    let gemma = c.alternatives.iter().find(|e| e.title() == "Gemma 4 26B-A4B").unwrap();
    assert_eq!(gemma.ubatch, Some(128));
    assert!(gemma.defaults.contains(&("temperature".to_string(), 1.0)) && gemma.defaults.contains(&("top_k".to_string(), 64.0)));
    let q38 = c.alternatives.iter().find(|e| e.title() == "Qwen3.8 27B").unwrap();
    assert!(q38.defaults.contains(&("temperature".to_string(), 0.6)) && q38.defaults.contains(&("top_k".to_string(), 20.0)));
    let light = c.find("qwen3.5:9b").unwrap();
    assert!(light.defaults.contains(&("temperature".to_string(), 1.0)) && light.defaults.contains(&("top_k".to_string(), 64.0)));
    let medium = c.find("qwen3.8:27b").unwrap();
    assert!(medium.defaults.contains(&("temperature".to_string(), 1.0)) && medium.defaults.contains(&("top_p".to_string(), 1.0)), "Inkling 2 Mini");
    let heavy = c.find("qwen3.6:35b-coding").unwrap();
    assert!(heavy.defaults.contains(&("temperature".to_string(), 1.0)) && heavy.defaults.contains(&("top_k".to_string(), 20.0))
        && heavy.defaults.contains(&("top_p".to_string(), 0.95)), "Qwen4 35B-A3B");
    // The setup's pull of Heavy's old registry source reaches Heavy (prepare_models `source`).
    assert_eq!(c.find("qwen3.6:35b-a3b-mtp-q8_0").map(|e| e.name.as_str()), Some("qwen3.6:35b-coding"));
    // A marker written with the file name after the hash still counts.
    let dir = scratch("hf-marker");
    let f = earendel_engine::catalog::HfFile::new("o/r", "c", "m.gguf", 2, &"ab".repeat(32));
    let p = f.path(&dir);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, b"xy").unwrap();
    std::fs::write(p.with_extension("gguf.sha256"), format!("{}  m.gguf  https://x\n", "ab".repeat(32))).unwrap();
    assert!(f.present(&dir).is_some());
}

/// 2026-12-04: a model published as a split GGUF (`<name>-00001-of-00003.gguf`, …; ggml-org's Qwen4-35B-A3B
/// Q8_0) is one level: every part pinned by its own SHA-256 and kept beside the others, so llama.cpp, given
/// the first part, loads the rest. It counts only when every part is present and marked; its size is all of them.
#[test]
fn a_split_gguf_level_resolves_only_with_every_part_and_loads_from_the_first() {
    use earendel_engine::catalog::HfFile;
    let dir = scratch("hf-split");
    let models = dir.join("models");
    let parts = HfFile::parts("org/split-GGUF", &"1".repeat(40), &[
        ("m-00001-of-00003.gguf", 2, &"a1".repeat(32)),
        ("m-00002-of-00003.gguf", 3, &"a2".repeat(32)),
        ("m-00003-of-00003.gguf", 4, &"a3".repeat(32)),
    ]);
    assert_eq!(parts.iter().map(|p| p.file.as_str()).collect::<Vec<_>>(), ["m-00001-of-00003.gguf", "m-00002-of-00003.gguf", "m-00003-of-00003.gguf"]);
    let head = HfFile::new("org/split-GGUF", &"1".repeat(40), "mtp-m.gguf", 1, &"b1".repeat(32));
    let e = Entry::hugging_face_split("qwen3.6:35b-coding", Role::Heavy, "Split", parts.clone(), Some(head.clone()));
    assert_eq!(e.hf.as_ref().map(|f| f.file.as_str()), Some("m-00001-of-00003.gguf"));
    assert_eq!(e.hf_files().iter().map(|f| f.file.as_str()).collect::<Vec<_>>(),
               ["m-00001-of-00003.gguf", "m-00002-of-00003.gguf", "m-00003-of-00003.gguf", "mtp-m.gguf"]);
    let store = Store::new(models.clone(), None);
    let write = |f: &HfFile, marked: bool| {
        let p = f.path(&models);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, vec![b'x'; f.size as usize]).unwrap();
        if marked {
            std::fs::write(p.with_extension("gguf.sha256"), &f.sha256).unwrap();
        }
    };
    write(&parts[0], true);
    write(&parts[1], true);
    write(&head, true);
    let err = store.resolve(&e).unwrap_err();
    assert!(err.contains("m-00003-of-00003.gguf"), "a missing part is named: {err}");
    write(&parts[2], false);
    assert!(store.resolve(&e).is_err(), "a part without its marker does not count");
    write(&parts[2], true);
    let r = store.resolve(&e).unwrap();
    assert_eq!(r.model, parts[0].path(&models), "llama.cpp is given the first part");
    assert!(parts.iter().all(|p| p.path(&models).parent() == r.model.parent()), "every part beside the first");
    assert_eq!(r.size, 2 + 3 + 4 + 1);
    assert_eq!(r.draft.as_deref(), Some(head.path(&models).as_path()));
}
