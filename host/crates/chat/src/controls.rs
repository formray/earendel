//! The top-bar Controls: a chat's System Prompt and model parameters (`Conversation.system_prompt`,
//! `Conversation.params`, 1.31.0) over the person's defaults (1.33.0: `Settings.system_prompt`,
//! `Settings.params`: today's Settings › General › System Prompt and Advanced Parameters).
//!
//! As today's Open WebUI chat does:
//! - the chat's parameters win name by name over the person's (`{...settings.params, ...chat params}`),
//!   its System Prompt over the person's (`params.system ?? settings.system`); a blank prompt is none
//!   on both levels (today an emptied chat prompt silenced the person's: docs parity row);
//! - the System Prompt's variables are rendered as the middleware renders them: the chat's
//!   `{{chat.variables.…}}` (its value, else its definition's default, else nothing:
//!   `render_chat_variables(required=False)`), the person's `{{user.variables.…}}`, the values the page
//!   sends (`getPromptVariables`), then the server's own template (`prompt_template`), which writes
//!   Python's `str(None)` for a profile field nobody filled;
//!
//! Also here: the refusal that names the parameter a patch got wrong, the chat-variables form's fields
//! (`get_chat_variables_schema`), the person's defaults and variables and each chat's variables read
//! from an Open WebUI database, and the one-time fill of chats imported before 1.31.0.

use crate::model::ChatParams;
use crate::store::R;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Map, Value};

/// The person's parameters with the chat's own over them, name by name.
pub fn merged_params(person: &ChatParams, chat: &ChatParams) -> ChatParams {
    let as_map = |p: &ChatParams| match serde_json::to_value(p) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let mut map = as_map(person);
    map.extend(as_map(chat));
    serde_json::from_value(Value::Object(map)).unwrap_or_default()
}

/// The chat's own System Prompt, else the person's; a blank one is none.
pub fn system_prompt<'a>(person: Option<&'a str>, chat: Option<&'a str>) -> Option<&'a str> {
    let given = |p: Option<&'a str>| p.filter(|p| !p.trim().is_empty());
    given(chat).or(given(person))
}

/// The System Prompt as the model reads it; None when there is none or it renders empty.
pub fn rendered_prompt(system: Option<&str>, vars: &Vars) -> Option<String> {
    system.map(|s| render(s, vars)).filter(|s| !s.trim().is_empty())
}

/// A patch's `params` that `ChatParams` would refuse: (the parameter's name, why). Lets the 400 name
/// the field (`error.field`), which serde's own message does not for a value of the wrong kind.
pub fn params_refusal(params: &Value) -> Option<(String, String)> {
    let Value::Object(given) = params else {
        return (!params.is_null()).then(|| ("params".to_string(), "params is an object".to_string()));
    };
    for (name, value) in given {
        if !ChatParams::NAMES.contains(&name.as_str()) {
            return Some((name.clone(), format!("{name} is not a model parameter")));
        }
        let mut one = Map::new();
        one.insert(name.clone(), value.clone());
        if let Err(e) = serde_json::from_value::<ChatParams>(Value::Object(one)) {
            return Some((name.clone(), format!("{name}: {e}")));
        }
    }
    None
}

/// What a `PATCH /settings` or `PATCH /conversations/{id}` body got wrong in its Controls, by name.
/// `person`: a `/settings` patch, whose `variables` are the person's (checked as today's Settings ›
/// Account saves them); else a chat's, saved as given when they are a map.
pub fn patch_refusal(body: &Value, person: bool) -> Option<(String, String)> {
    match body.get("system_prompt") {
        None | Some(Value::Null) | Some(Value::String(_)) => {}
        Some(_) => return Some(("system_prompt".into(), "system_prompt is a text or null".into())),
    }
    if let Some(refused) = body.get("params").and_then(params_refusal) {
        return Some(refused);
    }
    if person {
        match body.get("person").and_then(|p| p.get("birth_date")) {
            None | Some(Value::Null) => {}
            Some(Value::String(d)) if d.trim().is_empty() || calendar_day(d.trim()).is_some() => {}
            Some(_) => return Some(("birth_date".into(), "birth_date is a real calendar day, YYYY-MM-DD".into())),
        }
    }
    match body.get("variables") {
        None => None,
        Some(v) if person => person_variables_refusal(v),
        Some(Value::Null | Value::Object(_)) => None,
        Some(_) => Some(("variables".into(), "variables is an object".into())),
    }
}

