//! What left the Mac: one JSON line per cloud call in `cloud-egress.jsonl` (design
//! docs/design/cloud-models.md §5 rule 2). Provider, model, bytes each way, tokens, cost, the
//! provider's request id and how it ended. Never the content, never the key. Kept under 4 MiB:
//! past that the file becomes `cloud-egress.1.jsonl` and a new one starts.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "cloud-egress.jsonl";
const ROTATED: &str = "cloud-egress.1.jsonl";
const LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub struct Record {
    pub provider: String,
    pub model: String,
    pub bytes_out: u64,
    pub bytes_in: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: f64,
    pub cost_source: &'static str,
    /// Exact provider receipt when available (10 billion ticks per dollar for Grok).
    pub cost_in_usd_ticks: Option<u64>,
    pub request_id: String,
    /// `ok`, `failed_before_answer`, `interrupted` or `refused_by_provider`.
    pub outcome: String,
    pub elapsed_ms: u64,
    /// Token counts inferred from bytes. The cost may still have its own receipt.
    pub usage_estimated: bool,
}

impl Record {
    pub fn to_json(&self) -> Value {
        json!({
            "t": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
            "provider": self.provider, "model": self.model,
            "bytes_out": self.bytes_out, "bytes_in": self.bytes_in,
            "input_tokens": self.input_tokens, "output_tokens": self.output_tokens,
            "cost_usd": self.cost_usd, "request_id": self.request_id,
            "cost_source": self.cost_source, "cost_in_usd_ticks": self.cost_in_usd_ticks,
            "outcome": self.outcome, "elapsed_ms": self.elapsed_ms, "usage_estimated": self.usage_estimated,
        })
    }
}

pub struct Egress {
    path: PathBuf,
    lock: Mutex<()>,
}

impl Egress {
    pub fn open(dir: &Path) -> Egress {
        Egress { path: dir.join(FILE), lock: Mutex::new(()) }
    }

    pub fn append(&self, r: &Record) {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if std::fs::metadata(&self.path).map(|m| m.len() > LIMIT).unwrap_or(false) {
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::rename(&self.path, dir.join(ROTATED));
            }
        }
        let line = format!("{}\n", r.to_json());
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode_private()
            .open(&self.path)
            .and_then(|mut f| f.write_all(line.as_bytes()));
        if let Err(e) = written {
            eprintln!("[earendel-engine] cloud: egress record not written: {e}");
        }
    }
}

trait PrivateMode {
    fn mode_private(&mut self) -> &mut Self;
}

impl PrivateMode for std::fs::OpenOptions {
    fn mode_private(&mut self) -> &mut Self {
        use std::os::unix::fs::OpenOptionsExt;
        self.mode(0o600)
    }
}
