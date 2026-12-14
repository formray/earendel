//! Earendel's developer job (seam S3), ported from `developer_tools.py`, `developer_jobs.py`,
//! `developer_review_v2.py`, `developer_brief.py`, `developer_acceptance.py`.
//!
//! Python's single asyncio loop becomes one tokio current-thread runtime per job, so the ordering
//! assumptions of the Python code (module state mutated without locks) stay true.

pub mod agent_board;
pub mod bridge;
pub mod command_approval;
pub mod connector_tool;
pub mod developer_acceptance;
pub mod developer_agents;
pub mod developer_brief;
pub mod developer_builder;
pub mod developer_checker;
pub mod developer_job;
pub mod developer_jobs;
pub mod developer_tools;
pub mod developer_review_v2;
pub mod app_use;
pub mod self_check;
pub mod env_report;
pub mod harness_rules;
pub mod pyshared;
pub mod developer_subagent;
pub mod jobs_bridge;
pub mod jobs_host;
pub mod jobs_py;
pub mod job_runner;
pub mod journal;
pub mod notebook_edit;
pub mod ollama;
pub mod person_questions;
pub mod plan_context;
pub mod plan_engine;
pub mod rea_job;
pub mod refusals;
pub mod search_files;
pub mod skill_sources;
mod static_delivery;
pub mod review_v2_job;
pub mod tolerant_edit;
pub mod tool_loop;
pub mod write_diagnostics;
#[cfg(test)]
mod builder_tests;
#[cfg(test)]
mod job_tests;
#[cfg(test)]
mod journal_tests;
