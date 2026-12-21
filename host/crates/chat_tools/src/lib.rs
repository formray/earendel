//! The chat's tools in Rust (0.5.0): what the Python plug-ins pinned into Open WebUI do today
//! (`scripts/write_file_tool.py`, `scripts/context_budget.py`, `scripts/see_image_filter.py`), for
//! Earendel's own chat (`host/crates/chat`, run by the host's `chat_v1::runner`).
//!
//! Each module names the Python it ports; the tests port the cases of the Python tests named in
//! their headers. Texts are written in Italian at the call site and their English is in
//! earendel-i18n, as everywhere in the host.

pub mod search;
pub mod tabular;
pub mod query;
pub mod markdown;
pub mod write;
pub mod pdf;
pub mod docx;
pub mod docx_edit;
pub mod midi;
pub mod wav;
pub mod xlsx;
pub mod epub;
pub mod pptx;
pub mod context;
pub mod vision;
pub mod outlet;
