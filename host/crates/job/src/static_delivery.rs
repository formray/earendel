//! An explicit page or data file is delivered directly in the project workspace.
//! The sandbox runtime remains available to jobs that actually request a program.
use crate::jobs_host::{Workspace, JR};
use crate::jobs_py::s;
use earendel_sandbox::check_profile::CheckProfile;
use pycompat::{pyre, re::I};
use serde_json::{json, Value};

pub(crate) use earendel_core::developer_intent::static_file_format as format;

/// An expressly requested one-page delivery, excluding programs that consume HTML.
pub(crate) fn single_html_page(request: &str) -> bool {
    format(request) == Some("html") && (earendel_core::developer_intent::named_static_output(request).is_some() || pyre!(concat!(
        r"\b(?:(?:single|one|standalone|self[- ]contained)[- ]+(?:self[- ]contained\s+)?(?:html\s+(?:page|file)|web\s+page)|",
        r"(?:singol[oa]|unic[oa])\s+(?:pagina|file)\s+(?:web|html)|",
        r"(?:pagina|file)\s+html\s+(?:singol[oa]|unic[oa]))\b"), I).is_search(request))
}

/// A ZIP can contain a browser entry point without being a single-file handover.
/// Require the opening instruction, not just a filename that could be input data.
pub(crate) fn opens_index(request: &str) -> bool {
    use earendel_core::developer_intent as intent;
    intent::opens_browser_entry(request)
        && !intent::requests_cli(request) && !intent::names_runtime(request)
        && !pyre!(r"\b(?:server|backend|parser|npm|node|vite|webpack|script|converter|convertitore)\b", I).is_search(request)
}

/// Resolve the deliverable once using the user's requested name and the workspace files.
pub(crate) fn entry(format: &str, paths: &[String], request: &str, named_output: Option<&str>) -> Option<String> {
    let matches_format = |path: &str| {
        let ext = std::path::Path::new(path).extension().and_then(|s| s.to_str()).unwrap_or("");
        ext.eq_ignore_ascii_case(format) || (format == "html" && ext.eq_ignore_ascii_case("htm"))
    };
    if let Some(path) = named_output.filter(|path| matches_format(path)) {
        return Some(path.to_owned());
    }
    let mut candidates = paths.iter().filter(|path| matches_format(path));
    match (candidates.next(), candidates.next()) {
        (Some(path), None) => Some(path.clone()),
        (Some(_), Some(_)) if pyre!(r"\b(?:singl[eo]|singol[oa]|unic[oa]|one|standalone)\b", I).is_search(request) => None,
        _ => Some(if format == "html" { "index.html".to_owned() } else { format!("output.{format}") }),
    }
}

pub(crate) fn check_text(workspace: &dyn Workspace, path: &str) -> JR<Value> {
    if !crate::developer_checker::source_paths(workspace).iter().any(|p| p == path) {
        return Ok(json!({"ok":false,"reason":"missing_static_file"}));
    }
    let content = workspace.read_file(&s(path))?;
    let text = content.as_str().unwrap_or("");
    if text.trim().is_empty() {
        return Ok(json!({"ok":false,"reason":"empty_static_file"}));
    }
    if path.to_ascii_lowercase().ends_with(".json") {
        if let Err(error) = serde_json::from_str::<Value>(text) {
            return Ok(json!({"ok":false,"reason":"invalid_json","stderr":error.to_string()}));
        }
    }
    Ok(json!({"ok":true,"bytes":text.len()}))
}

/// The request itself asks for something online: a web address, a CDN, «da internet».
pub(crate) fn online_requested(request: &str) -> bool {
    pyre!(r"https?://|\bcdn\b|\b(?:da|via|su|from|over|via\s+the)\s+(?:internet|web|rete)\b|\bonline\b", I).is_search(request)
}

/// A browser result whose only faults are resources taken from the internet counts as a pass when
/// the request asks for them; otherwise (the default) an offline page must not need them.
pub(crate) fn internet_as_requested(request: &str, mut result: Value) -> Value {
    let faults: Vec<&Value> = result["console"].as_array().map(|c| c.iter().filter(|e| e["kind"] != "alert").collect()).unwrap_or_default();
    let only_internet = !faults.is_empty() && faults.iter().all(|e| e["kind"] == "offline")
        && result["missing"].as_array().is_none_or(Vec::is_empty);
    if result["reason"] == "page_errors" && only_internet && online_requested(request) {
        result["ok"] = json!(true);
        result["reason"] = Value::Null;
    }
    result
}

