//! «Usa per Light/Medium/Heavy» (role_files.rs): a GGUF file takes a level's place, checked and
//! measured from the file itself, saved in model-engine.json, applied to the level's entry and
//! resolved by the store; one that is not GGUF or does not fit is refused. Small synthetic GGUF
//! files only: no model is downloaded or loaded.

use earendel_engine::catalog::{entry_memory_gb, Catalog, Role};
use earendel_engine::role_files::{self, RoleFile};
use earendel_engine::store::{Origin, Store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("role-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A GGUF v3 with no tensors and these metadata (u32 numbers and strings), then `pad` bytes.
fn gguf(path: &Path, meta: &[(&str, Value)], pad: usize) {
    gguf_tensors(path, meta, &[], pad)
}

/// [`gguf`] with these tensors listed in the header (one dimension of 1, type F32): what tells a
/// separate MTP head (only the last block) from a model.
fn gguf_tensors(path: &Path, meta: &[(&str, Value)], tensors: &[&str], pad: usize) {
    let mut b = b"GGUF".to_vec();
    b.extend(3u32.to_le_bytes());
    b.extend((tensors.len() as u64).to_le_bytes());
    b.extend((meta.len() as u64).to_le_bytes());
    for (k, v) in meta {
        b.extend((k.len() as u64).to_le_bytes());
        b.extend(k.as_bytes());
        match v {
            Value::String(s) => {
                b.extend(8u32.to_le_bytes());
                b.extend((s.len() as u64).to_le_bytes());
                b.extend(s.as_bytes());
            }
            Value::Number(n) => {
                b.extend(4u32.to_le_bytes());
                b.extend((n.as_u64().unwrap() as u32).to_le_bytes());
            }
            _ => unreachable!(),
        }
    }
    for (i, name) in tensors.iter().enumerate() {
        b.extend((name.len() as u64).to_le_bytes());
        b.extend(name.as_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend(1u64.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend((i as u64 * 32).to_le_bytes());
    }
    b.extend(vec![0u8; pad]);
    std::fs::write(path, b).unwrap();
}

fn model(path: &Path, ctx: u64) {
    gguf(path, &[("general.architecture", json!("llama")), ("llama.context_length", json!(ctx)), ("llama.block_count", json!(32)),
                 ("llama.attention.head_count_kv", json!(8)), ("llama.attention.key_length", json!(128))], 4096);
}

#[test]
fn a_gguf_is_checked_measured_and_given_to_its_level() {
    let dir = scratch("check");
    let file = RoleFile { gguf: dir.join("m.gguf"), mmproj: None, mtp: false, draft: None };
    model(&file.gguf, 131_072);
    let checked = role_files::check(&file, "q8_0", 1, 262_144).unwrap();
    assert_eq!((checked.architecture.as_str(), checked.ctx), ("llama", 131_072), "its own context, at most Earendel's");
    // 32 layers × 8 heads × (128+128) × 2 bytes / 2 × 131072 tokens × 34/32 (q8_0).
    let kv = 32.0 * 8.0 * 256.0 * 131_072.0 * 34.0 / 32.0 / 1e9;
    assert!((checked.gb_per_slot - kv).abs() < 1e-6 && (checked.gb - (checked.bytes as f64 / 1e9 + kv + role_files::BUFFERS_GB)).abs() < 1e-6, "{checked:?}");

    let mut catalog = Catalog::pinned();
    let heavy = catalog.entries.iter_mut().find(|e| e.role == Role::Heavy).unwrap();
    role_files::apply(heavy, &file, &checked);
    assert!(!heavy.mtp && heavy.mmproj.is_none() && heavy.ctx == 131_072, "the file brings its own projector or none");
    assert!((entry_memory_gb(heavy, 2) - (checked.gb + checked.gb_per_slot)).abs() < 1e-9, "memory from the file, per slot");
    let resolved = Store::new(dir.join("own"), None).resolve(heavy).unwrap();
    assert_eq!((resolved.model, resolved.origin, resolved.size), (file.gguf.clone(), Origin::File, std::fs::metadata(&file.gguf).unwrap().len()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_is_not_gguf_or_too_big_is_refused() {
    let dir = scratch("refuse");
    std::fs::write(dir.join("x.gguf"), b"not a model").unwrap();
    let not = RoleFile { gguf: dir.join("x.gguf"), mmproj: None, mtp: false, draft: None };
    assert!(role_files::check(&not, "q8_0", 1, 262_144).unwrap_err().contains("GGUF"));
    let real = RoleFile { gguf: dir.join("m.gguf"), mmproj: Some(dir.join("p.gguf")), mtp: false, draft: None };
    model(&real.gguf, 262_144);
    gguf(real.mmproj.as_ref().unwrap(), &[("general.architecture", json!("llama"))], 0);
    assert!(role_files::check(&real, "q8_0", 1, 262_144).unwrap_err().contains("proiettore"), "a projector must be one");
    // 64 GiB: 53.5 GB for the models (what macOS gives the GPU, 55.66, less the router's 2 GiB; 2026-12-11);
    // Heavy beside Light (Gemma 4 E4B at 32K, 6.0, its picture projector 0.72, its head 0.15 and its host part 3.13,
    // 10.0 in a real load) has about 43.52.
    assert!(role_files::fits(Role::Heavy, 43.5, 64 << 30) && !role_files::fits(Role::Heavy, 43.6, 64 << 30));
    assert!(role_files::fits(Role::Light, 40.0, 64 << 30), "Light has the whole budget");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_choice_is_saved_beside_the_engines_other_settings_and_read_back() {
    let dir = scratch("save");
    let settings = dir.join("model-engine.json");
    std::fs::write(&settings, r#"{"engine": "embedded", "kv_cache": "q8_0"}"#).unwrap();
    let file = RoleFile { gguf: dir.join("m.gguf"), mmproj: None, mtp: false, draft: None };
    role_files::save(&settings, Role::Medium, Some(&file)).unwrap();
    let saved: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert_eq!((saved["engine"].clone(), saved["roles"]["medium"]["gguf"].clone()), (json!("embedded"), json!(file.gguf)));
    let read = earendel_engine::settings::Settings::read(&settings);
    assert_eq!(read.roles, vec![(Role::Medium, file.clone())]);
    role_files::save(&settings, Role::Medium, None).unwrap();
    assert!(earendel_engine::settings::Settings::read(&settings).roles.is_empty(), "back to Arc's own model");
    // «Torna al modello di Arc» keeps the other keys: the engine chosen stays the one chosen.
    let saved: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert_eq!((saved["engine"].clone(), saved["kv_cache"].clone()), (json!("embedded"), json!("q8_0")));
    // Without a file it writes no engine, so the bundled engine stays the choice.
    let fresh = dir.join("fresh.json");
    role_files::save(&fresh, Role::Heavy, None).unwrap();
    assert_eq!(earendel_engine::settings::choose(&fresh, None), earendel_engine::settings::Choice::Embedded);
    // A relative path or a non-GGUF name is never read as a choice.
    assert!(role_files::read(&json!({"roles": {"heavy": {"gguf": "m.gguf"}, "light": {"gguf": "/x/m.bin"}}})).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Inkling 2 Mini (2026-11-23): its KV heads are a per-layer array, so the formula has no shape, and
/// llama-server's own measure found 27.3 GB of compute buffers at 256K with ubatch 512 beside 17.1 GB of
/// weights and 4.7 GB of cache (49 GB; the formula's guess would have been about 23). The buffers grow
/// with ubatch × context: at ubatch 128 it takes 28.6 GB and keeps 256K. With a measure, the level gets
/// the largest context that fits its room, at the largest ubatch that fits there.
#[test]
fn a_measured_file_keeps_the_full_context_with_a_smaller_ubatch() {
    let dir = scratch("measured");
    let file = RoleFile { gguf: dir.join("m.gguf"), mmproj: None, mtp: false, draft: None };
    gguf(&file.gguf, &[("general.architecture", json!("inkling2_loop")), ("inkling2_loop.context_length", json!(1_048_576))], 4096);
    let asked = std::sync::Mutex::new(Vec::new());
    // The measures of 2026-11-23: weights 17.12 GB, cache 4.7 GB at 256K, compute 27.3 GB at 256K and ubatch 512.
    let measure = |_: &RoleFile, kv: &str, tried: &[(u32, u32)]| -> Result<Vec<role_files::Measured>, String> {
        asked.lock().unwrap().push((kv.to_string(), tried.to_vec()));
        Ok(tried.iter().map(|&(ctx, ubatch)| {
            let share = f64::from(ctx) / 262_144.0;
            let context_gb = 4.7 * share;
            role_files::Measured { ctx, ubatch, gb: 17.12 + context_gb + 27.3 * f64::from(ubatch) / 512.0 * share, context_gb }
        }).collect())
    };
    let room = 41.2 - 11.09;
    let checked = role_files::check_measured(&file, "q8_0", 262_144, Some(room), Some(&measure)).unwrap();
    assert_eq!(asked.lock().unwrap().clone(), vec![("q8_0".to_string(), vec![(262_144, 512), (262_144, 256), (262_144, 128)])],
               "the full context first, at each ubatch; nothing smaller once one fits");
    assert_eq!((checked.ctx, checked.ubatch), (262_144, Some(128)), "256K beside Light, with ubatch 128");
    assert!((checked.gb - 28.645).abs() < 0.01 && role_files::fits(Role::Heavy, checked.gb, 64 << 30), "{checked:?}");
    // Applied to the level: the router's preset gets its ubatch.
    let mut catalog = Catalog::pinned();
    let heavy = catalog.entries.iter_mut().find(|e| e.role == Role::Heavy).unwrap();
    role_files::apply(heavy, &file, &checked);
    assert_eq!((heavy.ctx, heavy.ubatch), (262_144, Some(128)));
    // Room for the preset's ubatch: none is set (the router's 512).
    assert_eq!(role_files::check_measured(&file, "q8_0", 262_144, None, Some(&measure)).unwrap().ubatch, None);
    // Less room: a smaller context, at the largest ubatch that fits there.
    let tight = role_files::check_measured(&file, "q8_0", 262_144, Some(25.0), Some(&measure)).unwrap();
    assert_eq!((tight.ctx, tight.ubatch), (131_072, Some(128)), "{tight:?}");
    // The level's own context setting bounds the file: Heavy set to 64K measures 64K and less.
    let set = role_files::check_measured(&file, "q8_0", 65_536, Some(room), Some(&measure)).unwrap();
    assert_eq!((set.ctx, set.ubatch), (65_536, None));
    // Nothing fits: the smallest measure, which the level's own check then refuses.
    let none = role_files::check_measured(&file, "q8_0", 262_144, Some(10.0), Some(&measure)).unwrap();
    assert!(none.ctx == 32_768 && none.ubatch == Some(128) && none.gb > 10.0, "{none:?}");
    // A model trained for less is measured at its own context first.
    let small = RoleFile { gguf: dir.join("s.gguf"), mmproj: None, mtp: false, draft: None };
    model(&small.gguf, 40_960);
    asked.lock().unwrap().clear();
    assert_eq!(role_files::check_measured(&small, "q8_0", 262_144, Some(room), Some(&measure)).unwrap().ctx, 40_960);
    assert_eq!(asked.lock().unwrap()[0].1, vec![(40_960, 512), (40_960, 256), (40_960, 128)]);
    // Without a measure (no llama-server): the formula, which has no shape for this file.
    assert!(role_files::check_measured(&file, "q8_0", 262_144, Some(room), None).unwrap_err().contains("attenzione"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Live: `EARENDEL_LIVE_MEASURE=<llama-server>|<model.gguf>[|<mmproj.gguf>] cargo test -p earendel-engine
/// --test role_files live_measure -- --ignored --nocapture`. Prints llama-server's own measure.
#[test]
#[ignore]
fn live_measure() {
    let Ok(spec) = std::env::var("EARENDEL_LIVE_MEASURE") else { return };
    let parts: Vec<&str> = spec.split('|').collect();
    let file = RoleFile { gguf: PathBuf::from(parts[1]), mmproj: parts.get(2).map(PathBuf::from), mtp: false, draft: None };
    let tried: Vec<(u32, u32)> = role_files::CONTEXTS.iter().flat_map(|&c| role_files::UBATCHES.iter().map(move |&u| (c, u))).collect();
    let measured = role_files::measure_with_server(Path::new(parts[0]), &file, "q8_0", &tried).unwrap();
    for m in &measured {
        println!("{m:?}");
    }
    let measure = |f: &RoleFile, kv: &str, c: &[(u32, u32)]| role_files::measure_with_server(Path::new(parts[0]), f, kv, c);
    let checked = role_files::check_measured(&file, "q8_0", 262_144, Some(role_files::room_gb(Role::Heavy, 64 << 30)), Some(&measure)).unwrap();
    println!("chosen for Heavy on 64 GiB: {checked:?}");
}

/// lavori-veloci (2026-11-24): «Usa per» always turned MTP off, so Qwen3.6 35B Q8_0 with its own MTP
/// layer ran without it. A role file asks for MTP with `"mtp": true`, and gets it only when the GGUF
/// declares its MTP layers (`<arch>.nextn_predict_layers`); Arc's own models are unchanged.
#[test]
fn a_role_file_keeps_mtp_only_when_asked_and_the_file_has_it() {
    let dir = scratch("mtp");
    let with_head = dir.join("mtp.gguf");
    gguf(&with_head, &[("general.architecture", json!("qwen35moe")), ("qwen35moe.context_length", json!(262_144)), ("qwen35moe.block_count", json!(41)),
                       ("qwen35moe.attention.head_count_kv", json!(2)), ("qwen35moe.attention.key_length", json!(256)), ("qwen35moe.nextn_predict_layers", json!(1))], 4096);
    let plain = dir.join("plain.gguf");
    model(&plain, 262_144);
    let read = role_files::read(&json!({"roles": {"heavy": {"gguf": with_head, "mtp": true}, "medium": {"gguf": plain, "mtp": true}}}));
    let file = |role: Role| read.iter().find(|(r, _)| *r == role).unwrap().1.clone();
    assert!(file(Role::Heavy).mtp && file(Role::Medium).mtp);
    let mut catalog = Catalog::pinned();
    for (role, expected) in [(Role::Heavy, true), (Role::Medium, false)] {
        let f = file(role);
        let checked = role_files::check(&f, "q8_0", 1, 262_144).unwrap();
        let entry = catalog.entries.iter_mut().find(|e| e.role == role).unwrap();
        role_files::apply(entry, &f, &checked);
        assert_eq!(entry.mtp, expected, "{role:?}");
    }
    let mut asked_not = file(Role::Heavy);
    asked_not.mtp = false;
    let entry = catalog.entries.iter_mut().find(|e| e.role == Role::Heavy).unwrap();
    role_files::apply(entry, &asked_not, &role_files::check(&asked_not, "q8_0", 1, 262_144).unwrap());
    assert!(!entry.mtp, "not asked: off, as before");
    let settings = dir.join("model-engine.json");
    role_files::save(&settings, Role::Heavy, Some(&file(Role::Heavy))).unwrap();
    assert_eq!(earendel_engine::settings::Settings::read(&settings).roles[0].1.mtp, true, "saved and read back");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Light and Medium have no MTP layer of their own: their heads are separate GGUF files (ggml-org's
/// `mtp-<model>.gguf`, one `nextn` block). A role file names one with `"draft"`; the engine checks it
/// (GGUF, same architecture as the model, declares its MTP layer), counts its size in the level's
/// memory, and the router's preset passes it the way the measured runs did (output/memoria-modelli,
/// `--spec-type draft-mtp --spec-draft-model <head>`). A head that does not match is refused.
#[test]
fn a_role_file_runs_with_its_separate_mtp_head() {
    let dir = scratch("draft");
    let main = dir.join("light.gguf");
    gguf(&main, &[("general.architecture", json!("qwen35")), ("qwen35.context_length", json!(262_144)), ("qwen35.block_count", json!(32)),
                  ("qwen35.attention.head_count_kv", json!(4)), ("qwen35.attention.key_length", json!(256))], 4096);
    let head = dir.join("mtp-light.gguf");
    gguf(&head, &[("general.architecture", json!("qwen35")), ("qwen35.block_count", json!(1)), ("qwen35.nextn_predict_layers", json!(1))], 2048);
    // Gemma 4's heads name an assistant architecture of the model's own.
    let gemma = dir.join("gemma.gguf");
    gguf(&gemma, &[("general.architecture", json!("gemma4")), ("gemma4.context_length", json!(262_144)), ("gemma4.block_count", json!(30)),
                   ("gemma4.attention.head_count_kv", json!(8)), ("gemma4.attention.key_length", json!(256))], 4096);
    let gemma_head = dir.join("mtp-gemma.gguf");
    gguf(&gemma_head, &[("general.architecture", json!("gemma4-assistant")), ("gemma4-assistant.block_count", json!(4)), ("gemma4-assistant.nextn_predict_layers", json!(4))], 1024);
    let gemma_file = RoleFile { gguf: gemma.clone(), mmproj: None, mtp: false, draft: Some(gemma_head.clone()) };
    assert!(role_files::check(&gemma_file, "q8_0", 1, 262_144).is_ok());
    let other = dir.join("mtp-other.gguf");
    gguf(&other, &[("general.architecture", json!("gemma4")), ("gemma4.nextn_predict_layers", json!(1))], 64);
    let no_head = dir.join("not-a-head.gguf");
    model(&no_head, 4096);
    let read = role_files::read(&json!({"roles": {"light": {"gguf": main, "draft": head}, "medium": {"gguf": main, "draft": "relative.gguf"}}}));
    let file = |role: Role| read.iter().find(|(r, _)| *r == role).unwrap().1.clone();
    assert_eq!(file(Role::Light).draft.as_deref(), Some(head.as_path()));
    assert_eq!(file(Role::Medium).draft, None, "only an absolute .gguf path");
    let light = file(Role::Light);
    let plain = role_files::check(&RoleFile { draft: None, ..light.clone() }, "q8_0", 1, 262_144).unwrap();
    let checked = role_files::check(&light, "q8_0", 1, 262_144).unwrap();
    let head_bytes = std::fs::metadata(&head).unwrap().len();
    assert_eq!(checked.bytes, plain.bytes + head_bytes, "the head is in the level's memory");
    for (bad, why) in [(&other, "architettura"), (&no_head, "MTP")] {
        let err = role_files::check(&RoleFile { draft: Some(bad.clone()), ..light.clone() }, "q8_0", 1, 262_144).unwrap_err();
        assert!(err.contains(why), "{err}");
    }
    let mut catalog = Catalog::pinned();
    let entry = catalog.entries.iter_mut().find(|e| e.role == Role::Light).unwrap();
    role_files::apply(entry, &light, &checked);
    assert!(entry.mtp, "a head is an MTP draft");
    let store = Store::new(dir.join("models"), None);
    let ini = earendel_engine::preset::preset_ini(&[store.resolve(entry).unwrap()]);
    assert!(ini.contains("spec-type = draft-mtp\n"), "{ini}");
    assert!(ini.contains(&format!("spec-draft-model = {}\n", head.display())), "{ini}");
    let settings = dir.join("model-engine.json");
    role_files::save(&settings, Role::Light, Some(&light)).unwrap();
    assert_eq!(earendel_engine::settings::Settings::read(&settings).roles[0].1.draft.as_deref(), Some(head.as_path()), "saved and read back");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 2026-11-29, llama-server crashed twice (SIGSEGV in `llama_model_qwen35::graph::build_qkvz` under
/// `common_measure_memory`): Settings › Models measured `mtp-Qwen3.5-4B-Q8_0.gguf`, ggml-org's separate
/// MTP head (architecture `qwen35`, `block_count` 33, `nextn_predict_layers` 1, tensors of block 32
/// only), as if it were a model; llama.cpp b12649 builds a whole qwen35 graph from it and reads
/// layer 0's missing attention. Gemma 4's heads (`gemma4-assistant`) fail cleanly instead. A head is
/// refused before any llama-server starts; a whole model that declares its own MTP layer is not.
#[test]
fn a_separate_mtp_head_is_never_measured_or_used_as_a_model() {
    let dir = scratch("head-as-model");
    let qwen_head = dir.join("mtp-Qwen3.5-4B-Q8_0.gguf");
    gguf_tensors(&qwen_head, &[("general.architecture", json!("qwen35")), ("qwen35.context_length", json!(262_144)), ("qwen35.block_count", json!(33)),
                               ("qwen35.attention.head_count_kv", json!(4)), ("qwen35.attention.key_length", json!(256)), ("qwen35.nextn_predict_layers", json!(1))],
                 &["token_embd.weight", "output_norm.weight", "blk.32.attn_q.weight", "blk.32.nextn.eh_proj.weight"], 4096);
    let gemma_head = dir.join("mtp-gemma-4-E4B-it-Q8_0.gguf");
    gguf_tensors(&gemma_head, &[("general.architecture", json!("gemma4-assistant")), ("gemma4-assistant.context_length", json!(131_072)), ("gemma4-assistant.block_count", json!(4)),
                                ("gemma4-assistant.attention.head_count_kv", json!(1)), ("gemma4-assistant.attention.key_length", json!(256)), ("gemma4-assistant.nextn_predict_layers", json!(4))],
                 &["blk.0.attn_q.weight", "blk.3.attn_q.weight", "nextn.pre_projection.weight"], 1024);
    let measured = std::cell::Cell::new(0);
    let measure = |_: &RoleFile, _: &str, c: &[(u32, u32)]| -> Result<Vec<role_files::Measured>, String> {
        measured.set(measured.get() + 1);
        Ok(c.iter().map(|&(ctx, ubatch)| role_files::Measured { ctx, ubatch, gb: 1.0, context_gb: 0.1 }).collect())
    };
    for head in [&qwen_head, &gemma_head] {
        let file = RoleFile { gguf: head.clone(), mmproj: None, mtp: false, draft: None };
        let err = role_files::check_measured(&file, "q8_0", 262_144, None, Some(&measure)).unwrap_err();
        assert!(err.contains("MTP"), "{err}");
        assert!(role_files::check(&file, "q8_0", 1, 262_144).unwrap_err().contains("MTP"), "{}", head.display());
    }
    assert_eq!(measured.get(), 0, "no llama-server is started for a head");
    // Qwen3.6 35B-A3B's own file declares its MTP layer and holds every block: a model.
    let whole = dir.join("qwen3.6-35b-mtp.gguf");
    let names: Vec<String> = (0..41).map(|i| format!("blk.{i}.attn_norm.weight")).collect();
    gguf_tensors(&whole, &[("general.architecture", json!("qwen35moe")), ("qwen35moe.context_length", json!(262_144)), ("qwen35moe.block_count", json!(41)),
                           ("qwen35moe.attention.head_count_kv", json!(2)), ("qwen35moe.attention.key_length", json!(256)), ("qwen35moe.nextn_predict_layers", json!(1))],
                 &names.iter().map(String::as_str).collect::<Vec<_>>(), 4096);
    let file = RoleFile { gguf: whole, mmproj: None, mtp: true, draft: None };
    assert_eq!(role_files::check_measured(&file, "q8_0", 262_144, None, Some(&measure)).unwrap().mtp_layers, 1);
    assert!(measured.get() > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A measuring llama-server that dies is reported at once with the file it was measuring and how it
/// ended, not after the 120 s wait as «non ha misurato il file in tempo» (2026-11-29: SIGSEGV).
#[test]
fn a_measuring_server_that_crashes_is_reported_with_the_file_at_once() {
    let dir = scratch("measure-crash");
    let server = dir.join("llama-server");
    std::fs::write(&server, "#!/bin/sh\nkill -SEGV $$\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
    let file = RoleFile { gguf: dir.join("Some-Q8_0.gguf"), mmproj: None, mtp: false, draft: None };
    model(&file.gguf, 4096);
    let started = std::time::Instant::now();
    let err = role_files::measure_with_server(&server, &file, "q8_0", &[(4096, 512)]).unwrap_err();
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
    assert!(err.contains("Some-Q8_0.gguf") && err.contains("11"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every catalog model (the levels and their alternatives) gets in the router's preset only the
/// companions it has: a draft head only with its own head file, `spec-type` only with MTP, a
/// projector only when it sees images. Medium (Qwen3.8 27B) and Heavy (Inkling 2 Mini) have no head.
#[test]
fn each_catalog_model_runs_only_with_the_companions_it_has() {
    use earendel_engine::store::Resolved;
    let catalog = Catalog::pinned();
    let all: Vec<_> = catalog.entries.iter().chain(catalog.alternatives.iter()).collect();
    assert!(all.len() >= 8);
    for e in all {
        let draft = e.draft.as_ref().map(|d| PathBuf::from(format!("/m/{}", d.file)));
        let projector = e.mmproj.as_ref().map(|p| PathBuf::from(format!("/m/{}", p.file)));
        let r = Resolved { entry: e.clone(), model: PathBuf::from("/m/model.gguf"), model_hex: String::new(), projector, params: Default::default(),
                           origin: Origin::Own, size: 0, draft: draft.clone() };
        let ini = earendel_engine::preset::preset_ini(&[r]);
        let who = format!("{} ({})", e.display.clone().unwrap_or_else(|| e.name.clone()), e.role.as_str());
        assert_eq!(ini.contains("spec-draft-model = "), draft.is_some(), "{who}: {ini}");
        if let Some(d) = &draft {
            assert!(d.file_name().unwrap().to_string_lossy().starts_with("mtp-") && e.mtp, "{who}");
        }
        assert_eq!(ini.contains("spec-type = draft-mtp"), e.mtp, "{who}: {ini}");
        assert_eq!(ini.contains("mmproj = "), e.mmproj.is_some(), "{who}: {ini}");
        if e.mtp && draft.is_none() {
            // Its own MTP layer: only the registry's Qwen3.6 35B-A3B, whose file declares one.
            assert_eq!(e.source(), "qwen3.6:35b-a3b-mtp-q8_0", "{who}");
        }
    }
    // Medium Inkling 2 Mini has no MTP head; Heavy Qwen4 35B-A3B has one in its own file (2026-12-05).
    let level = |name: &str, role: Role| catalog.entries.iter().find(|e| e.name == name && e.role == role).unwrap();
    let medium = level("qwen3.8:27b", Role::Medium);
    assert!(!medium.mtp && medium.draft.is_none() && medium.mmproj.is_some(), "Medium reads pictures itself (2026-12-11)");
    let heavy = level("qwen3.6:35b-coding", Role::Heavy);
    assert!(heavy.draft.as_ref().is_some_and(|d| d.file.starts_with("mtp-")) && heavy.mmproj.is_some(), "Heavy reads pictures itself (2026-12-11)");
}

/// 2026-12-04: «Usa per» on the first part of a split GGUF (`m-00001-of-00003.gguf`, `split.count = 3`;
/// ggml-org's Qwen4-35B-A3B Q8_0 is 10.9 MB + 42.6 GB + 6.4 GB) counts every part, or its memory would be
/// taken for the first part's few megabytes; a missing part is refused by name before anything loads.
#[test]
fn a_split_gguf_is_checked_with_all_its_parts() {
    let dir = scratch("split");
    let file = RoleFile { gguf: dir.join("m-00001-of-00003.gguf"), mmproj: None, mtp: false, draft: None };
    gguf(&file.gguf, &[("general.architecture", json!("llama")), ("llama.context_length", json!(131_072)), ("llama.block_count", json!(32)),
                       ("llama.attention.head_count_kv", json!(8)), ("llama.attention.key_length", json!(128)),
                       ("split.no", json!(0)), ("split.count", json!(3))], 64);
    std::fs::write(dir.join("m-00002-of-00003.gguf"), vec![0u8; 5000]).unwrap();
    let err = role_files::check(&file, "q8_0", 1, 262_144).unwrap_err();
    assert!(err.contains("m-00003-of-00003.gguf"), "{err}");
    std::fs::write(dir.join("m-00003-of-00003.gguf"), vec![0u8; 7000]).unwrap();
    let checked = role_files::check(&file, "q8_0", 1, 262_144).unwrap();
    assert_eq!(checked.bytes, std::fs::metadata(&file.gguf).unwrap().len() + 5000 + 7000);
    let resolved = {
        let mut catalog = Catalog::pinned();
        let heavy = catalog.entries.iter_mut().find(|e| e.role == Role::Heavy).unwrap();
        role_files::apply(heavy, &file, &checked);
        Store::new(dir.join("own"), None).resolve(heavy).unwrap()
    };
    assert_eq!((resolved.model, resolved.size), (file.gguf.clone(), checked.bytes), "llama.cpp gets the first part; the size is all of them");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A GGUF v3 with these metadata and tensors of these byte sizes (one F32 dimension each), laid out
/// one after another in a data section aligned at 32, as llama.cpp's writer does.
fn gguf_sized(path: &Path, meta: &[(&str, Value)], tensors: &[(&str, u64)]) {
    gguf(path, meta, 0);
    let encoded = std::fs::read(path).unwrap();
    let mut out = b"GGUF".to_vec();
    out.extend(3u32.to_le_bytes());
    out.extend((tensors.len() as u64).to_le_bytes());
    out.extend(&encoded[16..]);
    let mut offset = 0u64;
    for (name, size) in tensors {
        out.extend((name.len() as u64).to_le_bytes());
        out.extend(name.as_bytes());
        out.extend(1u32.to_le_bytes());
        out.extend((size / 4).to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += size;
    }
    while out.len() % 32 != 0 {
        out.push(0);
    }
    out.extend(vec![0u8; offset as usize]);
    std::fs::write(path, out).unwrap();
}

/// 2026-12-05: llama.cpp keeps a per-layer embedding table (`per_layer_token_embd`, Qwen4's and Gemma 4's PLE)
/// on the host, mapped from the file and read row by row: Qwen4-35B-A3B Q8_0's dry measure at 256K puts
/// 36.9 GB of weights on the GPU and 12.1 GB on the host, and the loaded model held 41.8 GB. The estimate
/// without llama-server counted the whole file (55.7 GB, refused on 64 GB). It now leaves the table out;
/// a model without one is estimated exactly as before.
#[test]
fn a_per_layer_embedding_table_is_not_counted_as_resident() {
    let dir = scratch("ple");
    let meta = [("general.architecture", json!("llama")), ("llama.context_length", json!(131_072)), ("llama.block_count", json!(32)),
                ("llama.attention.head_count_kv", json!(8)), ("llama.attention.key_length", json!(128))];
    let kv = 32.0 * 8.0 * 256.0 * 131_072.0 * 34.0 / 32.0 / 1e9;

    let plain = RoleFile { gguf: dir.join("plain.gguf"), mmproj: None, mtp: false, draft: None };
    gguf_sized(&plain.gguf, &meta, &[("token_embd.weight", 4096), ("blk.0.attn_q.weight", 8192), ("output.weight", 2048)]);
    let c = role_files::check(&plain, "q8_0", 1, 262_144).unwrap();
    assert!((c.gb - (c.bytes as f64 / 1e9 + kv + role_files::BUFFERS_GB)).abs() < 1e-9, "no table: the whole file, as before: {c:?}");

    let ple = RoleFile { gguf: dir.join("ple.gguf"), mmproj: None, mtp: false, draft: None };
    gguf_sized(&ple.gguf, &meta, &[("token_embd.weight", 4096), ("per_layer_token_embd.weight", 65_536), ("blk.0.attn_q.weight", 8192)]);
    let c = role_files::check(&ple, "q8_0", 1, 262_144).unwrap();
    assert_eq!(c.bytes, std::fs::metadata(&ple.gguf).unwrap().len(), "the disk size stays the file's");
    assert!((c.gb - ((c.bytes - 65_536) as f64 / 1e9 + kv + role_files::BUFFERS_GB)).abs() < 1e-9, "the table stays on the host: {c:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The table may sit in any part of a split GGUF (ggml-org's Qwen4 Q8_0 has three).
#[test]
fn a_per_layer_embedding_table_in_a_later_part_is_left_out_too() {
    let dir = scratch("ple-split");
    let split = |no: u64| vec![("general.architecture", json!("llama")), ("llama.context_length", json!(131_072)), ("llama.block_count", json!(32)),
                               ("llama.attention.head_count_kv", json!(8)), ("llama.attention.key_length", json!(128)),
                               ("split.no", json!(no)), ("split.count", json!(2))];
    let file = RoleFile { gguf: dir.join("m-00001-of-00002.gguf"), mmproj: None, mtp: false, draft: None };
    gguf_sized(&file.gguf, &split(0), &[("token_embd.weight", 4096)]);
    gguf_sized(&dir.join("m-00002-of-00002.gguf"), &split(1), &[("blk.0.attn_q.weight", 8192), ("per_layer_token_embd.weight", 32_768)]);
    let c = role_files::check(&file, "q8_0", 1, 262_144).unwrap();
    let kv = 32.0 * 8.0 * 256.0 * 131_072.0 * 34.0 / 32.0 / 1e9;
    assert!((c.gb - ((c.bytes - 32_768) as f64 / 1e9 + kv + role_files::BUFFERS_GB)).abs() < 1e-9, "{c:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