/// `YYYY-MM-DD` as (year, month, day) when it names a real calendar day.
pub fn calendar_day(text: &str) -> Option<(i64, u32, u32)> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !text.chars().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return None;
    }
    let (y, m, d): (i64, u32, u32) = (text[..4].parse().ok()?, text[5..7].parse().ok()?, text[8..].parse().ok()?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (y >= 1 && (1..=days).contains(&d)).then_some((y, m, d))
}

/// The local clock: `weekday` 0 is Sunday.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Now {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Now {
    /// From seconds of the local clock (the Unix time plus the zone's offset).
    pub fn from_local_seconds(t: i64) -> Now {
        let days = t.div_euclid(86_400);
        let secs = t.rem_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        Now {
            year: yoe + era * 400 + i64::from(month <= 2),
            month,
            day,
            weekday: (days + 4).rem_euclid(7) as u32,
            hour: (secs / 3600) as u32,
            minute: ((secs % 3600) / 60) as u32,
            second: (secs % 60) as u32,
        }
    }
}

/// What the System Prompt's variables read: the clock, the app's language (`it`/`en`) and the person.
/// A profile field none reads as today's chat reads one nobody filled.
#[derive(Clone, Debug, Default)]
pub struct Vars {
    pub now: Now,
    /// The IANA time zone.
    pub zone: String,
    pub language: String,
    pub name: String,
    pub email: Option<String>,
    pub location: Option<String>,
    pub bio: Option<String>,
    pub gender: Option<String>,
    /// (year, month, day)
    pub birth_date: Option<(i64, u32, u32)>,
    /// The chat's own values for `{{chat.variables.…}}` (`Conversation.variables`).
    pub chat_values: Map<String, Value>,
    /// The person's `{{user.variables.…}}` (`Settings.variables`).
    pub person_variables: std::collections::BTreeMap<String, String>,
}

const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// The System Prompt with its variables filled in, in the order today's chat fills them.
pub fn render(template: &str, vars: &Vars) -> String {
    let mut text = render_chat_variables(template, &vars.chat_values);
    text = render_person_variables(&text, &vars.person_variables);
    let n = &vars.now;
    let date = format!("{:04}-{:02}-{:02}", n.year, n.month, n.day);
    let time = format!("{:02}:{:02}:{:02}", n.hour, n.minute, n.second);
    let or_unknown = |v: &Option<String>| v.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "Unknown".into());
    let or_none = |v: &Option<String>| v.clone().unwrap_or_else(|| "None".into());
    // The page's `getPromptVariables`, in its order.
    let page = [
        ("{{USER_NAME}}", if vars.name.is_empty() { "Unknown".to_string() } else { vars.name.clone() }),
        ("{{USER_EMAIL}}", or_unknown(&vars.email)),
        ("{{USER_LOCATION}}", or_unknown(&vars.location)),
        ("{{CURRENT_DATETIME}}", format!("{date} {time}")),
        ("{{CURRENT_DATE}}", date),
        ("{{CURRENT_TIME}}", time),
        ("{{CURRENT_WEEKDAY}}", WEEKDAYS[n.weekday as usize % 7].to_string()),
        ("{{CURRENT_TIMEZONE}}", vars.zone.clone()),
        ("{{USER_LANGUAGE}}", if vars.language == "en" { "en-US" } else { "it-IT" }.to_string()),
    ];
    for (key, value) in page {
        text = text.replace(key, &value);
    }
    // The server's `prompt_template` for the rest.
    let age = vars.birth_date.map(|(y, m, d)| n.year - y - i64::from((n.month, n.day) < (m, d)));
    let server = [
        ("{{USER_BIO}}", or_none(&vars.bio)),
        ("{{USER_GENDER}}", or_none(&vars.gender)),
        ("{{USER_BIRTH_DATE}}", vars.birth_date.map_or("None".to_string(), |(y, m, d)| format!("{y:04}-{m:02}-{d:02}"))),
        ("{{USER_AGE}}", age.map_or("None".to_string(), |a| a.to_string())),
        ("{{USER_GROUPS}}", String::new()),
    ];
    for (key, value) in server {
        text = text.replace(key, &value);
    }
    text
}

