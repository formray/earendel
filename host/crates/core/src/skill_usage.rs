//! Port of `scripts/skill_usage.py`.
//!
//! Which skills Arc reads, and whether the jobs that read them were verified (after Hermes Agent).
//!
//! Hermes keeps per-skill telemetry (views, uses, patches) and a curator that archives skills unused
//! for 30 days (tools/skill_usage.py, agent/curator.py, MIT). Idleness is a weak signal; Earendel has
//! a better one, the host's verdict. So each job records the skills it read (`record_read`) and, at
//! the end, its verified outcome (`record_outcome`: True only when the host accepted the program).
//! `report()` gives per skill: reads, verified passes and failures among the jobs that read it, last
//! use. `archive_suggestions()` names skills that are never read or that keep appearing in failed
//! jobs: suggestions for a person or the promotion rule, never an automatic move or delete.
//!
//! The host owns the file (JSON, small, rewritten atomically); the model never writes it.
//!
//! The file is whatever `json.loads` accepts, so its values are held as Python values ([`pyval::Py`]):
//! ints of any size, non-finite floats, strings with lone surrogates, and the exceptions Python
//! raises on a hand-edited file with the wrong types (same kind; for an unsortable `at` the message
//! names the first incomparable pair Rust finds, which may differ from the pair timsort met).
//! Not reproduced (bridge error instead): sorting jobs whose `at` holds NaN or lists (timsort's
//! order for those depends on its merge pattern).

use crate::developer_context::pyobj::{self, PyErr, PyResult};
use pyval::Py;
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Oldest jobs are dropped; the report covers recent work.
pub const MAX_JOBS: usize = 500;
static LOCK: Mutex<()> = Mutex::new(());

/// `SkillUsage/usage.json` in Earendel's support folder: `EARENDEL_SUPPORT_DIR` when set (an
/// isolated host), else `Path.home() / 'Library/Application Support/Earendel'`.
pub fn default_file() -> PathBuf {
    support_from_env().join("SkillUsage/usage.json")
}

/// Earendel's support folder as the host resolves it (`resident_model::io::support_dir`).
pub fn support_from_env() -> PathBuf {
    match std::env::var_os("EARENDEL_SUPPORT_DIR").filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Library/Application Support/Earendel"),
    }
}

fn time_time() -> Py {
    Py::Float(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0))
}

/// `now or time.time()`.
fn now_or_time(now: &Py) -> Py {
    if now.truthy() {
        now.clone()
    } else {
        time_time()
    }
}

/// Python values as `json.loads` returns them and the functions handle them.
pub mod pyval {
    use super::{PyErr, PyResult};
    use crate::developer_context::pyobj;
    use num_bigint::BigInt;
    use num_traits::{FromPrimitive, ToPrimitive, Zero};
    use pycompat::json::{float_repr, write_str};
    use serde_json::{Map, Number, Value};
    use std::cmp::Ordering;

    #[derive(Debug, Clone)]
    pub enum Py {
        None,
        Bool(bool),
        Int(BigInt),
        Float(f64),
        /// A `str` of valid Unicode.
        Str(String),
        /// A `str` holding at least one lone surrogate, as code points.
        Lone(Vec<u32>),
        List(Vec<Py>),
        Tuple(Vec<Py>),
        /// A dict in insertion order (keys unique under Python `==`).
        Dict(Vec<(Py, Py)>),
    }

    impl Py {
        pub fn s(text: &str) -> Py {
            Py::Str(text.to_string())
        }

        pub fn int(n: i64) -> Py {
            Py::Int(BigInt::from(n))
        }

        pub fn from_units(units: Vec<u32>) -> Py {
            if units.iter().all(|&u| char::from_u32(u).is_some()) {
                Py::Str(pyobj::lossy(&units))
            } else {
                Py::Lone(units)
            }
        }

        /// The bridge's tagged JSON (developer_context transport) → a Python value.
        pub fn from_value(v: &Value) -> PyResult<Py> {
            Ok(match v {
                Value::Null => Py::None,
                Value::Bool(b) => Py::Bool(*b),
                Value::Number(n) => {
                    if pyobj::is_int(v) {
                        Py::Int(n.to_string().parse::<BigInt>().map_err(|e| PyErr::unsupported(e.to_string()))?)
                    } else {
                        Py::Float(n.to_string().parse::<f64>().map_err(|e| PyErr::unsupported(e.to_string()))?)
                    }
                }
                Value::String(s) => Py::Str(s.clone()),
                Value::Array(items) => Py::List(items.iter().map(Py::from_value).collect::<PyResult<_>>()?),
                Value::Object(map) => match pyobj::kind(v) {
                    None => Py::Dict(
                        map.iter().map(|(k, x)| Ok((Py::Str(k.clone()), Py::from_value(x)?))).collect::<PyResult<_>>()?,
                    ),
                    Some("str") => Py::from_units(pyobj::py_str(v).map(|s| s.units()).unwrap_or_default()),
                    Some("float") => Py::Float(match v["repr"].as_str().unwrap_or("nan") {
                        "inf" => f64::INFINITY,
                        "-inf" => f64::NEG_INFINITY,
                        _ => f64::NAN,
                    }),
                    Some("tuple") => Py::Tuple(
                        v["items"].as_array().map(|a| a.iter().map(Py::from_value).collect()).unwrap_or(Ok(vec![]))?,
                    ),
                    Some("dict") => {
                        let mut out: Vec<(Py, Py)> = Vec::new();
                        for pair in v["items"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
                            let key = Py::from_value(&pair[0])?;
                            let value = Py::from_value(&pair[1])?;
                            match out.iter().position(|(k, _)| k.py_eq(&key)) {
                                Some(at) => out[at].1 = value,
                                None => out.push((key, value)),
                            }
                        }
                        Py::Dict(out)
                    }
                    Some(other) => return Err(PyErr::unsupported(format!("a {other} value cannot be handled here"))),
                },
            })
        }