pub(crate) fn print_requested(request: &str) -> bool {
    pyre!(r"\b(?:print(?:able|ing|ed)?|stamp(?:a|are|abile|abili|ato|ata)|a4)\b", I).is_search(request)
}

fn screen_facts(page: &Value) -> Vec<String> {
    use earendel_i18n::{tr, trf};
    let mut facts = Vec::new();
    let observed = page["reason"] != "no_frames" && page["frames"] != 0;
    if observed && page["flat_colour"] == true {
        facts.push(tr("La pagina mostra un solo colore.").into());
    }
    for row in crate::jobs_py::list(&page["drawing"]).iter().filter(|_| observed) {
        let number = &row["canvas"];
        if row["context"] == "none" {
            facts.push(trf!("Il canvas {} non ha aperto un contesto di disegno.", number));
        } else if row["blank"] == true {
            facts.push(trf!("I pixel campionati del canvas {} hanno un solo colore.", number));
        }
    }
    for row in crate::jobs_py::list(&page["console"]) {
        let Some(message) = row["text"].as_str() else { continue };
        match row["kind"].as_str() {
            Some("console" | "exception" | "rejection") => facts.push(trf!("Errore nella console: {}", message)),
            Some("resource") => facts.push(trf!("Richiesta non riuscita: {}", message)),
            _ => {}
        }
    }
    // Uncaptured device errors can leave a moving HUD over an empty canvas. Both
    // check_web and the final check consume these facts. Keep one copy per error
    // in the model's input, separate from console errors and their offline policy.
    for message in crate::jobs_py::list(&page["webgpu"]).iter().filter_map(Value::as_str) {
        facts.push(format!("WebGPU · {message}"));
    }
    for path in crate::jobs_py::list(&page["missing"]).iter().filter_map(Value::as_str) {
        facts.push(trf!("Risorsa mancante: {}", path));
    }
    for url in crate::jobs_py::list(&page["internet"]).iter().filter_map(Value::as_str) {
        facts.push(trf!("Risorsa online: {}", url));
    }
    for path in crate::jobs_py::list(&page["blocked"]).iter().filter_map(Value::as_str) {
        facts.push(trf!("Richiesta bloccata: {}", path));
    }
    facts
}

/// Observations from the final pixels, the browser and its A4 print operation.
pub(crate) fn page_facts(page: &Value) -> Vec<String> {
    use earendel_i18n::{tr, trf};
    let mut facts = screen_facts(page);
    if let Some(count) = page["print"]["pages"].as_u64() {
        facts.push(trf!("Pagine A4: {}.", count));
        if page["print"]["last_nearly_empty"] == true {
            facts.push(tr("L’ultima pagina è quasi vuota (segni visibili su al massimo il 5% delle righe campionate).").into());
        } else if page["print"]["last_nearly_empty"] == false {
            facts.push(tr("I segni visibili sull’ultima pagina occupano più del 5% delle righe campionate.").into());
        } else {
            facts.push(tr("Copertura dell’ultima pagina non misurata.").into());
        }
    } else if page["print"]["unavailable"] == true {
        facts.push(tr("Numero di pagine A4 non disponibile.").into());
    }
    facts
}

impl crate::developer_job::Job {
    pub(crate) fn page_notice(&self, checks: &[Value]) -> Option<Value> {
        self.with_state(|state| {
            if state.tl.page_facts_told || state.tl.limit_reached.is_some() {
                return None;
            }
            let print_wanted = print_requested(self.inputs.request().unwrap_or(""));
            let mut observations = Vec::new();
            for row in checks.iter().filter(|row| row["profile"] == CheckProfile::CheckWeb.as_str()) {
                // Normal A4 pagination stays in the receipt. Only explicit print requests
                // or an observed issue warrant another model turn.
                if !print_wanted && row["ok"] == true && row["print"]["pages"].as_u64().is_some_and(|n| n > 0)
                    && row["print"]["last_nearly_empty"] == false && screen_facts(row).is_empty()
                {
                    continue;
                }
                let facts = crate::jobs_py::list(&row["observations"]);
                let what = format!("{} {}", CheckProfile::CheckWeb.as_str(), row["path"].as_str().unwrap_or(""));
                if !state.tl.ran.iter().any(|run| run["what"] == what && run["observations"] == row["observations"]) {
                    observations.extend_from_slice(facts);
                }
            }
            if observations.is_empty() {
                return None;
            }
            state.tl.page_facts_told = true;
            Some(json!({"reason":"page_facts", "observations":observations,
                "detail":"The browser observed these facts. If you want to change the page, edit it now. Calling finish again delivers it with the latest observations."}))
        })
    }
}
