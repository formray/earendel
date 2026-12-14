//! The composer's Workspace lists (contract 1.37.0), read from Open WebUI while it stays the one
//! place they are kept (founder, 2026-12-04): what today's composer lists, through the same routes
//! of Open WebUI 0.11.4 its page calls (`apis/prompts` `getPrompts`, `apis/skills` `getSkillItems`).

use crate::model::{KnowledgeItem, KnowledgeKind, KnowledgeList, ModelChoice, ModelDefaults, PromptItem, PromptList, SkillItem, SkillList};
use crate::service::OpenWebUi;
use serde_json::Value;

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

/// `GET /api/v1/prompts/`: the active prompts, newest first (`Prompts.get_prompts`).
pub fn prompts(webui: &dyn OpenWebUi) -> Result<PromptList, String> {
    let answer = webui.get("/api/v1/prompts/")?;
    let rows = answer.as_array().ok_or("Open WebUI's prompts are not a list")?;
    let prompts = rows
        .iter()
        .filter_map(|p| Some(PromptItem { command: text(p, "command")?, name: text(p, "name").unwrap_or_default(), content: text(p, "content").unwrap_or_default() }))
        .collect();
    Ok(PromptList { prompts })
}

/// `GET /api/v1/skills/list?query=`: the first page (30, newest first) whose name, description, id
/// or author has `q` (`Skills.search_skills`); a blank `q` asks for the whole first page.
pub fn skills(webui: &dyn OpenWebUi, q: Option<&str>) -> Result<SkillList, String> {
    let path = match q.map(str::trim).filter(|q| !q.is_empty()) {
        Some(q) => format!("/api/v1/skills/list?query={}", encode(q)),
        None => "/api/v1/skills/list".to_string(),
    };
    let answer = webui.get(&path)?;
    let rows = answer.get("items").and_then(Value::as_array).ok_or("Open WebUI's skills are not a list")?;
    let skills = rows
        .iter()
        .filter_map(|s| {
            Some(SkillItem {
                id: text(s, "id")?,
                name: text(s, "name").unwrap_or_default(),
                description: text(s, "description").filter(|d| !d.trim().is_empty()),
                active: s.get("is_active").and_then(Value::as_bool).unwrap_or(true),
            })
        })
        .collect();
    Ok(SkillList { skills })
}

/// «#»'s knowledge for the typed text, as b17's composer asks for it (`searchKnowledgeBases`, then
/// `searchKnowledgeFiles`, the text whole, blank for all): the knowledge bases, then the files of the
/// person's knowledge, each with its knowledge base's name. Folders and a typed URL, which the same
/// menu lists, are the new chat's own.
pub fn knowledge(webui: &dyn OpenWebUi, q: Option<&str>) -> Result<KnowledgeList, String> {
    let q = encode(q.unwrap_or_default());
    let mut items = Vec::new();
    let bases = webui.get(&format!("/api/v1/knowledge/search?query={q}"))?;
    for k in bases.get("items").and_then(Value::as_array).ok_or("Open WebUI's knowledge is not a list")? {
        let Some(id) = text(k, "id") else { continue };
        let description = text(k, "description").filter(|d| !d.trim().is_empty());
        items.push(KnowledgeItem { kind: KnowledgeKind::Collection, id, name: text(k, "name").unwrap_or_default(), description });
    }
    let files = webui.get(&format!("/api/v1/knowledge/search/files?query={q}"))?;
    for f in files.get("items").and_then(Value::as_array).ok_or("Open WebUI's knowledge files are not a list")? {
        let Some(id) = text(f, "id") else { continue };
        let description = f.get("collection").and_then(|c| text(c, "name")).filter(|d| !d.trim().is_empty());
        items.push(KnowledgeItem { kind: KnowledgeKind::File, id, name: text(f, "filename").unwrap_or_default(), description });
    }
    Ok(KnowledgeList { items })
}

/// A query value: unreserved characters kept, every other byte `%XX`.
pub(crate) fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The Workspace models today's selector lists (`GET /api/models`, the page's `$models`): each entry
/// with a `base_model_id`, not switched off and not hidden; Arc's own pinned rows have none.
fn workspace_rows(answer: &Value) -> Result<Vec<(String, String, &Value)>, String> {
    let rows = answer.get("data").and_then(Value::as_array).ok_or("Open WebUI's models are not a list")?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            let info = row.get("info")?;
            let base = info.get("base_model_id").and_then(Value::as_str).filter(|b| !b.is_empty())?;
            let off = info.get("is_active").and_then(Value::as_bool) == Some(false) || info["meta"]["hidden"].as_bool() == Some(true);
            if off {
                return None;
            }
            Some((text(row, "id")?, base.to_string(), row))
        })
        .collect())
}

