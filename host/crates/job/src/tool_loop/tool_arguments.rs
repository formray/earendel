use super::*;

pub(super) struct CommandWait<'a> {
    pub id: u64,
    pub timeout_ms: u64,
    pub text: Option<&'a str>,
}

/// Check the request before scalar coercion (a boolean is not a literal),
/// and at dispatch for callers that supply their own argument map.
pub(super) fn command_wait(args: &Value) -> JR<Option<CommandWait<'_>>> {
    if py::has(args, "tail_lines") {
        let n = py::str_of(get(args, "tail_lines")).trim().parse::<usize>().ok();
        let id = py::str_of(get(args, "id")).trim().parse::<u64>().ok();
        if !matches!(n, Some(1..=100)) || !id.is_some_and(|id| id > 0) || args.as_object().map_or(0, |m| m.len()) != 2 {
            return Err(JobError::value(Reason::InvalidArgumentValue.as_str()).with("detail",
                s("Use tail_lines from 1 to 100 and a single numeric id alone.")));
        }
        return Ok(None);
    }
    if py::has(args, "send_line") || py::has(args, "close_input") {
        let sending = py::has(args, "send_line");
        if (sending && (!args["send_line"].is_string() || py::has(args, "close_input")))
            || (!sending && py::flag_value(get(args, "close_input")) != Some(true))
            || ["stop", "wait_for", "timeout_ms"].iter().any(|key| py::has(args, key))
        {
            return Err(JobError::value(Reason::InvalidArgumentValue.as_str()).with("detail",
                s("Send one text line or close_input=true in its own call with a single id.")));
        }
        return Ok(None);
    }
    if !py::has(args, "wait_for") && !py::has(args, "timeout_ms") {
        return Ok(None);
    }
    let invalid = |detail: &str| JobError::value(Reason::InvalidArgumentValue.as_str()).with("detail", s(detail));
    if py::has(args, "stop") && py::flag_value(get(args, "stop")) != Some(false) {
        return Err(invalid("Wait and stop are separate calls. Omit stop when waiting."));
    }
    // The usual argument normalisation represents integer fields as decimal strings.
    let integer = |v: &Value| v.as_u64().or_else(|| {
        let digits = v.as_str()?.trim();
        digits.bytes().all(|b| b.is_ascii_digit()).then(|| digits.parse::<u64>().ok()).flatten()
    });
    let id = integer(get(args, "id")).filter(|n| *n > 0)
        .ok_or_else(|| invalid("Wait requires a single positive command id."))?;
    let timeout_ms = integer(get(args, "timeout_ms")).filter(|ms| (1..=dt::STATUS_WAIT_MAX_MS).contains(ms))
        .ok_or_else(|| invalid(&format!("Wait requires timeout_ms, an integer from 1 to {}.", dt::STATUS_WAIT_MAX_MS)))?;
    let text = if py::has(args, "wait_for") {
        Some(get(args, "wait_for").as_str()
            .filter(|t| !t.trim().is_empty() && t.chars().count() <= dt::STATUS_TEXT_MAX_CHARS)
            .ok_or_else(|| invalid(&format!("wait_for requires nonblank literal text up to {} characters.", dt::STATUS_TEXT_MAX_CHARS)))?)
    } else {
        None
    };
    Ok(Some(CommandWait { id, timeout_ms, text }))
}

impl Job {
    /// A tool behind a switch (delegate, report_environment) is known only to a job that offers it.
    pub(crate) fn offers_switched(&self, name: &str) -> bool {
        match name {
            dt::USER_MESSAGE => self.user_message.is_some(),
            "delegate" => self.a().delegate,
            crate::env_report::NAME => self.a().env_report,
            crate::app_use::NAME => self.a().use_app,
            _ => true,
        }
    }