        /// A Python value → the bridge's tagged JSON.
        pub fn to_value(&self) -> Value {
            match self {
                Py::None => Value::Null,
                Py::Bool(b) => Value::Bool(*b),
                Py::Int(i) => Value::Number(i.to_string().parse::<Number>().expect("int")),
                Py::Float(x) if x.is_finite() => Value::Number(float_repr(*x, true).parse::<Number>().expect("float")),
                Py::Float(x) => pyobj::nonfinite(if x.is_nan() {
                    "nan"
                } else if *x > 0.0 {
                    "inf"
                } else {
                    "-inf"
                }),
                Py::Str(s) => Value::String(s.clone()),
                Py::Lone(units) => pyobj::units_value(units.clone()),
                Py::List(items) => Value::Array(items.iter().map(Py::to_value).collect()),
                Py::Tuple(items) => {
                    let mut out = Map::new();
                    out.insert(pyobj::PY.into(), Value::String("tuple".into()));
                    out.insert("items".into(), Value::Array(items.iter().map(Py::to_value).collect()));
                    Value::Object(out)
                }
                Py::Dict(pairs) => {
                    let plain = pairs
                        .iter()
                        .all(|(k, _)| matches!(k, Py::Str(s) if s != pyobj::PY && s != pyobj::RAISE));
                    if plain {
                        Value::Object(
                            pairs
                                .iter()
                                .map(|(k, x)| match k {
                                    Py::Str(s) => (s.clone(), x.to_value()),
                                    _ => unreachable!(),
                                })
                                .collect(),
                        )
                    } else {
                        let mut out = Map::new();
                        out.insert(pyobj::PY.into(), Value::String("dict".into()));
                        let items = pairs.iter().map(|(k, x)| Value::Array(vec![k.to_value(), x.to_value()]));
                        out.insert("items".into(), Value::Array(items.collect()));
                        Value::Object(out)
                    }
                }
            }
        }

        /// `type(v).__name__`.
        pub fn type_name(&self) -> &'static str {
            match self {
                Py::None => "NoneType",
                Py::Bool(_) => "bool",
                Py::Int(_) => "int",
                Py::Float(_) => "float",
                Py::Str(_) | Py::Lone(_) => "str",
                Py::List(_) => "list",
                Py::Tuple(_) => "tuple",
                Py::Dict(_) => "dict",
            }
        }

        /// `bool(v)`.
        pub fn truthy(&self) -> bool {
            match self {
                Py::None => false,
                Py::Bool(b) => *b,
                Py::Int(i) => !i.is_zero(),
                Py::Float(x) => *x != 0.0,
                Py::Str(s) => !s.is_empty(),
                Py::Lone(u) => !u.is_empty(),
                Py::List(a) | Py::Tuple(a) => !a.is_empty(),
                Py::Dict(d) => !d.is_empty(),
            }
        }

        pub fn units(&self) -> Option<Vec<u32>> {
            match self {
                Py::Str(s) => Some(s.chars().map(|c| c as u32).collect()),
                Py::Lone(u) => Some(u.clone()),
                _ => None,
            }
        }

        fn num(&self) -> Option<Num> {
            match self {
                Py::Bool(b) => Some(Num::I(BigInt::from(*b as u8))),
                Py::Int(i) => Some(Num::I(i.clone())),
                Py::Float(x) => Some(Num::F(*x)),
                _ => None,
            }
        }

