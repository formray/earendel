//! Earendel's embedded model engine.
//!
//! `earendel-engine serve` runs llama.cpp's `llama-server` in router mode (one process that
//! loads, evicts and routes to one child per model) and serves Ollama's HTTP API on
//! 127.0.0.1 in front of it (11434, or the next free port when another program holds it:
//! earendel-address), so the Rust host, the chat, Open WebUI and the setup keep the
//! interface they use with Ollama. The engine is the default: Ollama runs only when
//! `model-engine.json` says `{"engine": "ollama"}` (see [`settings`]).
//!
//! - [`catalog`]: the pinned models (role, registry source, manifest digest, context).
//! - [`store`]: GGUF files resolved by digest, Earendel's own store first, then Ollama's
//!   (read-only).
//! - [`pull`]: missing models downloaded from the pinned registry, SHA-256 checked.
//! - [`downloads`]: each model's download state (bytes, speed, time left) and lock.
//! - [`plan`]: the memory plan, a budget and the models resident within it.
//! - [`metal`]: what macOS declares the GPU may hold, the plan's ceiling.
//! - [`policy`]: the memory decisions (who loads, who leaves, who answers) with no I/O.
//! - [`preset`]: the router's model presets and command line.
//! - [`supervisor`]: start, health, restart after a crash, clean shutdown.
//! - [`translate`] and [`facade`]: Ollama's API over llama-server's OpenAI-compatible one.
//! - [`slots`]: a chat's cache saved after each answer and restored for its next question.
//! - [`cloud`]: the cloud gate, `cloud/<provider>/<model>` names answered by Anthropic or OpenAI
//!   when the person turned them on, with the key in the Keychain and a daily budget.
//! - [`voice`]: dictation and voice conversation, OpenAI's `/v1/audio/*` on local speech servers
//!   started on demand and stopped when idle.

pub mod catalog;
pub mod cloud;
pub mod downloads;
pub mod facade;
pub mod gguf;
pub mod http;
pub mod memory;
pub mod metal;
mod local_job_calls;
pub mod model_search;
pub mod offer_downloads;
pub mod mirror;
pub mod offers;
pub mod pieces;
pub mod plan;
pub mod policy;
pub mod prewarm;
pub mod preset;
pub mod role_files;
pub mod pull;
pub mod settings;
pub mod slots;
pub mod store;
pub mod supervisor;
pub mod translate;
pub mod thinking_budget;
pub mod tts;
pub mod voice;

/// The bundled llama.cpp release (MIT). `scripts/bundle-llama-cpp.sh` pins the same archive.
pub const LLAMA_CPP_RELEASE: &str = "b12977";
pub const LLAMA_CPP_COMMIT: &str = "1579b02545274244eb159d204218d8dfab37baf0";
pub const LLAMA_CPP_ARCHIVE_SHA256: &str = "3eca6041c3a4e1a42c56136c34b88c55f5dc52028b8947f3e688548de1d7b1c9";

/// The router's own loopback port (callers never use it directly).
pub const ROUTER_PORT: u16 = 47323;
/// The registry the pinned manifests come from (Ollama's public OCI registry, anonymous reads).
pub const REGISTRY: &str = "https://registry.ollama.ai";