/// Every `{{\s*<prefix>([^\s|}]+)(?:\s*\|\s*([^}]*))?\s*}}` in `text`, in order, replaced by what
/// `fill(key, definition)` gives; the search goes on as the pattern's does.
fn replace_variables(text: &str, prefix: &str, mut fill: impl FnMut(&str, Option<&str>) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("{{") {
        out.push_str(&rest[..at]);
        match variable_at(&rest[at..], prefix) {
            Some((len, key, definition)) => {
                out.push_str(&fill(key, definition));
                rest = &rest[at + len..];
            }
            // As the pattern's search does: on from the next character (`{{{chat…}}` holds one).
            None => {
                out.push('{');
                rest = &rest[at + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Each variable of `text` with that prefix: (key, definition), as `finditer` gives them.
fn variables_in<'a>(text: &'a str, prefix: &str) -> Vec<(&'a str, Option<&'a str>)> {
    let mut found = Vec::new();
    let mut i = 0;
    while let Some(at) = text[i..].find("{{").map(|a| a + i) {
        match variable_at(&text[at..], prefix) {
            Some((len, key, definition)) => {
                found.push((key, definition));
                i = at + len;
            }
            None => i = at + 1,
        }
    }
    found
}

/// The variable at the start of `s` (which starts with `{{`), if it is one: its length, its key
/// (group 1) and its definition (group 2, `[^}]*` after the bar and its spaces).
fn variable_at<'a>(s: &'a str, prefix: &str) -> Option<(usize, &'a str, Option<&'a str>)> {
    let skip_space = |i: usize| i + s[i..].len() - s[i..].trim_start().len();
    let start = skip_space(2);
    if !s[start..].starts_with(prefix) {
        return None;
    }
    let key_at = start + prefix.len();
    let key_len = s[key_at..].find(|c: char| c.is_whitespace() || c == '|' || c == '}').unwrap_or(s.len() - key_at);
    if key_len == 0 {
        return None;
    }
    let key = &s[key_at..key_at + key_len];
    let after = skip_space(key_at + key_len);
    if s[after..].starts_with('|') {
        // `[^}]*` up to the first `}`, then `\s*}}` (the spaces are already in `[^}]*`).
        let definition_at = skip_space(after + 1);
        let close = s[after..].find('}')? + after;
        let definition = &s[definition_at.min(close)..close];
        return s[close..].starts_with("}}").then_some((close + 2, key, Some(definition)));
    }
    s[after..].starts_with("}}").then_some((after + 2, key, None))
}

/// Open WebUI's `CHAT_VARIABLE_KEY_RE`: `^[a-z][a-z0-9_]*$`.
pub fn is_variable_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase()) && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Today's `MAX_VARIABLE_VALUE_LENGTH` and `MAX_VARIABLES_JSON_LENGTH`.
pub const MAX_VARIABLE_VALUE_CHARS: usize = 20_000;
pub const MAX_VARIABLES_JSON_CHARS: usize = 100_000;

/// One field of the chat-variables form, by today's names (`key`, `type`, `required`, …).
pub type Field = Map<String, Value>;

/// The keys a field keeps (`_safe_field`).
const FIELD_KEYS: [&str; 11] = ["default", "label", "max", "maxlength", "min", "minlength", "options", "placeholder", "required", "step", "type"];

/// The fields of the chat-variables form a System Prompt defines (`collect_chat_variable_fields`), in
/// the order they first appear; Err as today's `ChatVariablesError` (a key that is not snake case, a
/// select without options, two different definitions of one key).
pub fn variable_fields(system: &str) -> Result<Vec<(String, Field)>, String> {
    let mut fields: Vec<(String, Field)> = Vec::new();
    let mut typed: Vec<(String, Field)> = Vec::new();
    for (key, definition) in variables_in(system, "chat.variables.") {
        let key = key.trim();
        if !is_variable_key(key) {
            return Err(format!("Invalid chat variable key: {key}"));
        }
        let definition = definition.map(str::trim).filter(|d| !d.is_empty());
        let Some(definition) = definition else {
            if !fields.iter().any(|(k, _)| k == key) {
                let mut text = Map::new();
                text.insert("type".into(), Value::from("text"));
                fields.push((key.to_string(), safe_field(key, text)));
            }
            continue;
        };
        let field = safe_field(key, parse_definition(definition));
        if field.get("type").and_then(Value::as_str) == Some("select") && !truthy(field.get("options")) {
            return Err(format!("Chat variable {key} select needs options."));
        }
        if let Some((_, previous)) = typed.iter().find(|(k, _)| k == key) {
            if previous != &field {
                return Err(format!("Chat variable {key} has conflicting definitions."));
            }
        }
        match typed.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = field.clone(),
            None => typed.push((key.to_string(), field.clone())),
        }
        match fields.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = field,
            None => fields.push((key.to_string(), field)),
        }
    }
    Ok(fields)
}