        /// `a == b` (numbers across bool/int/float; NaN never equal).
        pub fn py_eq(&self, other: &Py) -> bool {
            if let (Some(a), Some(b)) = (self.num(), other.num()) {
                return a.compare_num(&b) == Some(Ordering::Equal);
            }
            match (self, other) {
                (Py::None, Py::None) => true,
                (Py::Str(a), Py::Str(b)) => a == b,
                (Py::Lone(a), Py::Lone(b)) => a == b,
                (Py::List(a), Py::List(b)) | (Py::Tuple(a), Py::Tuple(b)) => {
                    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.py_eq(y))
                }
                (Py::Dict(a), Py::Dict(b)) => {
                    a.len() == b.len()
                        && a.iter().all(|(k, x)| b.iter().any(|(kb, y)| kb.py_eq(k) && x.py_eq(y)))
                }
                _ => false,
            }
        }

        pub fn hashable(&self) -> bool {
            match self {
                Py::List(_) | Py::Dict(_) => false,
                Py::Tuple(items) => items.iter().all(Py::hashable),
                _ => true,
            }
        }

        /// `str(v)`.
        pub fn py_str(&self) -> String {
            match self {
                Py::Str(s) => s.clone(),
                other => pyobj::str_units(&other.to_value()).into_iter().map(|u| char::from_u32(u).unwrap_or('\u{fffd}')).collect(),
            }
        }

        /// `a OP b` for `<`/`>`: `Ok(None)` when Python would answer by an order Rust does not
        /// reproduce (NaN in a sort, lists).
        pub fn compare(&self, other: &Py, op: &str) -> PyResult<Option<Ordering>> {
            if let (Some(a), Some(b)) = (self.num(), other.num()) {
                return Ok(a.compare_num(&b));
            }
            match (self, other) {
                (a @ (Py::Str(_) | Py::Lone(_)), b @ (Py::Str(_) | Py::Lone(_))) => {
                    Ok(Some(a.units().unwrap().cmp(&b.units().unwrap())))
                }
                (Py::List(_), Py::List(_)) | (Py::Tuple(_), Py::Tuple(_)) => {
                    Err(PyErr::unsupported("comparing sequences is not reproduced"))
                }
                _ => Err(PyErr::type_error(format!(
                    "'{op}' not supported between instances of '{}' and '{}'",
                    self.type_name(),
                    other.type_name()
                ))),
            }
        }

        /// `self[key]` for a str key.
        pub fn getitem(&self, key: &str) -> PyResult<&Py> {
            match self {
                Py::Dict(pairs) => pairs
                    .iter()
                    .find(|(k, _)| matches!(k, Py::Str(s) if s == key))
                    .map(|(_, v)| v)
                    .ok_or_else(|| PyErr::new("KeyError", key)),
                other => Err(not_subscriptable(other)),
            }
        }

        /// `self.get(key, default)` (AttributeError for a non-dict).
        pub fn get(&self, key: &str, default: Py) -> PyResult<Py> {
            match self {
                Py::Dict(pairs) => Ok(pairs
                    .iter()
                    .find(|(k, _)| matches!(k, Py::Str(s) if s == key))
                    .map(|(_, v)| v.clone())
                    .unwrap_or(default)),
                other => Err(no_attribute(other, "get")),
            }
        }

        /// `self[key] = value` for a str key.
        pub fn setitem(&mut self, key: &str, value: Py) -> PyResult<()> {
            match self {
                Py::Dict(pairs) => {
                    match pairs.iter_mut().find(|(k, _)| matches!(k, Py::Str(s) if s == key)) {
                        Some((_, slot)) => *slot = value,
                        None => pairs.push((Py::s(key), value)),
                    }
                    Ok(())
                }
                Py::List(_) => Err(PyErr::type_error("list indices must be integers or slices, not str")),
                other => Err(PyErr::type_error(format!(
                    "'{}' object does not support item assignment",
                    other.type_name()
                ))),
            }
        }

        /// `iter(self)` as values (a str iterates its characters, a dict its keys).
        pub fn iterate(&self) -> PyResult<Vec<Py>> {
            match self {
                Py::List(a) | Py::Tuple(a) => Ok(a.clone()),
                Py::Dict(d) => Ok(d.iter().map(|(k, _)| k.clone()).collect()),
                Py::Str(_) | Py::Lone(_) => Ok(self.units().unwrap().into_iter().map(|u| Py::from_units(vec![u])).collect()),
                other => Err(PyErr::type_error(format!("'{}' object is not iterable", other.type_name()))),
            }
        }
    }

    pub fn not_subscriptable(v: &Py) -> PyErr {
        match v {
            Py::List(_) => PyErr::type_error("list indices must be integers or slices, not str"),
            Py::Tuple(_) => PyErr::type_error("tuple indices must be integers or slices, not str"),
            Py::Str(_) | Py::Lone(_) => PyErr::type_error("string indices must be integers, not 'str'"),
            other => PyErr::type_error(format!("'{}' object is not subscriptable", other.type_name())),
        }
    }

    pub fn no_attribute(v: &Py, attr: &str) -> PyErr {
        PyErr::new("AttributeError", format!("'{}' object has no attribute '{attr}'", v.type_name()))
    }

    pub fn unhashable(v: &Py) -> PyErr {
        PyErr::type_error(format!("unhashable type: '{}'", v.type_name()))
    }

    /// A number as Python compares it: ints exactly, floats as IEEE values.
    #[derive(Debug, Clone)]
    pub enum Num {
        I(BigInt),
        F(f64),
    }

    impl Num {
        /// Exact comparison (Python compares int and float without rounding); None with NaN.
        pub fn compare_num(&self, other: &Num) -> Option<Ordering> {
            match (self, other) {
                (Num::I(a), Num::I(b)) => Some(a.cmp(b)),
                (Num::F(a), Num::F(b)) => a.partial_cmp(b),
                (Num::I(a), Num::F(b)) => int_float(a, *b),
                (Num::F(a), Num::I(b)) => int_float(b, *a).map(Ordering::reverse),
            }
        }
    }

    fn int_float(i: &BigInt, f: f64) -> Option<Ordering> {
        if f.is_nan() {
            return None;
        }
        if f.is_infinite() {
            return Some(if f > 0.0 { Ordering::Less } else { Ordering::Greater });
        }
        let floor = f.floor();
        let whole = BigInt::from_f64(floor)?;
        Some(match i.cmp(&whole) {
            Ordering::Equal if f > floor => Ordering::Less,
            o => o,
        })
    }

    pub fn as_num(v: &Py) -> Option<Num> {
        v.num()
    }

    fn to_f64(n: &Num) -> PyResult<f64> {
        match n {
            Num::F(x) => Ok(*x),
            Num::I(i) => match i.to_f64() {
                Some(x) if x.is_finite() => Ok(x),
                _ => Err(PyErr::new("OverflowError", "int too large to convert to float")),
            },
        }
    }

    /// `a - b`.
    pub fn sub(a: &Num, b: &Num) -> PyResult<Num> {
        Ok(match (a, b) {
            (Num::I(x), Num::I(y)) => Num::I(x - y),
            _ => Num::F(to_f64(a)? - to_f64(b)?),
        })
    }

    /// `a * b`.
    pub fn mul(a: &Num, b: &Num) -> PyResult<Num> {
        Ok(match (a, b) {
            (Num::I(x), Num::I(y)) => Num::I(x * y),
            _ => Num::F(to_f64(a)? * to_f64(b)?),
        })
    }

    pub fn num_py(n: Num) -> Py {
        match n {
            Num::I(i) => Py::Int(i),
            Num::F(x) => Py::Float(x),
        }
    }

    fn write_units(out: &mut String, units: &[u32]) {
        // ensure_ascii: every unit outside printable ASCII is escaped, lone surrogates as they are.
        out.push('"');
        for &u in units {
            match char::from_u32(u) {
                Some(c) if u < 0x7f => {
                    let mut one = String::new();
                    write_str(&mut one, c.encode_utf8(&mut [0; 4]), true);
                    out.push_str(&one[1..one.len() - 1]);
                }
                Some(c) => {
                    let mut buf = [0u16; 2];
                    for unit in c.encode_utf16(&mut buf) {
                        out.push_str(&format!("\\u{:04x}", unit));
                    }
                }
                None => out.push_str(&format!("\\u{:04x}", u)),
            }
        }
        out.push('"');
    }

    /// `json.dumps(value, indent=indent)` (ensure_ascii, allow_nan, default separators).
    pub fn dumps(value: &Py, indent: Option<usize>) -> PyResult<String> {
        let mut out = String::new();
        write(&mut out, value, indent, 0)?;
        Ok(out)
    }

    fn newline(out: &mut String, indent: Option<usize>, level: usize) {
        if let Some(n) = indent {
            out.push('\n');
            out.push_str(&" ".repeat(n * level));
        }
    }

    fn write(out: &mut String, value: &Py, indent: Option<usize>, level: usize) -> PyResult<()> {
        let item_sep = if indent.is_some() { "," } else { ", " };
        match value {
            Py::None => out.push_str("null"),
            Py::Bool(true) => out.push_str("true"),
            Py::Bool(false) => out.push_str("false"),
            Py::Int(i) => out.push_str(&i.to_string()),
            Py::Float(x) => out.push_str(&float_repr(*x, true)),
            Py::Str(s) => write_str(out, s, true),
            Py::Lone(u) => write_units(out, u),
            Py::List(items) | Py::Tuple(items) => {
                if items.is_empty() {
                    out.push_str("[]");
                    return Ok(());
                }
                out.push('[');
                newline(out, indent, level + 1);
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(item_sep);
                        newline(out, indent, level + 1);
                    }
                    write(out, item, indent, level + 1)?;
                }
                newline(out, indent, level);
                out.push(']');
            }
            Py::Dict(pairs) => {
                if pairs.is_empty() {
                    out.push_str("{}");
                    return Ok(());
                }
                out.push('{');
                newline(out, indent, level + 1);
                for (i, (key, item)) in pairs.iter().enumerate() {
                    if i > 0 {
                        out.push_str(item_sep);
                        newline(out, indent, level + 1);
                    }
                    match key {
                        Py::Str(_) | Py::Lone(_) => write(out, key, indent, level)?,
                        Py::Int(n) => write_str(out, &n.to_string(), true),
                        Py::Float(x) => write_str(out, &float_repr(*x, true), true),
                        Py::Bool(b) => out.push_str(if *b { "\"true\"" } else { "\"false\"" }),
                        Py::None => out.push_str("\"null\""),
                        other => {
                            return Err(PyErr::type_error(format!(
                                "keys must be str, int, float, bool or None, not {}",
                                other.type_name()
                            )))
                        }
                    }
                    out.push_str(": ");
                    write(out, item, indent, level + 1)?;
                }
                newline(out, indent, level);
                out.push('}');
            }
        }
        Ok(())
    }
}

