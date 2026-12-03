//! Port of `scripts/file_contract.py`: conservative file-action intent and verifiable tool
//! receipts; no model verdicts.

use earendel_i18n::tr;
use crate::developer_intent::{self as di, Routes};
use crate::frontend_prototype::{
    bad_contract, frontend_prototype, has_lone_surrogate, is_lone_surrogate, SURROGATE_BASE, py_json_loads, verify_prototype, Loads,
    FRONTEND_ID, FRONTEND_INPUT_ERROR, FRONTEND_INSTRUCTION, FRONTEND_UNAVAILABLE,
};
use crate::py::{get, list, truthy};
use pycompat::json::{float_repr, write_str};
use pycompat::pyre;
use pycompat::re::{Re, I, S};
use pycompat::text::{lower, lstrip, strip};
use serde_json::{json, Map, Value};

pub const SKILL_ID: &str = "document.text.export";
pub const SKILL_VERSION: &str = "1.0.0";
pub const SKILL_INPUT_ERROR: &str = "Per esportare il testo esatto, usa un solo blocco ```text con 1\u{2013}4096 byte UTF-8 e un nome come nota.txt (lettere, numeri, trattino o underscore).";
pub const SKILL_UNAVAILABLE: &str = "Esportazione TXT esatta non disponibile: verifica accesso, modello locale e strumenti Earendel aggiornati.";
pub const FILE_FAILURE: &str = "Non ho creato il file: in questa chat non ne \u{e8} stato salvato nessuno.";
pub const FILE_INSTRUCTION: &str = "Questa richiesta richiede un allegato reale. Chiama write_file adesso con il contenuto completo richiesto e un nome con estensione {suffix}, o quella del formato chiesto se \u{e8} un altro (per esempio .tex per LaTeX, .sql per SQL); per cambiare un file gi\u{e0} creato in questa chat usa il suo stesso nome. Usa il contesto della conversazione. Non sostituire lo strumento con istruzioni o dichiarazioni di successo. Il salvataggio sul Mac avviene solo quando la persona usa Scarica.";
pub const SKILL_FILE_INSTRUCTION: &str = "Questa richiesta TXT usa il testo e il nome gi\u{e0} acquisiti e validati dal server. Chiama write_file senza argomenti adesso; non copiare n\u{e9} riscrivere il testo negli argomenti. Attendi il risultato dello strumento prima di dichiarare un allegato. Il salvataggio sul Mac avviene solo quando la persona usa Scarica.";
/// [`FILE_INSTRUCTION`] and [`SKILL_FILE_INSTRUCTION`] in the English app (2026-11-29).
pub const FILE_INSTRUCTION_EN: &str = "This request needs a real attachment. Call write_file now with the complete requested content and a name with the {suffix} extension, or the one of the format asked for if it is another (for example .tex for LaTeX, .sql for SQL); to change a file already made in this chat use its same name. Use the conversation's context. Do not replace the tool with instructions or claims of success. Saving on the Mac happens only when the person uses Download.";
pub const SKILL_FILE_INSTRUCTION_EN: &str = "This TXT request uses the text and the name already acquired and validated by the server. Call write_file with no arguments now; do not copy or rewrite the text in the arguments. Wait for the tool's result before declaring an attachment. Saving on the Mac happens only when the person uses Download.";
pub const LITERAL: &str = "(?:con questo testo esatto|contenente esattamente|with this exact text|containing exactly)";

fn text_header() -> &'static Re {
    static RE: std::sync::LazyLock<Re> = std::sync::LazyLock::new(|| {
        Re::compile(
            &format!(
                r"(?:crea|esporta|salva) un file TXT(?: chiamato (?P<it>[^\n]+?))? {LITERAL}:\s*\n|(?:create|export|save) a TXT file(?: named (?P<en>[^\n]+?))? {LITERAL}:\s*\n"
            ),
            I,
        )
    });
    &RE
}

fn literal_colon() -> &'static Re {
    static RE: std::sync::LazyLock<Re> = std::sync::LazyLock::new(|| Re::compile(&format!(r"{LITERAL}\s*:"), I));
    &RE
}

