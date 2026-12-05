//! Earendel's pure host logic (seam S1 of the migration): intent, routing contracts, reasoning,
//! calculator, file contracts and the pure parts of the developer job. No I/O.

pub mod developer_contract;
pub mod developer_intent;
pub mod calculator;
pub mod tool_search;
pub mod file_contract;
pub mod frontend_prototype;
pub mod rea_intent;
pub mod rea_contract;
pub mod reasoning;
pub mod thinking;
pub mod skill_candidates;
pub mod skill_usage;
pub mod rpc;
pub mod developer_context;
pub mod developer_python_diagnostics;
pub mod developer_review;
pub mod developer_skill_learning;
pub mod developer_skills;
pub mod developer_variants;
pub mod developer_memory;
pub mod ollama_stream;
pub mod openai_stream;
pub mod py;