/// `{'jobs': {}}`.
fn empty() -> Py {
    Py::Dict(vec![(Py::s("jobs"), Py::Dict(vec![]))])
}

/// `Path(path).read_text(encoding='utf-8')` then `json.loads`; anything unreadable or not
/// `{'jobs': {...}}` starts over. RecursionError (deep nesting) propagates, as in Python.
pub fn load(path: &Path) -> PyResult<Py> {
    isolation_guard(path)?;
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(_) => return Ok(empty()),
    };
    let text = match String::from_utf8(bytes) {
        Ok(t) => t.replace("\r\n", "\n").replace('\r', "\n"),
        Err(_) => return Ok(empty()),
    };
    let units: Vec<u32> = text.chars().map(|c| c as u32).collect();
    let value = match pyobj::loads_units(&units, &pyobj::Loads::default()) {
        Ok(v) => v,
        Err(e) if e.kind == "JSONDecodeError" || e.kind == "ValueError" => return Ok(empty()),
        Err(e) => return Err(e),
    };
    let data = Py::from_value(&value)?;
    let ok = matches!(&data, Py::Dict(_)) && matches!(data.get("jobs", Py::None)?, Py::Dict(_));
    Ok(if ok { data } else { empty() })
}

fn jobs_of(data: &mut Py) -> &mut Vec<(Py, Py)> {
    match data {
        Py::Dict(pairs) => match pairs.iter_mut().find(|(k, _)| matches!(k, Py::Str(s) if s == "jobs")) {
            Some((_, Py::Dict(jobs))) => jobs,
            _ => unreachable!("load returns {{'jobs': dict}}"),
        },
        _ => unreachable!("load returns a dict"),
    }
}