fn format_re() -> &'static Re {
    pyre!(r"\b(pdf|csv|txt|md|json|html|docx|xlsx|pptx|epub|py|js|ts|css|xml|yaml|yml|sh|swift|rs)\b", I)
}

fn content_start() -> &'static Re {
    pyre!(
        concat!(
            r"\b(?:contenente|contenenti|containing|con\s+(?:(?:il|questo|seguente)\s+)?testo|",
            r"with\s+(?:(?:the|this|following)\s+)?text)\b"
        ),
        I
    )
}

fn action() -> &'static Re {
    pyre!(
        concat!(
            r"\b(?:crea(?:re|rmi|mi|lo)?|genera(?:re|rmi|mi|lo)?|prepara(?:re|rmi|mi|lo)?|fammi|farmi|fai|fallo|",
            r"salva(?:re|rmi|mi|lo)?|esporta(?:re|rmi|mi|lo)?|converti(?:re|mi|lo)?|trasforma(?:re|mi|lo)?|",
            r"costruisc\w*|costruire|metti\w*|mettere|dammi|vorrei|voglio|create|generate|make|save|export|convert|prepare|give me|i want)\b"
        ),
        I
    )
}

fn discussion() -> &'static Re {
    pyre!(
        concat!(
            r"\b(?:non\s+(?:\w+\s+){0,2}(?:crea\w*|costru\w*|mett\w*|genera\w*|salva\w*|esporta\w*|voglio)|",
            r"senza\s+(?:creare|costruire|mettere|generare|salvare)|do not|don['’]t|without\s+(?:creating|saving)|",
            r"come\s+(?:(?:si|posso|faccio\s+a)\s+)?(?:creare|crea|costru\w*|mett\w*|generare|salvare|esportare)|",
            r"how\s+(?:to|do|can)|spiega|spiegami|explain|tutorial|istruzioni|instructions|",
            r"cosa significa|what does)\b"
        ),
        I
    )
}

/// Python `repr` of a str (quote choice and escapes of `str.__repr__`).
fn py_repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if !repr_printable(c) => {
                let n = if is_lone_surrogate(c) { c as u32 - SURROGATE_BASE + 0xD800 } else { c as u32 };
                out.push_str(&match n {
                    0..=0xff => format!("\\x{n:02x}"),
                    0x100..=0xffff => format!("\\u{n:04x}"),
                    _ => format!("\\U{n:08x}"),
                });
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `str.isprintable()` for one character, without Unicode tables for unassigned code points:
/// control (Cc), separators other than space (Zs/Zl/Zp), common format (Cf) and private use (Co).
fn repr_printable(c: char) -> bool {
    // Python's str.isprintable() from the 3.12 (Unicode 15.0) tables; mapped lone surrogates (D4)
    // are never printable.
    !is_lone_surrogate(c) && pycompat::text::is_printable(c)
}

/// Python `repr` of a JSON value (as an element of a list or dict).
fn py_repr(v: &Value) -> String {
    match v {
        Value::String(s) => py_repr_str(s),
        Value::Array(items) => format!("[{}]", items.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter().map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr(v))).collect::<Vec<_>>().join(", ")
        ),
        other => py_str(other),
    }
}

/// `str(value)`.
pub fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_f64() => float_repr(n.as_f64().unwrap(), true),
        Value::Number(n) => n.to_string(),
        other => py_repr(other),
    }
}

