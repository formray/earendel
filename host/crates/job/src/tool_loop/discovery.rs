//! Optional tools belong to the same guarded job. Looking up a schema adds a tool
//! result to the conversation without changing the model's cached prefix.
use super::*;
use earendel_core::tool_search::{rank, words};
use std::cmp::Reverse;

/// The native browser is the first capability omitted by an imperfect route.
/// This allowlist only affects the gateway. Native tools retain their own paths.
/// With the small toolset, use_tool also runs the tools it leaves out of the offer.
pub(super) fn gateway_allows(job: &Job, h: &Host<'_>, name: &str) -> bool {
    (name == "check_web" && h.workspace.has("check_web"))
        || (job.a().small_toolset
            && job.a().shell
            && crate::developer_tools::SMALL_TOOLSET_DEFERRED.contains(&name))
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
        // An exact parameter lookup should surface only a tool that actually
        // offers the option in this workspace. Preserve normal free-text rank.
        let parameter = spec["parameters"]["properties"].as_object()
            .is_some_and(|fields| fields.keys().any(|key| query.eq_ignore_ascii_case(key)));
        let (score, extra) = rank(&asked, name, description, query.eq_ignore_ascii_case(name));
        let score = if parameter { score.max(usize::MAX - 1) } else { score };
        names.push(s(name));
        if score > 0 {
            let mut item = spec.clone();
            if gateway_allows(job, h, name)
                && !(name == "check_web" && job.web_job(h))
                && !job.with_state(|st| st.tl.tool_focus.contains(name))
            {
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

/// Compute once before the first generation, using only the request and file names.
/// A preference can promote an available schema, never enable a capability.
pub(super) fn focus<'a>(
    request: &str,
    files: impl Iterator<Item = &'a String>,
) -> BTreeSet<&'static str> {
    let mut selected = BTreeSet::new();
    let tokens = words(request);
    let has = |names: &[&str]| tokens.iter().any(|token| names.contains(&token.as_str()));
    if has(&[
        "html", "webgl", "webgpu", "webpage", "svelte", "vue", "threejs", "vite", "webapp",
    ]) || (has(&[
        "react",
        "angular",
        "nextjs",
        "canvas",
        "dashboard",
        "frontend",
    ]) && has(&[
        "render",
        "rendered",
        "preview",
        "interattiva",
        "interactive",
        "browser",
        "visualizza",
        "frontend",
        "ui",
        "dashboard",
        "anteprima",
    ])) {
        selected.insert("check_web");
    }
    if has(&["csv", "xlsx", "spreadsheet", "excel", "parquet", "tsv"])
        || (has(&["sql"]) && has(&["table", "tables", "tabella", "tabelle"]))
    {
        selected.insert(dt::QUERY_TABLE);
    }
    if has(&["ipynb", "jupyter"])
        || (has(&["notebook"]) && has(&["cell", "cells", "cella", "celle"]))
    {
        selected.insert(crate::notebook_edit::NAME);
    }
    if has(&["unittest", "pytest", "tests", "test", "collaudo"]) {
        selected.insert("run_check");
    }
    if has(&[
        "screenshot",
        "png",
        "jpeg",
        "image",
        "images",
        "immagine",
        "immagini",
        "schermata",
    ]) {
        selected.insert(dt::VIEW_IMAGE);
    }
    if has(&[
        "appkit", "swiftui", "tkinter", "desktop", "macos", "finestra", "gui",
    ]) {
        selected.insert("use_app");
    }
    if has(&["agents", "subagents", "sottoagenti", "delega", "delegate"]) {
        selected.insert("delegate");
    }
    // A native tool explicitly named by the person wins even in the small projection.
    for name in dt::SMALL_TOOLSET_DEFERRED.into_iter().chain([
        "check_web",
        "use_app",
        "read_skill",
        dt::VIEW_IMAGE,
        "run_command",
    ]) {
        if request
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|w| w.eq_ignore_ascii_case(name))
        {
            selected.insert(name);
        }
    }
    for file in files {
        let path = file.to_ascii_lowercase();
        let base = path.rsplit('/').next().unwrap_or("");
        let ext = base.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
        match ext {
            "vue" | "svelte" | "astro" | "jsx" | "tsx" | "htm" | "html" => {
                selected.insert("check_web");
            }
            "ipynb" => {
                selected.insert(crate::notebook_edit::NAME);
            }
            // Avoid treating arbitrary manifests or prose as tabular input.
            _ if !matches!(ext, "txt" | "json" | "xml") && earendel_tables::is_table(base) => {
                selected.insert(dt::QUERY_TABLE);
            }
            _ => {}
        }
        if base.starts_with("test_")
            || base.contains(".test.")
            || base.contains(".spec.")
            || path.starts_with("tests/")
        {
            selected.insert("run_check");
        }
    }
    selected
}
