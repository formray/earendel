//! `model-engine.json` in Earendel's support folder: which engine runs the models and the
//! embedded engine's limits. The embedded engine (the bundled llama.cpp) runs unless the file says
//! `{"engine": "ollama"}`: a missing, damaged or unknown file, or one without "engine" (live
//! 2026-11-02: «Torna al modello di Arc» left `{"roles": {}}` and the preparation opened Ollama),
//! means embedded. `EARENDEL_MODEL_ENGINE` overrides the file for one launch.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE: &str = "model-engine.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Ollama,
    Embedded,
}

impl Choice {
    pub fn as_str(self) -> &'static str {
        match self {
            Choice::Ollama => "ollama",
            Choice::Embedded => "embedded",
        }
    }

    fn parse(s: &str) -> Option<Choice> {
        match s.trim() {
            "ollama" => Some(Choice::Ollama),
            "embedded" => Some(Choice::Embedded),
            _ => None,
        }
    }
}

/// `~/Library/Application Support/Earendel` (or `EARENDEL_SUPPORT_DIR`).
pub fn support_dir() -> PathBuf {
    if let Ok(d) = std::env::var("EARENDEL_SUPPORT_DIR") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    PathBuf::from(home).join("Library/Application Support/Earendel")
}

/// The engine for this launch: `env` (the value of `EARENDEL_MODEL_ENGINE`) when valid, else the
/// file, else the embedded engine.
pub fn choose(file: &Path, env: Option<&str>) -> Choice {
    if let Some(c) = env.and_then(Choice::parse) {
        return c;
    }
    Settings::read(file).engine.unwrap_or(Choice::Embedded)
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub engine: Option<Choice>,
    /// `--models-max`: models loaded at once. Default 0, no limit: the host's memory plan decides what
    /// unloads (plan.rs); with 3 the router sent the least recently used model away at the fourth.
    pub models_max: Option<u32>,
    /// GB kept for macOS, Docker and the apps; the models' budget is the rest (plan.rs). `None`: the
    /// default, 40 % of the Mac and at least 16 GB.
    pub memory_reserve_gb: Option<f64>,
    /// Light's weights locked in memory (`load-mode = mmap+mlock`); default on.
    pub mlock_light: bool,
    /// `--models-memory-margin` in MiB.
    pub memory_margin_mib: Option<u32>,
    /// Context per model name, overriding the catalog's.
    pub ctx: BTreeMap<String, u32>,
    /// Default keep-alive when a request sets none (default: forever; the router still evicts by
    /// `models_max` and measured memory).
    pub keep_alive: Option<String>,
    /// `/api/pull` may download a missing model from the pinned registry (default: yes, at first
    /// start; `false` uses only the GGUF files already on disk).
    pub allow_pull: bool,
    /// KV cache type (`--cache-type-k/v`) by model name, `*` for every chat model: `"kv_cache":
    /// "q8_0"` or `{"*": "q8_0", "qwen3.6:35b-coding": "f16"}`. Unset is llama-server's f16.
    pub kv_cache: BTreeMap<String, String>,
    /// Where Earendel keeps its models (default `<support>/models`).
    pub models_dir: Option<PathBuf>,
    /// Settings › Models › External models folder: a second models folder (an external disk), searched
    /// after the internal one; `external_models` names the catalog models kept there.
    pub external_models_dir: Option<PathBuf>,
    pub external_models: Vec<String>,
    /// Ollama's store to reuse read-only: a path or `true` (`~/.ollama/models`); default none.
    pub ollama_models: Option<Value>,
    /// «Usa per»: a GGUF file in place of a level's model (role_files.rs).
    pub roles: Vec<(crate::catalog::Role, crate::role_files::RoleFile)>,
    /// `memory_mode`: «auto» (the default since 2026-11-25: by the Mac's memory, plan.rs,
    /// [`crate::plan::MemoryMode`]), «two» (Light beside the level that works) or «one» (only that
    /// level, with the whole budget).
    pub memory_mode: crate::plan::MemoryMode,
}

/// Heavy 2.7 GiB and Light 4.2 GiB of KV at 262144 instead of 5.0 and 8.0 (f16).
pub const DEFAULT_KV_CACHE: &str = "q8_0";