/// `'\n'.join(str(p.get('text') or '') for p in value if isinstance(p, dict))`.
fn join_parts(parts: &[Value]) -> String {
    parts
        .iter()
        .filter(|p| p.is_object())
        .map(|p| {
            let t = get(p, "text");
            if truthy(t) {
                py_str(t)
            } else {
                String::new()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `_file_text`.
pub fn file_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Array(parts) => join_parts(parts),
        _ => String::new(),
    }
}

/// `current_text`: the direct user message, else the last user message.
pub fn current_text(body: &Value) -> String {
    let direct = get(body, "user_message");
    let text = if direct.is_object() { file_text(get(direct, "content")) } else { file_text(direct) };
    if !text.is_empty() {
        return text;
    }
    list(get(body, "messages"))
        .iter()
        .rev()
        .find(|m| m.is_object() && get(m, "role").as_str() == Some("user"))
        .map(|m| file_text(get(m, "content")))
        .unwrap_or_default()
}

fn base_contract() -> Map<String, Value> {
    let mut contract = Map::new();
    contract.insert("operation".into(), json!("write_file"));
    contract.insert("suffix".into(), json!(".txt"));
    contract.insert("skill_id".into(), json!(SKILL_ID));
    contract.insert("skill_version".into(), json!(SKILL_VERSION));
    contract
}

/// Select only the documented literal-block entry. Payload never supplies intent.
pub fn text_export(body: &Value) -> Option<Value> {
    let text = current_text(body).replace("\r\n", "\n");
    let outer = text.split("```").next().unwrap_or("");
    // Inline legacy exact-content exports are not the new colon/block entry.
    if discussion().is_search(outer)
        || !pyre!(r"\s*(?:crea|esporta|salva|create|export|save)\b", I).is_match(outer)
        || !pyre!(r"\bTXT\b", I).is_search(outer)
        || !literal_colon().is_search(outer)
    {
        return None;
    }
    let contract = base_contract();
    let bad = || Some(bad_contract(&contract));
    let stripped = lstrip(&text);
    let Some(m) = text_header().match_(stripped) else { return bad() };
    let name = m.name("it").filter(|s| !s.is_empty()).or(m.name("en").filter(|s| !s.is_empty())).unwrap_or("nota.txt");
    if !pyre!(r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}\.txt").is_fullmatch(name) {
        return bad();
    }
    let block = &stripped[m.end()..];
    // Exclude exactly the two framing LFs; preserve every payload code point.
    let fenced = pyre!(r"```(?:text|txt)\n(.*?)\n```[ \t\n]*", S).fullmatch(block);
    let Some(fenced) = fenced else { return bad() };
    let content = fenced.group(1).unwrap_or("");
    if pyre!(r"(?m)^```").is_search(content) || has_lone_surrogate(content) {
        return bad();
    }
    let size = content.len();
    if strip(content).is_empty()
        || !(1..=4096).contains(&size)
        || content.contains('\u{feff}')
        || content.chars().any(|c| (c as u32) < 32 && c != '\t' && c != '\n')
    {
        return bad();
    }
    let direct = get(body, "user_message");
    if truthy(get(body, "files")) || (direct.is_object() && truthy(get(direct, "files"))) {
        return bad();
    }
    let mut out = contract;
    out.insert("name".into(), json!(name));
    out.insert("content".into(), json!(content));
    Some(Value::Object(out))
}

/// Discard client tool/feature authority before Open WebUI snapshots payload tools.
///
/// `Err` is Python's `ValueError(skill_input_error(contract))` for an invalid contract,
/// or a `TypeError` text when `body['messages']` cannot be iterated.
pub fn restrict_text_export(body: &mut Value, contract: &Value) -> Result<(), String> {
    if truthy(get(contract, "skill_error")) {
        return Err(skill_input_error(contract).to_string());
    }
    let text = current_text(body);
    // This operation needs only this user's supplied block. Old attachments,
    // tool exchanges and document instructions are not skill inputs.
    let mut messages: Vec<Value> = match body.get("messages") {
        None => Vec::new(),
        Some(Value::Array(items)) => {
            items.iter().filter(|m| m.is_object() && get(m, "role").as_str() == Some("system")).cloned().collect()
        }
        Some(Value::String(_) | Value::Object(_)) => Vec::new(),
        Some(_) => return Err("TypeError: messages is not iterable".into()),
    };
    messages.push(json!({"role": "user", "content": text}));
    let Some(map) = body.as_object_mut() else { return Err("TypeError: body is not a dict".into()) };
    map.insert("messages".into(), Value::Array(messages));
    for key in [
        "tools", "functions", "function_call", "tool_choice", "tool_servers", "terminal_id", "skill_ids", "folder_id",
        "files", "metadata", "model_item", "earendel_file_contract", "skill_id", "skill_version",
    ] {
        map.shift_remove(key);
    }
    map.insert("tool_ids".into(), json!(["write_file"]));
    map.insert("features".into(), json!({}));
    Ok(())
}

/// A tool output as JSON: lists of parts are joined; strings parsed with Python's `json.loads`.
fn output_value(value: &Value) -> Option<Value> {
    let value = match value {
        Value::Array(parts) => Value::String(join_parts(parts)),
        other => other.clone(),
    };
    match value {
        Value::String(s) => py_json_loads(&s, Loads { reject_duplicates: false, reject_constants: false }).ok(),
        other => Some(other),
    }
}

/// A workspace handoff needs the model's explicit tool call after the writer refused.
pub fn workspace_request(message: &Value, chat: &str, assistant: &str) -> Option<&'static str> {
    let output = message["output"].as_array()?;
    let mut calls = std::collections::HashMap::new();
    let mut refusal = None;
    for item in output {
        let Some(id) = item["call_id"].as_str().filter(|s| !s.is_empty()) else { continue };
        if item["type"] == "function_call" {
            if let Some(name) = item["name"].as_str() { calls.insert(id, name); }
            continue;
        }
        if item["type"] != "function_call_output" || item["status"] != "completed" { continue; }
        let Some(name) = calls.remove(id) else { continue };
        let Some(value) = output_value(&item["output"]) else { continue };
        if value["operation"] != name { continue; }
        match name {
            "write_file" => {
                refusal = match (value["ok"].as_bool(), value["refused"].as_str()) {
                    (Some(false), Some("file_conflict")) => Some("file_conflict"),
                    (Some(false), Some("format")) => Some("format"),
                    _ => None,
                };
            }
            "continue_in_workspace" if value["ok"] == true && value["chat_id"] == chat
                && value["message_id"] == assistant && refusal.is_some()
                && value["previous_refusal"].as_str() == refusal => return refusal,
            _ => {}
        }
    }
    None
}