/// Stable sort by `key` with Python's `<`; TypeError for incomparable keys.
fn sort_by_keys<T: Clone>(items: Vec<T>, keys: Vec<Py>) -> PyResult<Vec<T>> {
    if items.len() < 2 {
        return Ok(items);
    }
    // Validate first: every pair of keys must be comparable, and NaN is not reproduced.
    for key in &keys {
        if matches!(key, Py::Float(x) if x.is_nan()) {
            return Err(PyErr::unsupported("sorting NaN keys is not reproduced"));
        }
    }
    for pair in keys.windows(2) {
        pair[1].compare(&pair[0], "<")?;
    }
    for key in &keys[1..] {
        key.compare(&keys[0], "<")?;
    }
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| keys[a].compare(&keys[b], "<").ok().flatten().unwrap_or(std::cmp::Ordering::Equal));
    Ok(order.into_iter().map(|i| items[i].clone()).collect())
}

fn mkstemp(dir: &Path, prefix: &str) -> PyResult<(std::fs::File, PathBuf)> {
    use std::os::unix::fs::OpenOptionsExt;
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    for _ in 0..1000 {
        let mut seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
            ^ ((std::process::id() as u64) << 32)
            ^ COUNTER.fetch_add(0x9e37_79b9_7f4a_7c15, std::sync::atomic::Ordering::Relaxed);
        let mut name = String::from(prefix);
        for _ in 0..8 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            name.push(LETTERS[(seed % LETTERS.len() as u64) as usize] as char);
        }
        let candidate = dir.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&candidate) {
            Ok(file) => return Ok((file, candidate)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(os_error(&e, &candidate)),
        }
    }
    Err(PyErr::new("FileExistsError", "No usable temporary file name found"))
}

/// Test isolation (`pycompat::isolation`): the bridge, this crate's tests or a harness never
/// read or write the founder's real `usage.json` (the default under the real support folder).
fn isolation_guard(path: &Path) -> PyResult<()> {
    pycompat::isolation::guard(path, cfg!(test)).map_err(|e| os_error(&e, path))
}

/// An OSError as Python formats it: `[Errno n] strerror: 'path'`.
pub fn os_error(e: &std::io::Error, path: &Path) -> PyErr {
    let text = e.to_string();
    let strerror = text.split(" (os error").next().unwrap_or(&text).to_string();
    let kind = match e.kind() {
        std::io::ErrorKind::NotFound => "FileNotFoundError",
        std::io::ErrorKind::AlreadyExists => "FileExistsError",
        std::io::ErrorKind::PermissionDenied => "PermissionError",
        _ if e.raw_os_error() == Some(20) => "NotADirectoryError",
        _ if e.raw_os_error() == Some(21) => "IsADirectoryError",
        _ => "OSError",
    };
    let shown = pyobj::repr_units(&path.to_string_lossy().chars().map(|c| c as u32).collect::<Vec<_>>());
    match e.raw_os_error() {
        Some(n) => PyErr::new(kind, format!("[Errno {n}] {strerror}: {shown}")),
        None => PyErr::new(kind, strerror),
    }
}

