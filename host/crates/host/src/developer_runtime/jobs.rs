//! The engine choice of `developer_job_class` and the job it builds, with the Rust job classes
//! of `earendel-job`.
//!
//! Plan jobs implement migrations and read-only verification. Ordinary tool-loop jobs plan in
//! their first turn (a separate brief only with `EARENDEL_BRIEF=1`) and deliver the facts of what ran. `Job::init` completes workspace-dependent setup.

use earendel_job::developer_job::{ClassAttrs, Job, Kind};
use earendel_job::developer_jobs::JobsConfig;
use earendel_job::job_runner::JobClass;
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq)]
pub enum JobChoice {
    /// `DeveloperJob`: the previous engine (setting "plan"), migrations, read-only verification.
    Plan,
    /// The tool loop retains the configured review model in its metadata.
    ToolLoop { review_model: Value },
}

/// Whether a job asks for the separate brief before its tool loop (`EARENDEL_BRIEF=1`).
///
/// Off by default since 0.5.0: the actor plans in its own first turn with update_plan, in the same
/// conversation, so the engine's cache is warm from the first token. The brief call cost about four
/// minutes before the first line of code on RC7 and, on builds 14-15, never finished (31 minutes of
/// reasoning before its JSON answer). Questions that block the work go through ask_person; the
/// host-started builders need the brief's parts and come back with it.
pub fn brief_wanted(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some("1" | "true" | "on" | "yes"))
}

impl JobChoice {
    /// The Rust job class: kind and class attributes as the Python class has them.
    pub fn class(&self) -> JobClass {
        match self {
            JobChoice::Plan => JobClass { kind: Kind::default(), attrs: ClassAttrs::default(), name: "DeveloperJob" },
            JobChoice::ToolLoop { review_model } => {
                let attrs = ClassAttrs {
                    brief_first: brief_wanted(std::env::var("EARENDEL_BRIEF").ok().as_deref()),
                    review_v2_model: review_model.clone(),
                    review_v2_thinking: json!(true),
                    ..ClassAttrs::default()
                };
                JobClass { kind: Kind { tool_loop: true, review_v2: true }, attrs, name: "ToolLoopJobReviewV2" }
            }
        }
    }

    /// The bridge's description of the choice (the Python glue builds the same class from it).
    pub fn to_value(&self) -> Value {
        match self {
            JobChoice::Plan => json!({"engine": "plan"}),
            JobChoice::ToolLoop { review_model } => json!({"engine": "tools", "review_model": review_model}),
        }
    }

    /// `job_class(workspace, contract, model, prepared_support=...)`: the in-memory part of the
    /// constructor (`Job::init` with the job's host does the rest, migration binding included).
    pub fn construct(&self, cfg: JobsConfig, contract: Value, model: Value, prepared_support: Value) -> Job {
        let class = self.class();
        Job::new(class.kind, class.attrs, cfg, contract, model, prepared_support)
    }
}