/// A format refusal can be recovered by a subsequent successful write. A conflicting
/// write is a different file that the single-attachment tool could not deliver.
pub fn write_refusal(message: &Value) -> Option<String> {
    let output = list(get(message, "output"));
    let writers: Vec<&str> = output.iter().filter(|item|
        get(item, "type") == "function_call" && get(item, "name") == "write_file"
    ).filter_map(|item| get(item, "call_id").as_str()).collect();
    let mut refusal = None;
    for item in output {
        if get(item, "type") != "function_call_output"
            || !get(item, "call_id").as_str().is_some_and(|id| writers.contains(&id))
        {
            continue;
        }
        let Some(value) = output_value(get(item, "output")) else { continue };
        if get(&value, "operation") != "write_file" { continue; }
        if get(&value, "ok") == &Value::Bool(true) {
            if truthy(get(get(&value, "file"), "id")) && truthy(get(&value, "sha256")) {
                refusal = None;
            }
        } else if get(&value, "ok") == &Value::Bool(false) {
            let Some(text) = get(&value, "message").as_str().filter(|s| !s.trim().is_empty()) else { continue };
            match get(&value, "refused").as_str() {
                Some("file_conflict") => return Some(text.to_owned()),
                Some("format") => refusal = Some(text.to_owned()),
                _ => {}
            }
        }
    }
    refusal
}

/// Only fixed structured writer errors; never persist provider exception text.
pub fn skill_tool_error(message: &Value) -> Option<String> {
    for item in list(get(message, "output")) {
        if !item.is_object() || get(item, "type").as_str() != Some("function_call_output") {
            continue;
        }
        let Some(value) = output_value(get(item, "output")) else { continue };
        if let Some(e) = get(&value, "skill_error").as_str() {
            if value.is_object() && matches!(e, "input_mismatch" | "permission_denied" | "storage_failed" | "invalid_design") {
                return Some(e.to_string());
            }
        }
    }
    None
}

pub fn skill_input_error(contract: &Value) -> &'static str {
    if get(contract, "skill_id").as_str() == Some(FRONTEND_ID) {
        tr(FRONTEND_INPUT_ERROR)
    } else {
        tr(SKILL_INPUT_ERROR)
    }
}

pub fn skill_unavailable(contract: &Value) -> &'static str {
    if get(contract, "skill_id").as_str() == Some(FRONTEND_ID) {
        tr(FRONTEND_UNAVAILABLE)
    } else {
        tr(SKILL_UNAVAILABLE)
    }
}