/// The types llama-server b11960 accepts for `--cache-type-k/v`.
pub const KV_CACHE_TYPES: [&str; 9] = ["f32", "f16", "bf16", "q8_0", "q4_0", "q4_1", "iq4_nl", "q5_0", "q5_1"];

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            engine: None,
            models_max: None,
            memory_reserve_gb: None,
            mlock_light: true,
            memory_margin_mib: None,
            ctx: BTreeMap::new(),
            keep_alive: None,
            allow_pull: true,
            kv_cache: BTreeMap::new(),
            models_dir: None,
            external_models_dir: None,
            external_models: Vec::new(),
            ollama_models: None,
            roles: Vec::new(),
            memory_mode: crate::plan::MemoryMode::Auto,
        }
    }
}

impl Settings {
    pub fn read(file: &Path) -> Settings {
        let value: Value = match std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            Some(v @ Value::Object(_)) => v,
            _ => return Settings::default(),
        };
        let u32_of = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
        Settings {
            engine: value["engine"].as_str().and_then(Choice::parse),
            models_max: u32_of(&value["models_max"]),
            memory_reserve_gb: value["memory_reserve_gb"].as_f64().filter(|g| g.is_finite() && *g >= 0.0),
            mlock_light: value["mlock_light"].as_bool().unwrap_or(true),
            memory_margin_mib: u32_of(&value["memory_margin_mib"]),
            ctx: value["ctx"].as_object().map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), u32_of(v)?))).collect()).unwrap_or_default(),
            keep_alive: value["keep_alive"].as_str().map(str::to_string),
            allow_pull: value["allow_pull"].as_bool().unwrap_or(true),
            kv_cache: match &value["kv_cache"] {
                Value::String(t) => [("*".to_string(), t.clone())].into(),
                Value::Object(m) => m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect(),
                _ => BTreeMap::new(),
            }
            .into_iter()
            .filter(|(_, t)| KV_CACHE_TYPES.contains(&t.as_str()))
            .collect(),
            models_dir: value["models_dir"].as_str().filter(|p| !p.is_empty()).map(PathBuf::from),
            external_models_dir: value["external_models_dir"].as_str().filter(|p| !p.is_empty()).map(PathBuf::from),
            external_models: value["external_models"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            ollama_models: Some(value["ollama_models"].clone()).filter(|v| v.is_string() || v.is_boolean()),
            roles: crate::role_files::read(&value),
            memory_mode: value["memory_mode"].as_str().and_then(crate::plan::MemoryMode::parse).unwrap_or(crate::plan::MemoryMode::Auto),
        }
    }

    /// The KV type for `name`: its own entry, else `*`, else q8_0, for every model but the
    /// embedding model (which keeps f16 unless named).
    pub fn kv_cache_for(&self, name: &str, embedding: bool) -> Option<String> {
        if let Some(t) = self.kv_cache.get(name) {
            return Some(t.clone());
        }
        if embedding {
            return None;
        }
        Some(self.kv_cache.get("*").cloned().unwrap_or_else(|| DEFAULT_KV_CACHE.into()))
    }

    pub fn models_max(&self) -> u32 {
        self.models_max.unwrap_or(0)
    }

    /// `None` is forever; an unreadable value is forever too.
    pub fn keep_alive_default(&self) -> Option<std::time::Duration> {
        let v = Value::from(self.keep_alive.as_deref()?);
        crate::facade::keep_alive(&v).flatten()
    }
}

/// Saves the external models folder (`None` removes it) and the names kept there in `file`, keeping
/// every other key.
pub fn save_external(file: &Path, dir: Option<&Path>, models: &[String]) -> std::io::Result<()> {
    let mut value: Value = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).filter(Value::is_object).unwrap_or_else(|| serde_json::json!({}));
    match dir {
        Some(d) => value["external_models_dir"] = serde_json::json!(d),
        None => {
            value.as_object_mut().map(|m| m.remove("external_models_dir"));
        }
    }
    value["external_models"] = serde_json::json!(models);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = file.with_extension("json.tmp");
    std::fs::write(&temporary, serde_json::to_vec_pretty(&value).unwrap_or_default())?;
    std::fs::rename(&temporary, file)
}
