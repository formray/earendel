//! Earendel shell's logic without a window: everything here runs in `cargo test` with no Tauri,
//! no web view and no Mac-only API, so the start-up and quit rules are tested on their own and can
//! be shared with a Windows shell later. The Tauri app (`shell/app`) only draws and calls.

// serde_json's `json!` for the preferences' larger test tables.
#![recursion_limit = "256"]

pub mod attachment;
pub mod backup;
pub mod clients;
pub mod diagnostics;
pub mod engine;
pub mod menus;
pub mod migrate;
pub mod host;
pub mod notices;
pub mod http;
pub mod inventory;
pub mod page;
pub mod preferences;
pub mod preview;
pub mod cookies;
pub mod quick_entry;
pub mod quit;
pub mod readiness;
pub mod setup;
pub mod services;
pub mod sse;
pub mod shortcuts;
pub mod token;
pub mod ui;
pub mod verification;
pub mod webui;
pub mod window;
pub mod zoom;