/// `payload` is the Python bytes (None when it was not bytes). `Err` = Python KeyError /
/// UnicodeEncodeError raised on a malformed text contract.
pub fn skill_payload_matches(payload: Option<&[u8]>, contract: &Value) -> Result<bool, String> {
    if get(contract, "skill_id").as_str() == Some(FRONTEND_ID) {
        return Ok(verify_prototype(payload, contract));
    }
    if !(get(contract, "skill_id").as_str() == Some(SKILL_ID) && get(contract, "skill_version").as_str() == Some(SKILL_VERSION)) {
        return Ok(false);
    }
    let Some(content) = contract.get("content") else { return Err("KeyError: 'content'".into()) };
    let Some(content) = content.as_str() else { return Err("AttributeError: content has no encode".into()) };
    if has_lone_surrogate(content) {
        return Err("UnicodeEncodeError: surrogates not allowed".into());
    }
    Ok(payload == Some(content.as_bytes()))
}

/// The instruction for the model; `Err` = Python KeyError when a free-form contract has no suffix.
/// What a file turn that names a web page is told besides [`FILE_INSTRUCTION`]: read first, then write.
pub const WEB_FILE_NOTE: &str = "La richiesta nomina una pagina, un sito o il web: leggili prima con fetch_url o search_web, poi chiama write_file con il contenuto.";
pub const WEB_FILE_NOTE_EN: &str = "The request names a page, a site or the web: read them first with fetch_url or search_web, then call write_file with the content.";

/// Formats that look like a domain's ending in «nome.pdf»: a file name, not a site.
const NOT_DOMAINS: [&str; 23] = [
    "pdf", "csv", "txt", "md", "json", "html", "htm", "docx", "xlsx", "pptx", "doc", "xls", "py", "js", "ts", "css", "xml", "yaml",
    "yml", "sh", "swift", "rs", "epub",
];

/// The request names a web page to read: a URL, a domain («earendel.io»), the web or a site. A file
/// turn that does keeps the web tools (live 2026-11-29: «earendel.io dovresti consultare e scrivermi ora
/// il pdf» is one request, read the page and make the file). Python: file_contract.names_web_source.
pub fn names_web_source(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let named = |w: &str| matches!(w, "web" | "website" | "sito" | "online" | "internet" | "cercalo" | "cercala" | "cerca" | "search" | "url" | "link");
    if words.into_iter().any(named) {
        return true;
    }
    text.split_whitespace().any(|token| {
        let token = token.trim_matches(|c: char| !c.is_alphanumeric() && c != '/' && c != '.' && c != ':').trim_end_matches('.');
        token.contains("://") || token.to_lowercase().starts_with("www.") || token.rsplit_once('.').is_some_and(|(stem, tld)| {
            !stem.is_empty() && (2..=6).contains(&tld.len()) && tld.chars().all(|c| c.is_ascii_lowercase()) && !NOT_DOMAINS.contains(&tld)
        })
    })
}

pub fn file_instruction(contract: &Value) -> Result<String, String> {
    if get(contract, "skill_id").as_str() == Some(FRONTEND_ID) {
        return Ok(earendel_i18n::pick(FRONTEND_INSTRUCTION, crate::frontend_prototype::FRONTEND_INSTRUCTION_EN).to_string());
    }
    if truthy(get(contract, "skill_id")) {
        return Ok(earendel_i18n::pick(SKILL_FILE_INSTRUCTION, SKILL_FILE_INSTRUCTION_EN).to_string());
    }
    let Some(suffix) = contract.get("suffix") else { return Err("KeyError: 'suffix'".into()) };
    Ok(earendel_i18n::pick(FILE_INSTRUCTION, FILE_INSTRUCTION_EN).replace("{suffix}", &py_str(suffix)))
}