/// The form's fields as a client reads them (`get_chat_variables_schema`): none when the prompt
/// defines none or its definitions are refused.
pub fn form_fields(system: Option<&str>) -> Vec<Map<String, Value>> {
    system.filter(|s| !s.is_empty()).and_then(|s| variable_fields(s).ok()).unwrap_or_default().into_iter().map(|(_, f)| f).collect()
}

fn safe_field(key: &str, definition: Map<String, Value>) -> Map<String, Value> {
    let mut field = Map::new();
    field.insert("key".into(), Value::from(key));
    for name in FIELD_KEYS {
        if let Some(v) = definition.get(name) {
            field.insert(name.into(), v.clone());
        }
    }
    field.entry("type").or_insert_with(|| Value::from("text"));
    if field.get("type").and_then(Value::as_str) == Some("select") && !field.get("options").is_some_and(Value::is_array) {
        field.insert("options".into(), Value::Array(vec![]));
    }
    let required = truthy(field.get("required"));
    field.insert("required".into(), Value::Bool(required));
    field
}

/// `parse_variable_definition`: `type:prop=value:flag`, split at `:` and `=` outside strings and
/// brackets; a value in quotes is the text inside them, one in `[`/`{` JSON when it parses.
fn parse_definition(definition: &str) -> Map<String, Value> {
    let parts = split_properties(definition, ':');
    let mut field = Map::new();
    let Some((first, rest)) = parts.split_first() else {
        field.insert("type".into(), Value::from("text"));
        return field;
    };
    let kind = first.strip_prefix("type=").unwrap_or(first).trim();
    field.insert("type".into(), Value::from(if kind.is_empty() { "text" } else { kind }));
    for part in rest {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let pieces = split_properties(part, '=');
        if pieces.len() == 1 {
            field.insert(pieces[0].trim().to_string(), Value::Bool(true));
            continue;
        }
        let value = pieces[1..].join("=");
        field.insert(pieces[0].trim().to_string(), parse_json_value(value.trim()));
    }
    field
}

