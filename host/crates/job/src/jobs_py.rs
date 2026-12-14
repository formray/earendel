//! Python value semantics the developer job needs over `serde_json::Value` (tagged values from
//! `earendel_core::developer_context::pyobj` included): truthiness, `dict.get`, `str()`,
//! `json.dumps` with Python's options, bytes, and dict construction in Python's key order.

use crate::jobs_host::{JobError, JR};
use earendel_core::developer_context::pyobj;
use pycompat::json::{float_repr, write_str, Dumps};
use pycompat::text;
use serde_json::{Map, Value};

pub static NONE: Value = Value::Null;

pub use pyobj::truthy;

/// `v.get(key)` for a plain dict (None otherwise or when missing).
pub fn get<'a>(v: &'a Value, key: &str) -> &'a Value {
    match v {
        Value::Object(m) if pyobj::kind(v).is_none() => m.get(key).unwrap_or(&NONE),
        _ => &NONE,
    }
}

/// `key in v` for a plain dict.
pub fn has(v: &Value, key: &str) -> bool {
    matches!(v, Value::Object(m) if pyobj::kind(v).is_none() && m.contains_key(key))
}

/// `isinstance(v, dict)`.
pub fn is_dict(v: &Value) -> bool {
    pyobj::is_dict(v)
}

/// A plain dict (str keys only).
pub fn plain_dict(v: &Value) -> Option<&Map<String, Value>> {
    match v {
        Value::Object(m) if pyobj::kind(v).is_none() => Some(m),
        _ => None,
    }
}

/// `isinstance(v, str)`.
pub fn is_str(v: &Value) -> bool {
    pyobj::py_str(v).is_some()
}

/// `type(v) is int` (bool excluded).
pub fn is_int(v: &Value) -> bool {
    pyobj::is_int(v)
}

/// `type(v) in (int, float)`.
pub fn is_number(v: &Value) -> bool {
    v.is_number() || pyobj::kind(v) == Some("float")
}

pub fn int(v: &Value) -> Option<i128> {
    pyobj::int_i128(v)
}

/// A Python number as f64 (bool counts as int).
pub fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.to_string().parse::<f64>().ok(),
        _ if pyobj::kind(v) == Some("float") => Some(match v["repr"].as_str().unwrap_or("nan") {
            "inf" => f64::INFINITY,
            "-inf" => f64::NEG_INFINITY,
            _ => f64::NAN,
        }),
        _ => None,
    }
}

/// `str(v)`.
pub fn str_of(v: &Value) -> String {
    match pyobj::py_str(v) {
        Some(s) => s.lossy(),
        None => pyobj::repr(v),
    }
}

/// `str(v or '')`.
pub fn str_or_empty(v: &Value) -> String {
    if truthy(v) {
        str_of(v)
    } else {
        String::new()
    }
}

/// A tool's flag: JSON true/false, and for a model that still sends text, "true"/"false" in any case
/// or 1/0. Anything else is None: the call is refused naming the accepted values, never read as
/// false (take x050rc1: `"background":"True"` took the foreground branch and waited 10 minutes).
pub fn flag_value(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) if n.as_f64() == Some(1.0) => Some(true),
        Value::Number(n) if n.as_f64() == Some(0.0) => Some(false),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// A flag the call's arguments already passed ([`flag_value`] checked it in `tool_arguments`).
pub fn flag(v: &Value) -> bool {
    flag_value(v) == Some(true)
}

/// The text of a str value (lone surrogates replaced).
pub fn text_of(v: &Value) -> Option<String> {
    pyobj::py_str(v).map(|s| s.lossy())
}

pub fn s(text: &str) -> Value {
    Value::String(text.to_string())
}

/// A JSON float as Python prints it.
pub fn float(x: f64) -> Value {
    if x.is_finite() {
        pycompat::json::float(x)
    } else {
        pyobj::nonfinite(if x.is_nan() { "nan" } else if x > 0.0 { "inf" } else { "-inf" })
    }
}

pub fn bytes_of(v: &Value) -> Option<Vec<u8>> {
    pyobj::bytes_of(v)
}

