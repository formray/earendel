//! The developer job contract crosses HTTP, journals and plugin boundaries. Keep the original
//! ordered JSON so extension fields, missing fields and legacy value types survive a round trip.

use crate::developer_context::pyobj;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Runtime {
    Rust,
    Node,
    Python,
    Shell,
    Other,
}

impl Runtime {
    pub fn from_name(name: &str) -> Self {
        match name {
            "rust" => Self::Rust,
            "node" => Self::Node,
            "python" => Self::Python,
            "shell" => Self::Shell,
            _ => Self::Other,
        }
    }
}

/// A snapshot of the immutable job inputs. The runtime and decision flags are decoded once.
/// Text and extension values borrow their original storage in the wire object.
#[derive(Clone, Debug, Serialize)]
#[serde(transparent)]
pub struct Contract {
    wire: Value,
    #[serde(skip)]
    runtime: Option<Runtime>,
    #[serde(skip)]
    flags: ContractFlags,
    #[serde(skip)]
    named_output: Option<String>,
    #[serde(skip)]
    dictionary: bool,
}

#[derive(Clone, Debug)]
struct ContractFlags {
    continues: bool,
    needs_launch: bool,
    clarified: bool,
    needs_migration: bool,
    source_readonly: bool,
    run_only: bool,
    window_app: bool,
}

impl From<Value> for Contract {
    fn from(wire: Value) -> Self {
        let fields = wire.as_object().filter(|_| pyobj::kind(&wire).is_none());
        let field = |key: Field| fields.and_then(|m| m.get(key.name()));
        let runtime = field(Field::Runtime).and_then(Value::as_str).map(Runtime::from_name);
        let truthy = |key| field(key).is_some_and(pyobj::truthy);
        let enabled = |key| field(key).and_then(Value::as_bool) == Some(true);
        let flags = ContractFlags {
            continues: truthy(Field::Continues),
            needs_launch: truthy(Field::NeedsLaunch),
            clarified: truthy(Field::Clarified),
            needs_migration: enabled(Field::NeedsMigration),
            source_readonly: enabled(Field::SourceReadonly),
            run_only: enabled(Field::RunOnly),
            window_app: enabled(Field::WindowApp),
        };
        // Old and current wire contracts both preserve the request. Bind its declared
        // destination once so the entry, mandatory checks and download use the same path.
        let named_output = field(Field::StaticFormat).and_then(Value::as_str)
            .and_then(|_| field(Field::Request).and_then(Value::as_str))
            .and_then(crate::developer_intent::named_static_output);
        Self { dictionary: fields.is_some(), wire, runtime, flags, named_output }
    }
}

impl<'de> Deserialize<'de> for Contract {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Value::deserialize(deserializer).map(Self::from)
    }
}

/// Automatic delivery, like jobs that predate the field, honors an explicit
/// archive handoff in the person's request. A routed ZIP remains authoritative.
pub fn requests_project_archive(contract: &Value) -> bool {
    match contract.get(Field::Delivery.name()).and_then(Value::as_str) {
        None | Some("auto") => contract.get(Field::Request.name()).and_then(Value::as_str)
            .is_some_and(crate::developer_intent::project_archive_request),
        Some(delivery) => delivery == "project_zip",
    }
}

impl Contract {
    pub fn runtime(&self) -> Option<Runtime> {
        self.runtime
    }

    pub fn continues(&self) -> bool {
        self.flags.continues
    }

    pub fn needs_launch(&self) -> bool {
        self.flags.needs_launch
    }

    pub fn clarified(&self) -> bool {
        self.flags.clarified
    }

    pub fn as_value(&self) -> &Value {
        &self.wire
    }

    pub fn into_value(self) -> Value {
        self.wire
    }

    pub fn request(&self) -> Option<&str> {
        self.field(Field::Request).as_str()
    }

    pub fn static_format(&self) -> Option<&str> {
        self.field(Field::StaticFormat).as_str()
    }

    pub fn named_output(&self) -> Option<&str> {
        self.named_output.as_deref()
    }

    pub fn needs_migration(&self) -> bool {
        self.flags.needs_migration
    }

    pub fn source_readonly(&self) -> bool {
        self.flags.source_readonly
    }

    pub fn run_only(&self) -> bool {
        self.flags.run_only
    }