fn split_properties(value: &str, delimiter: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let (mut depth, mut in_string, mut escape_next) = (0i64, false, false);
    for c in value.chars() {
        if escape_next {
            current.push(c);
            escape_next = false;
            continue;
        }
        if c == '\\' {
            current.push(c);
            escape_next = true;
            continue;
        }
        if c == '"' {
            in_string = !in_string;
            current.push(c);
            continue;
        }
        if !in_string {
            match c {
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                _ => {}
            }
            if c == delimiter && depth == 0 {
                out.push(current.trim().to_string());
                current.clear();
                continue;
            }
        }
        current.push(c);
    }
    if !current.trim().is_empty() {
        out.push(current.trim().to_string());
    }
    out
}

fn parse_json_value(value: &str) -> Value {
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        return Value::from(&value[1..value.len() - 1]);
    }
    // Python's `startswith('"') and endswith('"')` holds for a lone `"` too.
    if value == "\"" {
        return Value::from("");
    }
    if value.starts_with('[') || value.starts_with('{') {
        if let Ok(v) = serde_json::from_str(value) {
            return v;
        }
    }
    Value::from(value)
}

/// Python's truth of a JSON value.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// None or `''`, as `value not in (None, '')` reads them.
fn is_blank(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null)) || v.and_then(Value::as_str) == Some("")
}

/// Python's `==` between two JSON values (`1 == 1.0 == True`).
fn py_eq(a: &Value, b: &Value) -> bool {
    let number = |v: &Value| match v {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64(),
        _ => None,
    };
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| py_eq(v, w))),
        _ => match (number(a), number(b)) {
            (Some(p), Some(q)) => p == q,
            _ => a == b,
        },
    }
}

/// `validate_chat_variables(..., required=False)`: each field's value, its default when the chat has
/// none, else empty.
fn validated_chat_values(system: &str, values: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let fields = variable_fields(system)?;
    if python_json_len(&Value::Object(values.clone())) > MAX_VARIABLES_JSON_CHARS {
        return Err("Chat variables are too large.".into());
    }
    let mut validated = Map::new();
    for (key, field) in fields {
        let label = || field.get("label").filter(|l| truthy(Some(l))).map(py_str).unwrap_or_else(|| key.clone());
        let mut value = values.get(&key).cloned();
        let mut has_value = !is_blank(value.as_ref());
        if !has_value {
            if !is_blank(field.get("default")) {
                value = field.get("default").cloned();
                has_value = true;
            } else {
                value = Some(Value::from(""));
            }
        }
        let mut value = value.unwrap_or(Value::Null);
        if field.get("type").and_then(Value::as_str) == Some("select") {
            let options = field.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
            if has_value && !options.iter().any(|o| py_eq(o, &value)) {
                return Err(format!("Invalid value for chat variable: {}", label()));
            }
        }
        if let Value::String(text) = &value {
            let text = text.replace("\r\n", "\n");
            if text.chars().count() > MAX_VARIABLE_VALUE_CHARS {
                return Err(format!("Chat variable is too long: {}", label()));
            }
            value = Value::String(text);
        }
        validated.insert(key, value);
    }
    Ok(validated)
}

/// `render_chat_variables(..., required=False)`: a refused set renders every variable empty.
pub fn render_chat_variables(system: &str, values: &Map<String, Value>) -> String {
    if system.is_empty() {
        return String::new();
    }
    let validated = validated_chat_values(system, values).unwrap_or_default();
    replace_variables(system, "chat.variables.", |key, _| match validated.get(key.trim()) {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_str(v),
    })
}

/// `render_user_variables`: the person's value for a snake-case key, else nothing.
pub fn render_person_variables(system: &str, variables: &std::collections::BTreeMap<String, String>) -> String {
    replace_variables(system, "user.variables.", |key, _| {
        let key = key.trim();
        if !is_variable_key(key) {
            return String::new();
        }
        variables.get(key).cloned().unwrap_or_default()
    })
}

