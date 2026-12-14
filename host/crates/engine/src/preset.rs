//! The router's model presets (`--models-preset`, INI) and its command line.
//!
//! The per-model settings repeat what Ollama 0.40.13 passes to the same llama-server today
//! (`-np 1 -b 512 -ub 512 --flash-attn auto --context-shift --keep 4`, for Heavy `--spec-type
//! draft-mtp --spec-draft-n-max 2 --spec-draft-backend-sampling`), with two differences that
//! replace Ollama's Go wrapper: the GGUF's own chat template renders the prompt (`jinja`) and
//! llama-server separates the reasoning (`reasoning-format = deepseek`), which the facade returns
//! as Ollama's `thinking`.

use crate::store::Resolved;
use std::fmt::Write;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct RouterConfig {
    pub port: u16,
    pub preset: PathBuf,
    pub models_max: u32,
    pub memory_margin_mib: u32,
    /// Where chats' slots are saved (`slots`); `None` turns saving off.
    pub slot_save_path: Option<PathBuf>,
}

/// A path as an INI value: llama.cpp's preset grammar ends a value at whitespace followed by `;`
/// or `#`, or at a newline.
fn value_path(p: &std::path::Path) -> String {
    let s = p.display().to_string();
    assert!(!s.contains('\n') && !s.contains(" ;") && !s.contains(" #"), "path not representable in a preset: {s}");
    s
}

/// The fewest image tokens a Qwen-VL projector gets (all pinned projectors are Qwen-VL): llama.cpp
/// b11960 reads a lower minimum from the GGUF and warns that grounding needs 1024
/// (tools/mtmd/clip.cpp); with the lower one small printed text in a picture came out invented.
pub const IMAGE_MIN_TOKENS: u32 = 1024;

/// Threads a model on the CPU may use (the documents model), so a chat beside it keeps its share.
pub const CPU_MODEL_THREADS: u32 = 4;

/// `stop-timeout` of the preset: llama-server kills a model's server that has not exited this many seconds after
/// its unload.
pub const STOP_TIMEOUT_S: u64 = 10;

pub fn preset_ini(models: &[Resolved]) -> String {
    let mut out = String::from("version = 1\n\n[*]\n");
    for line in [
        "parallel = 1",
        "batch-size = 512",
        "ubatch-size = 512",
        "flash-attn = auto",
        "jinja = true",
        "reasoning-format = deepseek",
        "context-shift = true",
        "keep = 4",
        "load-on-startup = false",
        // The seconds llama-server gives a stopping model's server before it kills it ([`STOP_TIMEOUT_S`]).
        "stop-timeout = 10",
        // llama-server keeps the prompt a slot gives up in RAM, up to 8192 MiB per model (b11960's
        // `--cache-ram` default), and 32 context checkpoints per slot (62.8 MiB each for Heavy), both
        // outside the measure the memory plan counts. final28l: Heavy held 7.6 GiB of it, 6.5 swapped,
        // and swap grew ~4 GB per live suite. The engine saves a slot to disk before another chat takes
        // it (slots.rs), the moment llama-server would copy it to RAM, so the RAM copy is off; 8
        // checkpoints keep the last turns' starts (0.5 GB for Heavy, inside the 5 GB margin).
        "cache-ram = 0",
        "ctx-checkpoints = 8",
    ] {
        out.push_str(line);
        out.push('\n');
    }
    for r in models {
        let e = &r.entry;
        let _ = write!(out, "\n; {} ({}), {}\n[{}]\nmodel = {}\n", e.name, e.role.as_str(), r.origin.as_str(), e.router_id(), value_path(&r.model));
        if let Some(p) = &r.projector {
            let _ = writeln!(out, "mmproj = {}\nimage-min-tokens = {IMAGE_MIN_TOKENS}", value_path(p));
        }
        // llama-server splits ctx-size across its slots: each slot keeps the full context.
        if e.slots > 1 {
            let _ = writeln!(out, "parallel = {}", e.slots);
        }
        let _ = writeln!(out, "ctx-size = {}", u64::from(e.ctx) * u64::from(e.slots.max(1)));
        out.push_str(&attention_lines(e.kv_cache.as_deref(), flash_attention_on_cpu(&r.model)));
        if let Some(u) = e.ubatch {
            // Compute buffers grow with ubatch × context; a smaller ubatch keeps the context.
            let _ = writeln!(out, "ubatch-size = {u}");
        }
        if e.mlock {
            let _ = writeln!(out, "load-mode = mmap+mlock");
        }
        if e.on_cpu {
            // Half the threads llama.cpp would take: on all the performance cores the documents model
            // starved Heavy's own CPU work while it embedded a document (final25: first word at
            // 255 s, 3 minutes of embedding beside the answer).
            let _ = writeln!(out, "n-gpu-layers = 0\nthreads = {0}\nthreads-batch = {0}", CPU_MODEL_THREADS);
        }
        if e.embedding {
            // Embeddings take a whole input in one batch.
            let _ = writeln!(out, "embeddings = true\nbatch-size = {0}\nubatch-size = {0}\ncontext-shift = false", e.ctx);
        }
        if let (true, Some(d)) = (e.mtp, &r.draft) {
            // The level's own MTP head in its own file (Qwen3.5 4B, Gemma 4 26B-A4B).
            let _ = writeln!(out, "spec-draft-model = {}", value_path(d));
        }
        if e.mtp {
            let depth = r.params.get("draft_num_predict").and_then(|v| v.as_u64()).unwrap_or(2);
            let _ = writeln!(out, "spec-type = draft-mtp\nspec-draft-n-max = {depth}\nspec-draft-backend-sampling = true");
            // A separate head (a role file's `draft`); without one the model's own MTP layer drafts.
            if let Some(head) = e.file.as_ref().and_then(|f| f.draft.as_deref()) {
                let _ = writeln!(out, "spec-draft-model = {}", value_path(head));
            }
        }
    }
    out
}