fn parent(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Keeps the newest `max_jobs` jobs (by `at`) and rewrites the file atomically.
pub fn save(path: &Path, data: &Py, max_jobs: usize) -> PyResult<()> {
    isolation_guard(path)?;
    let dir = parent(path);
    std::fs::create_dir_all(&dir).map_err(|e| os_error(&e, &dir))?;
    let jobs = match data.getitem("jobs")? {
        Py::Dict(pairs) => pairs.clone(),
        other => return Err(pyval::no_attribute(other, "items")),
    };
    let keys = jobs.iter().map(|(_, job)| job.get("at", Py::int(0))).collect::<PyResult<Vec<_>>>()?;
    let sorted = sort_by_keys(jobs, keys)?;
    let start = sorted.len().saturating_sub(max_jobs);
    let kept = Py::Dict(vec![(Py::s("jobs"), Py::Dict(sorted[start..].to_vec()))]);
    let text = pyval::dumps(&kept, None);
    let (mut file, temporary) = mkstemp(&dir, ".usage-")?;
    let text = text?; // after mkstemp: Python leaves the temporary file behind too.
    file.write_all(text.as_bytes()).map_err(|e| os_error(&e, &temporary))?;
    drop(file);
    std::fs::rename(&temporary, path).map_err(|e| os_error(&e, path))?;
    Ok(())
}

fn job_key(job_id: &Value) -> Py {
    Py::from_units(pyobj::str_units(job_id))
}

/// `data['jobs'].setdefault(str(job_id), {...})`: the index of the job.
fn setdefault_job(jobs: &mut Vec<(Py, Py)>, key: Py, now: &Py) -> usize {
    match jobs.iter().position(|(k, _)| k.py_eq(&key)) {
        Some(at) => at,
        None => {
            let job = Py::Dict(vec![
                (Py::s("skills"), Py::List(vec![])),
                (Py::s("ok"), Py::None),
                (Py::s("at"), now_or_time(now)),
            ]);
            jobs.push((key, job));
            jobs.len() - 1
        }
    }
}

/// `skill in container` (Python's `in` for each container type).
fn contains(container: &Py, item: &Py) -> PyResult<bool> {
    match container {
        Py::List(a) | Py::Tuple(a) => Ok(a.iter().any(|x| x.py_eq(item))),
        Py::Dict(d) => {
            if !item.hashable() {
                return Err(pyval::unhashable(item));
            }
            Ok(d.iter().any(|(k, _)| k.py_eq(item)))
        }
        Py::Str(_) | Py::Lone(_) => match item.units() {
            Some(needle) => {
                let hay = container.units().unwrap();
                Ok(needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle.as_slice()))
            }
            None => Err(PyErr::type_error(format!(
                "'in <string>' requires string as left operand, not {}",
                item.type_name()
            ))),
        },
        other => Err(PyErr::type_error(format!("argument of type '{}' is not iterable", other.type_name()))),
    }
}

pub fn record_read(job_id: &Value, skill: &Value, path: &Path, now: &Value, max_jobs: usize) -> PyResult<()> {
    let skill = Py::from_value(skill)?;
    let now = Py::from_value(now)?;
    let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut data = load(path)?;
    {
        let jobs = jobs_of(&mut data);
        let at = setdefault_job(jobs, job_key(job_id), &now);
        let job = &mut jobs[at].1;
        let skills = match job {
            Py::Dict(pairs) => match pairs.iter_mut().find(|(k, _)| matches!(k, Py::Str(s) if s == "skills")) {
                Some((_, v)) => v,
                None => return Err(PyErr::new("KeyError", "skills")),
            },
            other => return Err(pyval::not_subscriptable(other)),
        };
        if !contains(skills, &skill)? {
            match skills {
                Py::List(items) => items.push(skill),
                other => return Err(pyval::no_attribute(other, "append")),
            }
        }
    }
    save(path, &data, max_jobs)
}

/// `ok` is the host's verdict (acceptance, checks, review), never the model's claim.
pub fn record_outcome(job_id: &Value, ok: &Value, path: &Path, now: &Value, max_jobs: usize) -> PyResult<()> {
    let ok = truthy_value(ok)?;
    let now = Py::from_value(now)?;
    let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut data = load(path)?;
    {
        let jobs = jobs_of(&mut data);
        let at = setdefault_job(jobs, job_key(job_id), &now);
        let job = &mut jobs[at].1;
        job.setitem("ok", Py::Bool(ok))?;
        job.setitem("at", now_or_time(&now))?;
    }
    save(path, &data, max_jobs)
}

/// `bool(v)` for any value the bridge carries.
fn truthy_value(v: &Value) -> PyResult<bool> {
    match pyobj::kind(v) {
        Some("bytes") | Some("bytearray") => Ok(v["hex"].as_str().is_some_and(|h| !h.is_empty())),
        Some("object") => Err(PyErr::unsupported("bool() of an arbitrary object is not reproduced")),
        _ => Ok(Py::from_value(v)?.truthy()),
    }
}

/// One report row.
#[derive(Debug, Clone)]
pub struct Row {
    pub reads: i64,
    pub passed: i64,
    pub failed: i64,
    pub last: Py,
}

impl Row {
    fn zero() -> Row {
        Row { reads: 0, passed: 0, failed: 0, last: Py::None }
    }

    pub fn to_py(&self) -> Py {
        Py::Dict(vec![
            (Py::s("reads"), Py::int(self.reads)),
            (Py::s("passed"), Py::int(self.passed)),
            (Py::s("failed"), Py::int(self.failed)),
            (Py::s("last"), self.last.clone()),
        ])
    }
}

/// `table.setdefault(name, zero row)`: the index of the row.
fn row_for(table: &mut Vec<(Py, Row)>, name: Py) -> PyResult<usize> {
    if !name.hashable() {
        return Err(pyval::unhashable(&name));
    }
    Ok(match table.iter().position(|(k, _)| k.py_eq(&name)) {
        Some(at) => at,
        None => {
            table.push((name, Row::zero()));
            table.len() - 1
        }
    })
}