/// `validate_user_variables`, as today's Settings › Account saves them: (field, why) when refused.
pub fn person_variables_refusal(variables: &Value) -> Option<(String, String)> {
    let field = |why: String| Some(("variables".to_string(), why));
    let Value::Object(map) = variables else {
        return if variables.is_null() { None } else { field("User variables must be an object.".into()) };
    };
    if python_json_len(variables) > MAX_VARIABLES_JSON_CHARS {
        return field("User variables are too large.".into());
    }
    for (key, value) in map {
        if !is_variable_key(key) {
            return field(format!("Invalid user variable key: {key}"));
        }
        let Some(text) = value.as_str() else {
            return field(format!("User variable must be a string: {key}"));
        };
        if text.replace("\r\n", "\n").chars().count() > MAX_VARIABLE_VALUE_CHARS {
            return field(format!("User variable is too long: {key}"));
        }
    }
    None
}

/// Python's `str()` of a JSON value as `json.loads` gives it.
fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        _ => py_repr(v),
    }
}

fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => (if *b { "True" } else { "False" }).into(),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => i.to_string(),
            (_, Some(u)) => u.to_string(),
            _ => py_float(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => {
            // repr: single quotes unless the text holds one and no double quote.
            let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
            let mut out = String::from(quote);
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
                    c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
                    c => out.push(c),
                }
            }
            out.push(quote);
            out
        }
        Value::Array(a) => format!("[{}]", a.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}: {}", py_repr(&Value::from(k.as_str())), py_repr(v))).collect::<Vec<_>>().join(", ")),
    }
}

/// Python's `repr(float)`: the shortest text that reads back, `1.0` for a whole number, scientific
/// from 1e16 up and below 1e-4.
fn py_float(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf" } else { "-inf" }.into();
    }
    let a = f.abs();
    if a != 0.0 && !(1e-4..1e16).contains(&a) {
        let e = format!("{f:e}");
        let (mantissa, exponent) = e.split_once('e').unwrap_or((&e, "0"));
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exponent.abs());
    }
    let text = format!("{f}");
    if text.contains('.') { text } else { format!("{text}.0") }
}

/// The length of Python's `json.dumps(value)` (separators `, ` and `: `, non-ASCII escaped), the
/// measure today's size limits use.
fn python_json_len(v: &Value) -> usize {
    match v {
        Value::Null => 4,
        Value::Bool(b) => if *b { 4 } else { 5 },
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => i.to_string().len(),
            (_, Some(u)) => u.to_string().len(),
            _ => py_float(n.as_f64().unwrap_or(0.0)).len(),
        },
        Value::String(s) => {
            2 + s
                .chars()
                .map(|c| match c {
                    '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
                    c if (c as u32) < 0x20 => 6,
                    c if (c as u32) < 0x80 => 1,
                    c => 6 * c.len_utf16(),
                })
                .sum::<usize>()
        }
        Value::Array(a) => 2 + a.iter().map(python_json_len).sum::<usize>() + a.len().saturating_sub(1) * 2,
        Value::Object(o) => {
            2 + o.iter().map(|(k, v)| python_json_len(&Value::from(k.as_str())) + 2 + python_json_len(v)).sum::<usize>() + o.len().saturating_sub(1) * 2
        }
    }
}

/// An imported chat's own Controls from its Open WebUI `chat` JSON: the prompt is `params.system`
/// (the chat's top-level `system` is a copy of the person's default taken when the chat was made,
/// which today's page never reads back), the parameters `ChatParams::from_open_webui`.
pub fn of_open_webui_chat(chat: &Value) -> (Option<String>, ChatParams) {
    let prompt = chat["params"]["system"].as_str().filter(|p| !p.trim().is_empty()).map(str::to_string);
    (prompt, ChatParams::from_open_webui(&chat["params"]))
}