/// Architectures whose flash attention llama.cpp b12977 runs on the CPU on a Mac: Inkling 2's takes an indexed
/// bias (upstream #33053, 2026-11-25) that Metal does not run yet (#32808, open). Every layer's attention ran on
/// the CPU (98 graph splits): 8.9 tok/s at 1K, 6.1 at 16K; without flash attention 25.9 and 20.2 (bug 060,
/// 2026-12-09). Read from the GGUF, so it holds however the model was chosen: Arc's own, a file a person gives a
/// level («Usa per»), an offer.
pub fn flash_attention_on_cpu(model: &std::path::Path) -> bool {
    crate::gguf::metadata(model).ok().and_then(|m| m.get("general.architecture").and_then(|a| a.as_str()).map(|a| a.starts_with("inkling2"))).unwrap_or(false)
}

/// A model's cache types and, where its flash attention would run on the CPU, `flash-attn = off`. llama.cpp turns
/// flash attention back on for a quantized V cache, so there V stays f16 and only K keeps the chosen type.
pub fn attention_lines(kv_cache: Option<&str>, flash_on_cpu: bool) -> String {
    let kv = kv_cache.filter(|t| *t != "f16");
    match (flash_on_cpu, kv) {
        (true, Some(t)) => format!("flash-attn = off\ncache-type-k = {t}\ncache-type-v = f16\n"),
        (true, None) => "flash-attn = off\n".into(),
        // A quantized V cache needs flash attention, which `auto` turns on with Metal.
        (false, Some(t)) => format!("cache-type-k = {t}\ncache-type-v = {t}\n"),
        (false, None) => String::new(),
    }
}

/// Router mode: no model on the command line; loopback only; no web UI; no network.
pub fn router_args(c: &RouterConfig) -> Vec<String> {
    let mut a: Vec<String> = vec!["--host".into(), "127.0.0.1".into(), "--port".into(), c.port.to_string()];
    a.extend(["--models-preset".into(), c.preset.display().to_string()]);
    a.extend(["--models-max".into(), c.models_max.to_string()]);
    a.extend(["--models-memory-margin".into(), c.memory_margin_mib.to_string()]);
    a.extend(["--no-webui".into(), "--offline".into()]);
    if let Some(dir) = &c.slot_save_path {
        // llama-server joins this and the file name without a separator.
        a.extend(["--slot-save-path".into(), format!("{}/", dir.display())]);
    }
    a
}