    pub fn window_app(&self) -> bool {
        self.flags.window_app
    }

    /// The runner publishes these four keys in this order; absent values appear as JSON null.
    pub fn runner_summary(&self) -> Value {
        let mut summary = serde_json::Map::with_capacity(4);
        for field in [Field::Runtime, Field::Role, Field::RequestSha256, Field::LimitS] {
            field.insert(&mut summary, self.field(field).clone());
        }
        Value::Object(summary)
    }

    /// The selection error keeps its wire value when it is truthy, including tagged values.
    pub fn skill_error(&self) -> Option<&Value> {
        self.optional(Field::SkillError).filter(|error| pyobj::truthy(error))
    }

    /// Missing and tagged non-dictionary inputs have no field, as in the job's dictionary lookup.
    pub fn optional(&self, field: Field) -> Option<&Value> {
        if !self.dictionary {
            return None;
        }
        self.wire.get(field.name())
    }

    pub fn field(&self, field: Field) -> &Value {
        self.optional(field).unwrap_or(&Value::Null)
    }
}

macro_rules! contract_fields {
    ($($field:ident => $name:literal),+ $(,)?) => {
        /// Known keys shared by the job and the lower-level wire adapters. Each adapter retains
        /// its own missing-key, reference-resolution and dictionary error behaviour.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Field { $($field),+ }

        impl Field {
            pub const fn name(self) -> &'static str {
                match self { $(Self::$field => $name),+ }
            }
        }
    };
}

impl Field {
    pub(crate) fn insert(self, object: &mut serde_json::Map<String, Value>, value: Value) {
        object.insert(self.name().into(), value);
    }
}