/// Earendel's own tools on Arc's pinned rows (the file tool, the sessions server): the new chat
/// offers them itself, so they are no selection of the composer's.
const EARENDEL_TOOL_IDS: [&str; 2] = ["write_file", "server:mcp:earendel-sessioni"];

/// What today's page selects on choosing the model of `row` (an entry of `GET /api/models`),
/// `Chat.svelte` on a model change: its tools, its skills that are on, its default filters among its
/// own, web search from its default features.
fn defaults_of(webui: &dyn OpenWebUi, row: &Value, active: &mut Option<Vec<String>>, cache: &SkillCache) -> ModelDefaults {
    let meta = &row["info"]["meta"];
    // A list of ids as the page reads it: absent or null is none; each id once, in its order.
    let ids = |key: &str| -> Option<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for id in meta[key].as_array()?.iter().filter_map(Value::as_str) {
            if !out.iter().any(|o| o == id) {
                out.push(id.to_string());
            }
        }
        Some(out)
    };
    let wanted = ids("skillIds").unwrap_or_default();
    let skills = if wanted.is_empty() {
        Vec::new()
    } else {
        let on = active.get_or_insert_with(|| turn_skills(webui, &[], cache).map(|s| s.into_iter().map(|s| s.id).collect()).unwrap_or_default());
        wanted.into_iter().filter(|s| on.contains(s)).collect()
    };
    ModelDefaults {
        tools: ids("toolIds").map(|t| t.into_iter().filter(|id| !EARENDEL_TOOL_IDS.contains(&id.as_str())).collect()),
        skills,
        filters: ids("defaultFilterIds").map(|wanted| {
            let has = |id: &str| row["filters"].as_array().is_some_and(|f| f.iter().any(|f| f["id"].as_str() == Some(id)));
            wanted.into_iter().filter(|id| has(id)).collect()
        }),
        web_search: meta["defaultFeatureIds"]
            .as_array()
            .filter(|_| truthy(&meta["capabilities"]["web_search"]))
            .map(|features| features.iter().any(|f| f.as_str() == Some("web_search"))),
    }
}

/// The composer's defaults on the host's own models (`arc`) from their pinned rows, and the person's
/// Workspace models whose base is one of them, each with its base's levels and availability, its own
/// name, description and vision (else the base's), and its defaults, as today's page fills them on
/// choosing it.
pub fn workspace_models(webui: &dyn OpenWebUi, arc: &mut [ModelChoice], cache: &SkillCache) -> Result<Vec<ModelChoice>, String> {
    let answer = webui.get("/api/models")?;
    let mut active: Option<Vec<String>> = None;
    let rows = answer.get("data").and_then(Value::as_array).ok_or("Open WebUI's models are not a list")?;
    for own in arc.iter_mut().filter(|m| m.base.is_none()) {
        let pinned = rows.iter().find(|r| r["id"].as_str() == Some(own.id.as_str()) && workspace_base(&r["info"]).is_none());
        if let Some(row) = pinned {
            own.defaults = Some(defaults_of(webui, row, &mut active, cache));
        }
    }
    let mut out = Vec::new();
    for (id, base_id, row) in workspace_rows(&answer)? {
        let Some(base) = arc.iter().find(|m| m.id == base_id && m.base.is_none()) else { continue };
        let meta = &row["info"]["meta"];
        out.push(ModelChoice {
            name: text(row, "name").or_else(|| text(&row["info"], "name")).unwrap_or_else(|| id.clone()),
            id,
            slot: None,
            label: None,
            quant: None,
            available: base.available,
            reason: base.reason.clone(),
            downloading: None,
            state: None,
            reasoning: base.reasoning.clone(),
            vision: meta["capabilities"]["vision"].as_bool().unwrap_or(base.vision),
            cloud: base.cloud,
            base: Some(base_id),
            description: text(meta, "description").filter(|d| !d.trim().is_empty()),
            defaults: Some(defaults_of(webui, row, &mut active, cache)),
        });
    }
    Ok(out)
}

/// The base of `row` when it is a Workspace model's (a `base_model_id`); Arc's pinned rows have none.
pub fn workspace_base(row: &Value) -> Option<&str> {
    row.get("base_model_id").and_then(Value::as_str).filter(|b| !b.is_empty())
}