/// `max(a, b)`: b only when `b > a`.
fn py_max(a: Py, b: Py) -> PyResult<Py> {
    match b.compare(&a, ">") {
        Ok(Some(std::cmp::Ordering::Greater)) => Ok(b),
        Ok(_) => Ok(a),
        Err(e) if e.kind == "unsupported" => Err(e),
        Err(_) => Err(PyErr::type_error(format!(
            "'>' not supported between instances of '{}' and '{}'",
            b.type_name(),
            a.type_name()
        ))),
    }
}

/// {skill: {reads, passed, failed, last}} for every skill read, plus `skills` with zeros.
pub fn report(path: &Path, skills: &Value) -> PyResult<Vec<(Py, Row)>> {
    let mut table: Vec<(Py, Row)> = Vec::new();
    for name in Py::from_value(skills)?.iterate()? {
        let at = row_for(&mut table, name)?;
        table[at].1 = Row::zero();
    }
    let mut data = load(path)?;
    let jobs = std::mem::take(jobs_of(&mut data));
    for (_, job) in jobs {
        for name in job.get("skills", Py::List(vec![]))?.iterate()? {
            let at = row_for(&mut table, name)?;
            let ok = job.get("ok", Py::None)?;
            let row = &mut table[at].1;
            row.reads += 1;
            if matches!(ok, Py::Bool(true)) {
                row.passed += 1;
            } else if matches!(ok, Py::Bool(false)) {
                row.failed += 1;
            }
            let last = if row.last.truthy() { row.last.clone() } else { Py::int(0) };
            row.last = py_max(last, job.get("at", Py::int(0))?)?;
        }
    }
    Ok(table)
}

fn binary_error(op: &str, a: &Py, b: &Py) -> PyErr {
    PyErr::type_error(format!("unsupported operand type(s) for {op}: '{}' and '{}'", a.type_name(), b.type_name()))
}

/// `now - last`.
fn idle_for(now: &Py, last: &Py) -> PyResult<pyval::Num> {
    match (pyval::as_num(now), pyval::as_num(last)) {
        (Some(a), Some(b)) => pyval::sub(&a, &b),
        _ => Err(binary_error("-", now, last)),
    }
}

/// `idle > idle_days * 86400`; a str, list or tuple `idle_days` repeats, then cannot compare.
fn longer_than(idle: &pyval::Num, idle_days: &Py) -> PyResult<bool> {
    let seconds = Py::int(86400);
    let limit = match pyval::as_num(idle_days) {
        Some(days) => pyval::mul(&days, &pyval::Num::I(86400.into()))?,
        None => match idle_days {
            Py::Str(_) | Py::Lone(_) | Py::List(_) | Py::Tuple(_) => {
                return Err(PyErr::type_error(format!(
                    "'>' not supported between instances of '{}' and '{}'",
                    pyval::num_py(idle.clone()).type_name(),
                    idle_days.type_name()
                )))
            }
            other => return Err(binary_error("*", other, &seconds)),
        },
    };
    Ok(idle.compare_num(&limit) == Some(std::cmp::Ordering::Greater))
}

/// `finished >= min_reads`.
fn at_least(finished: i64, min_reads: &Py) -> PyResult<bool> {
    match pyval::as_num(min_reads) {
        Some(n) => Ok(matches!(
            pyval::Num::I(finished.into()).compare_num(&n),
            Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
        )),
        None => Err(PyErr::type_error(format!(
            "'>=' not supported between instances of 'int' and '{}'",
            min_reads.type_name()
        ))),
    }
}

