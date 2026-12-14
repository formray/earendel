//! Optional tools belong to the same guarded job. Looking up a schema adds a tool
//! result to the conversation without changing the model's cached prefix.
use super::*;
use earendel_core::tool_search::{rank, words};
use std::cmp::Reverse;

/// The native browser is the first capability omitted by an imperfect route.
/// This allowlist only affects the gateway. Native tools retain their own paths.
/// With the small toolset, use_tool also runs the tools it leaves out of the offer.
pub(super) fn gateway_allows(job: &Job, h: &Host<'_>, name: &str) -> bool {
    (name == "check_web" && h.workspace.has("check_web")) || (job.a().small_toolset && job.a().shell && crate::developer_tools::SMALL_TOOLSET_DEFERRED.contains(&name))
}

pub(super) fn find(job: &Job, h: &Host<'_>, query: &str) -> Value {
    let query = query.trim();
    let asked = words(query);
    let mut ranked = Vec::new();
    let mut names = Vec::new();
    for tool in py::list(&catalog_tools(job, h, true)) {
        let spec = &tool["function"];
        let name = spec["name"].as_str().unwrap_or("");
        if matches!(name, "find_tools" | "use_tool") {
            continue;
        }
        let description = spec["description"].as_str().unwrap_or("");
        let (score, extra) = rank(&asked, name, description, query.eq_ignore_ascii_case(name));
        names.push(s(name));
        if score > 0 {
            let mut item = spec.clone();
            if gateway_allows(job, h, name) && !(name == "check_web" && job.web_job(h)) {
                item["via"] = s("use_tool");
                if name == "check_web" {
                    item["usage"] = s("Supply the project-relative path of an HTML file that exists, or http://127.0.0.1:PORT/ for the page your background command serves.");
                }
            }
            ranked.push((Reverse(score), extra, item));
        }
    }
    ranked.sort_by_key(|r| (r.0, r.1));
    let matches: Vec<Value> = ranked
        .into_iter()
        .take(5)
        .map(|(_, _, item)| item)
        .collect();
    if matches.is_empty() {
        return json!({"ok":true,"matches":[],"available":names});
    }
    json!({"ok":true,"matches":matches})
}
