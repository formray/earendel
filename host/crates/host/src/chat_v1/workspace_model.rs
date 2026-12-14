//! A Workspace model of the person's (Open WebUI, contract 1.37.0) in a turn of the new chat, as b17
//! runs one (docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/MODELS.md): the engine gets its base
//! model, its prompt comes first in the system message (Open WebUI's Ollama route,
//! `add_or_update_system_message`), and each of its parameters the chat does not set fills the
//! options (`apply_model_params_to_body`: only a key the request does not have). Its context and
//! keep-alive are the base's; its tools are the base's plus Open WebUI's built-ins as the bridge names
//! them for it (`super::builtins`).

use earendel_chat::model::ChatParams;
use earendel_chat::TurnSink;
use serde_json::Value;

/// A Workspace model a turn runs.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkspaceModel {
    /// The id the person chose, kept on the answer.
    pub id: String,
    /// The Arc model it runs on.
    pub base: String,
    /// Its System Prompt, variables not yet filled in; None when it has none.
    pub prompt: Option<String>,
    /// Its model parameters the chat's Controls know (`ChatParams::NAMES`); others (`num_ctx`,
    /// `keep_alive`, `think`, `format`, Open WebUI's own) are the base's in the new chat.
    pub params: ChatParams,
    /// Open WebUI's built-ins run in its turns (b17 `use_builtin_tools`): not when its capabilities
    /// turn them off or it calls tools the legacy way (`params.function_calling`).
    pub builtins: bool,
    /// The knowledge attached to it, as b17 lists it at the end of the system message for its
    /// knowledge tools ([`attached_knowledge`]); None when it has none or its built-ins are off.
    pub knowledge: Option<String>,
}

/// `id` read from Open WebUI ([`OpenWebUi::model_row`]: its database, so it answers while Open WebUI
/// is down), for an id that is not one of the host's models. `Ok(None)`: not a Workspace model (gone,
/// or never one: an old import's name), the turn goes on as before; `Err`: one the turn cannot run as
/// it is (switched off, on a model the host does not serve, Open WebUI's data not readable), the
/// reason in the person's words.
pub fn resolve(sink: &TurnSink, id: &str, serves: &dyn Fn(&str) -> bool) -> Result<Option<WorkspaceModel>, String> {
    let Some(webui) = sink.open_webui() else { return Ok(None) };
    let row = match webui.model_row(id) {
        Ok(Some(row)) => row,
        Ok(None) => return Ok(None),
        Err(e) => return Err(earendel_i18n::trf!("Non ho potuto leggere il modello «{}» da Open WebUI: {}", id, e)),
    };
    let Some(base) = earendel_chat::composer::workspace_base(&row) else { return Ok(None) };
    if row.get("is_active").and_then(Value::as_bool) == Some(false) {
        return Err(earendel_i18n::trf!("Il modello «{}» è spento in Open WebUI.", id));
    }
    if !serves(base) {
        return Err(earendel_i18n::trf!("Il modello «{}» usa {}, che Earendel non ha.", id, base));
    }
    let prompt = row["params"]["system"].as_str().filter(|s| !s.is_empty()).map(String::from);
    // As the chat's Controls read Open WebUI's: `max_tokens` is `num_predict`, a stop text a list,
    // a value of the wrong kind left out alone.
    let params = ChatParams::from_open_webui(&row["params"]);
    let builtins = uses_builtins(&row);
    let knowledge = if builtins { attached_knowledge(&row) } else { None };
    Ok(Some(WorkspaceModel { id: id.to_string(), base: base.to_string(), prompt, params, builtins, knowledge }))
}

/// b17's `use_builtin_tools` for a turn from the chat's page: the model's `capabilities.builtin_tools`
/// (default on) and a tool calling that is not `legacy`.
pub fn uses_builtins(row: &Value) -> bool {
    row["meta"]["capabilities"]["builtin_tools"].as_bool() != Some(false) && row["params"]["function_calling"] != "legacy"
}

