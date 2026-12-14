//! A System Prompt's `{{chat.variables.…}}` and `{{user.variables.…}}` (contract 1.34.0), as today's
//! Open WebUI renders them (`utils/chat_variables.py`: `render_chat_variables(required=False)`, then
//! `render_user_variables`) and as its form reads their fields (`get_chat_variables_schema`). The
//! expected texts and fields were produced by running the shipped module:
//! docs/0.5.0/evidence/variables-2026-12-04/cases.py.

use earendel_chat::controls::{form_fields, render, render_chat_variables, render_person_variables, Vars};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

fn cases() -> Vec<Value> {
    serde_json::from_str(include_str!("fixtures/variables_cases.json")).expect("the cases parse")
}

fn person(case: &Value) -> BTreeMap<String, String> {
    case["user"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect()
}

#[test]
fn each_variable_renders_as_today() {
    for case in cases() {
        let template = case["template"].as_str().unwrap();
        let chat: Map<String, Value> = case["chat"].as_object().unwrap().clone();
        let rendered = render_person_variables(&render_chat_variables(template, &chat), &person(&case));
        assert_eq!(rendered, case["rendered"].as_str().unwrap(), "{}", case["name"]);
    }
}

#[test]
fn the_form_reads_the_fields_as_today() {
    for case in cases() {
        let fields: Vec<Value> = form_fields(case["template"].as_str()).into_iter().map(Value::Object).collect();
        assert_eq!(Value::Array(fields), case["fields"], "{}", case["name"]);
    }
}

#[test]
fn a_chat_value_is_rendered_by_the_later_passes_too() {
    // Today the page's and the server's variables come after the chat's and the person's, so a
    // value holding one is filled as well.
    let mut vars = Vars { name: "Ada".into(), language: "it".into(), ..Default::default() };
    vars.chat_values.insert("chi".into(), Value::from("{{USER_NAME}} da {{user.variables.sede}}"));
    vars.person_variables.insert("sede".into(), "Roma".into());
    assert_eq!(render("Parla con {{chat.variables.chi}}.", &vars), "Parla con Ada da Roma.");
}