/// Only action turns. Historical mentions alone never authorize a write.
///
/// Exact skill formats come first. Then the router's decision for this message
/// selects; the keyword rules below decide only when no model has read it.
pub fn requested_file_with(body: &Value, use_routes: bool, routes: &Routes) -> Option<Value> {
    if let Some(skill) = frontend_prototype(body).or_else(|| text_export(body)) {
        return Some(skill);
    }
    let route = if use_routes { di::route_of(body, None, routes) } else { None };
    if let Some(route) = route {
        let route = route.value;
        if get(&route, "route").as_str() != Some("file") {
            return None;
        }
        let mut suffix = keyword_suffix(body);
        if truthy(get(&route, "file_format")) {
            suffix = format!(".{}", py_str(get(&route, "file_format")));
        }
        if suffix.is_empty() {
            suffix = ".txt".into();
        }
        return Some(json!({"operation": "write_file", "suffix": suffix}));
    }
    if di::developer_request(body, false, routes).is_some_and(|c| truthy(&c)) {
        return None;
    }
    keyword_file(body, true)
}

/// `requested_file(body)` with the router memo.
pub fn requested_file(body: &Value, routes: &Routes) -> Option<Value> {
    requested_file_with(body, true, routes)
}

/// `_keyword_suffix`.
pub fn keyword_suffix(body: &Value) -> String {
    keyword_file(body, false).and_then(|c| c["suffix"].as_str().map(str::to_string)).unwrap_or_default()
}

fn last_format(text: &str) -> Option<String> {
    format_re().findall(text).last().map(|f| format!(".{}", lower(f.one())))
}