/// A JSON value as JavaScript tests it.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// Whether `id` is one of the person's Workspace models, switched on, on a base the host serves
/// (`known`). Hidden ones too: hiding takes a model off today's selector, not out of the chats that
/// name it, and a turn on it runs.
pub fn is_workspace_model(webui: &dyn OpenWebUi, id: &str, known: &dyn Fn(&str) -> bool) -> Result<bool, String> {
    let Some(row) = webui.model_row(id)? else { return Ok(false) };
    let on = row.get("is_active").and_then(Value::as_bool) != Some(false);
    Ok(on && workspace_base(&row).is_some_and(known))
}

/// A Workspace model's own System Prompt (`params.system`), as Open WebUI keeps it; None for an id
/// that is not one, one with no prompt, or while Open WebUI cannot be read.
pub fn workspace_prompt(webui: &dyn OpenWebUi, id: &str) -> Option<String> {
    let row = webui.model_row(id).ok()??;
    workspace_base(&row)?;
    row["params"]["system"].as_str().filter(|s| !s.is_empty()).map(String::from)
}

/// An active skill as a turn uses it: the manifest's fields and, for a mentioned one, its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub content: String,
}

/// What the person's skills add to a turn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkillsEffect {
    /// Appended to the system message after a `\n`; None when there is nothing to add.
    pub system: Option<String>,
    /// `view_skill`, offered while the manifest lists a skill.
    pub tool: Option<Value>,
}

/// Today's skills effect (b17 middleware 2771-2909, native function calling with a session): every
/// active skill (`skills`, sorted by id) is either mentioned (`mentioned`: its whole text in
/// `<skill name=…>`) or listed in `<available_skills>` for `view_skill`.
pub fn skills_effect(skills: &[Skill], mentioned: &[String]) -> SkillsEffect {
    let mut sorted: Vec<&Skill> = skills.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    let mut parts = Vec::new();
    let mut manifest = String::new();
    for skill in sorted {
        if mentioned.contains(&skill.id) {
            parts.push(format!("<skill name=\"{}\">\n{}\n</skill>", skill.name, skill.content));
        } else {
            manifest.push_str(&format!(
                "<skill>\n<id>{}</id>\n<name>{}</name>\n<description>{}</description>\n</skill>\n",
                skill.id,
                skill.name,
                skill.description.as_deref().unwrap_or("")
            ));
        }
    }
    let tool = (!manifest.is_empty()).then(view_skill_tool);
    if !manifest.is_empty() {
        parts.push(format!("<available_skills>\n{manifest}</available_skills>"));
    }
    SkillsEffect { system: (!parts.is_empty()).then(|| parts.join("\n")), tool }
}

/// Open WebUI's `view_skill` as its engine request spells it (tools/builtin.py 3482).
pub fn view_skill_tool() -> Value {
    serde_json::json!({"type": "function", "function": {
        "name": "view_skill",
        "description": "Load the full instructions of a skill by its id from the available skills manifest.\nUse this when you need detailed instructions for a skill listed in <available_skills>.",
        "parameters": {"type": "object", "properties": {"id": {"type": "string", "description": "The id of the skill to load (as shown in the manifest)"}}, "required": ["id"]}
    }})
}

/// Today's mention tag (`<$id|label>`) reads as its label in the text the model gets, for a skill
/// the turn resolved (active); the native composer keeps the ids on the question
/// (`Message.skills`), so their names, each followed by a space, come before the person's words.
/// A skill switched off or gone adds nothing (today its raw tag stayed, with a label the host does
/// not keep).
pub fn mention_prefix(skills: &[Skill], named: &[String]) -> String {
    named
        .iter()
        .filter_map(|id| skills.iter().find(|s| &s.id == id))
        .map(|s| format!("{} ", s.name))
        .collect()
}

/// The skills read before: Open WebUI's list with the mark it had ([`OpenWebUi::stamp`]), and
/// each mentioned skill's text with the `updated_at` it was listed with. A turn asks for the list
/// again only when the mark moved (or there is none), and for a text only when its `updated_at`
/// moved or the list was read again for a new mark: an edit in Open WebUI applies at the next turn.
#[derive(Default)]
pub struct SkillCache {
    list: std::sync::Mutex<Option<(String, Value)>>,
    texts: std::sync::Mutex<std::collections::HashMap<String, (Value, String)>>,
}

