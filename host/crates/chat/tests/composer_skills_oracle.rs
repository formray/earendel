//! The skills' turn effect (1.37.0) is today's, byte for byte: what b17's Open WebUI sent the engine
//! (docs/0.5.0/evidence/composer-2026-12-04/oracle-b17, recorded by oracle.sh) for a plain turn, a
//! «$»-mentioned skill and a menu-selected one, with the skills `brevity` and `code-review` active.

use earendel_chat::composer::{mention_prefix, skills_effect, Skill};
use serde_json::Value;

fn engine(n: u32) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/engine-{n}.jsonl"));
    let line = std::fs::read_to_string(&path).unwrap();
    serde_json::from_str::<Value>(line.lines().next().unwrap()).unwrap()["body"].clone()
}

fn skills() -> Vec<Skill> {
    // Listed in the order Open WebUI gives them (newest first): the effect sorts by id, as today.
    vec![
        Skill { id: "code-review".into(), name: "Code review".into(), description: Some("Reviews a diff".into()), content: "Check every changed line.".into() },
        Skill { id: "brevity".into(), name: "Brevity".into(), description: Some("Short answers".into()), content: "Answer in one line.".into() },
    ]
}

fn system(body: &Value) -> String {
    body["messages"][0]["content"].as_str().unwrap().to_string()
}

#[test]
fn the_system_and_tools_are_todays() {
    let view_skill = |body: &Value| body["tools"].as_array().unwrap().iter().find(|t| t["function"]["name"] == "view_skill").cloned().unwrap();
    for (n, mentioned) in [(1, vec![]), (2, vec!["code-review"]), (3, vec![])] {
        let body = engine(n);
        let effect = skills_effect(&skills(), &mentioned.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let added = effect.system.expect("skills add to the system message");
        assert!(system(&body).ends_with(&format!("\n{added}")), "case {n}:\n{added}\n---\n{}", system(&body));
        assert_eq!(effect.tool, Some(view_skill(&body)), "case {n}");
    }
}

#[test]
fn the_mention_reads_as_its_name_and_nothing_is_added_without_skills() {
    let body = engine(2);
    assert_eq!(body["messages"][1]["content"], "Code review controlla questo");
    assert_eq!(mention_prefix(&skills(), &["code-review".to_string()]), "Code review ");
    assert_eq!(mention_prefix(&skills(), &["code-review".to_string(), "gone".to_string(), "brevity".to_string()]), "Code review Brevity ", "in the question's order");
    let none = skills_effect(&[], &["gone".to_string()]);
    assert_eq!((none.system, none.tool, mention_prefix(&[], &["gone".to_string()]).as_str()), (None, None, ""), "a mention of a skill that is not there adds nothing");
    // Every skill mentioned: no manifest, so no view_skill (today's `__skill_ids__` is empty).
    let all = skills_effect(&skills(), &["brevity".to_string(), "code-review".to_string()]);
    assert_eq!(all.tool, None);
    assert_eq!(all.system.unwrap(), "<skill name=\"Brevity\">\nAnswer in one line.\n</skill>\n<skill name=\"Code review\">\nCheck every changed line.\n</skill>");
}