/// The person's defaults in an Open WebUI database (`user.settings.ui.system` and `.params`), of the
/// admin (the person who set Earendel up) or else the first account; None when there is no `user`
/// table, no account, or nothing set.
pub fn person_of_open_webui(src: &Connection) -> R<Option<(Option<String>, ChatParams)>> {
    let has_table: bool = src.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'user'", [], |_| Ok(())).optional()?.is_some();
    if !has_table {
        return Ok(None);
    }
    let settings: Option<Option<String>> =
        src.query_row("SELECT settings FROM user ORDER BY (role = 'admin') DESC, created_at, id LIMIT 1", [], |r| r.get(0)).optional()?;
    let Some(ui) = settings.flatten().and_then(|t| serde_json::from_str::<Value>(&t).ok()).map(|v| v["ui"].clone()) else {
        return Ok(None);
    };
    let prompt = ui["system"].as_str().filter(|p| !p.trim().is_empty()).map(str::to_string);
    let params = ChatParams::from_open_webui(&ui["params"]);
    Ok((prompt.is_some() || !params.is_empty()).then_some((prompt, params)))
}

fn has_column(src: &Connection, table: &str, column: &str) -> R<bool> {
    let mut q = src.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = q.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<Vec<_>, _>>()?;
    Ok(names.iter().any(|n| n == column))
}

/// Each Open WebUI chat's own variable values (`chat.variables`, the form above the composer), by
/// its id; none from a database older than the column.
pub fn chat_variables_of_open_webui(src: &Connection) -> R<std::collections::HashMap<String, Map<String, Value>>> {
    let mut out = std::collections::HashMap::new();
    if !has_column(src, "chat", "variables")? {
        return Ok(out);
    }
    let mut q = src.prepare("SELECT id, variables FROM chat WHERE variables IS NOT NULL")?;
    let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?;
    for row in rows {
        let (id, text) = row?;
        if let Some(Value::Object(map)) = text.and_then(|t| serde_json::from_str(&t).ok()) {
            if !map.is_empty() {
                out.insert(id, map);
            }
        }
    }
    Ok(out)
}

/// The person's variables in an Open WebUI database (`user.variables`, Settings › Account), of the
/// same account as `person_of_open_webui`: text values under keys a prompt can name, as
/// `normalize_user_variables` and `render_user_variables` read them.
pub fn person_variables_of_open_webui(src: &Connection) -> R<std::collections::BTreeMap<String, String>> {
    let has_table: bool = src.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'user'", [], |_| Ok(())).optional()?.is_some();
    if !has_table || !has_column(src, "user", "variables")? {
        return Ok(Default::default());
    }
    let text: Option<Option<String>> =
        src.query_row("SELECT variables FROM user ORDER BY (role = 'admin') DESC, created_at, id LIMIT 1", [], |r| r.get(0)).optional()?;
    let Some(Value::Object(map)) = text.flatten().and_then(|t| serde_json::from_str(&t).ok()) else {
        return Ok(Default::default());
    };
    Ok(map.into_iter().filter(|(k, _)| is_variable_key(k)).filter_map(|(k, v)| v.as_str().map(|v| (k, v.to_string()))).collect())
}

/// The person's profile in an Open WebUI database (Settings › Account: `email`, `bio`, `gender`,
/// `date_of_birth`), of the same account as `person_of_open_webui`; each column only where it exists.
/// The address Earendel's setup made for the chat's login (`<slug>@earendel.local`) is not one the
/// person gave, so it is left out.
pub fn person_profile_of_open_webui(src: &Connection) -> R<crate::model::Person> {
    let mut profile = crate::model::Person::default();
    let has_table: bool = src.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'user'", [], |_| Ok(())).optional()?.is_some();
    if !has_table {
        return Ok(profile);
    }
    for (column, field) in [("email", &mut profile.email), ("bio", &mut profile.bio), ("gender", &mut profile.gender), ("date_of_birth", &mut profile.birth_date)] {
        if !has_column(src, "user", column)? {
            continue;
        }
        let value: Option<Option<String>> = src
            .query_row(&format!("SELECT CAST({column} AS TEXT) FROM user ORDER BY (role = 'admin') DESC, created_at, id LIMIT 1"), [], |r| r.get(0))
            .optional()?;
        *field = value.flatten().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    }
    if profile.email.as_deref().is_some_and(|e| e.to_ascii_lowercase().ends_with("@earendel.local")) {
        profile.email = None;
    }
    if profile.birth_date.as_deref().is_some_and(|d| calendar_day(d).is_none()) {
        profile.birth_date = None;
    }
    Ok(profile)
}