/// A `bytes` value.
pub fn bytes_value(data: &[u8]) -> Value {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(data.len() * 2);
    for &byte in data {
        hex.push(char::from(HEX[usize::from(byte >> 4)]));
        hex.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    let mut out = Map::new();
    out.insert(pyobj::PY.into(), s("bytes"));
    out.insert("hex".into(), Value::String(hex));
    Value::Object(out)
}

/// A `tuple` value.
pub fn tuple(items: Vec<Value>) -> Value {
    let mut out = Map::new();
    out.insert(pyobj::PY.into(), s("tuple"));
    out.insert("items".into(), Value::Array(items));
    Value::Object(out)
}

/// Items of a list or tuple.
pub fn items(v: &Value) -> Option<&Vec<Value>> {
    match v {
        Value::Array(a) => Some(a),
        _ if pyobj::kind(v) == Some("tuple") => v["items"].as_array(),
        _ => None,
    }
}

/// `a, b = v` for a tuple or list of two.
pub fn unpack2(v: Value) -> JR<(Value, Value)> {
    let list = match v {
        Value::Array(a) => a,
        ref t if pyobj::kind(t) == Some("tuple") => t["items"].as_array().cloned().unwrap_or_default(),
        other => {
            return Err(JobError::raise(
                "TypeError",
                format!("cannot unpack non-iterable {} object", pyobj::type_name(&other)),
            ))
        }
    };
    match list.len() {
        2 => {
            let mut it = list.into_iter();
            Ok((it.next().unwrap(), it.next().unwrap()))
        }
        n if n > 2 => Err(JobError::value("too many values to unpack (expected 2)")),
        n => Err(JobError::value(format!("not enough values to unpack (expected 2, got {n})"))),
    }
}

/// `a == b` with Python's numeric equality.
pub fn eq(a: &Value, b: &Value) -> bool {
    crate::pyshared::pyv::eq(a, b)
}

/// UTF-8 bytes of a str value (`str.encode()`); UnicodeEncodeError for lone surrogates.
pub fn encode(v: &Value) -> JR<Vec<u8>> {
    match pyobj::py_str(v) {
        Some(pyobj::PyStr::Plain(s)) => Ok(s.as_bytes().to_vec()),
        Some(pyobj::PyStr::Lone(_)) => Err(JobError::raise("UnicodeEncodeError", "'utf-8' codec can't encode character: surrogates not allowed")),
        None => Err(JobError::raise("AttributeError", format!("'{}' object has no attribute 'encode'", pyobj::type_name(v)))),
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    text::sha256_hex(data)
}

/// `hashlib.sha256(text.encode()).hexdigest()`.
pub fn sha_text(v: &Value) -> JR<String> {
    Ok(sha256_hex(&encode(v)?))
}

/// `bytes.decode('utf-8', 'replace')`.
pub fn decode_replace(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// `json.dumps(v, ...)` over tagged values: tuples as lists, nan/inf, dicts with int/float/
/// bool/None keys converted as Python does; TypeError for bytes and other objects. Lone
/// surrogates are escaped with `ensure_ascii`, and raise UnicodeEncodeError otherwise (every
/// caller encodes the text right after, which is where Python raises it).
pub fn dumps(v: &Value, opts: &Dumps) -> JR<String> {
    let mut out = String::new();
    write(&mut out, v, opts, 0)?;
    Ok(out)
}

/// `json.dumps(v, ensure_ascii=False).encode()` byte length.
pub fn dumps_len_utf8(v: &Value) -> JR<usize> {
    Ok(dumps(v, &Dumps::new().ascii(false))?.len())
}

fn newline(out: &mut String, opts: &Dumps, level: usize) {
    if let Some(n) = opts.indent {
        out.push('\n');
        for _ in 0..n * level {
            out.push(' ');
        }
    }
}

fn write_units(out: &mut String, units: &[u32], ensure_ascii: bool) -> JR<()> {
    if !ensure_ascii && units.iter().any(|u| (0xd800..0xe000).contains(u)) {
        return Err(JobError::raise("UnicodeEncodeError", "'utf-8' codec can't encode character: surrogates not allowed"));
    }
    out.push('"');
    for &u in units {
        match char::from_u32(u) {
            Some(c) => {
                let mut one = String::new();
                write_str(&mut one, &c.to_string(), ensure_ascii);
                out.push_str(&one[1..one.len() - 1]);
            }
            None => out.push_str(&format!("\\u{u:04x}")),
        }
    }
    out.push('"');
    Ok(())
}

fn key_text(key: &Value) -> JR<Option<String>> {
    Ok(match key {
        Value::String(s) => Some(s.clone()),
        Value::Bool(true) => Some("true".into()),
        Value::Bool(false) => Some("false".into()),
        Value::Null => Some("null".into()),
        Value::Number(_) => Some(Dumps::new().dumps(key)),
        _ if pyobj::kind(key) == Some("float") => Some(match key["repr"].as_str().unwrap_or("nan") {
            "inf" => "Infinity".into(),
            "-inf" => "-Infinity".into(),
            _ => "NaN".into(),
        }),
        _ if pyobj::kind(key) == Some("str") => None,
        _ => {
            return Err(JobError::raise(
                "TypeError",
                format!("keys must be str, int, float, bool or None, not {}", pyobj::type_name(key)),
            ))
        }
    })
}

fn write(out: &mut String, v: &Value, opts: &Dumps, level: usize) -> JR<()> {
    match v {
        Value::Object(map) if pyobj::kind(v).is_some() => match pyobj::kind(v) {
            Some("str") => write_units(out, &pyobj::py_str(v).map(|s| s.units()).unwrap_or_default(), opts.ensure_ascii),
            Some("float") => {
                out.push_str(match v["repr"].as_str().unwrap_or("nan") {
                    "inf" => "Infinity",
                    "-inf" => "-Infinity",
                    _ => "NaN",
                });
                Ok(())
            }
            Some("tuple") => write(out, &Value::Array(v["items"].as_array().cloned().unwrap_or_default()), opts, level),
            Some("dict") => {
                let mut pairs = Vec::new();
                for pair in v["items"].as_array().cloned().unwrap_or_default() {
                    let key = &pair[0];
                    match key_text(key)? {
                        Some(k) => pairs.push((k, pair[1].clone(), None)),
                        None => pairs.push((String::new(), pair[1].clone(), Some(key.clone()))),
                    }
                }
                if opts.sort_keys {
                    pairs.sort_by(|a, b| a.0.cmp(&b.0));
                }
                if pairs.is_empty() {
                    out.push_str("{}");
                    return Ok(());
                }
                out.push('{');
                newline(out, opts, level + 1);
                for (i, (k, value, raw)) in pairs.iter().enumerate() {
                    if i > 0 {
                        out.push_str(&opts.item_sep);
                        newline(out, opts, level + 1);
                    }
                    match raw {
                        Some(raw) => write(out, raw, opts, level + 1)?,
                        None => write_str(out, k, opts.ensure_ascii),
                    }
                    out.push_str(&opts.key_sep);
                    write(out, value, opts, level + 1)?;
                }
                newline(out, opts, level);
                out.push('}');
                let _ = map;
                Ok(())
            }
            _ => Err(JobError::raise("TypeError", format!("Object of type {} is not JSON serializable", pyobj::type_name(v)))),
        },
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return Ok(());
            }
            out.push('{');
            newline(out, opts, level + 1);
            let mut keys: Vec<&String> = map.keys().collect();
            if opts.sort_keys {
                keys.sort();
            }
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push_str(&opts.item_sep);
                    newline(out, opts, level + 1);
                }
                write_str(out, key, opts.ensure_ascii);
                out.push_str(&opts.key_sep);
                write(out, &map[key], opts, level + 1)?;
            }
            newline(out, opts, level);
            out.push('}');
            Ok(())
        }
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return Ok(());
            }
            out.push('[');
            newline(out, opts, level + 1);
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(&opts.item_sep);
                    newline(out, opts, level + 1);
                }
                write(out, item, opts, level + 1)?;
            }
            newline(out, opts, level);
            out.push(']');
            Ok(())
        }
        Value::Number(n) => {
            let text = n.to_string();
            if text.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
                out.push_str(if text == "-0" { "0" } else { &text });
            } else {
                out.push_str(&float_repr(text.parse::<f64>().unwrap_or(0.0), true));
            }
            Ok(())
        }
        other => {
            out.push_str(&Dumps { indent: None, ..opts.clone() }.dumps(other));
            Ok(())
        }
    }
}