/// [(skill, reason)]: never read in the recorded window, idle for `idle_days`, or read by at
/// least `min_reads` finished jobs of which none passed.
pub fn archive_suggestions(
    path: &Path,
    skills: &Value,
    min_reads: &Value,
    now: &Value,
    idle_days: &Value,
) -> PyResult<Vec<(Py, String)>> {
    let now = now_or_time(&Py::from_value(now)?);
    let min_reads = Py::from_value(min_reads)?;
    let idle_days = Py::from_value(idle_days)?;
    let table = report(path, skills)?;
    let keys: Vec<Py> = table.iter().map(|(k, _)| k.clone()).collect();
    let rows = sort_by_keys(table, keys)?;
    let mut suggestions = Vec::new();
    for (name, row) in rows {
        let finished = row.passed + row.failed;
        if row.reads == 0 {
            suggestions.push((name, "never read".to_string()));
            continue;
        }
        if row.last.truthy() && longer_than(&idle_for(&now, &row.last)?, &idle_days)? {
            suggestions.push((name, format!("not read for {} days", idle_days.py_str())));
            continue;
        }
        if at_least(finished, &min_reads)? && row.passed == 0 {
            suggestions.push((name, format!("read by {finished} finished jobs, none verified")));
        }
    }
    Ok(suggestions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const DAY: i64 = 86400;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(name: &str) -> Tmp {
            let dir = std::env::temp_dir().join(format!("skill-usage-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Tmp(dir)
        }
        fn file(&self) -> PathBuf {
            self.0.join("state").join("usage.json")
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn row(table: &[(Py, Row)], name: &str) -> Value {
        table.iter().find(|(k, _)| matches!(k, Py::Str(s) if s == name)).map(|(_, r)| r.to_py().to_value()).unwrap()
    }

    #[test]
    fn reads_are_counted_once_per_job_against_the_verdict() {
        let tmp = Tmp::new("reads");
        let f = tmp.file();
        record_read(&json!("j1"), &json!("debugging"), &f, &json!(10), MAX_JOBS).unwrap();
        record_read(&json!("j1"), &json!("debugging"), &f, &json!(11), MAX_JOBS).unwrap();
        record_read(&json!("j1"), &json!("rust-cli"), &f, &json!(12), MAX_JOBS).unwrap();
        record_outcome(&json!("j1"), &json!(true), &f, &json!(13), MAX_JOBS).unwrap();
        record_read(&json!("j2"), &json!("debugging"), &f, &json!(20), MAX_JOBS).unwrap();
        record_outcome(&json!("j2"), &json!(false), &f, &json!(21), MAX_JOBS).unwrap();
        record_read(&json!("j3"), &json!("debugging"), &f, &json!(30), MAX_JOBS).unwrap();
        let table = report(&f, &json!(["clustering"])).unwrap();
        assert_eq!(row(&table, "debugging"), json!({"reads": 3, "passed": 1, "failed": 1, "last": 30}));
        assert_eq!(row(&table, "rust-cli")["passed"], json!(1));
        assert_eq!(row(&table, "clustering"), json!({"reads": 0, "passed": 0, "failed": 0, "last": null}));
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.starts_with("{\"jobs\": {\"j1\": {\"skills\": [\"debugging\", \"rust-cli\"], \"ok\": true, \"at\": 13}"), "{text}");
    }

    #[test]
    fn suggestions_never_read_idle_and_never_verified() {
        let tmp = Tmp::new("suggest");
        let f = tmp.file();
        let now = 100 * DAY;
        record_read(&json!("old"), &json!("stale-skill"), &f, &json!(now - 40 * DAY), MAX_JOBS).unwrap();
        for i in 0..5 {
            record_read(&json!(format!("f{i}")), &json!("bad-skill"), &f, &json!(now - DAY), MAX_JOBS).unwrap();
            record_outcome(&json!(format!("f{i}")), &json!(false), &f, &json!(now - DAY), MAX_JOBS).unwrap();
        }
        record_read(&json!("ok"), &json!("good-skill"), &f, &json!(now - DAY), MAX_JOBS).unwrap();
        record_outcome(&json!("ok"), &json!(true), &f, &json!(now - DAY), MAX_JOBS).unwrap();
        let s = archive_suggestions(&f, &json!(["unused", "good-skill"]), &json!(5), &json!(now), &json!(30)).unwrap();
        let get = |n: &str| s.iter().find(|(k, _)| matches!(k, Py::Str(x) if x == n)).map(|(_, w)| w.clone());
        assert_eq!(get("unused").unwrap(), "never read");
        assert_eq!(get("stale-skill").unwrap(), "not read for 30 days");
        assert_eq!(get("bad-skill").unwrap(), "read by 5 finished jobs, none verified");
        assert!(get("good-skill").is_none());
        assert!(f.exists());
    }

    #[test]
    fn a_corrupt_file_starts_over_and_old_jobs_are_dropped() {
        let tmp = Tmp::new("corrupt");
        let f = tmp.file();
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "{not json").unwrap();
        assert!(report(&f, &json!([])).unwrap().is_empty());
        for i in 0..MAX_JOBS + 3 {
            record_outcome(&json!(format!("j{i}")), &json!(true), &f, &json!(i + 1), MAX_JOBS).unwrap();
        }
        let data = load(&f).unwrap().to_value();
        let jobs = data["jobs"].as_object().unwrap();
        assert_eq!(jobs.len(), MAX_JOBS);
        assert!(!jobs.contains_key("j0"));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600); // mkstemp
    }

    #[test]
    fn wrong_types_raise_what_python_raises() {
        let tmp = Tmp::new("types");
        let f = tmp.file();
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, r#"{"jobs": {"a": [1], "b": {"at": 1}}}"#).unwrap();
        let e = report(&f, &json!([])).unwrap_err();
        assert_eq!((e.kind, e.msg.as_str()), ("AttributeError", "'list' object has no attribute 'get'"));
        let e = record_read(&json!("b"), &json!("x"), &f, &json!(5), MAX_JOBS).unwrap_err();
        assert_eq!((e.kind, e.msg.as_str()), ("KeyError", "skills"));
        let e = record_outcome(&json!("a"), &json!(1), &f, &json!(5), MAX_JOBS).unwrap_err();
        assert_eq!(e.kind, "TypeError");
        std::fs::write(&f, r#"{"jobs": {"a": {"skills": ["s"], "at": "x"}}}"#).unwrap();
        let e = report(&f, &json!([])).unwrap_err();
        assert_eq!(e.msg, "'>' not supported between instances of 'str' and 'int'");
    }

    #[test]
    fn max_keeps_the_first_of_equal_values_and_ints_compare_exactly_with_floats() {
        assert!(matches!(py_max(Py::int(0), Py::Float(0.0)).unwrap(), Py::Int(_)));
        assert!(matches!(py_max(Py::int(5), Py::Float(5.5)).unwrap(), Py::Float(_)));
        let big = Py::Int("9007199254740993".parse().unwrap());
        assert!(matches!(py_max(Py::Float(9007199254740992.0), big).unwrap(), Py::Int(_)));
    }
}