/// The `<attached_knowledge>` block b17 appends to the system message (`process_chat_payload`, after
/// the skills), from the model's `meta.knowledge` (`get_attached_knowledge`, source `model`), when its
/// `builtinTools.knowledge` is on (default): one tag per item with a type and an id, the first of each
/// pair kept, its attributes escaped as Python's `html.escape`.
pub fn attached_knowledge(row: &Value) -> Option<String> {
    if row["meta"]["builtinTools"]["knowledge"].as_bool() == Some(false) {
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut tags = Vec::new();
    for item in row["meta"]["knowledge"].as_array().into_iter().flatten().filter(|i| i.is_object()) {
        let (kind, id) = (&item["type"], &item["id"]);
        if !truthy(kind) || !truthy(id) || !seen.insert((kind.to_string(), id.to_string())) {
            continue;
        }
        let mut attrs = format!(r#"type="{}" id="{}""#, escape(kind), escape(id));
        if truthy(&item["name"]) {
            attrs += &format!(r#" name="{}""#, escape(&item["name"]));
        }
        attrs += r#" source="model""#;
        tags.push(format!("<knowledge {attrs}/>"));
    }
    (!tags.is_empty()).then(|| format!("<attached_knowledge>\n{}\n</attached_knowledge>", tags.join("\n")))
}

/// Python's truth of a JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python's `html.escape(str(v), quote=True)` for a string or a number.
fn escape(v: &Value) -> String {
    let text = v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#x27;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const B17: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/");

    fn row() -> Value {
        serde_json::from_str(&std::fs::read_to_string(format!("{B17}model-reviewer-knowledge.json")).unwrap()).unwrap()
    }

    #[test]
    fn the_block_is_the_end_of_b17s_system_message_case_25() {
        let engine: Value = serde_json::from_str(std::fs::read_to_string(format!("{B17}engine-25.jsonl")).unwrap().lines().next().unwrap()).unwrap();
        let system = engine["body"]["messages"][0]["content"].as_str().unwrap();
        let block = attached_knowledge(&row()).expect("a model with knowledge attached");
        assert!(system.ends_with(&format!("</available_skills>\n{block}")), "after the skills, joined by one newline: {block}");
        assert!(block.starts_with("<attached_knowledge>\n<knowledge type=\"collection\" id=\"0bb427fd-"), "{block}");
    }

    #[test]
    fn items_are_kept_and_escaped_as_b17_keeps_them() {
        let with = |knowledge: Value| attached_knowledge(&json!({"meta": {"knowledge": knowledge}}));
        assert_eq!(with(json!(null)), None);
        assert_eq!(with(json!([])), None);
        assert_eq!(with(json!(["k1", {"id": "k1"}, {"type": "collection"}, {"type": "", "id": "k1"}])), None, "no type or no id: left out");
        assert_eq!(
            with(json!([{"type": "file", "id": "f\"1", "name": "R&D <notes> 'v2'"}, {"type": "file", "id": "f\"1", "name": "again"}, {"type": "note", "id": "n1", "name": ""}])).unwrap(),
            "<attached_knowledge>\n<knowledge type=\"file\" id=\"f&quot;1\" name=\"R&amp;D &lt;notes&gt; &#x27;v2&#x27;\" source=\"model\"/>\n<knowledge type=\"note\" id=\"n1\" source=\"model\"/>\n</attached_knowledge>"
        );
        let mut off = row();
        off["meta"]["builtinTools"] = json!({"knowledge": false});
        assert_eq!(attached_knowledge(&off), None, "builtinTools.knowledge off");
        off["meta"]["builtinTools"] = json!({"knowledge": true});
        assert!(attached_knowledge(&off).is_some());
    }

    #[test]
    fn built_ins_are_off_for_the_capability_or_legacy_tool_calling() {
        assert!(uses_builtins(&row()));
        assert!(uses_builtins(&json!({"meta": {"capabilities": null}, "params": {"function_calling": "native"}})));
        assert!(!uses_builtins(&json!({"meta": {"capabilities": {"builtin_tools": false}}, "params": {}})));
        assert!(!uses_builtins(&json!({"meta": {}, "params": {"function_calling": "legacy"}})));
    }
}