fn locked<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The person's active skills as a turn reads them (b17 middleware 2832-2838): the list
/// (`GET /api/v1/skills/`, without their text) and the text of each one `mentioned`
/// (`GET /api/v1/skills/id/{id}`, unless `texts` has it at the listed `updated_at`). A mentioned
/// skill gone between the two reads (404) is left out; any other failure is the turn's reason.
pub fn turn_skills(webui: &dyn OpenWebUi, mentioned: &[String], cache: &SkillCache) -> Result<Vec<Skill>, String> {
    let mark = webui.stamp("skill");
    let kept = mark.as_ref().and_then(|m| locked(&cache.list).as_ref().filter(|(at, _)| at == m).map(|(_, list)| list.clone()));
    let answer = match kept {
        Some(list) => list,
        None => {
            let list = webui.get("/api/v1/skills/")?;
            if let Some(m) = mark {
                // A new mark may come from an edit within the same second: no text is trusted.
                locked(&cache.texts).clear();
                *locked(&cache.list) = Some((m, list.clone()));
            }
            list
        }
    };
    let rows = answer.as_array().ok_or("Open WebUI's skills are not a list")?;
    let mut skills = Vec::new();
    for row in rows {
        let Some(id) = text(row, "id") else { continue };
        if row.get("is_active").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let content = if mentioned.contains(&id) {
            let stamp = row.get("updated_at").cloned().unwrap_or(Value::Null);
            let known = locked(&cache.texts).get(&id).filter(|(at, _)| !at.is_null() && *at == stamp).map(|(_, t)| t.clone());
            match known {
                Some(t) => t,
                None => match webui.get(&format!("/api/v1/skills/id/{}", encode(&id))) {
                    Ok(whole) => {
                        let t = text(&whole, "content").unwrap_or_default();
                        locked(&cache.texts).insert(id.clone(), (stamp, t.clone()));
                        t
                    }
                    Err(e) if e.starts_with("HTTP Error 404") => continue,
                    Err(e) => return Err(e),
                },
            }
        } else {
            String::new()
        };
        skills.push(Skill { id, name: text(row, "name").unwrap_or_default(), description: text(row, "description"), content });
    }
    Ok(skills)
}

/// Today's `view_skill` (tools/builtin.py 3482): the skill's name and text by its id (lowercased, as
/// ids are kept), or why not, written as Open WebUI's `json.dumps` writes them (ENABLE_ORJSON off).
pub fn view_skill(webui: &dyn OpenWebUi, id: &str) -> String {
    let not_found = || skill_not_found(id);
    match webui.get(&format!("/api/v1/skills/id/{}", encode(&id.to_lowercase()))) {
        Ok(skill) if skill.get("is_active").and_then(Value::as_bool) == Some(true) => py_object(
            &[("name", &text(&skill, "name").unwrap_or_default()), ("content", &text(&skill, "content").unwrap_or_default())],
            false,
        ),
        Ok(_) => not_found(),
        Err(e) if e.starts_with("HTTP Error 404") => not_found(),
        Err(e) => py_object(&[("error", &e)], true),
    }
}

/// `view_skill`'s answer for an id it has no skill for.
pub fn skill_not_found(id: &str) -> String {
    py_object(&[("error", &format!("Skill '{id}' not found"))], true)
}

/// Python's `json.dumps` of a dict of strings: `{"k": "v", ...}`; `ascii` escapes every character
/// outside space..tilde as `\uXXXX` (`ensure_ascii`), otherwise only quotes, backslashes and controls.
fn py_object(pairs: &[(&str, &str)], ascii: bool) -> String {
    let body: Vec<String> = pairs.iter().map(|(k, v)| format!("{}: {}", py_string(k, ascii), py_string(v, ascii))).collect();
    format!("{{{}}}", body.join(", "))
}

fn py_string(s: &str, ascii: bool) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (ascii && !(' '..='~').contains(&c)) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_asked_for_as_a_query_value() {
        assert_eq!(encode("my model/1"), "my%20model%2F1");
        assert_eq!(encode("qwen3.5:9b"), "qwen3.5%3A9b");
    }

    #[test]
    fn strings_are_written_as_python_writes_them() {
        assert_eq!(py_object(&[("name", "Città \"x\"\n"), ("content", "a\\b\u{1}\u{7f}")], false), "{\"name\": \"Città \\\"x\\\"\\n\", \"content\": \"a\\\\b\\u0001\u{7f}\"}");
        assert_eq!(py_object(&[("error", "Città 😀\u{7f}")], true), "{\"error\": \"Citt\\u00e0 \\ud83d\\ude00\\u007f\"}");
    }
}