    pub fn tool_arguments(&self, name: &str, arguments: &Value) -> JR<Value> {
        let Some((required, optional)) = dt::tool_contract(name).filter(|_| self.offers_switched(name)) else {
            return Err(JobError::value(Reason::UnknownTool.as_str()));
        };
        let mut arguments = arguments.clone();
        if let Some(t) = pyobj::py_str(&arguments).map(|t| t.lossy()) {
            arguments = if text::strip(&t).is_empty() {
                json!({})
            } else {
                pyobj::loads(&s(&t), &pyobj::Loads::default()).map_err(|_| JobError::value(Reason::InvalidArguments.as_str()))?
            };
        }
        if !py::is_dict(&arguments) {
            return Err(JobError::value(Reason::InvalidArguments.as_str()));
        }
        let keys: Vec<String> = match py::plain_dict(&arguments) {
            Some(m) => m.keys().cloned().collect(),
            None => vec!["\u{0}nonstr".into()],
        };
        let fits = required.iter().all(|r| keys.iter().any(|k| k == r))
            && keys.iter().all(|k| required.contains(&k.as_str()) || optional.contains(&k.as_str()));
        if !fits {
            // Audit 2026-11-29: a bare code left the model guessing which name was wrong.
            let unknown: Vec<String> = keys.iter().filter(|k| !required.contains(&k.as_str()) && !optional.contains(&k.as_str())).cloned().collect();
            let missing: Vec<String> = required.iter().filter(|r| !keys.iter().any(|k| k == *r)).map(|r| r.to_string()).collect();
            let quoted = |names: &[String]| names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
            let mut detail = Vec::new();
            if !unknown.is_empty() {
                detail.push(format!("{name} has no argument {}", quoted(&unknown)));
            }
            if !missing.is_empty() {
                detail.push(format!("it needs {}", quoted(&missing)));
            }
            let allowed: Vec<String> = required.iter().chain(optional.iter()).map(|n| n.to_string()).collect();
            let detail = format!("{}. Send the call again with only these arguments: {}.", detail.join("; "), quoted(&allowed));
            return Err(JobError::value(Reason::ArgumentsMismatch.as_str()).with("unknown", json!(unknown)).with("missing", json!(missing)).with("detail", s(&detail)));
        }
        if name == dt::USER_MESSAGE && !arguments["message"].is_string() {
            return Err(JobError::value(Reason::InvalidArguments.as_str()));
        }
        if name == dt::COMMAND_STATUS {
            command_wait(&arguments)?;
        }
        if name == "update_plan" {
            if let Some(steps) = arguments["steps"].as_str() {
                let parsed = pyobj::loads(&s(steps), &pyobj::Loads::default()).map_err(|_| JobError::value(Reason::InvalidArguments.as_str()))?;
                arguments["steps"] = parsed;
            }
        }
        // A build part's files (a list) and check (an object) are structured (developer_builder.rs).
        let structured = |k: &str| k == "steps" || (name == "use_tool" && k == "arguments") || (name == "delegate" && (k == "files" || k == "check")) || (name == crate::person_questions::NAME && k == "options");
        // A number or a boolean in a text slot is taken as its text (audit 2026-11-29: `"background":
        // true`, `"seconds": 10` were refused): booleans as "true"/"false", whole numbers without ".0".
        for (key, value) in arguments.as_object_mut().expect("validated tool arguments") {
            if structured(key) || py::is_str(value) {
                continue;
            }
            let text = match value {
                Value::Bool(b) => Some(b.to_string()),
                Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
                    (Some(i), _, _) => Some(i.to_string()),
                    (_, Some(u), _) => Some(u.to_string()),
                    (_, _, Some(f)) if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 => Some(format!("{}", f as i64)),
                    (_, _, Some(f)) => Some(f.to_string()),
                    _ => None,
                },
                _ => None,
            };
            let Some(text) = text else {
                return Err(JobError::value(Reason::ArgumentsMustBeStrings.as_str()).with(
                    "detail",
                    Value::String(format!("The argument `{key}` must be one text value (not an object, a list or null). Send the same call with `{key}` as a string, or leave it out when it is optional.")),
                ));
            };
            *value = Value::String(text);
        }
        // A flag is true or false and an enum argument one of its values, in any case; anything else is
        // refused with what is accepted, never taken as the other branch (founder review of take
        // x050rc1: `"background":"True"` ran a server in the foreground for 10 minutes).
        for (key, value) in arguments.as_object_mut().expect("validated tool arguments") {
            let Some(values) = dt::argument_values(name, key) else { continue };
            let sent = value.as_str().unwrap_or_default().to_string();
            let (accepted, chosen) = match values {
                dt::ArgumentValues::Flag => ("true or false".to_string(), py::flag_value(value).map(|b| b.to_string())),
                dt::ArgumentValues::OneOf(choices) => (
                    format!("one of {}", choices.join(", ")),
                    choices.iter().find(|c| c.eq_ignore_ascii_case(sent.trim())).cloned(),
                ),
            };
            let Some(chosen) = chosen else {
                let accepted_list = match values {
                    dt::ArgumentValues::Flag => json!([true, false]),
                    dt::ArgumentValues::OneOf(choices) => json!(choices),
                };
                return Err(JobError::value(Reason::InvalidArgumentValue.as_str()).with("accepted", accepted_list).with(
                    "detail",
                    Value::String(format!("`{key}` is {accepted}; {} is not. Send the call again with one of those, or leave `{key}` out when it is optional.", serde_json::to_string(&sent).unwrap_or_default())),
                ));
            };
            *value = Value::String(chosen);
        }
        // «./src/main.py» names the same file as «src/main.py»: the leading ./ is dropped, not refused
        // as unsafe_path (audit 2026-11-29), before the repeat guard and the writer see the path.
        if matches!(name, "write_file" | "apply_edit" | "read_file" | "delete_file" | "notebook_edit") {
            if let Some(path) = arguments.get("path").and_then(Value::as_str) {
                let mut trimmed = path;
                while let Some(rest) = trimmed.strip_prefix("./") {
                    trimmed = rest.trim_start_matches('/');
                }
                if trimmed.len() != path.len() && !trimmed.is_empty() {
                    let trimmed = trimmed.to_string();
                    arguments["path"] = Value::String(trimmed);
                }
            }
        }
        Ok(arguments)
    }

    /// What the model reads when [`Self::tool_arguments`] refused a call: the reason, what it said
    /// (`detail`, the `unknown` and `missing` names) and the tool's arguments. The caller adds
    /// `tools`, the names it offers (the job's turn and a helper are offered different ones).
    pub fn argument_refusal(&self, name: &str, error: &JobError) -> Value {
        let mut result = Value::from_iter([("ok", json!(false)), ("reason", s(error.message()))]);
        for key in ["detail", "unknown", "missing", "accepted"] {
            if let Some(value) = error.attr(key) {
                result[key] = value.clone();
            }
        }
        if let Some((required, optional)) = dt::tool_contract(name).filter(|_| self.offers_switched(name)) {
            result["expected"] = json!({"required": required, "optional": optional});
        }
        result
    }
}