/// `_keyword_file`.
pub fn keyword_file(body: &Value, require_action: bool) -> Option<Value> {
    let messages = list(get(body, "messages"));
    let direct = get(body, "user_message");
    let mut text = if direct.is_object() { file_text(get(direct, "content")) } else { file_text(direct) };
    if text.is_empty() {
        text = messages
            .iter()
            .rev()
            .find(|m| m.is_object() && get(m, "role").as_str() == Some("user"))
            .map(|m| file_text(get(m, "content")))
            .unwrap_or_default();
    }
    // Quoted examples and code are data, not imperative requests.
    let intent = pyre!(r#"```.*?```|["“].*?["”]"#, S).sub("", &text, 0);
    // A document can contain instructions; that noun is not itself a request
    // for advice about creating files. Keep negation/how-to guards intact.
    let intent = pyre!(
        concat!(
            r"\b(?:con|contenente|contenenti|containing|with)\s+",
            r"(?:(?:queste|le|seguenti|delle|these|the|following)\s+)*",
            r"(?:istruzioni|instructions|tutorial)\b"
        ),
        I
    )
    .sub("", &intent, 0);
    if require_action && (discussion().is_search(&intent) || !action().is_search(&intent)) {
        return None;
    }
    // An explicitly introduced document payload is data: its format words do
    // not override the output format in the preceding creation request.
    let request_clause = content_start().split_str(&intent, 1).into_iter().next().unwrap_or_default();
    let mut suffix = last_format(&request_clause).unwrap_or_default();
    if suffix.is_empty()
        && pyre!(r"\b(?:salvalo|esportalo|crealo|fallo|save it|export it|create it)\b", I).is_search(&intent)
    {
        for message in messages.iter().rev() {
            if !message.is_object() || !crate::py::str_in(get(message, "role"), &["user", "assistant"]) {
                continue;
            }
            let prior = file_text(get(message, "content"));
            if prior == text {
                continue;
            }
            if let Some(found) = last_format(&prior) {
                suffix = found;
                break;
            }
        }
    }
    if suffix.is_empty() && pyre!(r"\b(?:file|nota|documento|note|document)\b", I).is_search(&intent) {
        suffix = ".txt".into();
    }
    if suffix.is_empty() {
        None
    } else {
        Some(json!({"operation": "write_file", "suffix": suffix}))
    }
}

/// A hashable stand-in for a Python dict key taken from JSON (`card['id']`).
fn key_of(v: &Value) -> String {
    let mut out = String::new();
    match v {
        Value::String(s) => write_str(&mut out, s, false),
        other => out.push_str(&other.to_string()),
    }
    out
}

/// Pair structured successful receipts with their actual write_file call.
pub fn receipts(message: &Value) -> Vec<Value> {
    let output = list(get(message, "output"));
    let calls: Vec<&Value> = output
        .iter()
        .filter(|i| {
            i.is_object() && get(i, "type").as_str() == Some("function_call") && get(i, "name").as_str() == Some("write_file")
        })
        .map(|i| get(i, "call_id"))
        .collect();
    let mut found: Vec<(String, Value)> = Vec::new();
    for item in output {
        if !item.is_object() || get(item, "type").as_str() != Some("function_call_output") {
            continue;
        }
        if !calls.contains(&get(item, "call_id")) || get(item, "status").as_str() != Some("completed") {
            continue;
        }
        let Some(value) = output_value(get(item, "output")) else { continue };
        if value.is_object() && get(&value, "ok") == &Value::Bool(true) && get(&value, "operation").as_str() == Some("write_file") {
            let card = get(&value, "file");
            if card.is_object() && truthy(get(card, "id")) && truthy(get(&value, "sha256")) {
                let key = key_of(get(card, "id"));
                match found.iter_mut().find(|(k, _)| *k == key) {
                    Some(slot) => slot.1 = value.clone(),
                    None => found.push((key, value.clone())),
                }
            }
        }
    }
    found.into_iter().map(|(_, v)| v).collect()
}

// ---------------------------------------------------------------------------------------------
// Bridge.

#[cfg(test)]
mod tests {
    use super::*;

    fn user(text: &str) -> Value {
        json!({"messages": [{"role": "user", "content": text}]})
    }

    #[test]
    fn text_export_contract() {
        let c = text_export(&user("Crea un file TXT chiamato nota.txt con questo testo esatto:\n```text\nciao\n```")).unwrap();
        assert_eq!(c["content"], "ciao");
        assert_eq!(c["name"], "nota.txt");
        let bad = text_export(&user("Crea un file TXT chiamato no!.txt con questo testo esatto:\n```text\nciao\n```")).unwrap();
        assert_eq!(bad["skill_error"], "input_invalid");
    }

    #[test]
    fn only_a_paired_workspace_decision_after_a_refusal_can_transfer_its_own_turn() {
        let call = |name, id| json!({"type":"function_call","name":name,"call_id":id});
        let reply = |id, payload: Value| json!({"type":"function_call_output","call_id":id,"status":"completed","output":payload.to_string()});
        let denied = reply("w", json!({"ok":false,"operation":"write_file","refused":"file_conflict"}));
        let decision = reply("p", json!({"ok":true,"operation":"continue_in_workspace","previous_refusal":"file_conflict","chat_id":"c","message_id":"m"}));
        let steps = vec![call("write_file","w"),denied,call("continue_in_workspace","p"),decision];
        let saved = |steps: &[Value]| json!({"output":steps});
        let workspace_requested = |value: &Value, c, m| workspace_request(value, c, m).is_some();
        assert!(workspace_requested(&saved(&steps), "c", "m"));
        assert!(!workspace_requested(&saved(&steps), "c", "another"));
        assert!(!workspace_requested(&saved(&steps[..2]), "c", "m"));
        assert!(!workspace_requested(&saved(&steps[1..]), "c", "m"));
        assert!(!workspace_requested(&saved(&steps[2..]), "c", "m"));
        let mut spoof = steps.clone();
        spoof[2]["name"] = json!("some_other_tool");
        assert!(!workspace_requested(&saved(&spoof), "c", "m"));
        let retry = [steps[0].clone(), steps[1].clone(), call("write_file","retry"),
            reply("retry",json!({"ok":true,"operation":"write_file"})), steps[2].clone(), steps[3].clone()];
        assert!(!workspace_requested(&saved(&retry), "c", "m"));
    }

    #[test]
    fn keyword_and_instruction() {
        let r = Routes::new();
        assert_eq!(requested_file(&user("Crea un file csv con i dati"), &r).unwrap()["suffix"], ".csv");
        assert!(requested_file(&user("Come si crea un file pdf?"), &r).is_none());
        assert!(file_instruction(&json!({"suffix": ".md"})).unwrap().contains(".md"));
        assert!(file_instruction(&json!({})).is_err());
        assert_eq!(py_str(&json!([1, "a'b", {"k": null}])), "[1, \"a'b\", {'k': None}]");
    }

    /// Live test 2026-11-30, defect 12: the `.txt` a contract falls back to was told to the model as the
    /// extension to use (an SQL file came back as `library_schema.sql.txt`), and a file not made was
    /// announced as «not a verified attachment… not saved to the Desktop». The model is told to use the
    /// format asked for; the failure says plainly that no file was made in the chat.
    #[test]
    fn the_file_turn_names_the_asked_format_and_no_verdict() {
        let told = file_instruction(&json!({"operation": "write_file", "suffix": ".txt"})).unwrap();
        assert!(told.contains("formato chiesto") && told.contains("stesso nome"), "{told}");
        assert!(!FILE_FAILURE.contains("verificat") && !FILE_FAILURE.contains("Scrivania"), "{FILE_FAILURE}");
        assert!(FILE_INSTRUCTION_EN.contains("format asked for"));
    }

    #[test]
    fn an_epub_request_names_its_suffix() {
        let r = Routes::new();
        assert_eq!(requested_file(&user("Make an EPUB of a three-chapter short story about a lighthouse."), &r).unwrap()["suffix"], ".epub");
    }

    #[test]
    fn a_refused_format_is_the_answer() {
        let refused = json!({"output": [
            {"type": "function_call", "name": "write_file", "call_id": "c1"},
            {"type": "function_call_output", "call_id": "c1", "status": "completed",
             "output": "{\"ok\": false, \"operation\": \"write_file\", \"refused\": \"format\", \"message\": \"I did not create the file: .sqlite…\"}"}]});
        assert_eq!(write_refusal(&refused).as_deref(), Some("I did not create the file: .sqlite…"));
        let other = json!({"output": [{"type": "function_call_output", "output": "I did not create the file: the complete content is missing."}]});
        assert_eq!(write_refusal(&other), None);
    }

    #[test]
    fn only_a_confirmed_writer_can_recover_a_format_refusal() {
        let refusal = json!({"operation":"write_file","ok":false,"refused":"format","message":"Unsupported format"});
        let success = json!({"operation":"write_file","ok":true,"file":{"id":"a"},"sha256":"digest"});
        let mut message = json!({"output":[
            {"type":"function_call","name":"write_file","call_id":"writer"},
            {"type":"function_call_output","call_id":"writer","output":success},
            {"type":"function_call_output","call_id":"writer","output":refusal},
            {"type":"function_call","name":"search_document","call_id":"reader"},
            {"type":"function_call_output","call_id":"reader","output":success}
        ]});
        assert_eq!(write_refusal(&message).as_deref(), Some("Unsupported format"));
        message["output"].as_array_mut().unwrap().push(json!({"type":"function_call_output","call_id":"writer","output":success}));
        assert_eq!(write_refusal(&message), None);
        message["output"][2]["output"]["refused"] = json!("file_conflict");
        assert!(write_refusal(&message).is_some());
    }

    #[test]
    fn restrict_mutates_like_python() {
        let mut body = json!({"messages": [{"role": "system", "content": "s"}, {"role": "user", "content": "u"}],
                              "tools": [1], "files": [2], "model": "m"});
        restrict_text_export(&mut body, &json!({})).unwrap();
        assert_eq!(body, json!({"messages": [{"role": "system", "content": "s"}, {"role": "user", "content": "u"}],
                                "model": "m", "tool_ids": ["write_file"], "features": {}}));
        assert!(restrict_text_export(&mut body, &json!({"skill_error": "input_invalid"})).is_err());
    }

    #[test]
    fn receipts_pair_calls() {
        let message = json!({"output": [
            {"type": "function_call", "name": "write_file", "call_id": "c1"},
            {"type": "function_call_output", "call_id": "c1", "status": "completed",
             "output": "{\"ok\": true, \"operation\": \"write_file\", \"file\": {\"id\": \"f\"}, \"sha256\": \"x\"}"},
            {"type": "function_call_output", "call_id": "c2", "status": "completed", "output": "{}"}]});
        assert_eq!(receipts(&message).len(), 1);
        assert_eq!(skill_tool_error(&json!({"output": [{"type": "function_call_output", "output": "{\"skill_error\": \"storage_failed\"}"}]})),
                   Some("storage_failed".into()));
    }
}