/// Once, at store migration 6: a chat imported from Open WebUI before 1.31.0 kept its Controls only
/// in `extra.open_webui.params`; they move to its own columns when both are still empty.
pub fn backfill_imported(tx: &rusqlite::Transaction<'_>) -> R<usize> {
    let rows: Vec<(String, String)> = {
        let mut q = tx.prepare(
            "SELECT id, extra FROM conversations WHERE imported_source = ?1 AND system_prompt IS NULL AND params IS NULL AND extra IS NOT NULL",
        )?;
        let rows = q.query_map([crate::import::SOURCE], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        rows
    };
    let mut filled = 0;
    for (id, extra) in rows {
        let Ok(extra) = serde_json::from_str::<Value>(&extra) else { continue };
        let (prompt, params) = of_open_webui_chat(&extra["open_webui"]);
        if prompt.is_none() && params.is_empty() {
            continue;
        }
        let params = (!params.is_empty()).then(|| serde_json::to_string(&params).unwrap_or_default());
        tx.execute("UPDATE conversations SET system_prompt = ?2, params = ?3 WHERE id = ?1", rusqlite::params![id, prompt, params])?;
        filled += 1;
    }
    Ok(filled)
}

/// Open WebUI's settings of the signed-in person, read as kept (`raw`, without its interface defaults
/// merged in) and updated (Open WebUI v0.11.4 `routers/users.py`; an update's `ui` keys are written
/// one by one, so `params` alone leaves the others as they are).
const OPEN_WEBUI_SETTINGS: &str = "/api/v1/users/user/settings?raw=true";
const OPEN_WEBUI_SETTINGS_UPDATE: &str = "/api/v1/users/user/settings/update";

/// The person's «max_tokens» on its way to Open WebUI's chat (bug 060 A5, founder 2026-12-09): that
/// chat sends its person's `ui.params` with every request, `max_tokens` as the engine's `num_predict`.
/// Written beside the settings' answer, one write at a time, each with the latest value, so two quick
/// changes leave Open WebUI with the second.
#[derive(Default)]
pub struct MaxTokensSync {
    latest: std::sync::Mutex<Option<i64>>,
    writing: std::sync::Mutex<()>,
}

impl MaxTokensSync {
    /// Sends `bound` to `webui` on its own thread; a write that fails is said in the log only (the
    /// setting stays saved here, and Open WebUI keeps what it had).
    pub fn send(self: &std::sync::Arc<Self>, webui: std::sync::Arc<dyn crate::service::OpenWebUi>, bound: Option<i64>) {
        *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = bound;
        let sync = self.clone();
        std::thread::spawn(move || {
            let _one = sync.writing.lock().unwrap_or_else(|e| e.into_inner());
            let bound = *sync.latest.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(why) = push_max_tokens(webui.as_ref(), bound) {
                eprintln!("[earendel-chat] max_tokens not written to Open WebUI: {why}");
            }
        });
    }
}

/// Sets Open WebUI's `ui.params.max_tokens` to `bound`, or takes it away when there is none (or it is
/// not a positive number: «0 or less is the model's own maximum»); its other parameters stay.
pub fn push_max_tokens(webui: &dyn crate::service::OpenWebUi, bound: Option<i64>) -> Result<(), String> {
    let settings = webui.get(OPEN_WEBUI_SETTINGS)?;
    let mut params = settings["ui"]["params"].as_object().cloned().unwrap_or_default();
    match bound.filter(|n| *n >= 1) {
        Some(n) => {
            params.insert("max_tokens".into(), Value::from(n));
        }
        None => {
            params.remove("max_tokens");
        }
    }
    webui.post(OPEN_WEBUI_SETTINGS_UPDATE, &serde_json::json!({"ui": {"params": params}}))?;
    Ok(())
}