/// `json.dumps(v)` (Python defaults).
pub fn dumps_default(v: &Value) -> JR<String> {
    dumps(v, &Dumps::new())
}

/// `json.dumps(v, ensure_ascii=False)`.
pub fn dumps_utf8(v: &Value) -> JR<String> {
    dumps(v, &Dumps::new().ascii(false))
}

/// `json.dumps(v, ensure_ascii=False, sort_keys=True, separators=(',', ':'))`.
pub fn canonical(v: &Value) -> JR<String> {
    dumps(v, &Dumps::new().ascii(false).sorted(true).compact())
}

/// A dict literal in Python's key order: later duplicates replace the value in place.
pub fn dict(pairs: Vec<(&str, Value)>) -> Value {
    let mut out = Map::new();
    for (k, v) in pairs {
        out.insert(k.to_string(), v);
    }
    Value::Object(out)
}

/// `{**a, **b}` for plain dicts (a non-dict side contributes nothing).
pub fn merge(a: &Value, b: &Value) -> Value {
    let mut out = plain_dict(a).cloned().unwrap_or_default();
    if let Some(m) = plain_dict(b) {
        for (k, v) in m {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

/// `dict(**base, key=value)` in place.
pub fn set(map: &mut Value, key: &str, value: Value) {
    if let Value::Object(m) = map {
        m.insert(key.to_string(), value);
    }
}

/// `str.splitlines()`.
pub fn splitlines(text: &str) -> Vec<&str> {
    earendel_core::developer_python_diagnostics::splitlines(text)
}

/// `str.splitlines(keepends=True)`.
pub fn splitlines_keepends(text: &str) -> Vec<&str> {
    pycompat::text::splitlines_iter(text, true).collect()
}

/// `text[:n]` in code points.
pub fn head(text: &str, n: usize) -> &str {
    text::head(text, n)
}

/// `len(text)` in code points.
pub fn len(text: &str) -> usize {
    text::len(text)
}

/// `str(error) or default`.
pub fn or<'a>(text: &'a str, default: &'a str) -> &'a str {
    if text.is_empty() {
        default
    } else {
        text
    }
}

/// `isinstance(v, list)` items, else empty.
pub fn list(v: &Value) -> &[Value] {
    match v {
        Value::Array(a) => a,
        _ => &[],
    }
}

/// `v[key]` for a plain dict, KeyError otherwise.
pub fn idx<'a>(v: &'a Value, key: &str) -> JR<&'a Value> {
    crate::pyshared::pyv::idx(v, key).map_err(JobError::from)
}

/// `str(v)` for an f-string field.
pub fn fstr(v: &Value) -> String {
    crate::pyshared::pyv::fstr(v)
}

/// `repr(v)`.
pub fn repr(v: &Value) -> String {
    crate::pyshared::pyv::repr(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Take x050rc1 (2026-12-05): Qwen4 sent `"background":"True"`, read as false, and its server ran
    /// in the foreground for 10 minutes. A flag is JSON true/false, or a string a model may send for
    /// it in any case, or 1/0; anything else is no flag at all (the call is refused, never read as false).
    #[test]
    fn a_flag_is_true_false_or_neither() {
        for yes in [json!("true"), json!("True"), json!("TRUE"), json!(" true "), json!("1"), json!(true), json!(1)] {
            assert_eq!(flag_value(&yes), Some(true), "{yes}");
            assert!(flag(&yes), "{yes}");
        }
        for no in [json!("false"), json!("False"), json!("FALSE"), json!("0"), json!(false), json!(0)] {
            assert_eq!(flag_value(&no), Some(false), "{no}");
            assert!(!flag(&no), "{no}");
        }
        for neither in [json!(""), json!("yes"), json!("yes please"), json!("on"), json!(2), Value::Null, json!(["true"])] {
            assert_eq!(flag_value(&neither), None, "{neither}");
        }
    }

    #[test]
    fn bytes_value_preserves_the_ordered_wire_for_every_byte() {
        let all: Vec<u8> = (0..=255).collect();
        for data in std::iter::once(&[][..]).chain(all.chunks(1)).chain(std::iter::once(all.as_slice())) {
            let hex: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
            let expected = format!(r#"{{"\u0000py":"bytes","hex":"{hex}"}}"#);
            let tagged = bytes_value(data);
            assert_eq!(tagged.to_string(), expected);
            assert_eq!(bytes_of(&tagged).as_deref(), Some(data));
        }
    }
}
