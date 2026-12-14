//! Earendel reachable from outside, on this Mac only: an MCP server (`earendel-host mcp`, stdio
//! or streamable HTTP on 127.0.0.1) and an Agent Client Protocol agent for editors
//! (`earendel-host acp`). Both act for the person only with a per-client token the person
//! approves in the app ([`clients`]); the host's gateway exchanges it for the app's login.
//! Setup for each client: docs/external-clients.md.

pub mod acp;
pub mod backend;
pub mod clients;
pub mod http;
pub mod mcp_http;
pub mod mcp_tools;

use std::path::PathBuf;
use std::sync::OnceLock;

/// Earendel's support folder ([`crate::resident_model::io::support_dir`]).
pub fn support_dir() -> PathBuf {
    crate::resident_model::io::support_dir()
}

/// The host's registry of external clients (`<support>/external-clients.json`).
pub fn registry() -> &'static clients::Registry {
    static REGISTRY: OnceLock<clients::Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let support = support_dir();
        if crate::resident_model::io::test_isolation() && crate::resident_model::io::in_real_support(&support) {
            return clients::Registry::open(None);
        }
        let _ = std::fs::create_dir_all(&support);
        clients::Registry::for_support(&support)
    })
}

pub fn epoch() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}