contract_fields! {
    AssistantMessageId => "assistant_message_id",
    CargoRun => "cargo_run",
    Clarified => "clarified",
    Continues => "continues",
    ExportDesktop => "export_desktop",
    Help => "help",
    LimitS => "limit_s",
    NeedsBuild => "needs_build",
    NeedsLaunch => "needs_launch",
    NeedsMigration => "needs_migration",
    OpenTerminal => "open_terminal",
    Prerequisites => "prerequisites",
    ProjectSlug => "project_slug",
    Request => "request",
    RequestSha256 => "request_sha256",
    ResumeContext => "resume_context",
    Role => "role",
    RunOnly => "run_only",
    Runtime => "runtime",
    SkillError => "skill_error",
    SkillId => "skill_id",
    SkillVersion => "skill_version",
    SourceReadonly => "source_readonly",
    StaticFormat => "static_format",
    Delivery => "delivery",
    Thinking => "thinking",
    WindowApp => "window_app",
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn runner_summary_preserves_wire_types_order_and_missing_keys() {
        let wire = r#"{"limit_s":123456789012345678901234567890,"ignored":1,"role":{"z":0,"a":2},"runtime":"future"}"#;
        let contract: Contract = serde_json::from_str(wire).unwrap();
        let summary = r#"{"runtime":"future","role":{"z":0,"a":2},"request_sha256":null,"limit_s":123456789012345678901234567890}"#;
        assert_eq!(contract.runner_summary().to_string(), summary);
        assert_eq!(serde_json::to_string(&contract).unwrap(), wire);
        let empty = r#"{"runtime":null,"role":null,"request_sha256":null,"limit_s":null}"#;
        for wire in [Value::Null, json!([]), json!({}), json!({(pyobj::PY):"dict","runtime":"rust"})] {
            assert_eq!(Contract::from(wire).runner_summary().to_string(), empty);
        }
    }

    #[test]
    fn flags_decode_once_and_keep_legacy_truth_values() {
        for (value, expected) in [
            (Value::Null, false), (json!(false), false), (json!(0.0), false),
            (json!("0"), true), (json!(""), false), (json!([]), false),
            (json!([false]), true), (json!({}), false),
            (json!({(pyobj::PY): "tuple", "items": []}), false),
            (json!({(pyobj::PY): "bytes", "hex": "00"}), true),
        ] {
            let wire = json!({"continues": value, "needs_launch": value, "clarified": value});
            let input = Contract::from(wire.clone());
            assert_eq!([input.continues(), input.needs_launch(), input.clarified()], [expected; 3]);
            assert_eq!(input.into_value().to_string(), wire.to_string());
        }
        let tagged = Contract::from(json!({(pyobj::PY): "dict", "needs_launch": true}));
        assert!(!tagged.needs_launch());
    }

    #[test]
    fn strict_flags_preserve_wire_bytes_and_borrow_the_original_fields() {
        let keys = [Field::NeedsMigration, Field::SourceReadonly, Field::RunOnly, Field::WindowApp];
        for value in [json!(false), json!(true), Value::Null, json!(1), json!(1.0), json!("true"),
                      json!([]), json!([true]), json!({}), json!({(pyobj::PY): "bytes", "hex": "01"})] {
            for tag in [None, Some(json!(7)), Some(json!("dict"))] {
                let mut wire = json!({"extension": {"z": 1, "a": 0}});
                for key in keys {
                    wire[key.name()] = value.clone();
                }
                if let Some(tag) = tag {
                    wire[pyobj::PY] = tag;
                }
                let bytes = serde_json::to_vec(&wire).unwrap();
                let input: Contract = serde_json::from_slice(&bytes).unwrap();
                let dictionary = pyobj::kind(&wire).is_none();
                let enabled = dictionary && value == Value::Bool(true);
                assert_eq!([input.needs_migration(), input.source_readonly(), input.run_only(), input.window_app()], [enabled; 4]);
                for key in keys {
                    assert_eq!(input.as_value().get(key.name()), Some(&value));
                    if dictionary {
                        assert!(std::ptr::eq(input.optional(key).unwrap(), &input.as_value()[key.name()]));
                    } else {
                        assert!(input.optional(key).is_none());
                    }
                }
                assert_eq!(serde_json::to_vec(&input).unwrap(), bytes);
            }
        }
        for key in keys {
            let input = Contract::from(json!({(key.name()): true}));
            let decoded = [input.needs_migration(), input.source_readonly(), input.run_only(), input.window_app()];
            assert_eq!(decoded, keys.map(|field| field == key));
        }
        for wire in [Value::Null, json!([]), json!(""), json!({})] {
            let input = Contract::from(wire.clone());
            assert_eq!([input.needs_migration(), input.source_readonly(), input.run_only(), input.window_app()], [false; 4]);
            assert_eq!(input.into_value(), wire);
        }
    }

    #[test]
    fn wire_bytes_preserve_order_extensions_numbers_and_legacy_shapes() {
        for original in [
            r#"{"x-first":7,"runtime":"future","skill_id":null,"x-last":{"b":2,"a":1}}"#,
            r#"{"request":"caffè","runtime":"python","number":123456789012345678901234567890}"#,
            r#"{"needs_launch":"yes","runtime":42}"#,
            r#"{"runtime":null}"#,
            "{}",
            "[]",
            "false",
            "null",
        ] {
            let contract: Contract = serde_json::from_str(original).unwrap();
            assert_eq!(serde_json::to_string(&contract).unwrap(), original);
        }
    }

    #[test]
    fn typed_reads_keep_missing_null_and_malformed_fields_distinct() {
        let contract = Contract::from(
            json!({"request": null, "needs_migration": 1, "source_readonly": true, "static_format": []}),
        );
        assert_eq!(contract.optional(Field::Request), Some(&Value::Null));
        assert_eq!(contract.optional(Field::Role), None);
        assert!(contract.request().is_none());
        assert!(contract.static_format().is_none());
        assert!(!contract.needs_migration());
        assert!(contract.source_readonly());
    }

    #[test]
    fn runtime_recognizes_known_and_unknown_names_and_keeps_non_string_values() {
        for (raw, expected) in [
            (json!("shell"), Some(Runtime::Shell)),
            (json!("python"), Some(Runtime::Python)),
            (json!("node"), Some(Runtime::Node)),
            (json!("rust"), Some(Runtime::Rust)),
            (json!("future"), Some(Runtime::Other)),
            (json!(23), None),
            (Value::Null, None),
        ] {
            let contract = Contract::from(json!({"runtime": raw}));
            assert_eq!(contract.runtime, expected);
            assert_eq!(contract.field(Field::Runtime), &raw);
        }
        let tagged = Contract::from(json!({(pyobj::PY): "tuple", "runtime":"rust"}));
        assert_eq!(tagged.runtime, None);
        assert!(tagged.field(Field::Runtime).is_null());
    }
}
