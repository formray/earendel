//! Rust tests of developer_runtime: the pure parts, the files, the timeout scopes, the Open
//! WebUI client and the engine choice. (Every unchanged Python test also runs against this
//! code through tests/rust_port/runtime/run_tests.py.)

use super::*;
use std::os::unix::fs::PermissionsExt;

const PROMPT: &str = "costruiscimi un gioco giocabile di snake in rust e mettimi l eseguibile sul desktop";

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("earendel-runtime-{name}-{}", uuid4_hex()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.to_string_lossy().into_owned()
}

// ---------------------------------------------------------------------------------------------
// A host whose awaited calls answer from a script

struct ScriptedEnv {
    expire_below: f64,
    /// Every `obj[key] = value` the runtime made, in order.
    sets: std::cell::RefCell<Vec<(String, Value)>>,
}

impl Env for ScriptedEnv {
    fn call(&self, _: &Value, _: Option<&str>, _: Vec<Value>, _: Map<String, Value>, mode: Mode, timeout: Option<f64>) -> R<Value> {
        match (mode, timeout) {
            (Mode::Await, Some(t)) if t < self.expire_below => Err(RtErr::Expired(0)),
            _ => Ok(json!(true)),
        }
    }
    fn call_keep(&self, _: &Value, _: Option<&str>, _: Option<f64>) -> R<(Value, Value)> {
        unimplemented!()
    }
    fn call_refs(&self, _: &Value, _: &str, _: Vec<Value>) -> R<Value> {
        unimplemented!()
    }
    fn get(&self, _: &Value, _: &Value, _: bool) -> R<Value> {
        Ok(Value::Null)
    }
    fn item(&self, _: &Value, key: &str, _: bool) -> R<Value> {
        Err(RtErr::key(key))
    }
    fn set_item(&self, _: &Value, key: &str, value: Value) -> R<()> {
        self.sets.borrow_mut().push((key.to_string(), value));
        Ok(())
    }
    fn update(&self, _: &Value, _: Map<String, Value>) -> R<()> {
        Ok(())
    }
    fn pop(&self, _: &Value, _: &str) -> R<Value> {
        Ok(Value::Null)
    }
    fn values(&self, _: &Value) -> R<Vec<Value>> {
        Ok(vec![])
    }
    fn attr(&self, _: &Value, _: &str, default: Option<Value>, _: bool) -> R<Value> {
        Ok(default.unwrap_or(Value::Null))
    }
    fn set_attr(&self, _: &Value, _: &str, _: Value) -> R<()> {
        Ok(())
    }
    fn has_attr(&self, _: &Value, _: &str) -> R<bool> {
        Ok(false)
    }
    fn callable(&self, _: &Value) -> R<bool> {
        Ok(false)
    }
    fn str(&self, v: &Value) -> R<String> {
        Ok(py::str_of(v))
    }
    fn same(&self, a: &Value, b: &Value) -> bool {
        a == b
    }
    fn global(&self, _: &str) -> Global {
        Global { value: Value::Null, native: true }
    }
    fn current_task(&self) -> Value {
        Value::Null
    }
    fn create_task(&self, _: &Value, _: Vec<Value>, _: Map<String, Value>) -> R<Value> {
        unimplemented!()
    }
    fn closure(&self, _: &str, _: Map<String, Value>, _: bool) -> R<Value> {
        unimplemented!()
    }
    fn new_dict(&self) -> R<Value> {
        unimplemented!()
    }
    fn on_done_finish_owned(&self, _: &Value, _: Vec<Value>) -> R<()> {
        unimplemented!()
    }
    fn wait_task(&self, _: &Value, _: f64) -> R<()> {
        unimplemented!()
    }
    fn sleep(&self, _: &Value) -> R<()> {
        Ok(())
    }
    fn acquire(&self, _: &Value) -> R<()> {
        Ok(())
    }
    fn release(&self, _: &Value) -> R<()> {
        Ok(())
    }
    fn environ(&self, _: &str) -> R<Option<String>> {
        Ok(None)
    }
    fn home(&self) -> R<String> {
        Ok("/nonexistent-home".into())
    }
    fn routes(&self) -> R<di::Routes> {
        Ok(di::Routes::new())
    }
    fn engine(&self) -> R<Value> {
        Ok(json!("tools"))
    }
    fn heavy_model(&self) -> R<Value> {
        Ok(json!("qwen3.6:35b-coding"))
    }
    fn heavy_inventory(&self) -> R<Value> {
        Err(RtErr::new(&["OSError", "Exception", "BaseException"], "ollama unavailable"))
    }
    fn job_class(&self, choice: &JobChoice) -> R<Value> {
        Ok(choice.to_value())
    }
    fn workspace(&self, _: &str) -> R<Value> {
        unimplemented!()
    }
    fn sessions_stop_project(&self, _: &str) -> R<()> {
        unimplemented!()
    }
    fn sessions_migration_binding(&self, _: &Value, _: &Value) -> R<Value> {
        unimplemented!()
    }
    fn sessions_project(&self, _: &Value, _: &Value) -> R<Value> {
        unimplemented!()
    }
    fn rea_runner(&self) -> R<Value> {
        unimplemented!()
    }
    fn rea_aggregate_mode(&self) -> R<Value> {
        unimplemented!()
    }
    fn exchange(&self, _: &Value, _: &str, _: &str, _: &Value, _: Option<Vec<u8>>, _: Option<f64>, _: Option<f64>) -> R<(Value, Value)> {
        unimplemented!()
    }
}

#[test]
fn an_inner_timeout_catches_its_own_expiry() {
    let env = ScriptedEnv { expire_below: 5.0, sets: Default::default() };
    let rt = Rt::new(&env);
    let inner = rt.with_timeout(10.0, || {
        let r = rt.with_timeout(3.0, || rt.awaited(&Value::Null, None, vec![], Map::new()));
        assert!(r.as_ref().is_err_and(|e| e.is("TimeoutError") && e.caught()), "{r:?}");
        Ok(())
    });
    assert!(inner.is_ok());
}

#[test]
fn an_outer_deadline_passes_an_inner_except_and_becomes_timeout_at_its_own_scope() {
    // stop_owned's timeout(10) around finish_lifecycle → release_activity's timeout(3): an outer
    // expiry is a cancellation inside, not release_activity's TimeoutError.
    let env = ScriptedEnv { expire_below: 2.0, sets: Default::default() };
    let rt = Rt::new(&env);
    let outer = rt.with_timeout(1.0, || {
        let inner = rt.with_timeout(3.0, || rt.awaited(&Value::Null, None, vec![], Map::new()));
        assert!(matches!(inner, Err(RtErr::Expired(_))), "{inner:?}");
        assert!(!inner.as_ref().unwrap_err().caught());
        inner
    });
    assert!(outer.is_err_and(|e| e.is("TimeoutError")));
}

/// tests/test_environment_gaps.py (same name): the owned turn's deadline is
/// `started_at + min(limit_s, DEVELOPER_LIMIT_S) * DEADLINE_STRETCH`, room for the job's own
/// stretched deadline (developer_runtime.run_owned, fa8607c4); an existing deadline is kept.
#[test]
fn test_the_runtime_turn_allows_the_stretched_deadline() {
    assert_eq!(earendel_job::developer_tools::DEADLINE_STRETCH, 1.5);
    let limit = di::DEVELOPER_LIMIT_S as f64;
    let deadline = |turn: Value| {
        let env = ScriptedEnv { expire_below: 0.0, sets: Default::default() };
        Rt::new(&env).deadline_of(&turn).unwrap();
        env.sets.into_inner()
    };
    let one = |turn: Value| match &deadline(turn)[..] {
        [(key, value)] if key == "deadline" => value.as_f64().unwrap(),
        other => panic!("{other:?}"),
    };
    assert_eq!(one(json!({"started_at": 100.0, "developer_contract": {"limit_s": 60}})), 100.0 + 60.0 * 1.5);
    assert_eq!(one(json!({"started_at": 100.0, "developer_contract": {}})), 100.0 + limit * 1.5);
    assert_eq!(one(json!({"started_at": 100.0, "developer_contract": {"limit_s": limit * 10.0}})), 100.0 + limit * 1.5);
    assert!(deadline(json!({"deadline": 5.0, "started_at": 100.0, "developer_contract": {}})).is_empty());
    // Audit 2026-11-29: the job got back the time it waited for the person; the turn's ceiling follows.
    use super::owned::moved_deadline;
    assert_eq!(moved_deadline(Some(1000.0), Some(1600.0)), Some(1600.0));
    assert_eq!(moved_deadline(Some(1000.0), Some(900.0)), None, "a job that ended before keeps the ceiling");
    assert_eq!((moved_deadline(None, Some(9.0)), moved_deadline(Some(9.0), None)), (None, None));
}

#[test]
fn review_model_is_none_when_the_inventory_fails() {
    let env = ScriptedEnv { expire_below: 0.0, sets: Default::default() };
    let rt = Rt::new(&env);
    assert_eq!(rt.review_model().unwrap(), Value::Null);
    let choice = rt.job_choice(&json!({"runtime": "python"})).unwrap();
    assert_eq!(choice, JobChoice::ToolLoop { review_model: Value::Null });
    assert_eq!(rt.job_choice(&json!({"needs_migration": true})).unwrap(), JobChoice::Plan);
    assert_eq!(rt.job_choice(&json!({"source_readonly": true})).unwrap(), JobChoice::Plan);
    // `is True`: a truthy non-True flag keeps the tool loop.
    assert!(matches!(rt.job_choice(&json!({"needs_migration": 1})).unwrap(), JobChoice::ToolLoop { .. }));
}

// ---------------------------------------------------------------------------------------------
// Pure functions

fn support() -> Value {
    json!({"path": "earendel_macos.rs", "source_sha256": "a".repeat(64), "workspace_sha256": "b".repeat(64)})
}

#[test]
fn support_receipt_keeps_only_host_tool_identities() {
    let mut extended = support();
    extended["api"] = json!("host documentation");
    extended["root"] = json!("/tmp/forged");
    assert_eq!(support_receipt(&extended), support());
    assert_eq!(support_receipt(&json!({"path": "caller-library.rs"})), Value::Null);
    assert_eq!(support_receipt(&json!({"path": "earendel_macos.rs", "source_sha256": "A".repeat(64), "workspace_sha256": "b".repeat(64)})), Value::Null);
    assert_eq!(support_receipt(&json!(null)), Value::Null);
}

#[test]
fn review_receipt_requires_the_current_completed_review() {
    let mut report = json!({"state": "model_review_completed", "finish": true, "model": "m", "review_fingerprint": "c".repeat(64),
                            "source_fingerprint": "d".repeat(64), "request_sha256": "e".repeat(64), "summary_sha256": "f".repeat(64),
                            "acceptance_verified": false, "execution_observed": false, "summary": "not persisted"});
    let kept = review_receipt_of(&report);
    assert_eq!(kept.as_object().unwrap().keys().collect::<Vec<_>>(),
               ["state", "finish", "model", "review_fingerprint", "source_fingerprint", "request_sha256", "summary_sha256",
                "acceptance_verified", "execution_observed"]);
    report["finish"] = json!(1);
    assert_eq!(review_receipt_of(&report), Value::Null);
    report["finish"] = json!(false);
    report["model"] = json!("m".repeat(129));
    assert_eq!(review_receipt_of(&report), Value::Null);
}

#[test]
fn runtime_tuple_preserves_nested_values_and_list_tuple_membership() {
    let wide: Value = serde_json::from_str("9999999999999999999999999999999999").unwrap();
    let items = vec![wide, json!({"$serde_json::private::Number":"42"}), py::bytes_value("ü".as_bytes())];
    let expected = json!({"\u{0}py": "tuple", "items": items});
    assert_eq!(py::tuple(items.clone()).to_string(), expected.to_string());
    assert_eq!(py::items(&expected), Some(items.clone()));
    assert_eq!(py::items(&Value::Array(items.clone())), Some(items));
    for malformed in [json!({"\u{0}py":"tuple","items":{}}), json!({"\u{0}py":"set","items":[]}), Value::Null] {
        assert_eq!(py::items(&malformed), None);
    }
}

#[test]
fn runtime_json_preserves_wire_format_and_rejects_embedded_handles() {
    let opts = Dumps::default().ascii(false).indent(2);
    let native = json!({"ó": [1, null, false], "last": {"𐐷": "è"}});
    assert_eq!(py::dumps(&native, &opts).unwrap(), opts.dumps(&native));
    let tuple = json!({"ó": py::tuple(vec![json!(1), Value::Null, json!(false)]), "last": {"𐐷": "è"}});
    assert_eq!(py::dumps(&tuple, &opts).unwrap(), opts.dumps(&native));

    let odd_key = json!({"\u{0}py": false, "item": py::tuple(vec![json!(1)])});
    assert_eq!(py::dumps(&odd_key, &opts).unwrap(), opts.dumps(&json!({"\u{0}py": false, "item": [1]})));
    let invalid = json!([{"row": py::tuple(vec![py::bytes_value(b"x")])}]);
    let err = py::dumps(&invalid, &opts).unwrap_err();
    assert!(err.is("TypeError"));
    assert_eq!(err.message(), "Object of type bytes is not JSON serializable");
}

#[test]
fn legacy_tagged_receipts_keep_the_first_matching_key_and_the_wire_order() {
    fn tagged(value: &Value) -> Value {
        let pairs = value.as_object().unwrap().iter().map(|(key, value)| json!([key, value])).collect::<Vec<_>>();
        json!({"\u{0}py": "dict", "items": pairs})
    }
    let plain = support();
    let mut wrapped = tagged(&plain);
    let pairs = wrapped["items"].as_array_mut().unwrap();
    pairs.insert(0, json!([1, "ignored"]));
    pairs.push(json!(["path", "ignored-later-path"]));
    assert_eq!(support_receipt(&wrapped).to_string(), plain.to_string());

    let review = json!({"state": "model_review_completed", "finish": false, "model": "è".repeat(128),
                        "review_fingerprint": "a".repeat(64), "source_fingerprint": "b".repeat(64),
                        "request_sha256": "c".repeat(64), "summary_sha256": "d".repeat(64),
                        "acceptance_verified": false, "execution_observed": false});
    assert_eq!(review_receipt_of(&tagged(&review)).to_string(), review.to_string());
    assert_eq!(review_receipt_of(&json!({"\u{0}py": "tuple", "state": "model_review_completed"})), Value::Null);
}

#[test]
fn continuation_openers_continue_and_creations_start_new_work() {
    for text in ["ok vai", "Sì, procedi", "per favore continua", "Modifica il progetto Rust aggiungendo controlli.", "ok vai e poi metti l eseguibile su desktop"] {
        assert!(project_continuation(&json!(text)), "{text}");
    }
    for text in ["Crea un nuovo gioco Rust giocabile.", "Ok, crea un nuovo gioco Rust giocabile.", "Ciao come stai", PROMPT] {
        assert!(!project_continuation(&json!(text)), "{text}");
    }
}

#[test]
fn test_a_delivery_with_review_concerns_never_says_verified() {
    let passed = json!({"state": "observed_pass", "reason": null, "detail": ""});
    // No label at all since 2026-11-25: a review note is said as a note, never as a verdict.
    let text = delivery_headline(&json!("controlli sui sorgenti e test superati"), &json!("Not delivered. Verified problems:\n- totals"), &passed).unwrap();
    assert_eq!(text, "Fatto. Rileggendo il codice ho notato: - totals.");
    assert_eq!(delivery_headline(&json!("build e test superati"), &Value::Null, &passed).unwrap(), "Fatto.");
    assert_eq!(delivery_headline(&json!("build e test superati"), &Value::Null, &Value::Null).unwrap(), "Fatto.");
}

#[test]
fn the_receipt_keeps_the_label_and_the_checkers_reason() {
    let receipt: Map<String, Value> = acceptance_receipt(&json!({"ok": true, "acceptance": {"state": "reserved", "reason": "input_ignored", "checks": 2, "ran": 4}}))
        .into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    assert_eq!(receipt["labelled_verified"], json!(false));
    assert_eq!(receipt["acceptance"], json!({"state": "reserved", "reason": "input_ignored", "checks": 2, "ran": 4}));
    let passed: Map<String, Value> = acceptance_receipt(&json!({"ok": true, "acceptance": {"state": "observed_pass", "reason": null}}))
        .into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    assert_eq!(passed["labelled_verified"], json!(false), "no delivery is labelled verified since 2026-11-25");
}

/// Facts only (2026-11-25): why the job stopped and the last result of each check, never «verificato»,
/// «incompleto» or a review; the archive is the project as it is.
#[test]
fn failure_texts_are_distinct_and_state_only_facts() {
    let none: Vec<Value> = vec![];
    let empty = json!({});
    // source_preservation_required, migration_not_verified and source_limit: the tool loop's and the
    // plan engine's stops past the plan frame (review 2026-11-29), each with what to do next.
    let reasons = ["local_model_timeout", "developer_deadline", "project_context_too_large", "fixture_build_failed",
                   "source_preservation_required", "migration_not_verified", "source_limit"];
    let texts: Vec<String> = reasons.iter().map(|r| failure_text(r, &empty, &none).unwrap()).collect();
    assert_eq!(texts.iter().collect::<std::collections::BTreeSet<_>>().len(), reasons.len());
    assert!(texts[4..].iter().all(|t| !t.contains("errore interno")), "{texts:?}");
    let source = vec![json!({"phase": "source", "ok": false, "reason": "source_creation_required"})];
    assert!(failure_text("correction_limit", &empty, &source).unwrap().contains("build e test non sono partiti"));
    let checks = vec![json!({"phase": "check", "profile": "python_test", "path": "", "ok": true, "exit_code": 0}),
                      json!({"phase": "check", "profile": "python_test", "path": "", "ok": false, "exit_code": 1, "stderr": "AssertionError: 2 != 3"})];
    let text = failure_text("correction_limit", &empty, &checks).unwrap();
    assert!(text.contains("sono finiti i tentativi") && text.contains("test del progetto: uscita 1 — «AssertionError: 2 != 3»"), "{text}");
    assert_eq!(text.matches("test del progetto").count(), 1, "the last run of each check only: {text}");
    for t in texts.iter().chain([&text]) {
        assert!(!t.contains("verificat") && !t.contains("incomplet") && !t.contains("review"), "{t}");
    }
    assert!(failure_text("x", &json!([]), &none).is_err(), "result.get on a list raises");
    // Audit 2026-11-29: replies without a tool call and nothing written said why, but neither what to do
    // next nor what the model had said; its words are the only answer the person can get.
    let said = failure_text("no_tool_calls", &json!({"last_words": "The sum of 2 and 3 is 5."}), &none).unwrap();
    assert!(said.contains("Riprova") && said.contains("«The sum of 2 and 3 is 5.»"), "{said}");
    let text = incomplete_text("Il lavoro si è fermato.");
    assert!(text.contains("usa Scarica") && !text.contains("incomplet"), "{text}");
}

// ---------------------------------------------------------------------------------------------
// Files

#[test]
fn private_write_is_atomic_private_and_refuses_links() {
    let dir = scratch("write");
    let path = format!("{dir}/receipt.json");
    private_write(&py::path_value(&path), &json!({"state": "è", "n": [1, 2.5]})).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\n  \"state\": \"è\",\n  \"n\": [\n    1,\n    2.5\n  ]\n}");
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary left behind");
    let link = format!("{dir}/link.json");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(private_write(&py::path_value(&link), &json!({})).is_err_and(|e| e.message() == "unsafe_job_record"));
    assert!(private_write(&json!("not a path"), &json!({})).is_err_and(|e| e.is("AttributeError")));
    assert!(private_write(&py::path_value(&path), &py::bytes_value(b"x")).is_err_and(|e| e.is("TypeError")));
    std::fs::remove_dir_all(&dir).ok();
}

fn saved_messages() -> Value {
    json!({"first-user": {"id": "first-user", "role": "user", "content": PROMPT, "parentId": null},
           "first-reply": {"id": "first-reply", "role": "assistant", "content": "prose is not authority", "parentId": "first-user"},
           "sibling-user": {"id": "sibling-user", "role": "user", "content": "Ciao", "parentId": "first-reply"},
           "sibling-reply": {"id": "sibling-reply", "role": "assistant", "content": "other branch", "parentId": "sibling-user"}})
}

fn receipt(changed: Value) -> Value {
    let sha = pycompat::text::sha256_hex(PROMPT.as_bytes());
    let mut value = json!({"identity": {"request_sha256": sha, "model": "fixture", "window": "00000000-0000-0000-0000-000000000000"},
                           "chat_id": "fixture-chat", "state": "verified_build", "workspace_slug": "owned-snake",
                           "user_message_id": "first-user", "assistant_message_id": "first-reply", "user_message_sha256": sha,
                           "user_parent_id": null, "host_support": support()});
    for (k, v) in changed.as_object().unwrap() {
        value[k] = v.clone();
    }
    value
}

fn ancestor(records: &str, messages: &Value, user: Value) -> R<Value> {
    ancestor_project(&py::path_value(records), &json!("fixture-chat"), messages, &user, &di::Routes::new(), &|v| Ok(support_receipt(v)))
}

#[test]
fn test_receipt_forgery_changed_saved_user_or_cross_chat_is_rejected() {
    let changes = [
        json!({"chat_id": "another-chat"}),
        json!({"workspace_slug": "../../escape"}),
        json!({"user_message_id": "sibling-user"}),
        json!({"user_message_sha256": "0".repeat(64)}),
        json!({"user_parent_id": "foreign"}),
        json!({"host_support": {"path": "earendel_macos.rs"}}),
        json!({"state": "invented"}),
    ];
    for changed in changes {
        let dir = scratch("forgery");
        let path = format!("{dir}/{}.json", pycompat::text::sha256_hex(b"first-reply"));
        private_write(&py::path_value(&path), &receipt(changed.clone())).unwrap();
        let found = ancestor(&dir, &saved_messages(), json!({"id": "next-user", "parentId": "first-reply"}));
        assert!(found.as_ref().is_err_and(|e| e.message() == "developer_receipt_invalid"), "{changed}: {found:?}");
        std::fs::remove_dir_all(&dir).ok();
    }
    let dir = scratch("valid");
    let path = format!("{dir}/{}.json", pycompat::text::sha256_hex(b"first-reply"));
    private_write(&py::path_value(&path), &receipt(json!({}))).unwrap();
    let found = ancestor(&dir, &saved_messages(), json!({"id": "next-user", "parentId": "first-reply"})).unwrap();
    assert_eq!(found, json!({"workspace_slug": "owned-snake", "user_message_id": "first-user", "assistant_message_id": "first-reply", "host_support": support()}));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn test_intervening_cancelled_user_ends_project_reuse() {
    for text in ["Non modificare il progetto Rust", "annulla il progetto", "lascia perdere"] {
        let dir = scratch("intervening");
        let mut messages = saved_messages();
        messages["sibling-user"]["content"] = json!(text);
        let path = format!("{dir}/{}.json", pycompat::text::sha256_hex(b"first-reply"));
        private_write(&py::path_value(&path), &receipt(json!({}))).unwrap();
        assert_eq!(ancestor(&dir, &messages, json!({"id": "next-user", "parentId": "sibling-reply"})).unwrap(), Value::Null, "{text}");
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn a_question_or_command_between_delivery_and_correction_keeps_the_project() {
    // S4 rows 24 and 25 (2026-10-29): "che numero stampa adesso?" (routed to a command) and a
    // timed-out turn sat between the delivery and the correction, and each correction became a
    // new project written from scratch while the delivered one stayed unchanged.
    for text in ["Ciao come stai", "lo script che mi hai sistemato prima, che numero stampa?"] {
        let dir = scratch("question");
        let mut messages = saved_messages();
        messages["sibling-user"]["content"] = json!(text);
        let path = format!("{dir}/{}.json", pycompat::text::sha256_hex(b"first-reply"));
        private_write(&py::path_value(&path), &receipt(json!({}))).unwrap();
        let found = ancestor(&dir, &messages, json!({"id": "next-user", "parentId": "sibling-reply"})).unwrap();
        assert_eq!(found["workspace_slug"], json!("owned-snake"), "{text}");
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn a_reopened_project_continues_in_the_language_of_its_sources() {
    // S4 row 23 (2026-10-29): the router said Python for a correction of a Rust converter, and
    // the job wrote a new main.py instead of changing main.rs.
    let dir = scratch("reopened");
    std::fs::write(format!("{dir}/main.rs"), "fn main() {}").unwrap();
    std::fs::create_dir_all(format!("{dir}/build")).unwrap();
    std::fs::write(format!("{dir}/build/helper.py"), "").unwrap();
    std::fs::create_dir_all(format!("{dir}/.earendel")).unwrap();
    let contract = json!({"runtime": "python", "prerequisites": ["python3"], "request": "rifiuta i negativi"});
    let continued = super::owned::continued_contract(contract.clone(), &dir);
    assert_eq!((&continued["runtime"], &continued["prerequisites"], &continued["continues"]),
               (&json!("rust"), &json!(["cargo", "rustc"]), &json!(true)));
    assert_eq!(continued["request"], contract["request"]);
    // Sources in two languages, or none: the contract's language stays.
    std::fs::write(format!("{dir}/tool.py"), "").unwrap();
    assert_eq!(super::owned::continued_contract(contract, &dir)["runtime"], json!("python"));
    assert!(super::owned::project_runtimes(&format!("{dir}/missing")).is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_reopened_interpreted_project_uses_its_own_prerequisites() {
    let dir = scratch("reopened-ruby");
    std::fs::write(format!("{dir}/tool.rb"), "puts 42").unwrap();
    let request = "Add a running total to the existing tool";
    let bound = super::owned::continued_contract(json!({"request":request,"runtime":"generic"}), &dir);
    assert_eq!(bound["runtime"], "ruby");
    let explicit = earendel_core::developer_intent::routed_contract("Write a Ruby script", &json!({}));
    assert_eq!(bound["prerequisites"], explicit["prerequisites"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_existing_project_can_gain_a_script_in_another_language() {
    let dir = scratch("project-script-language");
    std::fs::write(format!("{dir}/main.py"), "print(42)").unwrap();
    let route = json!({"source":"model","runtime":"python"});
    for (request, expected) in [
        ("Build a Python game.\n\nThe person's next request:\nAlongside this game I need a separate Lua utility named echo.lua. The only download I want is echo.lua.", "lua"),
        ("In project progetto-1aae8d437228. Write a Lua script called initials.lua.", "lua"),
        ("Inside this project I also need a Lua utility called shift.lua. Send me the utility.", "lua"),
        ("Add a utility named table.raku that reads counts.py. Send me the utility.", "generic"),
        ("Add a utility that counts unique rows.", "python"),
        ("Create a Raku script that processes our data.", "generic"),
        ("Add a running total while reading a Ruby script as input.", "python"),
    ] {
        let contract = earendel_core::developer_intent::routed_contract(request, &route);
        let admitted = super::owned::continued_contract(contract, &dir);
        assert_eq!(admitted["runtime"], expected, "{request}");
        assert_eq!(admitted["prerequisites"], earendel_core::developer_intent::prerequisites(Some(expected)));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_reopened_page_or_swift_project_keeps_its_existing_implementation() {
    for name in ["clock.htm", "Clock.swift"] {
        let dir = scratch("reopened-unprofiled");
        std::fs::write(format!("{dir}/{name}"), "").unwrap();
        if name == "clock.htm" {
            std::fs::write(format!("{dir}/clock.js"), "").unwrap();
        }
        let contract = json!({"runtime":"python","prerequisites":["python3"],"request":"Make the clock larger"});
        let bound = super::owned::continued_contract(contract, &dir);
        assert_eq!(bound["runtime"], "generic", "{name}");
        assert_eq!(bound["prerequisites"], json!([]));
        assert_eq!(bound["continues"], true);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_reopened_contract_preserves_extensions_and_wire_order() {
    let dir = scratch("contract-order");
    std::fs::write(format!("{dir}/main.rs"), "").unwrap();
    let input = r#"{"extra":[null,{"k":7}],"runtime":"python","request":"è"}"#;
    let contract = serde_json::from_str(input).unwrap();
    let continued = super::owned::continued_contract(contract, &dir);
    assert_eq!(continued.to_string(), r#"{"extra":[null,{"k":7}],"runtime":"rust","request":"è","continues":true,"prerequisites":["cargo","rustc"]}"#);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_parent_cycle_or_missing_parent_is_unavailable() {
    let dir = scratch("cycle");
    let messages = json!({"a": {"id": "a", "role": "assistant", "parentId": "b"}, "b": {"id": "b", "role": "assistant", "parentId": "a"}});
    assert!(ancestor(&dir, &messages, json!({"id": "x", "parentId": "a"})).is_err_and(|e| e.message() == "developer_parent_unavailable"));
    assert!(ancestor(&dir, &messages, json!({"id": "x", "parentId": "missing"})).is_err_and(|e| e.message() == "developer_parent_unavailable"));
    assert!(ancestor(&dir, &messages, json!({"parentId": "a"})).is_err_and(|e| e.is("KeyError")));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_engine_choice_builds_the_classes_python_builds() {
    let plan = JobChoice::Plan.class();
    assert_eq!(plan.name, "DeveloperJob");
    assert!(!plan.kind.tool_loop && !plan.kind.review_v2 && !plan.attrs.brief_first);
    let tools = JobChoice::ToolLoop { review_model: json!("qwen3.6:35b-coding") }.class();
    assert_eq!(tools.name, "ToolLoopJobReviewV2");
    assert!(tools.kind.tool_loop && tools.kind.review_v2 && tools.attrs.shell);
    // 0.5.0 thin harness: the actor plans in its own first turn (update_plan), in the conversation
    // whose cache it then reuses; the separate brief call comes back only with EARENDEL_BRIEF=1.
    assert!(!tools.attrs.brief_first, "no brief call before the loop by default");
    assert!(super::jobs::brief_wanted(Some("1")) && super::jobs::brief_wanted(Some(" true ")));
    assert!(!super::jobs::brief_wanted(None) && !super::jobs::brief_wanted(Some("0")) && !super::jobs::brief_wanted(Some("")));
    assert_eq!(tools.attrs.review_v2_model, json!("qwen3.6:35b-coding"));
    assert_eq!(tools.attrs.review_v2_thinking, json!(true));
    let job = JobChoice::Plan.construct(Default::default(), json!({"runtime": "rust"}), json!("m"), Value::Null);
    assert_eq!(job.contract(), json!({"runtime": "rust"}));
}

#[test]
fn the_live_view_quotes_reasoning_and_folds_the_steps_into_grey_lines() {
    let mut state = live::LiveState::new();
    state.take(&json!("turn"), &json!("1")).unwrap();
    state.take(&json!("thinking"), &json!("Devo leggere la cartella <foto>.\n\nPoi rinomino.")).unwrap();
    let text = state.render("Progetto: genero le modifiche.").unwrap();
    assert!(text.starts_with("<details type=\"reasoning\" done=\"false\">\n<summary>Sta ragionando…</summary>\n> Devo leggere la cartella ‹foto›.\n>\n> Poi rinomino.\n</details>"));
    assert!(text.ends_with("\n\n*Progetto: genero le modifiche.*"));
    state.take(&json!("call"), &json!({"name": "✓ esegue: cargo test · 41 s", "arguments": {"command": "cargo test 'a&b'"}, "output": "ok <fine>"})).unwrap();
    for i in 0..live::LIVE_ROWS + 1 {
        state.take(&json!("step"), &json!(format!("✓ passo {i}"))).unwrap();
    }
    assert_eq!((state.rows.len(), state.dropped), (live::LIVE_ROWS, 2));
    let text = state.render("").unwrap();
    assert!(text.contains("done=\"true\" duration=\"1\""));
    // Founder, 2026-11-30: no tool card in the conversation; consecutive steps of one kind are one
    // closed grey line that opens on each step's line as text, the dropped ones counted before it.
    assert!(!text.contains("type=\"tool_calls\""), "{text}");
    assert!(text.starts_with("*2 passaggi precedenti*\n\n"), "{text}");
    assert!(text.contains("<details>\n<summary>60 passi</summary>\n\n✓ passo 1\n\n"), "{text}");
    assert!(text.ends_with(&format!("✓ passo {}\n</details>", live::LIVE_ROWS)), "{text}");
    assert!(!text.contains("passo 0\n"));
    let row = live::step_blocks(&[json!({"name": "✓ esegue: cargo test · 41 s", "arguments": {"command": "cargo test 'a&b'"}, "output": "ok <fine>"})], 0);
    assert_eq!(row, "<details type=\"tool_calls\" done=\"true\" id=\"step-1\" name=\"✓ esegue: cargo test · 41 s\" arguments=\"{&quot;command&quot;: &quot;cargo test &#39;a&amp;b&#39;&quot;}\" result=\"&quot;ok &lt;fine&gt;&quot;\">\n<summary>Tool Executed</summary>\n</details>");
    assert!(state.take(&json!("thinking"), &json!(3)).is_err_and(|e| e.is("TypeError")));
}

#[test]
fn a_long_reasoning_keeps_its_beginning_live_and_in_the_final_answer() {
    let mut state = live::LiveState::new();
    state.take(&json!("turn"), &json!("1")).unwrap();
    state.take(&json!("thinking"), &json!(format!("INIZIO del ragionamento. {}FINE.", "passo ".repeat(1500)))).unwrap();
    let text = state.render("").unwrap();
    assert!(text.contains("INIZIO del ragionamento.") && text.contains("FINE.") && text.contains("done=\"false\""));
    state.take(&json!("step"), &json!("✓ scrive main.rs")).unwrap();
    // In the final answer's closed line the reasoning and the steps are text (founder, 2026-11-30).
    let answer = state.answer_blocks();
    assert!(answer.starts_with("*Ragionamento · ") && !answer.contains("<details"), "{answer}");
    assert!(answer.find("INIZIO").unwrap() < answer.find("scrive main.rs").unwrap());
    state.take(&json!("turn"), &json!("2")).unwrap();
    state.take(&json!("thinking"), &json!(format!("{}ULTIMO", "x".repeat(13000)))).unwrap();
    // The earlier turn's reasoning stays, folded, before the step it led to (one stream).
    let text = state.render("").unwrap();
    assert!(text.find("INIZIO").unwrap() < text.find("scrive main.rs").unwrap() && text.find("scrive main.rs").unwrap() < text.find("ULTIMO").unwrap(), "{text}");
    assert_eq!(state.reasoning.chars().count(), 12000);
}

/// Prova guidata 2026-11-27: the message showed the plan, then one long reasoning block, then the
/// summary, then every step, then the diffs: not the order things happened. Like a terminal agent,
/// each turn's reasoning (folded into one line once done) now comes right before the actions it led
/// to, and the next turn's after them; the plan and the summary stay on top.
#[test]
fn the_live_view_is_one_stream_in_the_order_things_happened() {
    let mut state = live::LiveState::new();
    state.take(&json!("plan"), &json!({"revision": 1, "steps": [{"step": "conta le lettere", "status": "doing"}]})).unwrap();
    state.take(&json!("turn"), &json!("1")).unwrap();
    state.take(&json!("thinking"), &json!("PRIMO pensiero")).unwrap();
    state.take(&json!("call"), &json!({"name": "✓ esegue: cargo init · 1 s", "tool": "run_command", "ok": true, "seconds": 1.0})).unwrap();
    state.take(&json!("turn"), &json!("2")).unwrap();
    state.take(&json!("thinking"), &json!("SECONDO pensiero")).unwrap();
    state.take(&json!("call"), &json!({"name": "✓ scrive src/main.rs · 0 s", "tool": "write_file", "ok": true, "seconds": 0.0})).unwrap();
    state.take(&json!("call"), &json!({"name": "✓ controlla: cargo_test · 2 s", "tool": "run_check", "ok": true, "seconds": 2.0})).unwrap();
    state.take(&json!("turn"), &json!("3")).unwrap();
    state.take(&json!("thinking"), &json!("TERZO pensiero")).unwrap();
    let order = |text: &str, marks: &[&str]| marks.iter().map(|m| text.find(m).unwrap_or_else(|| panic!("{m} in {text}"))).collect::<Vec<_>>();
    let marks = ["Piano", "PRIMO", "cargo init", "SECONDO", "src/main.rs", "cargo_test", "TERZO"];
    let live = state.render("").unwrap();
    // A step is Markdown text in its grey line too; a `_` inside a word stays as written (no emphasis).
    let at = order(&live, &marks);
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{live}");
    assert_eq!(live.matches("done=\"false\"").count(), 1, "only the turn in progress is open: {live}");
    assert_eq!(live.matches("type=\"reasoning\" done=\"true\"").count(), 2, "earlier turns are folded: {live}");
    // One grey line per run of steps of one kind, in order, each saying what was done.
    let lines: Vec<&str> = live.match_indices("<details>\n<summary>").map(|(i, _)| live[i + 19..].split("</summary>").next().unwrap()).collect();
    assert_eq!(lines, ["Ha eseguito 1 comando", "Ha modificato 1 file", "Ha fatto 1 controllo"], "{live}");
    let answer = state.answer_blocks();
    // In the answer's details a step is Markdown text, a `_` inside a word as written.
    let at = order(&answer, &marks);
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{answer}");
    assert!(!answer.contains("done=\"false\""));
}

const DIR: &str = r"~/Library/Application\ Support/Earendel/Projects/acct/bpm";

/// A delivery's sentence after its headline, then its details ([`super::delivery_parts`]), as one text
/// for the assertions on what they say (founder, 2026-11-30: the answer shows the first, the closed line
/// «What Arc did» the others).
fn delivery_text(contract: &Value, verification: &Value, concerns: &Value, desktop: Option<&str>, example: &Value, dir: Option<&str>, acceptance: &Value) -> R<String> {
    let (what, how) = super::delivery_parts(contract, desktop, example, dir)?;
    let mut parts = vec![format!("{} {what}", super::delivery_headline(verification, concerns, acceptance)?)];
    parts.extend(how);
    Ok(parts.join("\n\n"))
}

/// "Progetto verificato" needs the independent checker's passing verdict (docs/acceptance-checks.md).
fn passed() -> Value {
    json!({"state": "observed_pass", "reason": null, "detail": ""})
}

#[test]
fn a_published_page_points_to_the_actual_browser_file() {
    let checked = json!({"step":7,"phase":"check","origin":"finish","profile":"check_web","ok":true,"path":"pages/turni estivi.HTM"});
    let files = json!(["pages/turni estivi.HTM", "build/web-check/screenshot.png"]);
    for folder in [false,true] {
        let directions = super::checked_file_directions(std::slice::from_ref(&checked), &files, folder).expect("opening instructions for the published HTML");
        assert!(directions.contains("pages/turni estivi.HTM") && directions.contains("browser"));
        assert!(!directions.contains("main.py") && !directions.contains("Terminale"));
    }
    assert!(super::checked_file_directions(std::slice::from_ref(&checked), &json!(["other.html"]), true).is_none());
    let cli = json!({"step":8,"phase":"check","origin":"finish","profile":"python_check","ok":true,"path":"main.py"});
    let recipe = json!({"step":8,"phase":"check","origin":"finish","profile":"project_recipe","ok":true,"path":"build"});
    for last in [cli,recipe] {
        assert!(super::checked_file_directions(&[checked.clone(),last], &files, true).is_none());
    }
    let data = json!({"step":7,"phase":"check","origin":"finish","profile":"check_static_file","ok":true,"path":"catalogo.csv"});
    assert!(super::checked_file_directions(&[data], &json!(["catalogo.csv"]), true).unwrap().contains("catalogo.csv"));
}

/// Live, 2026-11-30: at the open level a Rust program is a Cargo package, and the person runs it with
/// `cargo run`; the run quoted stays the one the job made. A fenced level's cargo build keeps ./build/app.
#[test]
fn a_cargo_package_built_at_the_open_level_is_run_with_cargo_run() {
    let cargo = json!({"runtime": "rust", "needs_launch": false, "cargo_run": true});
    let text = delivery_text(&cargo, &json!("x"), &Value::Null, None, &json!({"command": "build/app words.txt", "output": "3"}), Some(DIR), &passed()).unwrap();
    assert!(text.contains("Per usarlo: `cargo run -- words.txt` nella cartella del progetto."), "{text}");
    assert!(text.contains(&format!("```\ncd {DIR}\ncargo run -- words.txt\n```")) && text.contains("Durante le prove `./build/app words.txt` ha stampato `3`."), "{text}");
    let bare = delivery_text(&cargo, &json!("x"), &Value::Null, None, &Value::Null, Some(DIR), &passed()).unwrap();
    assert!(bare.contains("Per usarlo: `cargo run` nella cartella del progetto."), "{bare}");
    let built = |profile: &str, backend: &str| json!({"phase": "check", "profile": profile, "ok": true, "backend": backend});
    assert!(super::cargo_run(&[built("cargo_test", "open"), built("cargo_build", "open")]));
    assert!(!super::cargo_run(&[built("cargo_build", "protected")]) && !super::cargo_run(&[built("rust_build", "open")]));
    // The model ran it as the person will, `cargo run -- words.txt`: that run is the one quoted.
    let ran = json!({"phase": "command", "ok": true, "exit_code": 0, "command": "cargo run -- words.txt", "with_stdin": false, "stdout_head": "3\n"});
    let example = super::delivery_example(&[built("cargo_build", "open"), ran.clone()], &|_| true);
    assert_eq!(example, json!({"command": "cargo run -- words.txt", "output": "3"}));
    let text = delivery_text(&cargo, &json!("x"), &Value::Null, None, &example, Some(DIR), &passed()).unwrap();
    assert!(text.contains("Per usarlo: `cargo run -- words.txt`") && text.contains("Durante le prove `cargo run -- words.txt` ha stampato `3`."), "{text}");
    // A fenced level's delivery does not quote it.
    assert_eq!(super::delivery_example(&[built("cargo_build", "protected"), ran], &|_| true), Value::Null);
}

#[test]
fn test_a_command_line_tool_is_run_where_it_is_with_a_real_run_quoted() {
    let cli = json!({"runtime": "rust", "needs_launch": false, "request": "Build a Rust CLI"});
    let text = delivery_text(&cli, &json!("build e test superati"), &Value::Null, None, &json!({"command": "build/app 120", "output": "500.00"}), Some(DIR), &passed()).unwrap();
    // The answer says the one command; the `cd` into the project folder and the run are details.
    assert_eq!(text, format!("Fatto. È un programma da riga di comando in Rust. Per usarlo: `./build/app 120` nella cartella del progetto.\n\nPer usarlo, apri il Terminale e scrivi:\n\n```\ncd {DIR}\n./build/app 120\n```\n\nDurante le prove `./build/app 120` ha stampato `500.00`."));
    let text = delivery_text(&json!({"runtime": "python", "request": "Build a Python CLI"}), &json!("x"), &Value::Null, None, &json!({"command": "python3 main.py  a`b", "output": "ok `x`"}), Some(DIR), &Value::Null).unwrap();
    assert!(text.contains("È un programma da riga di comando in Python.") && text.contains(&format!("```\ncd {DIR}\npython3 main.py a'b\n```")) && text.contains("ha stampato `ok 'x'`."));
    assert!(delivery_text(&json!({"runtime": "node", "role": "backend"}), &json!("x"), &Value::Null, None, &Value::Null, Some(DIR), &Value::Null).unwrap().contains("È un servizio in Node."));
}

#[test]
fn test_no_output_is_claimed_when_no_run_was_recorded() {
    let cli = json!({"runtime": "rust", "needs_launch": false});
    let text = delivery_text(&cli, &json!("build e test superati"), &Value::Null, None, &Value::Null, Some(DIR), &Value::Null).unwrap();
    assert!(text.ends_with(&format!("```\ncd {DIR}\n./build/app\n```")) && !text.contains("ha stampato"), "{text}");
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &json!({"command": "python3 a.py", "output": ""}), Some(DIR), &Value::Null).unwrap();
    // rc1 row 36: without a recorded run the brief's command is shown, not `cd` alone.
    assert!(!text.contains("ha stampato") && text.contains(&format!("```\ncd {DIR}\npython3 main.py\n```")), "{text}");
    let text = delivery_text(&cli, &json!("build e test superati"), &Value::Null, None, &Value::Null, None, &Value::Null).unwrap();
    assert!(text.ends_with("Scarica il progetto con Scarica: il programma e i sorgenti sono nella cartella."));
}

/// Live 2026-11-30 (dist-alpha-f711d93c, re-check 4): a program that needs a file had no usable run, so the
/// answer showed no command, but the details still said «Per usarlo, apri il Terminale e scrivi:» over a
/// lone `cd`. Without a command to type there is nothing to say how to use: no Terminal block.
#[test]
fn test_no_terminal_block_without_a_command_to_type() {
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &json!({"no_run": true}), Some(DIR), &Value::Null).unwrap();
    assert!(!text.contains("Per usarlo") && !text.contains(&format!("cd {DIR}")), "{text}");
    let text = earendel_i18n::in_english(|| delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &json!({"no_run": true}), Some(DIR), &Value::Null).unwrap());
    assert!(!text.contains("To use it") && !text.contains("open Terminal"), "{text}");
}

#[test]
fn test_a_window_app_says_where_it_is() {
    let window = json!({"runtime": "rust", "needs_launch": true});
    let text = delivery_text(&window, &json!("build e test superati"), &Value::Null, Some("orto"), &json!({"command": "build/app", "output": "x"}), Some(DIR), &passed()).unwrap();
    assert_eq!(text, "Fatto. È un’app con finestra in Rust. L’app è sulla Scrivania: orto. Aprila con doppio clic; i sorgenti sono anche in Scarica.");
    let text = delivery_text(&window, &json!("build e test superati"), &Value::Null, None, &Value::Null, Some(DIR), &Value::Null).unwrap();
    assert!(text.contains("Non l’ho ancora vista aprirsi sul tuo Mac e non è sulla Scrivania") && text.ends_with(&format!("```\nopen {DIR}/build\n```")), "{text}");
    for word in ["review statica", "accettazione", "Ecco cosa preparo", "ha stampato"] {
        assert!(!text.contains(word));
    }
}

#[test]
fn test_real_reservations_stay_in_plain_words() {
    let text = delivery_text(&json!({"runtime": "rust", "needs_launch": false}), &json!("build e test superati"),
        &json!("Not delivered. Verified problems: 0 BPM prints inf."), None, &json!({"command": "build/app 120", "output": "500.00"}), Some(DIR), &passed()).unwrap();
    assert!(text.starts_with("Fatto. Rileggendo il codice ho notato: 0 BPM prints inf.") && text.contains("./build/app 120"), "{text}");
}

#[test]
fn test_the_project_folder_is_written_as_typed_in_the_terminal() {
    assert_eq!(super::shell_path("/Users/p/Library/Application Support/Earendel/Projects/a/b", "/Users/p"), DIR.replace("acct/bpm", "a/b"));
    assert_eq!(super::shell_path("/Users/px/a b'c", "/Users/p"), r"/Users/px/a\ b\'c");
}

#[test]
fn test_the_brief_becomes_a_folded_step_above_the_others() {
    let mut state = live::LiveState::new();
    state.take(&json!("step"), &json!("✓ scrive main.rs · 3 s")).unwrap();
    state.note(&json!("Cosa avevo previsto"), &json!("Ecco cosa preparo: un contatore BPM."));
    let blocks = state.answer_blocks();
    assert!(blocks.find("Cosa avevo previsto").unwrap() < blocks.find("scrive main.rs").unwrap());
    assert!(blocks.contains("Cosa avevo previsto\n\n```\nEcco cosa preparo: un contatore BPM.\n```"), "{blocks}");
    assert!(state.job_line().starts_with("Cosa ha fatto Arc · 1 passo"), "the brief is not a step: {}", state.job_line());
}

#[test]
fn test_the_printed_folder_is_the_project_folder_where_build_app_is() {
    // Coordinator review, 2026-10-28: a cd to the account folder made ./build/app "no such file".
    let home = std::env::temp_dir().join(format!("earendel-folder-{}", std::process::id())).canonicalize().unwrap_or_else(|_| {
        let p = std::env::temp_dir().join(format!("earendel-folder-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        p.canonicalize().unwrap()
    });
    let project = home.join("Library/Application Support/Earendel/Projects/acct/progetto-6d1ce2dca4f8");
    std::fs::create_dir_all(project.join("build")).unwrap();
    std::fs::write(project.join("build/app"), "#!/bin/sh\n").unwrap();
    let folder = super::shell_path(&project.to_string_lossy(), &home.to_string_lossy());
    assert!(folder.starts_with(r"~/Library/Application\ Support/Earendel/Projects/acct/progetto-"), "{folder}");
    let expanded = std::path::PathBuf::from(folder.replacen('~', &home.to_string_lossy(), 1).replace('\\', ""));
    assert_eq!(expanded, project);
    assert!(expanded.join("build/app").is_file());
    let _ = std::fs::remove_dir_all(&home);
}

/// final6 live test (2026-10-30): the person asked for the parts to be done "in parallelo a più
/// aiutanti"; no subagent ran (0 delegate calls in the journal), yet the delivery read as if they
/// had. The host now says how many helpers really worked, from the job's own record, and says
/// "nessuno" when the request asked for helpers and none ran. Arc's own words are not trusted for it.
#[test]
fn the_delivery_says_which_helpers_really_worked() {
    let text = "Progetto verificato.\n\nCosa ho fatto: Tre parti separate come richiesto, eseguite in parallelo.\n\nSe vuoi una copia, usa Scarica.";
    let asked = "sono parti separate: falle fare in parallelo a più aiutanti";
    let none = super::with_helpers(text, asked, &[json!({"phase": "check", "ok": true})]);
    assert_eq!(none, "Progetto verificato.\n\nCosa ho fatto: Tre parti separate come richiesto, eseguite in parallelo.\n\n\
        Sotto-agenti: nessuno. Ho scritto e verificato io ogni parte, una dopo l\u{2019}altra; in Earendel i sotto-agenti \
        cercano, controllano e provano, ma il codice lo scrivo io.\n\nSe vuoi una copia, usa Scarica.");
    for request in ["usa dei sotto-agenti", "use subagents for this", "chiedi a un helper", "lavorate in più agenti"] {
        assert!(super::with_helpers("Fatto.", request, &[]).contains("Sotto-agenti: nessuno."), "{request}");
    }
    assert_eq!(super::with_helpers(text, "uno strumento che conta le righe", &[]), text, "nobody asked, nothing ran: no line");
    let rows = [json!({"phase": "delegate", "kind": "explore", "ok": true, "turns": 3}),
                json!({"phase": "check", "ok": true}),
                json!({"phase": "delegate", "kind": "diagnose", "ok": false, "reason": "stopped_by_person"}),
                json!({"phase": "delegate", "kind": "experiment", "ok": false, "reason": "subagent_timeout"})];
    let used = super::with_helpers("Fatto.", "uno strumento", &rows);
    assert_eq!(used, "Fatto.\n\nSotto-agenti: 3, uno alla volta: esplorazione (riuscita), controllo (fermato da te), esperimento (non riuscito).");
}

/// Builder parts (2026-10-30): what each built, its check, whether it was merged, and whether
/// they worked at the same time, all from the job's rows.
#[test]
fn the_delivery_says_what_each_builder_built_and_whether_they_worked_together() {
    let rows = [
        json!({"phase": "delegate", "kind": "build", "ok": true, "files": ["parser.py"], "merged": ["parser.py", "tests/test_parser.py"], "check_ok": true, "started_at": 100.0, "ended_at": 160.0}),
        json!({"phase": "delegate", "kind": "build", "ok": false, "reason": "part_check_failed", "files": ["report.py"], "check_ok": false, "started_at": 101.0, "ended_at": 150.0}),
        json!({"phase": "delegate", "kind": "build", "ok": false, "reason": "merge_conflict", "files": ["main.py"], "conflicts": ["main.py"], "check_ok": true, "started_at": 102.0, "ended_at": 170.0}),
    ];
    assert_eq!(super::with_helpers("Fatto.", "uno strumento", &rows),
        "Fatto.\n\nSotto-agenti: 3, in parallelo: costruzione di parser.py, tests/test_parser.py (verifica superata, unita al progetto), \
         costruzione di report.py (verifica non superata, non unita), costruzione di main.py (in conflitto con il progetto, non unita).");
    let serial = [
        json!({"phase": "delegate", "kind": "build", "ok": true, "files": ["a.py"], "merged": ["a.py"], "check_ok": true, "started_at": 100.0, "ended_at": 110.0}),
        json!({"phase": "delegate", "kind": "explore", "ok": true}),
        json!({"phase": "delegate", "kind": "build", "ok": false, "reason": "stopped_by_person", "files": ["b.py"], "started_at": 120.0, "ended_at": 125.0}),
    ];
    assert_eq!(super::with_helpers("Fatto.", "uno strumento", &serial),
        "Fatto.\n\nSotto-agenti: 3, uno alla volta: costruzione di a.py (verifica superata, unita al progetto), esplorazione (riuscita), \
         costruzione di b.py (fermata da te).");
    // A part that was not merged but whose files were left in the project (2026-11-29): the delivery
    // says so, never «non unita» for files that are there.
    let kept = [
        json!({"phase": "delegate", "kind": "build", "ok": false, "reason": "part_check_failed", "files": ["report.py", "tests/test_report.py"], "kept": ["report.py"], "check_ok": false}),
        json!({"phase": "delegate", "kind": "build", "ok": false, "reason": "subagent_no_report", "files": ["c.py"], "kept": ["c.py"], "check_ok": true}),
    ];
    assert_eq!(super::with_helpers("Fatto.", "uno strumento", &kept),
        "Fatto.\n\nSotto-agenti: 2, uno alla volta: costruzione di report.py (verifica non superata, file lasciati nel progetto), \
         costruzione di c.py (non finita, file lasciati nel progetto).");
    // A conflict or a write outside the part with other files kept says both (review 2026-11-29).
    let mixed = [
        json!({"phase": "delegate", "kind": "build", "ok": false, "reason": "merge_conflict", "files": ["a.py", "shared.py"], "kept": ["a.py"], "conflicts": ["shared.py"]}),
        json!({"phase": "delegate", "kind": "build", "ok": false, "reason": "outside_part", "files": ["b.py"], "kept": ["b.py"]}),
        json!({"phase": "delegate", "kind": "build", "ok": false, "reason": "outside_part", "files": ["d.py"]}),
    ];
    assert_eq!(super::with_helpers("Fatto.", "uno strumento", &mixed),
        "Fatto.\n\nSotto-agenti: 3, uno alla volta: costruzione di a.py (file lasciati nel progetto; altri in conflitto con il progetto, non uniti), \
         costruzione di b.py (ha scritto anche fuori dalla sua parte, file della parte lasciati nel progetto), \
         costruzione di d.py (ha scritto anche fuori dalla sua parte, non unita).");
    let english = earendel_i18n::in_english(|| super::with_helpers("Done.", "a tool", &mixed));
    assert!(english.contains("building a.py (files left in the project; others in conflict with the project, not merged)")
        && english.contains("building b.py (also wrote outside its part, the part's files left in the project)")
        && english.contains("building d.py (also wrote outside its part, not merged)"), "{english}");
}

/// final22 gym: the job ran out of time after four builders passed their checks one at a time; the
/// failure message must say so as a delivery does.
#[test]
fn a_failed_delivery_also_says_which_helpers_worked() {
    let rows = [
        json!({"phase": "delegate", "kind": "build", "ok": true, "files": ["iscritti.py"], "merged": ["iscritti.py"], "check_ok": true, "started_at": 100.0, "ended_at": 340.0}),
        json!({"phase": "delegate", "kind": "build", "ok": true, "files": ["corsi.py"], "merged": ["corsi.py"], "check_ok": true, "started_at": 350.0, "ended_at": 600.0}),
    ];
    let text = super::failure_with_helpers("developer_deadline", &json!({}), &rows, "fai fare le parti a degli aiutanti").unwrap();
    assert!(text.starts_with("Il lavoro si è fermato prima della consegna: è finito il tempo totale del lavoro."), "{text}");
    assert!(text.ends_with("\n\nSotto-agenti: 2, uno alla volta: costruzione di iscritti.py (verifica superata, unita al progetto), \
        costruzione di corsi.py (verifica superata, unita al progetto)."), "{text}");
    let failed = super::failure_with_helpers("correction_limit", &json!({}), &[json!({"phase": "check", "ok": false})], "usa dei sotto-agenti").unwrap();
    assert!(failed.contains("Sotto-agenti: nessuno."), "{failed}");
    assert!(!super::failure_with_helpers("developer_deadline", &json!({}), &[], "uno strumento").unwrap().contains("Sotto-agenti"));
}

/// Prova guidata 2026-11-27 (the «pong», his note: how the final answer is presented): a one-page
/// game in HTML with a small server.py was delivered as «a command-line program in Python. To use
/// it, open Terminal and type: cd …», while the page had already opened by itself beside the chat.
/// A project with a web page at its top is delivered as a web page: where it opens, no Terminal.
#[test]
fn a_web_page_is_delivered_as_a_web_page_not_a_terminal_program() {
    let dir = std::env::temp_dir().join(format!("earendel-web-delivery-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><title>pong</title>").unwrap();
    std::fs::write(dir.join("server.py"), "print('serve')\n").unwrap();
    let shown = dir.to_string_lossy().to_string();
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None,
        &json!({"command": "python3 server.py", "output": "serving"}), Some(&shown), &Value::Null).unwrap();
    assert!(text.starts_with("Fatto. È una pagina web: si apre da sola nel browser accanto alla chat"), "{text}");
    assert!(!text.contains("Terminale") && !text.contains("cd ") && !text.contains("riga di comando"), "{text}");
    assert!(!text.contains("Scarica"), "the copy is the chip or the details' link: {text}");
    crate::language::FORCED.with(|f| f.set(Some(true)));
    let english = delivery_text(&json!({"runtime": "node", "role": "frontend"}), &json!("x"), &Value::Null, None, &Value::Null, None, &Value::Null).unwrap();
    crate::language::FORCED.with(|f| f.set(None));
    assert!(english.contains("It is a web page: it opens by itself in the browser beside the chat"), "{english}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// rc.5 walk (2026-12-06): «una piccola app web con un server Node» put its page in public/ beside main.js and was
/// delivered as «un'app con finestra in Node» with a Terminal command; the page never opened. A page in public/ or
/// static/, with or without a small server, is delivered as a web page, in both languages.
#[test]
fn a_page_in_public_or_static_beside_its_server_is_delivered_as_a_web_page() {
    for (folder, server, runtime, command) in [("public", "main.js", "node", "node main.js"), ("static", "server.py", "python", "python3 server.py")] {
        let dir = std::env::temp_dir().join(format!("earendel-web-folder-{folder}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        std::fs::write(dir.join(folder).join("index.html"), "<!doctype html><title>contatore</title>").unwrap();
        std::fs::write(dir.join(server), "serve\n").unwrap();
        let shown = dir.to_string_lossy().to_string();
        let contract = json!({"runtime": runtime, "open_terminal": true});
        let example = json!({"command": command, "output": "pronto"});
        let text = delivery_text(&contract, &json!("x"), &Value::Null, None, &example, Some(&shown), &Value::Null).unwrap();
        assert!(text.starts_with("Fatto. È una pagina web: si apre da sola nel browser accanto alla chat"), "{folder}: {text}");
        assert!(!text.contains("finestra") && !text.contains("Terminale"), "{folder}: {text}");
        crate::language::FORCED.with(|f| f.set(Some(true)));
        let english = delivery_text(&contract, &json!("x"), &Value::Null, None, &example, Some(&shown), &Value::Null).unwrap();
        crate::language::FORCED.with(|f| f.set(None));
        assert!(english.contains("It is a web page: it opens by itself in the browser beside the chat"), "{folder}: {english}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    // A public/ folder of pictures only is no page.
    let dir = std::env::temp_dir().join(format!("earendel-web-folder-pictures-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("public")).unwrap();
    std::fs::write(dir.join("public").join("logo.png"), "png").unwrap();
    std::fs::write(dir.join("main.js"), "serve\n").unwrap();
    let shown = dir.to_string_lossy().to_string();
    let text = delivery_text(&json!({"runtime": "node", "open_terminal": true}), &json!("x"), &Value::Null, None, &Value::Null, Some(&shown), &Value::Null).unwrap();
    assert!(!text.contains("pagina web"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// rc.5 walk (2026-12-06), second request: «Build a small Vite app: a page with a big button…» had an
/// index.html at its top and no app bundle, yet a routing guess left window_app on and it was delivered as
/// «un'app con finestra in Node». What was delivered decides: a page and no window bundle is a web page; a
/// real .app bundle is still a window app.
#[test]
fn a_delivered_page_without_a_window_bundle_is_a_web_page_whatever_the_routing_guessed() {
    let dir = std::env::temp_dir().join(format!("earendel-web-not-window-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><div id=app></div><script type=module src=/src/main.js></script>").unwrap();
    std::fs::write(dir.join("package.json"), r#"{"scripts": {"dev": "vite", "build": "vite build"}}"#).unwrap();
    let shown = dir.to_string_lossy().to_string();
    let guessed = json!({"runtime": "node", "open_terminal": true, "window_app": true,
        "request": "Build a small Vite app: a page with a big button and a counter that goes up on every click, plus a reset link. Clean light style."});
    let text = delivery_text(&guessed, &json!("x"), &Value::Null, None, &Value::Null, Some(&shown), &Value::Null).unwrap();
    assert!(text.starts_with("Fatto. È una pagina web: si apre da sola nel browser accanto alla chat"), "{text}");
    assert!(!text.contains("finestra"), "{text}");
    // A real window bundle beside the page: the app with a window it is.
    std::fs::create_dir_all(dir.join("Contatore.app/Contents")).unwrap();
    std::fs::write(dir.join("Contatore.app/Contents/Info.plist"), "<plist/>").unwrap();
    let native = json!({"runtime": "node", "open_terminal": true, "window_app": true, "request": "Crea un'app con finestra nativa in Node con un contatore."});
    let text = delivery_text(&native, &json!("x"), &Value::Null, None, &Value::Null, Some(&shown), &Value::Null).unwrap();
    assert!(text.contains("un’app con finestra") && !text.contains("pagina web"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Rc.5 walk (coordinator, 2026-12-06): «Crea una piccola app web con un server Node: una pagina con un
/// contatore…» kept its page in main.js (no .html) and was told «È un servizio in Node. Per avviarlo:
/// `npm start`». A server whose own source holds the page it serves is a web page; a JSON API stays a service.
#[test]
fn a_server_that_serves_its_own_page_is_a_web_page_and_a_json_api_a_service() {
    let dir = std::env::temp_dir().join(format!("earendel-served-delivery-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("package.json"), r#"{"name": "contatore", "scripts": {"start": "node main.js", "test": "node --test"}}"#).unwrap();
    std::fs::write(dir.join("main.js"), crate::task_loop::project_server::tests::INLINE_NODE).unwrap();
    let shown = dir.to_string_lossy().to_string();
    let contract = json!({"runtime": "node", "open_terminal": true, "role": "backend", "request": "Crea una piccola app web con un server Node: una pagina con un contatore e un pulsante grande."});
    let service = json!({"service": true, "command": "npm start"});
    let text = delivery_text(&contract, &json!("x"), &Value::Null, None, &service, Some(&shown), &Value::Null).unwrap();
    assert!(text.starts_with("Fatto. È una pagina web: si apre da sola nel browser accanto alla chat"), "{text}");
    assert!(!text.contains("servizio"), "{text}");
    std::fs::write(dir.join("main.js"), "const http = require('node:http');\nhttp.createServer((q, s) => { s.writeHead(200, {'Content-Type': 'application/json'}); s.end('{\"items\":[]}'); }).listen(process.env.PORT || 3000);\n").unwrap();
    let api = json!({"runtime": "node", "open_terminal": true, "role": "backend", "request": "Make a small JSON API in Node for a todo list."});
    let text = delivery_text(&api, &json!("x"), &Value::Null, None, &service, Some(&shown), &Value::Null).unwrap();
    assert!(text.contains("un servizio") && !text.contains("pagina web"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Coordinator, rc.5: at the Protected and Ask levels the host starts no project's server for a page
/// (`artifacts::start_live`), so a page held in its server's source is not «si apre da sola»: it is a
/// program the person runs from the Terminal, with the server's own command, `npm start` or `python3 …`.
#[test]
fn a_page_in_a_servers_source_at_a_fenced_level_is_run_from_the_terminal() {
    for level in ["protected", "ask"] {
        let dir = std::env::temp_dir().join(format!("earendel-served-fenced-{level}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("package.json"), r#"{"name": "contatore", "scripts": {"start": "node main.js"}}"#).unwrap();
        std::fs::write(dir.join("main.js"), crate::task_loop::project_server::tests::INLINE_NODE).unwrap();
        let shown = dir.to_string_lossy().to_string();
        let open = level == "open";
        let node = json!({"runtime": "node", "open_terminal": open, "role": "backend", "request": "Crea una piccola app web con un server Node: una pagina con un contatore."});
        let text = delivery_text(&node, &json!("x"), &Value::Null, None, &json!({"service": true, "command": "npm start"}), Some(&shown), &Value::Null).unwrap();
        assert!(!text.contains("si apre da sola") && !text.contains("pagina web"), "{level}: {text}");
        assert!(text.contains("`npm start`") && text.contains("Terminale"), "{level}: {text}");
        // A Python server with its page inline, read by the router as a «frontend».
        std::fs::remove_file(dir.join("package.json")).unwrap();
        std::fs::remove_file(dir.join("main.js")).unwrap();
        std::fs::write(dir.join("server.py"), "from http.server import HTTPServer, BaseHTTPRequestHandler\nPAGE = b'<!DOCTYPE html><html><body><button>+1</button></body></html>'\nclass H(BaseHTTPRequestHandler):\n    def do_GET(self):\n        self.send_response(200); self.send_header('Content-Type', 'text/html'); self.end_headers(); self.wfile.write(PAGE)\nHTTPServer(('127.0.0.1', 8000), H).serve_forever()\n").unwrap();
        let python = json!({"runtime": "python", "open_terminal": open, "role": "frontend", "request": "Make a small web app with a Python server: a page with a counter."});
        let text = delivery_text(&python, &json!("x"), &Value::Null, None, &Value::Null, Some(&shown), &Value::Null).unwrap();
        assert!(!text.contains("si apre da sola") && !text.contains("pagina web"), "{level}: {text}");
        assert!(text.contains("python3 server.py") && text.contains("Terminale"), "{level}: {text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The same delivery's «What I did: Ho realizzato … ### Caratteristiche del gioco: - **Modalità** …»:
/// Arc's account lost its headings and lists and was cut at 600 characters. Its lines stay, in a
/// block of their own; a very long one is cut at a line, with «…».
#[test]
fn arcs_account_keeps_its_lines_and_lists() {
    let account = "Ho realizzato un piccolo gioco di Ping Pong.\n\n### Caratteristiche\n- **Modalità**: un giocatore contro la CPU.\n- **Controlli**: il mouse.   \n\n\n\nBuon divertimento!";
    let done = super::with_summary("Fatto.\n\nSe vuoi una copia, usa Scarica.", &json!(account));
    assert_eq!(done, "Fatto.\n\nCosa ho fatto:\n\nHo realizzato un piccolo gioco di Ping Pong.\n\n### Caratteristiche\n- **Modalità**: un giocatore contro la CPU.\n- **Controlli**: il mouse.\n\nBuon divertimento!\n\nSe vuoi una copia, usa Scarica.");
    let long = (0..200).map(|i| format!("- riga {i} del resoconto")).collect::<Vec<_>>().join("\n");
    let cut = super::with_summary("Fatto.", &json!(long));
    assert!(cut.ends_with("…") && cut.chars().count() < 2700 && cut.contains("- riga 0 del resoconto\n- riga 1"), "{}", cut.len());
}

/// «Cosa avevo previsto», the brief folded among the steps, was Italian in the English app.
#[test]
fn the_brief_step_follows_the_language() {
    crate::language::FORCED.with(|f| f.set(Some(true)));
    let label = super::owned::BRIEF_STEP;
    assert_eq!(crate::language::tr(label), "What I planned");
    crate::language::FORCED.with(|f| f.set(None));
}

#[test]
fn the_delivery_says_what_arc_changed() {
    let text = "Progetto verificato.\n\nSe vuoi una copia, usa Scarica.";
    let done = super::with_summary(text, &json!("La funzione sottraeva la percentuale dal prezzo; ora applica prezzo * (1 - sconto/100)."));
    assert_eq!(done, "Progetto verificato.\n\nCosa ho fatto: La funzione sottraeva la percentuale dal prezzo; ora applica prezzo * (1 - sconto/100).\n\nSe vuoi una copia, usa Scarica.");
    assert_eq!(super::with_summary(text, &Value::Null), text);
    assert!(super::with_summary("Fatto.", &json!("x".repeat(3000))).ends_with("…"));
}

/// Live test 2026-10-30, b2: the checker never ran the tools (its command named a main.py nobody
/// wrote), a codice fiscale validator refused valid codes, and the delivery still carried Arc's word.
#[test]
fn a_delivery_nobody_saw_run_says_so_and_claims_nothing() {
    let missing = json!({"state": "reserved", "reason": "missing_command", "detail": "manca main.py; nel progetto ci sono: fiscal_code_validator.py, temp_converter.py"});
    let head = delivery_text(&json!({"runtime": "python", "needs_launch": false}), &json!("controlli sui sorgenti e test superati"),
        &Value::Null, None, &Value::Null, Some(DIR), &missing).unwrap();
    assert!(head.starts_with("Fatto. È un progetto in Python.") && !head.contains("verificat") && !head.contains("riserve"), "{head}");
    let summary = json!("Creati tre strumenti con i loro test. Il validatore è verificato con le tabelle ufficiali. Tutti i 31 test passano.");
    let text = super::with_summary_checked("Consegnato con riserve.\n\nSe vuoi una copia, usa Scarica.", &summary, &missing);
    assert_eq!(text, "Consegnato con riserve.\n\nCosa ho fatto: Creati tre strumenti con i loro test. Tutti i 31 test passano.\n\nSe vuoi una copia, usa Scarica.");
    // Seen working: Arc's account stays whole.
    let seen = super::with_summary_checked("Progetto verificato.", &summary, &passed());
    assert!(seen.contains("verificato con le tabelle ufficiali"), "{seen}");
}

#[test]
fn the_delivery_repeats_a_target_no_code_can_guarantee() {
    let text = "Progetto verificato.\n\nSe vuoi una copia, usa Scarica.";
    let notes = vec!["Obiettivo «vincere nel 99%»: non si può garantire.".to_string()];
    assert_eq!(super::with_target_notes(text, &notes), "Progetto verificato.\n\nObiettivo «vincere nel 99%»: non si può garantire.\n\nSe vuoi una copia, usa Scarica.");
    assert_eq!(super::with_target_notes(text, &[]), text);
}

#[test]
fn the_project_card_says_when_a_stand_in_did_the_work() {
    let rows = |heavy_usable: bool, ready_at: Option<f64>| {
        json!({"models": [
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "usable": true},
            {"name": "qwen3.8:27b", "label": "Arc Medium", "role": "medium", "usable": false},
            {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "usable": heavy_usable, "ready_at": ready_at}]})
    };
    let heavy = "qwen3.6:35b-coding";
    assert_eq!(super::stand_in_notice(heavy, &rows(false, None), 1000.0), "\n\n_Arc Heavy si stava ancora scaricando: questo progetto l'ha fatto Arc Light._");
    assert_eq!(
        super::stand_in_notice(heavy, &rows(true, Some(1500.0)), 1000.0),
        "\n\n_Arc Heavy ha finito di scaricarsi durante il lavoro: la prima parte l'ha fatta Arc Light._"
    );
    assert_eq!(super::stand_in_notice(heavy, &rows(true, Some(900.0)), 1000.0), "", "ready before the job: Heavy did it all");
    assert_eq!(super::stand_in_notice(heavy, &rows(true, None), 1000.0), "");
    assert_eq!(super::stand_in_notice("qwen3.5:9b", &rows(false, None), 1000.0), "", "Light itself answered");
    assert_eq!(super::stand_in_notice(heavy, &json!(null), 1000.0), "", "Ollama: no downloads");

    // A cloud job still carries Heavy as its local admission alias. The download
    // state is true of this Mac, but says nothing about who ran the cloud job.
    let env = ChatFollowupEnv::default();
    let turn = obj_ref("turn");
    let body = json!({"model": heavy, crate::cloud_projects::JOB_KEY: "cloud/chatgpt/example"});
    env.turn.borrow_mut().insert("engine_downloads".into(), rows(false, None));
    let rt = Rt::new(&env);
    assert!(rt.stand_in_line(&turn, &body).unwrap().contains("Arc Light"), "legacy turn without an actor");
    env.turn.borrow_mut().insert("developer_job_model".into(), body[crate::cloud_projects::JOB_KEY].clone());
    assert_eq!(rt.stand_in_line(&turn, &body).unwrap(), "", "a cloud job has no local stand-in");
    env.turn.borrow_mut().insert("developer_job_model".into(), json!(heavy));
    assert_eq!(rt.stand_in_line(&turn, &body).unwrap(), "", "later downloads cannot retroactively replace the actor");
    // A cloud selection may genuinely have fallen back to Light at admission.
    env.turn.borrow_mut().insert("developer_job_model".into(), json!("qwen3.5:9b"));
    env.turn.borrow_mut().insert("developer_stand_in".into(), json!("Arc Light ran this job"));
    assert_eq!(rt.stand_in_line(&turn, &body).unwrap(), "Arc Light ran this job");
}

/// First start from zero, 2026-12-01 (tester's Z7): a project request sent while the working model
/// (Arc Heavy) was queued failed in 4.8 s with `local_model_invalid`: the engine stood in with Light
/// under Light's name and the job's stream refused it. The job now runs on the stand-in under its own
/// name, says so from its start and at delivery, in the app's language; a model on disk is untouched.
#[test]
fn a_project_job_sent_while_its_model_downloads_runs_on_the_stand_in_and_says_so() {
    use earendel_core::ollama_stream::{ChatStream, NoSink};
    let rows = |state: &str, percent: Option<f64>, usable: bool| {
        json!({"models": [
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "usable": true, "state": "loaded"},
            {"name": "qwen3.8:27b", "label": "Arc Medium", "role": "medium", "usable": false, "state": "on_request"},
            {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "usable": usable, "state": state, "percent": percent}]})
    };
    let project = std::env::temp_dir().join(format!("earendel-stand-in-job-{}", std::process::id()));
    std::fs::create_dir_all(&project).unwrap();
    let root = project.to_string_lossy().to_string();
    let body = json!({"model": "qwen3.6:35b-coding"});
    let decide = |downloads: Value, english: bool| {
        earendel_i18n::in_language(english, || {
            let env = ChatFollowupEnv::default();
            env.turn.borrow_mut().insert("engine_downloads".into(), downloads);
            let rt = Rt::new(&env);
            let model = rt.cloud_job_model(&obj_ref("turn"), &body, &root).unwrap();
            let turn = env.turn.borrow().clone();
            let delivered = rt.stand_in_line(&obj_ref("turn"), &body).unwrap();
            (model, turn.get("developer_stand_in_note").cloned().unwrap_or(Value::Null), delivered)
        })
    };
    let (model, note, delivered) = decide(rows("queued", None, false), true);
    assert_eq!(model, "qwen3.5:9b", "the job runs on the model that is there");
    assert_eq!(note, "Arc Heavy is queued for download: working with Arc Light for now.");
    assert_eq!(delivered, "\n\n_Arc Heavy was still downloading: Arc Light did this project._");
    let (_, note, _) = decide(rows("downloading", Some(42.7), false), true);
    assert_eq!(note, "Arc Heavy is still downloading (42%): working with Arc Light for now.");
    let (model, note, delivered) = decide(rows("downloading", Some(42.7), false), false);
    assert_eq!(model, "qwen3.5:9b");
    assert_eq!(note, "Arc Heavy si sta ancora scaricando (42 %): per ora lavoro con Arc Light.");
    assert_eq!(delivered, "\n\n_Arc Heavy si stava ancora scaricando: questo progetto l'ha fatto Arc Light._");
    // The answer's label names the model that writes it (defect 4), the request's otherwise.
    let env = ChatFollowupEnv::default();
    env.turn.borrow_mut().insert("engine_downloads".into(), rows("queued", None, false));
    let rt = Rt::new(&env);
    assert_eq!(rt.answering_model(&obj_ref("turn"), &body).unwrap(), "qwen3.6:35b-coding", "not decided yet: the request's");
    rt.cloud_job_model(&obj_ref("turn"), &body, &root).unwrap();
    assert_eq!(rt.answering_model(&obj_ref("turn"), &body).unwrap(), "qwen3.5:9b", "the label names Arc Light");
    let (model, note, _) = decide(rows("loaded", Some(100.0), true), true);
    assert_eq!((model, note), (json!("qwen3.6:35b-coding"), Value::Null), "Heavy on disk runs its own job");

    // The outcome: the stream of the model that answers is the job's own, where it was refused.
    let light = b"{\"model\":\"qwen3.5:9b\",\"done\":false,\"message\":{\"content\":\"ok\"}}\n";
    assert!(ChatStream::new("qwen3.6:35b-coding", None, 1 << 20).feed(light, 0.0, &mut NoSink).is_err(), "before: local_model_invalid");
    assert!(ChatStream::new("qwen3.5:9b", None, 1 << 20).feed(light, 0.0, &mut NoSink).is_ok());
    let _ = std::fs::remove_dir_all(&project);
}

#[test]
fn memory_stand_in_sets_the_actor_and_label_once_per_project_turn() {
    let heavy = "qwen3.6:35b-coding";
    let light = "qwen3.5:9b";
    let body = json!({"model": heavy});
    let snapshot = json!({"job_stand_in": {"asked": heavy, "model": light, "reason": "Arc Heavy needs 35 GB."},
        "models": [{"name":heavy,"usable":true,"label":"Arc Heavy"}, {"name":light,"usable":true,"label":"Arc Light"}]});
    let project = scratch("pressure-model-job");
    let env = ChatFollowupEnv::default();
    let turn = obj_ref("turn");
    env.turn.borrow_mut().insert("engine_downloads".into(), snapshot.clone());
    let rt = Rt::new(&env);
    assert_eq!(rt.cloud_job_model(&turn, &body, &project).unwrap(), light);
    assert_eq!(rt.answering_model(&turn, &body).unwrap(), light);
    assert!(rt.stand_in_line(&turn, &body).unwrap().contains("Arc Light"));
    assert!(env.turn.borrow()["developer_stand_in_note"].as_str().unwrap().contains("35 GB"));
    env.turn.borrow_mut().insert("engine_downloads".into(), json!({}));
    assert_eq!(rt.cloud_job_model(&turn, &body, &project).unwrap(), light);
    for (field, value) in [("asked", json!("another")), ("model", json!("unknown")), ("model", json!(heavy))] {
        let mut stale = snapshot.clone();
        stale["job_stand_in"][field] = value;
        assert!(super::job_stand_in(heavy, &stale).is_none());
    }
    let _ = std::fs::remove_dir_all(project);
}

#[test]
fn the_working_model_stands_in_for_a_chosen_download_in_both_languages() {
    let medium = "qwen3.8:27b";
    let heavy = "qwen3.6:35b-coding";
    let downloads = json!({"working": heavy, "models": [
        {"name": "qwen3.5:9b", "role": "light", "label": "Arc Light", "usable": true},
        {"name": medium, "role": "medium", "label": "Arc Medium", "usable": false, "state": "downloading", "percent": 12.5},
        {"name": heavy, "role": "heavy", "label": "Arc Heavy", "usable": true}
    ]});
    let project = scratch("chosen-model-job");
    for (english, job, chat) in [
        (true, "Arc Medium is still downloading (12%): working with Arc Heavy for now.",
         "_Arc Medium is still downloading (12%): answering with Arc Heavy for now._\n\n"),
        (false, "Arc Medium si sta ancora scaricando (12 %): per ora lavoro con Arc Heavy.",
         "_Arc Medium si sta ancora scaricando (12 %): rispondo con Arc Heavy per ora._\n\n"),
    ] {
        earendel_i18n::in_language(english, || {
            let env = ChatFollowupEnv::default();
            env.turn.borrow_mut().insert("engine_downloads".into(), downloads.clone());
            let rt = Rt::new(&env);
            let turn = obj_ref("turn");
            let body = json!({"model": medium});
            assert_eq!(rt.cloud_job_model(&turn, &body, &project).unwrap(), heavy);
            assert_eq!(rt.answering_model(&turn, &body).unwrap(), heavy);
            assert_eq!(env.turn.borrow()["developer_stand_in_note"], job);
            assert_eq!(crate::heavy_model::downloading_chat_note("Arc Medium", Some(12.5), None, "Arc Heavy"), chat);
        });
    }
    std::fs::remove_dir_all(project).unwrap();
}

/// Coordinator, 2026-12-01: the failed job said «Try again; if it happens again, try another model
/// for this chat» when its model was not downloaded yet. The real cause, in both languages.
#[test]
fn a_model_error_while_the_model_downloads_names_the_download() {
    let rows = |state: &str, usable: bool| json!({"models": [{"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "usable": usable, "state": state, "percent": 12.9}]});
    let heavy = "qwen3.6:35b-coding";
    let en = earendel_i18n::in_language(true, || super::model_missing_text("local_model_invalid", heavy, &rows("downloading", false))).unwrap();
    assert_eq!(en, "The work stopped before delivery: Arc Heavy is not on this Mac yet (downloading, 12%). When the download has finished, send me the request again.");
    let it = earendel_i18n::in_language(false, || super::model_missing_text("local_model_failed", heavy, &rows("queued", false))).unwrap();
    assert!(it.contains("Arc Heavy non è ancora su questo Mac (è in coda per il download)") && !it.contains("altro modello"), "{it}");
    assert_eq!(super::model_missing_text("local_model_invalid", heavy, &rows("loaded", true)), None, "on disk: the engine error stands");
    assert_eq!(super::model_missing_text("developer_deadline", heavy, &rows("queued", false)), None, "not a model error");
    let before = earendel_i18n::in_language(true, || super::failure_text("local_model_invalid", &json!({}), &[]).unwrap());
    assert!(before.contains("another model"), "the generic text, kept for a model on disk: {before}");
}

/// The delivery's helpers line for a runner result (live measurement of 2026-10-30):
/// `EARENDEL_HELPERS_IN=<file with {"request", "result"}> cargo test -p earendel-host --lib
/// developer_runtime::tests::helpers_line_of_a_run -- --ignored --nocapture`.
#[test]
#[ignore]
fn helpers_line_of_a_run() {
    let path = std::env::var("EARENDEL_HELPERS_IN").expect("EARENDEL_HELPERS_IN");
    let run: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let rows = run["result"]["history"].as_array().cloned().unwrap_or_default();
    let text = super::with_summary("Progetto verificato.\n\nSe vuoi una copia, usa Scarica.", &run["result"]["finish_summary"]);
    println!("DELIVERY>>>{}<<<", super::with_helpers(&text, run["request"].as_str().unwrap_or(""), &rows));
}

/// Hermes study 2026-11-01, point 1: the plan heads the message, and an older revision never
/// replaces a newer one.
#[test]
fn the_plan_heads_the_live_message_and_only_a_newer_revision_replaces_it() {
    let mut state = live::LiveState::new();
    let plan = |revision: u64, doing: &str| json!({"revision": revision, "steps": [{"step": "leggi i dati", "status": "done"}, {"step": doing, "status": "doing"}, {"step": "prova *tutto* <b>", "status": "todo"}]});
    state.take(&json!("plan"), &plan(2, "scrivi i test")).unwrap();
    state.take(&json!("plan"), &plan(1, "vecchio passo")).unwrap();
    state.take(&json!("step"), &json!("✓ scrive main.rs")).unwrap();
    let text = state.render("Progetto: genero le modifiche.").unwrap();
    assert!(text.starts_with("**Piano · 1 di 3 fatti**\n\n- ✓ leggi i dati\n- ▸ scrivi i test *(in corso)*\n- ○ prova \\*tutto\\* ‹b›"), "{text}");
    assert!(!text.contains("vecchio passo") && state.plan_revision == 2);
    state.take(&json!("plan"), &plan(3, "esegui sul file")).unwrap();
    let answer = state.answer_blocks();
    assert!(answer.starts_with("**Piano · 1 di 3 fatti**\n\n- ✓ leggi i dati\n- ▸ esegui sul file"), "{answer}");
    assert!(answer.find("esegui sul file").unwrap() < answer.find("scrive main.rs").unwrap() && !answer.contains("<details"));
}

/// Point 2: a change's diff joins its own row, by call id, even after later rows.
#[test]
fn a_diff_joins_its_rows_name_and_output() {
    let mut state = live::LiveState::new();
    let row = |id: &str, name: &str| json!({"name": name, "arguments": {"path": "main.py"}, "output": "", "tool": "apply_edit", "ok": true, "seconds": 1.0, "call_id": id});
    state.take(&json!("call"), &row("j:1.1", "✓ modifica main.py · 1 s")).unwrap();
    state.take(&json!("call"), &row("j:2.1", "✓ modifica main.py · 1 s")).unwrap();
    let diff = "--- a/main.py\n+++ b/main.py\n@@ -1 +1,2 @@\n-a\n+b\n+c\n";
    state.take(&json!("diff"), &json!({"call_id": "j:1.1", "files": [{"path": "main.py", "op": "modified", "plus": 2, "minus": 1, "diff": diff}]})).unwrap();
    assert_eq!(state.rows[0]["name"], json!("✓ modifica main.py (+2 −1) · 1 s"));
    assert_eq!(state.rows[0]["output"], json!(diff));
    assert_eq!(state.rows[1]["name"], json!("✓ modifica main.py · 1 s"), "the other row is untouched");
    state.take(&json!("diff"), &json!({"call_id": "altro", "files": [{"diff": "x", "plus": 1, "minus": 0}]})).unwrap();
    assert!(state.rows.iter().all(|r| r["output"] != json!("x")));
    assert!(state.blocks().contains("(+2 −1) · 1 s"));
}

/// Point 3: each row carries when it began and ended; the summary counts by kind, in the present
/// while Arc works and in the past, with the time taken, at the end.
#[test]
fn rows_carry_coherent_clocks_and_the_summary_counts_by_kind() {
    let mut state = live::LiveState::new();
    let call = |tool: &str, path: &str, ok: bool, seconds: f64| json!({"name": tool, "arguments": {"path": path}, "output": "", "tool": tool, "ok": ok, "seconds": seconds});
    let before = crate::chat_agent::support::monotonic();
    for (tool, path, ok, seconds) in [("read_file", "a.py", true, 0.5), ("read_file", "a.py", true, 0.2), ("read_file", "b.py", true, 0.1), ("run_command", "", true, 3.0), ("run_command", "", false, 2.0), ("apply_edit", "a.py", true, 0.3), ("update_plan", "", true, 0.0)] {
        state.take(&json!("call"), &call(tool, path, ok, seconds)).unwrap();
    }
    state.take(&json!("step"), &json!("fase")).unwrap();
    let after = crate::chat_agent::support::monotonic();
    let mut last_end = before;
    for row in &state.rows {
        let (started, ended) = (row["started"].as_f64().unwrap(), row["ended"].as_f64().unwrap());
        let seconds = row["seconds"].as_f64().unwrap_or(0.0);
        assert!((ended - started - seconds).abs() < 1e-9, "{row}");
        assert!(ended >= last_end && ended <= after, "rows end in order: {row}");
        last_end = ended;
    }
    assert_eq!(state.summary_line(false), "Legge 2 file, modifica 1 file, esegue 2 comandi (1 fallito)");
    let past = state.summary_line(true);
    assert!(past.starts_with("Ha letto 2 file, ha modificato 1 file, ha eseguito 2 comandi (1 fallito) · "), "{past}");
    assert!(past.ends_with(" 3 s") || past.ends_with(" 4 s"), "from the first start to the last end: {past}");
    // The count outlives the rows the view drops.
    for _ in 0..live::LIVE_ROWS {
        state.take(&json!("call"), &call("run_check", "", true, 0.0)).unwrap();
    }
    assert!(state.dropped > 0 && state.summary_line(false).contains("esegue 2 comandi (1 fallito), fa 60 controlli"));
    let text = state.render("").unwrap();
    // The grey line says it; no tally line over the steps while Arc works.
    assert!(text.contains("<summary>Ha fatto 60 controlli</summary>") && !text.contains("fa 60 controlli"), "{text}");
}

/// Point 2: the card under the answer counts the job's files and links to Rivedi o annulla.
#[test]
fn the_card_counts_the_changed_files_and_opens_undo() {
    let mut state = live::LiveState::new();
    assert_eq!(state.answer_card(), "");
    state.take(&json!("changes"), &json!({"job_id": "j", "files": [
        {"path": "main.py", "op": "modified", "plus": 10, "minus": 2},
        {"path": "test_`x`.py", "op": "added", "plus": 5, "minus": 0},
        {"path": "a.bin", "op": "added", "plus": null, "minus": null},
        {"path": "b.py", "op": "deleted", "plus": 0, "minus": 7},
    ]})).unwrap();
    assert_eq!(state.answer_card(), "**4 file cambiati** · +15 −9 · `main.py`, `test_'x'.py`, `a.bin`, e altri 1 · [Rivedi o annulla](/earendel/open-undo)");
}

/// Each changed file gets its card in the message, without opening a step: a fenced ```diff block
/// (Open WebUI highlights it; loader.js draws the card). The latest edit's diff while Arc works,
/// the job's whole diff per file once the journal has it; the summary card stays last.
#[test]
fn every_changed_file_gets_a_diff_card_in_the_message() {
    let mut state = live::LiveState::new();
    let row = json!({"name": "✓ modifica main.py · 1 s", "arguments": {"path": "main.py"}, "output": "", "tool": "apply_edit", "ok": true, "seconds": 1.0, "call_id": "j:1.1"});
    state.take(&json!("call"), &row).unwrap();
    let first = "--- a/main.py\n+++ b/main.py\n@@ -1 +1,2 @@\n-a\n+b\n+c\n";
    state.take(&json!("diff"), &json!({"call_id": "j:1.1", "files": [{"path": "main.py", "plus": 2, "minus": 1, "diff": first}]})).unwrap();
    let test = "--- a/test_main.py\n+++ b/test_main.py\n@@ -0,0 +1 @@\n+assert True\n";
    state.take(&json!("diff"), &json!({"call_id": "j:2.1", "files": [{"path": "test_main.py", "plus": 1, "minus": 0, "diff": test}]})).unwrap();
    let second = "--- a/main.py\n+++ b/main.py\n@@ -1,2 +1,2 @@\n b\n-c\n+d\n";
    state.take(&json!("diff"), &json!({"call_id": "j:3.1", "files": [{"path": "main.py", "plus": 1, "minus": 1, "diff": second}, {"path": "a.bin", "plus": null, "minus": null, "diff": null}]})).unwrap();
    assert_eq!(state.cards.len(), 2, "one card per file with a text diff: {:?}", state.cards);
    assert_eq!(state.files_block(), format!("```diff\n{}\n```\n\n```diff\n{}\n```", second.trim_end(), test.trim_end()), "the latest edit, in first-changed order");
    let live = state.render("Sto controllando").unwrap();
    assert!(live.find("<summary>Ha modificato main.py +2 −1</summary>").unwrap() < live.find("```diff").unwrap() && live.ends_with("*Sto controllando*"), "{live}");
    // The journal's whole diff replaces the edits'; the summary card stays under the cards.
    let whole = "--- a/main.py\n+++ b/main.py\n@@ -1 +1,2 @@\n-a\n+b\n+d\n";
    state.take(&json!("changes"), &json!({"job_id": "j", "files": [
        {"path": "main.py", "op": "modified", "plus": 2, "minus": 1, "diff": whole, "diff_truncated": false},
        {"path": "a.bin", "op": "added", "plus": null, "minus": null, "diff": null},
    ]})).unwrap();
    let card = state.answer_card();
    assert!(card.starts_with(&format!("```diff\n{}\n```\n\n**2 file cambiati**", whole.trim_end())), "{card}");
    assert!(card.ends_with("[Rivedi o annulla](/earendel/open-undo)"));
    assert!(!card.contains("test_main.py\n"), "a file the job left as it was has no card");
}

/// Long diffs are cut with unified diff's own remark line; a diff holding backticks gets a longer
/// fence; beyond the limits the other files are counted.
#[test]
fn diff_cards_stay_bounded_and_fenced() {
    let mut state = live::LiveState::new();
    let long = format!("--- a/big.py\n+++ b/big.py\n@@ -1,500 +1,500 @@\n{}", (0..2000).map(|i| format!("+riga {i}\n")).collect::<String>());
    let ticks = "--- a/README.md\n+++ b/README.md\n@@ -1 +1 @@\n-```\n+````python\n";
    state.take(&json!("diff"), &json!({"files": [{"path": "big.py", "plus": 2000, "minus": 0, "diff": long}, {"path": "README.md", "plus": 1, "minus": 1, "diff": ticks}]})).unwrap();
    let block = state.files_block();
    assert!(block.contains("\n\\ Diff accorciato: il resto in Rivedi o annulla\n```\n"), "cut, with the remark");
    assert!(block.contains(&format!("`````diff\n{}\n`````", ticks.trim_end())), "a fence longer than the diff's backticks: {block}");
    let first = block.split("\n```\n").next().unwrap();
    assert!(first.len() <= live::CARD_DIFF_CHARS + 120, "a card's diff is bounded: {}", first.len());
    for i in 0..20 {
        state.take(&json!("diff"), &json!({"files": [{"path": format!("f{i}.py"), "plus": 1, "minus": 0, "diff": format!("--- a/f{i}.py\n+++ b/f{i}.py\n@@ -0,0 +1 @@\n+x\n")}]})).unwrap();
    }
    let block = state.files_block();
    assert_eq!(block.matches("diff\n--- a/").count(), live::CARDS, "at most {} cards", live::CARDS);
    assert!(block.ends_with("*Altri 10 file in Rivedi o annulla.*"), "{}", &block[block.len() - 60..]);
    assert!(block.len() <= live::CARDS_CHARS + 2000);
}

// ---------------------------------------------------------------------------------------------
// A follow-up that stays ordinary chat (live final27d, 2026-11-02)

/// The loop as `dispatch` reaches it for one message: one turn dict (`TURN`), an Open WebUI chat
/// with a plain answer as the parent, and a record of what the runtime finished.
#[derive(Default)]
struct ChatFollowupEnv {
    defer_worker: bool,
    installed_models: Vec<&'static str>,
    held: RefCell<Option<crate::cloud_projects::CloudHold>>,
    events: RefCell<Vec<Value>>,
    strict_cloud_fixture: bool,
    denied_hold: bool,
    project_test_replies: RefCell<Vec<Vec<Value>>>,
    project_hold_requests: RefCell<Vec<Value>>,
    projects: Option<String>,
    chats: RefCell<Value>,
    routes: RefCell<di::Routes>,
    turn: RefCell<Map<String, Value>>,
    /// The turn's `diagnostics` each time the loop was asked to finish its trace.
    finished: RefCell<Vec<Value>>,
}

/// A reference as the loop passes objects: `{"\0py": "object", "id": …}`.
fn obj_ref(id: &str) -> Value {
    json!({pyobj::PY: "object", "id": id})
}

impl ChatFollowupEnv {
    fn is_turn(obj: &Value) -> bool {
        obj == &obj_ref("turn")
    }
}

impl Env for ChatFollowupEnv {
    fn attach_cloud_hold(&self, _: &Value, hold: crate::cloud_projects::CloudHold) -> R<()> {
        assert!(self.held.replace(Some(hold)).is_none());
        Ok(())
    }
    fn release_cloud_hold(&self, _: &Value) { self.held.borrow_mut().take(); }
    fn cloud_project_hold(&self, request: &Value) -> Result<Value, String> {
        assert!(self.strict_cloud_fixture);
        self.project_hold_requests.borrow_mut().push(request.clone());
        if self.denied_hold { return Err("ChatGPT usage limit".into()); }
        Ok(json!({"id":"fixture-hold","plan":true}))
    }
    fn call(&self, _: &Value, method: Option<&str>, args: Vec<Value>, kwargs: Map<String, Value>, _: Mode, _: Option<f64>) -> R<Value> {
        match method {
            Some("declare_message") => {
                self.turn.borrow_mut().insert("declared".into(),json!({"args":args,"kwargs":kwargs}));
                Ok(json!(true))
            }
            Some("auth_from") if self.defer_worker && self.turn.borrow().contains_key("workspace_handoff") =>
                Ok(Value::Object(crate::task_loop::view::auth_from(args[0].as_object().unwrap()))),
            Some("auth_from") => Ok(json!({"authorization": "Bearer t"})),
            Some("messages_of") => Ok(crate::task_loop::view::messages_of(&args[0])),
            Some("remember" | "trace_finish") if args.first().is_some_and(Self::is_turn) => {
                self.finished.borrow_mut().push(self.turn.borrow().get("diagnostics").cloned().unwrap_or(Value::Null));
                Ok(Value::Null)
            }
            Some("reply") if self.strict_cloud_fixture => { self.project_test_replies.borrow_mut().push(args); Ok(Value::Null) }
            Some("reply") if self.projects.is_some() => { assert_eq!(args[0], 200, "{args:?}"); Ok(Value::Null) }
            Some("turn_busy") => Ok(json!(false)),
            _ => Ok(Value::Null),
        }
    }
    fn call_keep(&self, _: &Value, _: Option<&str>, _: Option<f64>) -> R<(Value, Value)> {
        unimplemented!()
    }
    fn call_refs(&self, _: &Value, method: &str, args: Vec<Value>) -> R<Value> {
        assert_eq!(method, "begin_turn");
        let mut turn = self.turn.borrow_mut();
        turn.insert("message_id".into(), args[0].clone());
        turn.insert("chat_id".into(), args[1].clone());
        turn.insert("auth".into(), json!({"authorization": "Bearer t"}));
        turn.insert("window_id".into(), json!(WINDOW));
        turn.insert("stopped_event".into(), obj_ref("stopped"));
        Ok(json!([true, obj_ref("turn")]))
    }
    fn get(&self, obj: &Value, key: &Value, _: bool) -> R<Value> {
        if obj == &obj_ref("active") && self.turn.borrow().get("workspace_handoff") == Some(&json!(true))
            && self.turn.borrow().get("message_id") == Some(key) {
            return Ok(obj_ref("turn"));
        }
        Ok(if Self::is_turn(obj) { key.as_str().and_then(|k| self.turn.borrow().get(k).cloned()).unwrap_or(Value::Null) } else { Value::Null })
    }
    fn item(&self, obj: &Value, key: &str, _: bool) -> R<Value> {
        if Self::is_turn(obj) {
            return self.turn.borrow().get(key).cloned().ok_or_else(|| RtErr::key(key));
        }
        Err(RtErr::key(key))
    }
    fn set_item(&self, obj: &Value, key: &str, value: Value) -> R<()> {
        if Self::is_turn(obj) {
            self.turn.borrow_mut().insert(key.into(), value);
        }
        Ok(())
    }
    fn update(&self, obj: &Value, fields: Map<String, Value>) -> R<()> {
        if Self::is_turn(obj) {
            self.turn.borrow_mut().extend(fields);
        }
        Ok(())
    }
    fn pop(&self, _: &Value, _: &str) -> R<Value> {
        Ok(Value::Null)
    }
    fn values(&self, _: &Value) -> R<Vec<Value>> {
        Ok(vec![])
    }
    fn attr(&self, _: &Value, name: &str, default: Option<Value>, _: bool) -> R<Value> {
        Ok(match name {
            "CHAT_MODELS" => json!(["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding"]),
            "WINDOW_HEADER" => json!("x-earendel-window"),
            "ACTIVE" => obj_ref("active"),
            _ => default.unwrap_or(Value::Null),
        })
    }
    fn set_attr(&self, _: &Value, _: &str, _: Value) -> R<()> {
        Ok(())
    }
    fn has_attr(&self, _: &Value, _: &str) -> R<bool> {
        Ok(false)
    }
    fn callable(&self, _: &Value) -> R<bool> {
        Ok(false)
    }
    fn str(&self, v: &Value) -> R<String> {
        Ok(py::str_of(v))
    }
    fn same(&self, a: &Value, b: &Value) -> bool {
        a == b
    }
    fn global(&self, _: &str) -> Global {
        Global { value: Value::Null, native: true }
    }
    fn current_task(&self) -> Value {
        obj_ref("task")
    }
    fn create_task(&self, _: &Value, args: Vec<Value>, _: Map<String, Value>) -> R<Value> {
        use earendel_sandbox::workspace::{HostConfig, Workspace};
        if self.defer_worker { return Ok(obj_ref("queued-job")); }
        let body = &args[1];
        let root = std::path::Path::new(args[3].as_str().unwrap());
        let mut workspace = Workspace::new(root, &HostConfig { python: "/usr/bin/python3".into(), support_dir: None }).unwrap();
        let mut text = if root.join("main.py").exists() { workspace.read_file("main.py").unwrap() } else { String::new() };
        text.push_str(&format!("# {}\n", body["user_message"]["content"].as_str().unwrap()));
        workspace.write_file("main.py", &text).unwrap();
        let receipt = py::path_of(&args[4], "test").unwrap();
        let mut delivery: Value = serde_json::from_slice(&std::fs::read(&receipt).unwrap()).unwrap();
        delivery["state"] = json!("verified_build");
        delivery["file"] = json!({"id":"fixture-artifact"});
        delivery["sha256"] = json!(pycompat::text::sha256_hex(b"fixture"));
        private_write(&args[4], &delivery)?;
        let chat = body["chat_id"].as_str().unwrap();
        let id = body["id"].as_str().unwrap();
        self.chats.borrow_mut()[chat]["history"]["messages"][id]["content"] = json!("Delivered.");
        Ok(obj_ref("scripted-job"))
    }
    fn closure(&self, _: &str, _: Map<String, Value>, _: bool) -> R<Value> {
        unimplemented!()
    }
    fn new_dict(&self) -> R<Value> {
        unimplemented!()
    }
    fn on_done_finish_owned(&self, _: &Value, _: Vec<Value>) -> R<()> {
        Ok(())
    }
    fn wait_task(&self, _: &Value, _: f64) -> R<()> {
        unimplemented!()
    }
    fn sleep(&self, _: &Value) -> R<()> {
        Ok(())
    }
    fn acquire(&self, _: &Value) -> R<()> {
        Ok(())
    }
    fn release(&self, _: &Value) -> R<()> {
        Ok(())
    }
    fn environ(&self, name: &str) -> R<Option<String>> {
        Ok(self.projects.clone().filter(|_| name == "EARENDEL_PROJECTS_DIR"))
    }
    fn home(&self) -> R<String> {
        Ok("/nonexistent-home".into())
    }
    fn routes(&self) -> R<di::Routes> {
        Ok(self.routes.borrow().clone())
    }
    fn engine(&self) -> R<Value> {
        Ok(json!("tools"))
    }
    fn heavy_model(&self) -> R<Value> {
        Ok(json!("qwen3.6:35b-coding"))
    }
    fn heavy_inventory(&self) -> R<Value> {
        Ok(json!(self.installed_models))
    }
    fn job_class(&self, choice: &JobChoice) -> R<Value> {
        Ok(choice.to_value())
    }
    fn workspace(&self, root: &str) -> R<Value> {
        std::fs::create_dir_all(root).unwrap();
        Ok(json!(root))
    }
    fn sessions_stop_project(&self, _: &str) -> R<()> {
        Ok(())
    }
    fn sessions_migration_binding(&self, _: &Value, _: &Value) -> R<Value> {
        unimplemented!()
    }
    fn sessions_project(&self, _: &Value, _: &Value) -> R<Value> {
        unimplemented!()
    }
    fn rea_runner(&self) -> R<Value> {
        unimplemented!()
    }
    fn rea_aggregate_mode(&self) -> R<Value> {
        unimplemented!()
    }
    fn exchange(&self, _: &Value, method: &str, path: &str, _: &Value, body: Option<Vec<u8>>, _: Option<f64>, _: Option<f64>) -> R<(Value, Value)> {
        if self.projects.is_some() {
            let response = match (method, path) {
                ("POST", "/api/v1/chats/new") if self.defer_worker => {
                    let submitted: Value = serde_json::from_slice(body.as_ref().unwrap()).unwrap();
                    self.chats.replace(json!({"chat":submitted["chat"]}));
                    json!({"id":"chat"})
                }
                ("GET", "/api/tasks") => json!({"tasks":[]}),
                ("GET", "/api/v1/files/fixture-artifact/content") => return Ok((json!(200), py::bytes_value(b"fixture"))),
                ("GET", "/api/v1/auths/") => json!({"id":"fixture-user"}),
                _ => {
                    let chat = path.strip_prefix("/api/v1/chats/").unwrap();
                    if chat.ends_with("/event") && self.defer_worker {
                        self.events.borrow_mut().push(serde_json::from_slice(body.as_ref().unwrap()).unwrap());
                        json!({})
                    } else if chat.contains('/') { json!({}) }
                    else if method == "POST" {
                        let value: Value = serde_json::from_slice(body.as_ref().unwrap()).unwrap();
                        self.chats.borrow_mut()[chat] = value["chat"].clone();
                        json!({})
                    } else { json!({"chat":self.chats.borrow()[chat]}) }
                }
            };
            return Ok((json!(200), json!(response.to_string())));
        }
        assert_eq!((method, path), ("GET", "/api/v1/chats/c1"));
        let saved = json!({"id": "c1", "chat": {"history": {"currentId": "a1", "messages": {
            "u1": {"id": "u1", "parentId": null, "role": "user", "content": "Che differenza c'è tra TCP e UDP?"},
            "a1": {"id": "a1", "parentId": "u1", "role": "assistant", "content": "TCP garantisce l'ordine, UDP no."},
        }}}});
        Ok((json!(200), json!(saved.to_string())))
    }
}

const WINDOW: &str = "0123abcd-0123-4567-89ab-0123456789ab";

#[test]
fn admission_rejects_symbolic_links_at_project_and_record_boundaries() {
    let dir = scratch("admission-symlinks");
    let base = std::fs::canonicalize(&dir).unwrap();
    let owner_key = pycompat::text::sha256_hex(b"fixture-user");
    let record_key = format!("{}.json", pycompat::text::sha256_hex(b"message"));
    let owner = base.join("projects").join(&owner_key[..24]);
    let records = owner.join(".earendel-jobs");
    let target = base.join("target");
    std::fs::create_dir(&target).unwrap();
    for (link, error) in [
        (base.join("projects"), "unsafe_project_directory"),
        (owner.clone(), "unsafe_project_directory"),
        (records.clone(), "unsafe_job_directory"),
        (records.join(record_key), "unsafe_job_record"),
    ] {
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let projects = base.join("projects").to_str().unwrap().to_string();
        let env = ChatFollowupEnv { projects: Some(projects), ..Default::default() };
        let result = Rt::new(&env).admit(&obj_ref("loop"), &obj_ref("writer"), &json!({"model":"qwen3.6:35b-coding"}),
            &json!({}), &obj_ref("trace"), &json!({}), &json!({}), &json!(WINDOW), &json!("message"), &Value::Null, &obj_ref("turn"));
        assert_eq!(result.unwrap_err().message(), error);
        std::fs::remove_file(link).unwrap();
    }
    std::fs::remove_dir_all(base).unwrap();
}

/// Live final27d (request 62ec03fd, Claude Haiku): «Ok, …» after a plain answer opens like a
/// project continuation, so `dispatch` claimed the turn with the request's trace, found no project
/// on the branch and released it as ordinary chat; the release finished the trace (`terminal`
/// `partial` at 16.9 s, before `forward` at 17.2 s) and the real end of the turn was never written.
/// A turn given back to the chat never ends the request's trace.
#[test]
fn a_followup_given_back_to_the_chat_leaves_the_request_trace_open() {
    let env = ChatFollowupEnv::default();
    let body = json!({"id": "m1", "chat_id": "c1", "model": "cloud/anthropic/claude-haiku-5-5",
                      "user_message": {"id": "u2", "parentId": "a1", "content": "Ok, e per lo streaming video quale conviene?"},
                      "messages": [{"role": "user", "content": "Ok, e per lo streaming video quale conviene?"}]});
    let headers = json!({"authorization": "Bearer t", "x-earendel-window": WINDOW});
    let handled = Rt::new(&env).dispatch(&obj_ref("loop"), &obj_ref("writer"), &body, &headers, &obj_ref("trace")).map_err(|e| format!("{e:?}"));
    assert_eq!(handled, Ok(false), "ordinary chat");
    let finished = env.finished.borrow().clone();
    assert!(!finished.is_empty(), "the claim was released through the loop");
    assert!(finished.iter().all(Value::is_null), "the request's trace was finished by the released claim: {finished:?}");
}

/// A project request in a chat set to a cloud model (design docs/design/cloud-tools.md §4): without
/// the project's consent the job runs on Arc's model and the delivery's line says which folder would
/// have left the Mac and how to allow it; with consent, the engine is asked to hold the estimate, and
/// when it cannot (here: the live engine is closed to tests) the job still stays local and says why.
/// Decided once per turn: the validation build and the real job use the same model.
#[test]
fn a_cloud_chats_project_job_runs_locally_without_consent_and_says_why() {
    let project = std::env::temp_dir().join(format!("earendel-cloud-job-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&project);
    std::fs::create_dir_all(&project).unwrap();
    let root = project.to_string_lossy().to_string();
    let body = json!({"model": "qwen3.6:35b-coding", crate::cloud_projects::JOB_KEY: "cloud/anthropic/claude-haiku-5-5"});
    let fresh = || ChatFollowupEnv::default();

    let env = fresh();
    let model = Rt::new(&env).cloud_job_model(&obj_ref("turn"), &body, &root).unwrap();
    assert_eq!(model, "qwen3.6:35b-coding");
    let note = env.turn.borrow()["developer_cloud_note"].as_str().unwrap().to_string();
    assert!(note.contains("rimasto sul Mac") && note.contains("Consenti il cloud") && note.contains("claude-haiku-5-5"), "{note}");
    // The real job asks again: the same answer, decided once.
    env.turn.borrow_mut().insert("developer_cloud_note".into(), json!("kept"));
    assert_eq!(Rt::new(&env).cloud_job_model(&obj_ref("turn"), &body, &root).unwrap(), "qwen3.6:35b-coding");
    assert_eq!(env.turn.borrow()["developer_cloud_note"], "kept");

    crate::cloud_projects::set_consent(&project, true, 1).unwrap();
    let env = fresh();
    let model = Rt::new(&env).cloud_job_model(&obj_ref("turn"), &body, &root).unwrap();
    assert_eq!(model, "qwen3.6:35b-coding", "the engine could not hold the estimate");
    let note = env.turn.borrow()["developer_cloud_note"].as_str().unwrap().to_string();
    assert!(note.contains("rimasto sul Mac") && !note.contains("Consenti"), "{note}");

    let env = fresh();
    let local = json!({"model": "qwen3.6:35b-coding"});
    assert_eq!(Rt::new(&env).cloud_job_model(&obj_ref("turn"), &local, &root).unwrap(), "qwen3.6:35b-coding");
    assert_eq!(env.turn.borrow()["developer_cloud_note"], "", "a local chat's job says nothing");
    let _ = std::fs::remove_dir_all(&project);
}

#[test]
fn queued_cloud_project_persists_selection_during_authorized_admission() {
    for (new_chat, message, installed_models, local_identity) in [
        (false, "queued-existing-chat", vec!["qwen3.6:35b-coding"], "qwen3.6:35b-coding"),
        (true, "queued-new-chat", vec!["qwen3.6:35b-coding"], "qwen3.6:35b-coding"),
        (true, "queued-no-heavy", vec![], "qwen3.5:9b"),
    ] {
        let dir = std::fs::canonicalize(scratch("queued-cloud-identity")).unwrap().to_string_lossy().into_owned();
        let env = ChatFollowupEnv { installed_models, projects: Some(dir.clone()), defer_worker: true, strict_cloud_fixture: true, ..Default::default() };
        let cloud = "cloud/chatgpt/gpt-6.2-sol";

        let brief = "Create a Python app for inventory";
        if !new_chat { env.chats.replace(json!({"chat":{"models":[cloud],"history":{"messages":{}}}})); }
        let body = cloud_admission::routed_body(brief, if new_chat { "" } else { "chat" }, message);
        let headers = json!({"authorization":"Bearer t","x-earendel-window":WINDOW});
        let owner = std::path::Path::new(&dir).join(crate::cloud_gate::account_key("fixture-user"));
        std::fs::create_dir_all(&owner).unwrap();
        let token = crate::cloud_projects::turn::issue(&crate::cloud_gate::account_key("fixture-user"), message, &owner.join("progetto-b0123456789a"), cloud, crate::cloud_projects::turn::Scope::New, false, brief).unwrap();
        let mut headers = headers;
        headers["x-earendel-project-grant"] = json!(token);
        headers["x-earendel-expected-cloud-model"] = json!(cloud);
        let rt = Rt::new(&env);
        assert!(rt.dispatch(&obj_ref("loop"), &obj_ref("writer"), &body, &headers, &obj_ref("trace")).unwrap());
        let saved: Value = serde_json::from_slice(&serde_json::to_vec(&*env.chats.borrow()).unwrap()).unwrap();
        assert_eq!(saved["chat"]["models"], json!([cloud]));
        let pending = &saved["chat"]["history"]["messages"][message];
        assert_eq!(pending["done"], false);
        assert_eq!(pending["model"], cloud);
        assert_eq!(env.turn.borrow()["developer_job_model"], cloud);
        let status = pending["content"].as_str().unwrap();
        assert!(status.contains("gpt-6.2-sol"), "{status}");
        let records = std::path::Path::new(&dir).join(&pycompat::text::sha256_hex(b"fixture-user")[..24]).join(".earendel-jobs");
        let file = records.join(format!("{}.json", pycompat::text::sha256_hex(message.as_bytes())));
        let receipt: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(receipt["identity"]["model"], local_identity);
        assert_eq!(receipt["assistant_message_id"], message);
        assert_eq!(receipt["answer_model"], cloud);
        assert_eq!(receipt["requested_model"], cloud);
        assert_eq!(receipt["placeholder"], status);
        rt.post_live(&obj_ref("loop"), &obj_ref("turn"), &json!("In coda: posizione 1")).unwrap();
        let events = env.events.borrow();
        let progress = events.iter().find(|e| e["type"] == "chat:completion").unwrap();
        assert_eq!(progress["data"]["done"], false);
        let shown = progress["data"]["content"].as_str().unwrap();
        assert!(shown.contains("posizione 1") && shown.contains("gpt-6.2-sol"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_cloud_projects_receipt_remembers_the_engine_reported_actor_after_a_fallback() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mock = std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&client);
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        assert!(first.starts_with("GET /earendel/reasoning/applied?turn=reply "));
        for line in reader.lines() { if line.unwrap().is_empty() { break } }
        let body = json!({"turns":{"reply":{"id":"qwen3.5:9b","model":"Local fixture model","slot":"Arc Light"}}}).to_string();
        write!(client,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
    });
    let env = ChatFollowupEnv::default();
    let cloud = "cloud/chatgpt/gpt-6.2-sol";
    let receipt = json!({"assistant_message_id":"reply","requested_model":cloud,"answer_model":cloud});
    env.turn.borrow_mut().insert("developer_receipt".into(), receipt);
    Rt::new(&env).keep_applied_project_model(&obj_ref("turn"), Some(port)).unwrap();
    mock.join().unwrap();
    let turn = env.turn.borrow();
    assert_eq!(turn["developer_receipt"]["applied_model"],"qwen3.5:9b");
    assert_eq!(turn["developer_receipt"]["requested_model"],cloud);
    assert!(turn["developer_cloud_note"].as_str().unwrap().contains("Local fixture model"));
}

#[test]
fn cloud_project_response_uses_the_admitted_actor_while_request_identity_stays_local() {
    let path = scratch("cloud-job-answer");
    let project = std::path::Path::new(&path);
    let cloud = "cloud/chatgpt/gpt-6.2-sol";
    let local = "qwen3.6:35b-coding";
    let body = json!({"model":local, crate::cloud_projects::JOB_KEY:cloud});
    crate::cloud_projects::set_consent(project, true, 1).unwrap();
    for allowed in [true, false] {
        let decision = crate::cloud_projects::decide(project, Some(cloud), local, 11, &|request| {
            assert_eq!(request["model"], cloud);
            if allowed { Ok(json!({"plan":true,"id":"test"})) } else { Err("budget".into()) }
        });
        let env = ChatFollowupEnv::default();
        env.turn.borrow_mut().insert("developer_job_model".into(), json!(decision.model));
        let rt = Rt::new(&env);
        let turn = obj_ref("turn");
        assert_eq!(rt.cloud_job_model(&turn, &body, &path).unwrap(), if allowed {cloud} else {local});
        assert_eq!(rt.answering_model(&turn, &body).unwrap(), if allowed {cloud} else {local});
        assert_eq!(body["model"], local);
    }
    std::fs::remove_dir_all(project).unwrap();
}

/// Live final27t, 2026-11-03: a read-only question ended with «Allego un archivio incompleto…». A
/// run-only job answers in the chat: the headline and Arc's report, or why it could not, never an archive.
#[test]
fn a_run_only_job_answers_without_an_archive() {
    let acceptance = json!({"state": "run_only", "reason": "run_only", "changed": false});
    let text = super::run_only_text(&acceptance, &json!("La media si calcola in main.py, righe 12-14."));
    assert!(text.starts_with("Solo esecuzione") && text.contains("main.py, righe 12-14"), "{text}");
    assert!(!text.contains("Scarica") && !text.contains("archivio"), "{text}");
    for reason in ["local_model_failed", "developer_deadline", "internal_error"] {
        let text = super::run_only_failure_text(reason);
        assert!(text.contains("Non ho cambiato nessun file"), "{text}");
        assert!(!text.contains("archivio") && !text.contains("build e test"), "{text}");
    }
    assert!(super::run_only_failure_text("local_model_failed").contains("modello"));
}


#[test]
fn project_publication_reports_only_observed_acceptance_as_verified() {
    let observed = json!({"state":"observed_pass","checks":2,"ran":2});
    for (acceptance, concerns, expected) in [
        // No verdict since 2026-11-25: every delivery is «delivered».
        (json!({"state":"reserved","checks":2,"ran":0}), Value::Null, ("delivered", "completed")),
        (Value::Null, Value::Null, ("delivered", "completed")),
        (observed.clone(), json!("Incorrect total"), ("delivered", "completed")),
        (observed, Value::Null, ("delivered", "completed")),
        (json!({"state":"facts","facts":[]}), Value::Null, ("delivered", "completed")),
    ] {
        let result = json!({"ok":true,"acceptance":acceptance,"review_concerns":concerns});
        assert_eq!(super::owned::publication_outcomes(&result), expected, "{result}");
    }
}

#[test]
fn project_publication_replay_preserves_the_saved_verdict() {
    for receipt in [
        json!({"state":"verified_build","labelled_verified":false,"acceptance":{"state":"reserved","checks":2,"ran":0}}),
        json!({"state":"verified_build"}),
    ] {
        assert!(super::owned::replay_headline(&receipt).contains(tr("Con riserve")), "{receipt}");
    }
    assert_eq!(super::owned::replay_headline(&json!({"state":"verified_analysis"})),
               tr("Analisi statica già verificata. Usa Scarica per salvare il rapporto."));
    assert_eq!(super::owned::replay_headline(&json!({"state":"verified_build","labelled_verified":true})),
               tr("Progetto già verificato. Usa Scarica per salvarlo."));
}

/// Build 22: a job that only wrote a new index.html (+145 −0) read «Ha modificato 1 file». A file the
/// journal marks as added is created, not modified; a file that existed is modified.
#[test]
fn the_summary_says_created_for_a_new_file_and_modified_for_one_that_existed() {
    let mut state = live::LiveState::new();
    let call = |tool: &str, path: &str, id: &str| json!({"name": tool, "arguments": {"path": path}, "output": "", "tool": tool, "ok": true, "seconds": 0.1, "call_id": id});
    state.take(&json!("call"), &call("write_file", "index.html", "c1")).unwrap();
    state.take(&json!("diff"), &json!({"call_id": "c1", "files": [{"path": "index.html", "op": "added", "plus": 145, "minus": 0, "diff": "+<html>"}]})).unwrap();
    assert_eq!(state.summary_line(false), "Crea 1 file");
    assert!(state.summary_line(true).starts_with("Ha creato 1 file · "), "{}", state.summary_line(true));
    state.take(&json!("call"), &call("apply_edit", "main.py", "c2")).unwrap();
    state.take(&json!("diff"), &json!({"call_id": "c2", "files": [{"path": "main.py", "op": "modified", "plus": 2, "minus": 1, "diff": "-a\n+b"}]})).unwrap();
    assert!(state.summary_line(true).starts_with("Ha creato 1 file, ha modificato 1 file · "), "{}", state.summary_line(true));
    // The job's whole diff at the end can say it too.
    let mut late = live::LiveState::new();
    late.take(&json!("call"), &call("write_file", "app/main.rs", "c3")).unwrap();
    late.take(&json!("changes"), &json!({"files": [{"path": "app/main.rs", "op": "added", "plus": 40, "minus": 0, "diff": "+fn main() {}"}]})).unwrap();
    assert_eq!(late.summary_line(false), "Crea 1 file");
}

/// Build 23: a new chat got «Una richiesta è già in corso» while a stopped job still ran in another
/// chat. The 409 says the job is in another chat; within the same chat the sentence stays.
#[test]
fn a_job_running_in_another_chat_is_named_in_the_busy_answer() {
    use super::owned::{busy_detail, BUSY_OTHER_CHAT};
    assert_eq!(busy_detail(&json!("chat-b"), &json!("chat-a")), BUSY_OTHER_CHAT);
    assert!(busy_detail(&json!("chat-a"), &json!("chat-a")).starts_with("Una richiesta è già in corso"));
    assert!(busy_detail(&json!(""), &json!("chat-a")).starts_with("Una richiesta è già in corso"), "no chat named: as before");
}

/// final2 (2026-11-25): a job the person stopped was neither built nor checked. The Stop's message says
/// what ran on the files written so far, with exit codes and excerpts, and no verdict.
#[test]
fn a_stop_says_what_ran_on_the_files_written_so_far() {
    use super::owned::stop_facts_text;
    let facts = json!({"state": "facts", "stopped": true, "written": true, "facts": [
        {"what": "rust_build main.rs", "by": "host", "ok": false, "exit_code": 1, "excerpt": "error[E0425]: cannot find value `x`"},
        {"what": "python3 main.py", "by": "model", "ok": true, "exit_code": 0, "excerpt": "42"}]});
    let text = stop_facts_text(Some(&facts));
    assert!(text.starts_with("Sui file scritti finora ho eseguito:"), "{text}");
    assert!(text.contains("non compila: «error[E0425]"), "{text}");
    assert!(text.contains("`python3 main.py`: uscita 0"), "{text}");
    for word in ["verificat", "riserve", "corretto"] {
        assert!(!text.contains(word), "facts only: {text}");
    }
    assert!(stop_facts_text(Some(&json!({"written": false, "facts": []}))).contains("nessun file"));
    assert!(stop_facts_text(Some(&json!({"written": true, "facts": []}))).contains("niente da compilare"));
    assert!(stop_facts_text(None).contains("non sono finiti in tempo"));
    let noted = stop_facts_text(Some(&json!({"written": true, "facts": [], "notes": ["mi hai scritto «rosso» quando avevo già finito"]})));
    assert!(noted.contains("Da guardare quando lo provi:\n- mi hai scritto «rosso»"), "{noted}");
}

#[test]
fn stop_chat_shows_recorded_runs_without_new_files_and_keeps_unread_notes() {
    let facts = json!({"run_only":true,"written":false,"facts":[
        {"what":"check ledger","ok":false,"by":"model","exit_code":2,"excerpt":"invalid row in /private/tmp/customer/ledger.csv"}],
        "notes":["Use the April totals"]});
    let text = owned::stop_facts_text(Some(&facts));
    assert!(text.contains("Prima dello Stop ho eseguito") && text.contains("uscita 2"), "{text}");
    assert!(text.contains("invalid row") && !text.contains("ledger.csv"), "{text}");
    assert!(text.contains("Use the April totals"), "{text}");
    let empty = owned::stop_facts_text(Some(&json!({"written":false,"facts":[],"notes":["Use April"]})));
    assert!(empty.contains("nessun file") && empty.contains("Use April"), "{empty}");
}

/// collaudo-unica, 2026-11-25: the job ran `python3 main.py` with build/venv first on its PATH; the
/// same words in a plain Terminal found no pandas (ModuleNotFoundError). The command shown to the
/// person must run from the project folder with a minimal PATH, and say where the libraries are.
#[test]
fn test_the_shown_command_uses_the_project_venv_and_node_modules() {
    let dir = std::env::temp_dir().join(format!("earendel consegna (prova)-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let made = std::process::Command::new("python3").args(["-m", "venv", "--without-pip", "build/venv"]).current_dir(&dir).status().unwrap();
    assert!(made.success());
    let site = std::process::Command::new("build/venv/bin/python3").args(["-c", "import sysconfig; print(sysconfig.get_paths()['purelib'])"]).current_dir(&dir).output().unwrap();
    let site = String::from_utf8(site.stdout).unwrap();
    std::fs::write(std::path::Path::new(site.trim()).join("fakelib_consegna.py"), "VALUE = 42\n").unwrap();
    std::fs::write(dir.join("main.py"), "import fakelib_consegna\nprint(fakelib_consegna.VALUE)\n").unwrap();
    std::fs::create_dir_all(dir.join("build/node_modules/fakemod")).unwrap();
    std::fs::write(dir.join("build/node_modules/fakemod/index.js"), "module.exports = 7;\n").unwrap();
    std::fs::write(dir.join("main.js"), "console.log(require('fakemod'));\n").unwrap();
    let project = super::shell_path(&dir.to_string_lossy(), "/nonexistent-home");
    let run_block = |text: &str| -> String {
        let block = text.split("```\n").nth(1).unwrap().split("\n```").next().unwrap().to_string();
        let out = std::process::Command::new("/bin/sh").args(["-c", &block]).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent-home").output().unwrap();
        format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
    };
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &json!({"command": "python3 main.py", "output": "42"}), Some(&project), &Value::Null).unwrap();
    assert!(text.contains("build/venv/bin/python3 main.py") && text.contains("build/venv"), "{text}");
    assert_eq!(run_block(&text).trim(), "42", "{text}");
    // Live test 2026-11-29 (J4): the line of what the run printed named `python3 main.py`, the command that
    // fails outside the project's environment; it names the one that runs.
    assert!(text.contains("`build/venv/bin/python3 main.py`") && !text.contains("`python3 main.py`"), "{text}");
    if std::path::Path::new("/opt/homebrew/bin/node").exists() {
        let text = delivery_text(&json!({"runtime": "node"}), &json!("x"), &Value::Null, None, &json!({"command": "node main.js", "output": "7"}), Some(&project), &Value::Null).unwrap();
        assert!(text.contains("NODE_PATH=build/node_modules"), "{text}");
        let block = text.split("```\n").nth(1).unwrap().split("\n```").next().unwrap().replace("NODE_PATH=build/node_modules node", "NODE_PATH=build/node_modules /opt/homebrew/bin/node");
        let out = std::process::Command::new("/bin/sh").args(["-c", &block]).env_clear().env("PATH", "/usr/bin:/bin").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "7", "{text} {out:?}");
    }
    // A project under the home folder is shown as `~/…` with escapes; the folder checked is the real one.
    let home = dir.parent().unwrap().to_string_lossy().into_owned();
    let shown = super::shell_path(&dir.to_string_lossy(), &home);
    assert!(shown.starts_with("~/") && shown.contains("\\ "), "{shown}");
    assert_eq!(super::local_dir(&shown, &home), dir);
    assert_eq!(super::person_command("python3 main.py", &super::local_dir(&shown, &home)).0, "build/venv/bin/python3 main.py");
    // Without a venv the command is the recorded one.
    let bare = std::env::temp_dir().join(format!("earendel-consegna-bare-{}", std::process::id()));
    std::fs::create_dir_all(&bare).unwrap();
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &json!({"command": "python3 main.py", "output": "1"}), Some(&bare.to_string_lossy()), &Value::Null).unwrap();
    assert!(text.contains("\npython3 main.py\n") && !text.contains("build/venv"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&bare);
}

/// collaudo-f72833bb, 2026-11-26: the delivery told the person to run «python3 main.py» in a
/// project whose files were data_generator.py and analyzer.py. The brief's default command is shown
/// only when the project has that file.
#[test]
fn the_default_command_is_shown_only_when_its_file_is_there() {
    let dir = std::env::temp_dir().join(format!("earendel-entry-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("analyzer.py"), "print(1)\n").unwrap();
    let shown = dir.to_string_lossy().to_string();
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &Value::Null, Some(&shown), &Value::Null).unwrap();
    assert!(!text.contains("main.py"), "{text}");
    // No command, so no lone `cd` either (live 2026-11-30, re-check 4).
    assert!(!text.contains(&format!("cd {shown}")), "{text}");
    std::fs::write(dir.join("main.py"), "print(1)\n").unwrap();
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &Value::Null, Some(&shown), &Value::Null).unwrap();
    assert!(text.contains("python3 main.py"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// collaudo-f72833bb e2, 2026-11-26: the job's only clean run of the project was the chain
/// «mkdir -p build/run && cd build/run && python3 ../../data_generator.py && python3 ../../analyzer.py»
/// (journal seq 38). The delivery showed no command at all, and nothing said the files were in
/// build/run. The person gets that run, rewritten for a plain Terminal, and it works there.
#[test]
fn a_chained_run_of_the_project_is_shown_as_the_person_types_it_and_says_where_the_files_are() {
    let dir = std::env::temp_dir().join(format!("earendel-chain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("build/venv/bin")).unwrap();
    std::os::unix::fs::symlink("/usr/bin/python3", dir.join("build/venv/bin/python3")).unwrap();
    std::fs::write(dir.join("data_generator.py"), "open('visits.csv', 'w').write('a,1\\n')\n").unwrap();
    std::fs::write(dir.join("analyzer.py"), "print(open('visits.csv').read().strip())\nopen('totals.csv', 'w').write('a,1\\n')\n").unwrap();
    let command = |line: &str, exit: i64, out: &str| json!({"phase": "command", "command": line, "ok": exit == 0, "exit_code": exit, "stdout_head": out, "with_stdin": false});
    let rows = vec![
        command("build/venv/bin/python data_generator.py && build/venv/bin/python analyzer.py", 1, ""),
        command("mkdir -p build/run && cd build/run && python3 ../../data_generator.py && python3 ../../analyzer.py", 0, "a,1"),
        command("build/venv/bin/python build/run/analyzer.py --input build/run/gym_visits.csv", 2, ""),
        command("mkdir -p build/run && cd build/run && python3 ../../data_generator.py && python3 ../../analyzer.py && ls -l", 0, "a,1\ntotal 8"),
        command("build/venv/bin/python -c \"import pandas\"", 0, "x"),
        command("python3 test_analyzer.py", 0, "ok"),
    ];
    let root = dir.clone();
    let exists = |p: &str| root.join(p).exists();
    assert!(earendel_job::developer_tools::example_from_where(&Value::Array(rows.clone()), &exists).is_none());
    let example = super::chained_example(&rows, &exists).expect("the clean chain is the example");
    assert_eq!(example["command"], "mkdir -p build/run && cd build/run && python3 ../../data_generator.py && python3 ../../analyzer.py");
    assert_eq!(example["folder"], "build/run");
    let shown = dir.to_string_lossy().to_string();
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &example, Some(&shown), &Value::Null).unwrap();
    assert!(text.contains("mkdir -p build/run && cd build/run && ../../build/venv/bin/python3 ../../data_generator.py && ../../build/venv/bin/python3 ../../analyzer.py"), "{text}");
    assert!(text.contains("build/run") && text.contains("ha stampato `a,1`"), "{text}");
    assert!(text.contains("Il comando lavora nella cartella build/run del progetto"), "{text}");
    // Typed in a plain shell, as the person would: the files appear where the text says.
    let block = text.split("```\n").nth(1).unwrap().split("\n```").next().unwrap().to_string();
    let out = std::process::Command::new("/bin/sh").args(["-c", &block]).env_clear().env("PATH", "/usr/bin:/bin").output().unwrap();
    assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "a,1", "{text} {out:?}");
    assert!(dir.join("build/run/totals.csv").is_file());
    // The English app says the same.
    let english = earendel_i18n::FORCED.with(|f| f.replace(Some(true)));
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &example, Some(&shown), &Value::Null).unwrap();
    earendel_i18n::FORCED.with(|f| f.set(english));
    assert!(text.contains("The command works in the project's build/run folder"), "{text}");
    // A chain that names a script the project no longer has, or runs something else, is not shown.
    assert!(super::chained_example(&[command("cd build && python3 ../gone.py", 0, "x")], &exists).is_none());
    assert!(super::chained_example(&[command("cd build/run && rm -rf ../..", 0, "")], &exists).is_none());
    assert!(super::chained_example(&[command("cd ../.. && python3 analyzer.py", 0, "")], &exists).is_none());
    // collaudo-unica 2026-11-25: a run naming an input file the job deleted is not shown, chained or not.
    assert!(super::chained_example(&[command("./build/app --top 3 sample.txt", 0, "x")], &exists).is_none());
    assert!(super::chained_example(&[command("python3 analyzer.py sample.txt", 0, "")], &exists).is_none());
    assert!(super::chained_example(&[command("cd build && python3 ../analyzer.py ../sample.txt", 0, "")], &exists).is_none());
    assert!(super::chained_example(&[command("python3 analyzer.py --top 3", 0, "")], &exists).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// rc.18 walk (2026-12-10, eb7442658, Orione chat 2): a change job's only run of the program was
/// «python3 orione.py; echo ---; python3 orione.py --en» (exit 0, both modes printed), and its card showed no
/// command at all, where chat 1's showed `python3 orione.py` and its two lines. A part that only prints a
/// literal (`echo ---`, `echo`, `printf '\n'`) separates runs: the first run is shown with what it printed
/// before the separator. Without a separator the output cannot be told apart, and nothing is shown.
#[test]
fn a_run_separated_by_a_printed_literal_is_shown_with_its_own_output() {
    let command = |line: &str, out: &str| json!({"phase": "command", "command": line, "ok": true, "exit_code": 0, "stdout_head": out, "with_stdin": false, "backend": "open"});
    let exists = |p: &str| p == "orione.py";
    let both = "Oggi è 10/12/2026\nMancano 15 giorni a Natale.\n---\nToday is 10/12/2026\nThere are 15 days left until Christmas.\n";
    let italian = "Oggi è 10/12/2026\nMancano 15 giorni a Natale.";
    for line in [
        "python3 orione.py; echo ---; python3 orione.py --en",
        "python3 orione.py && echo --- && python3 orione.py --en",
        "python3 orione.py; echo '---'; python3 orione.py --en",
    ] {
        let rows = vec![command(line, both)];
        let example = super::delivery_run(&rows, &exists);
        assert_eq!(example["command"], "python3 orione.py", "{line}");
        assert_eq!(example["output"], "Oggi è 10/12/2026", "{line}");
        assert_eq!(super::printed_whole(&rows, &example).as_deref(), Some(italian), "{line}");
    }
    // A blank line printed by `echo` or `printf '\n'` separates as well.
    for line in ["python3 orione.py; echo; python3 orione.py --en", "python3 orione.py; printf '\\n'; python3 orione.py --en"] {
        let rows = vec![command(line, &both.replace("---\n", "\n"))];
        let example = super::delivery_run(&rows, &exists);
        assert_eq!(example["command"], "python3 orione.py", "{line}");
        assert_eq!(super::printed_whole(&rows, &example).as_deref(), Some(italian), "{line}");
    }
    // Never shown: two runs with nothing between them, a status that is not a literal, a loop, a first part
    // that is not the project's program, and a first run that printed nothing before the separator.
    for (line, out) in [
        ("python3 orione.py; python3 orione.py --en", both),
        ("python3 orione.py; echo \"exit=$?\"", "Oggi è 10/12/2026\nexit=0\n"),
        ("for a in '' --en; do python3 orione.py $a; echo ---; done", both),
        ("ls; echo ---; python3 orione.py", "orione.py\n---\nOggi è 10/12/2026\n"),
        ("python3 gone.py; echo ---; python3 orione.py", "---\nOggi è 10/12/2026\n"),
        ("python3 orione.py; echo ---; python3 orione.py --en", "---\nToday is 10/12/2026\n"),
    ] {
        let example = super::chained_example(&[command(line, out)], &exists);
        assert!(example.is_none(), "{line}: {example:?}");
    }
    // A `;` inside quotes separates nothing: the check snippet after the run is dropped as before.
    let snippet = command("python3 orione.py && python3 -c \"import orione; print(orione.__name__)\"", "Oggi è 10/12/2026\norione\n");
    let example = super::chained_example(&[snippet], &exists).expect("the run before the snippet");
    assert_eq!((example["command"].as_str(), example.get("output_whole")), (Some("python3 orione.py"), None));
}

/// collaudo 2026-11-26 (e1, e3, n1: «it stopped on an error (turn_limit)»; e5: «I could not answer: the
/// job stopped on an error»): every way a job can end without a delivery says, in words a person
/// reads, what happened and what to do next, in Italian and in English. The reasons are the ones the
/// code produces: `stop_result` in tool_loop.rs (turn_limit, no_tool_calls, an engine refusal repeated
/// three times), `run_tool_loop`'s caught errors (developer_deadline, local_model_*, internal_error, any
/// ValueError message such as host_support_changed), the plan engine's correction_limit.
#[test]
fn every_way_a_job_stops_is_said_plainly_with_a_next_step_in_both_languages() {
    let reasons = [
        "turn_limit", "no_tool_calls", "correction_limit", "developer_deadline", "local_model_timeout", "project_context_too_large",
        "local_model_failed", "local_model_unreachable", "local_model_incomplete", "local_model_truncated", "local_model_invalid",
        "model_output_too_large", "internal_error", "host_support_changed", "unfinished_verification_no_progress", "developer_failed",
    ];
    let loading = json!({"metrics": {"upstream_status": 503}});
    let code = pycompat::pyre!(r"\b[a-z0-9]+_[a-z0-9_]+\b");
    let next_it = ["Scrivimi", "scrivimi", "Riprova", "riprova", "Chiedimi", "chiedimi", "Prova ", "Riavvia", "Installalo", "Allegalo", "Scegli"];
    let next_en = ["Tell me", "tell me", "Try again", "try again", "Ask me", "ask me", "Try ", "Restart", "Install it", "Attach it", "Choose"];
    for english in [false, true] {
        let before = earendel_i18n::FORCED.with(|f| f.replace(Some(english)));
        let next = if english { &next_en } else { &next_it };
        for reason in reasons {
            for result in [json!({}), loading.clone()] {
                let failed = failure_text(reason, &result, &[]).unwrap();
                for text in [incomplete_text(&failed), super::nothing_kept_text(&failed, reason, &result), super::run_only_failure_text(reason)] {
                    assert!(!code.is_search(&text), "{reason}: internal word in «{text}»");
                    assert!(next.iter().any(|n| text.contains(n)), "{reason}: no next step in «{text}»");
                    if english {
                        assert!(!["Il lavoro", "Non ho", "progetto", "modello"].iter().any(|w| text.contains(w)), "{reason}: Italian in «{text}»");
                    }
                }
            }
        }
        // A model still loading is told apart from a model that broke.
        assert_ne!(failure_text("local_model_failed", &loading, &[]).unwrap(), failure_text("local_model_failed", &json!({}), &[]).unwrap());
        earendel_i18n::FORCED.with(|f| f.set(before));
    }
    assert!(failure_text("turn_limit", &json!({}), &[]).unwrap().contains("tutti i passi"));
    // An error raised in the host itself (owned.rs `Err(Exc)`): by its message, never one sentence for all.
    let raised = ["project_prerequisite_missing", "project_confinement_unavailable", "attachment_unreadable", "copied_data_selection_required",
                  "artifact_publication_failed", "source_finalization_timeout", "developer_deadline", "unsafe_job_record", "KeyError"];
    for english in [false, true] {
        let before = earendel_i18n::FORCED.with(|f| f.replace(Some(english)));
        let next = if english { &next_en } else { &next_it };
        for reason in raised {
            let text = super::broken_job_text(reason, "");
            assert!(!code.is_search(&text) && next.iter().any(|n| text.contains(n)), "{reason}: «{text}»");
            if english {
                assert!(!["Il lavoro", "Non ho", "progetto", "modello"].iter().any(|w| text.contains(w)), "{reason}: Italian in «{text}»");
            }
        }
        earendel_i18n::FORCED.with(|f| f.set(before));
    }
    assert!(!super::broken_job_text("project_prerequisite_missing", "").contains("errore interno"));
}

/// A regenerated answer that cannot be given again said «Invia un nuovo turno esplicito» and
/// «L’artefatto precedente non è più verificabile»: words of the code, not of a person, and no step.
#[test]
fn a_replay_that_cannot_be_given_says_what_to_do_in_plain_words() {
    for english in [false, true] {
        let before = earendel_i18n::FORCED.with(|f| f.replace(Some(english)));
        for kind in ["changed", "file_gone", "stopped"] {
            let text = super::owned::replay_refusal(kind);
            for word in ["turno", "turn", "verificabil", "verified", "artefatt", "artifact", "incomplet"] {
                assert!(!text.contains(word), "{kind}: «{word}» in «{text}»");
            }
            assert!(text.contains(if english { "new message" } else { "nuovo messaggio" }), "{kind}: no next step in «{text}»");
        }
        earendel_i18n::FORCED.with(|f| f.set(before));
    }
}

/// A Stop whose closing the chat did not confirm said «la chiusura del lavoro nell’interfaccia non è
/// confermata»: the host's words, with nothing to do. The person reads what to do.
#[test]
fn a_stop_the_chat_did_not_confirm_says_what_to_do() {
    for (english, step) in [(false, "riaprila"), (true, "open it again")] {
        let before = earendel_i18n::FORCED.with(|f| f.replace(Some(english)));
        let text = tr(super::CANCELLED_HOLD);
        earendel_i18n::FORCED.with(|f| f.set(before));
        assert!(text.contains(step) && !text.contains("interfac"), "{text}");
    }
}

/// Job e2 (collaudo-f72833bb, 2026-11-26): the results were in build/run/ and the delivery did not
/// say so. After the command the person reads which files are under build/, with their path; never the
/// libraries (build/venv, build/node_modules) or caches, at most eight.
#[test]
fn the_files_a_run_left_under_build_are_named_after_the_command() {
    let dir = std::env::temp_dir().join(format!("earendel-outputs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for path in ["build/venv/bin/python3", "build/node_modules/x/index.js", "build/__pycache__/a.pyc", "build/.hidden", "build/run/totals.csv", "build/run/chart.png", "main.py"] {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "x").unwrap();
    }
    let shown = dir.to_string_lossy().to_string();
    let example = json!({"command": "python3 main.py", "output": "ok"});
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &example, Some(&shown), &Value::Null).unwrap();
    assert!(text.contains("build/run/chart.png, build/run/totals.csv"), "{text}");
    let listed = text.lines().find(|l| l.starts_with("I file in build/:")).expect("the line");
    assert_eq!(listed, "I file in build/: build/run/chart.png, build/run/totals.csv.", "{text}");
    let english = earendel_i18n::FORCED.with(|f| f.replace(Some(true)));
    let text_en = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &example, Some(&shown), &Value::Null).unwrap();
    earendel_i18n::FORCED.with(|f| f.set(english));
    assert!(text_en.contains("The files under build/:") && text_en.contains("build/run/totals.csv"), "{text_en}");
    for i in 0..10 {
        std::fs::write(dir.join(format!("build/run/out{i}.txt")), "x").unwrap();
    }
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &example, Some(&shown), &Value::Null).unwrap();
    assert!(text.contains("e altri 4"), "eight named, the rest counted: {text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// First install, 2026-11-26: a Mac with no Node, no Rust or no Apple command line tools. The
/// person reads which tool is missing and how to get it, not a list of every tool of every language.
#[test]
fn a_missing_tool_is_named_with_the_way_to_get_it() {
    let node = super::broken_job_text("project_prerequisite_missing: node", "");
    assert!(node.contains("Node.js") && node.contains("nodejs.org") && !node.contains("rustc"), "{node}");
    let rust = super::broken_job_text("project_prerequisite_missing: rustc, clang", "");
    assert!(rust.contains("rustup.rs") && rust.contains("xcode-select --install") && !rust.contains("Node"), "{rust}");
    let english = earendel_i18n::in_english(|| super::broken_job_text("project_prerequisite_missing: node", ""));
    assert!(english.starts_with("The job did not start. Node.js is not installed on this Mac: install it from nodejs.org"), "{english}");
    assert!(super::broken_job_text("project_prerequisite_missing", "").contains("manca lo strumento"), "the plain reason keeps its text");
}

/// The owned job's admission check (owned.rs, the chat path): a runtime whose required tool the
/// workspace did not find raises `project_prerequisite_missing: <tools>`, the form the chat text
/// names the tool from (job_runner.rs raises the same). Every missing tool is named, in order.
#[test]
fn the_owned_admission_names_the_missing_tools() {
    let env = ScriptedEnv { expire_below: 0.0, sets: Default::default() };
    let rt = Rt::new(&env);
    let message = |runtime: &str, tools: Value| rt.check_prerequisites(&json!(runtime), &tools).map_err(|e| (e.is("ValueError"), e.message()));
    assert_eq!(message("node", json!({"python": "/usr/bin/python3", "node": null})), Err((true, "project_prerequisite_missing: node".to_string())));
    assert_eq!(message("rust", json!({"rustc": false, "clang": null})), Err((true, "project_prerequisite_missing: rustc, clang".to_string())));
    assert_eq!(message("rust", json!({"rustc": "/x/rustc", "clang": null})), Err((true, "project_prerequisite_missing: clang".to_string())));
    assert_eq!(message("node", json!({"node": "/pack/node/bin/node"})), Ok(()));
    assert_eq!(message("shell", json!({})), Ok(()));
    assert!(rt.check_prerequisites(&json!("cobol"), &json!({})).is_err_and(|e| e.is("KeyError")));
}

/// ROADMAP Now 1: on a Mac without Node the engine downloads the pinned Node build itself
/// (engine/src/mirror.rs, status key `node-toolchain`). While it is on its way the person is told so,
/// not sent to nodejs.org; Rust still needs Apple's tools and keeps its guidance.
#[test]
fn a_node_job_on_a_mac_without_node_says_earendel_is_downloading_it() {
    let status = |state: &str, percent: u64| json!({"node-toolchain": {"state": state, "percent": percent}});
    let downloading = super::broken_job_text_with("project_prerequisite_missing: node", "", &status("downloading", 40));
    assert!(downloading.contains("Node.js") && downloading.contains("40%") && !downloading.contains("nodejs.org"), "{downloading}");
    let queued = earendel_i18n::in_english(|| super::broken_job_text_with("project_prerequisite_missing: node", "", &status("queued", 0)));
    assert_eq!(queued, "The job did not start. Earendel is still downloading Node.js (0%): ask again in a few minutes.");
    let paused = earendel_i18n::in_english(|| super::broken_job_text_with("project_prerequisite_missing: node", "", &status("paused", 70)));
    assert!(paused.contains("paused (70%)") && !paused.contains("nodejs.org"), "{paused}");
    let failed = earendel_i18n::in_english(|| super::broken_job_text_with("project_prerequisite_missing: node", "", &status("failed", 12)));
    assert!(failed.contains("tries again by itself") && failed.contains("nodejs.org"), "a failed download also names the other way: {failed}");
    // Ready but not usable (a changed binary), or no download tracked: the way to get it by hand.
    for nothing in [status("ready", 100), json!(null), json!({"npm": {"state": "downloading", "percent": 5}})] {
        let text = earendel_i18n::in_english(|| super::broken_job_text_with("project_prerequisite_missing: node", "", &nothing));
        assert!(text.starts_with("The job did not start. Node.js is not installed on this Mac: install it from nodejs.org"), "{nothing}: {text}");
    }
    let rust = earendel_i18n::in_english(|| super::broken_job_text_with("project_prerequisite_missing: rustc, clang", "", &status("downloading", 40)));
    assert!(rust.contains("rustup.rs") && rust.contains("xcode-select --install") && !rust.contains("Node"), "{rust}");
}

/// Founder, 2026-11-29: tools may download what they need from official sources. On a Mac without
/// rustc the engine downloads the pinned Rust toolchain (engine/src/mirror.rs, status key
/// `rust-toolchain`): while it is on its way the person is told so, not sent to rustup.rs. Apple's
/// command line tools are the person's to install (xcode-select's licence), so that line stays.
#[test]
fn a_rust_job_on_a_mac_without_rust_says_earendel_is_downloading_it() {
    let status = |state: &str, percent: u64| json!({"rust-toolchain": {"state": state, "percent": percent}});
    let english = |reason: &str, status: &Value| earendel_i18n::in_english(|| super::broken_job_text_with(reason, "", status));
    assert_eq!(english("project_prerequisite_missing: rustc", &status("queued", 0)), "The job did not start. Earendel is still downloading Rust (0%): ask again in a few minutes.");
    let both = english("project_prerequisite_missing: rustc, clang", &status("downloading", 40));
    assert!(both.contains("downloading Rust (40%)") && !both.contains("rustup.rs") && both.contains("xcode-select --install"), "{both}");
    let italian = super::broken_job_text_with("project_prerequisite_missing: rustc", "", &status("downloading", 40));
    assert!(italian.contains("Rust") && italian.contains("40%") && !italian.contains("rustup.rs"), "{italian}");
    let paused = english("project_prerequisite_missing: rustc", &status("paused", 70));
    assert!(paused.contains("Rust is paused (70%)") && !paused.contains("rustup.rs"), "{paused}");
    let failed = english("project_prerequisite_missing: rustc", &status("failed", 12));
    assert!(failed.contains("tries again by itself") && failed.contains("rustup.rs"), "a failed download also names the other way: {failed}");
    for nothing in [status("ready", 100), json!(null), json!({"node-toolchain": {"state": "downloading", "percent": 5}})] {
        let text = english("project_prerequisite_missing: rustc", &nothing);
        assert_eq!(text, "The job did not start. Rust is not installed on this Mac: install it from rustup.rs, then ask again.", "{nothing}");
    }
    let clang = english("project_prerequisite_missing: clang", &status("ready", 100));
    assert_eq!(clang, "The job did not start. Building needs Apple's command line tools: run xcode-select --install in Terminal, then ask again.");
}

/// Prova guidata 2026-11-28 (chat 6aa8291b): «Thought for 5 seconds» opened on «‹|channel›thought»,
/// Gemma 4's channel marker streamed as text in the reasoning. The model's control markers are not
/// shown; a reasoning that was only a marker shows no block.
#[test]
fn the_models_channel_markers_never_reach_the_reasoning() {
    let mut state = live::LiveState::new();
    state.take(&json!("turn"), &json!("1")).unwrap();
    state.take(&json!("thinking"), &json!("<|chan")).unwrap();
    state.take(&json!("thinking"), &json!("nel>thought\nI should read the folder first.<channel|>")).unwrap();
    state.take(&json!("call"), &json!({"name": "✓ lists the project files · 0 s", "tool": "list_files", "ok": true, "seconds": 0.0})).unwrap();
    state.take(&json!("turn"), &json!("2")).unwrap();
    state.take(&json!("thinking"), &json!("<|channel>thought")).unwrap();
    state.take(&json!("call"), &json!({"name": "✓ updates the plan · 0 s", "tool": "update_plan", "ok": true, "seconds": 0.0})).unwrap();
    let text = state.render("").unwrap();
    assert!(!text.contains("channel") && !text.contains("‹|") && !text.contains("|›"), "{text}");
    assert!(text.contains("> I should read the folder first."), "{text}");
    assert_eq!(text.matches("type=\"reasoning\"").count(), 1, "the marker-only reasoning shows no block: {text}");
    let answer = state.answer_blocks();
    assert!(!answer.contains("channel"), "{answer}");
}

/// Prova guidata 2026-11-28 (defect 12 d): the chat's header read «New Chat» while the tab had the
/// real title: a job's chat never gets Open WebUI's title event. Admission keeps a real title, names
/// a «New Chat» after the request, and the page is told either way.
#[test]
fn a_jobs_chat_has_a_title_and_the_page_hears_it() {
    let long = "Write a small Python script that renames all photos in a folder by the date they were taken, with pytest tests.";
    assert_eq!(super::job_chat_title("", long), crate::chat_commands::titled(long, crate::language::tr("Progetto locale")));
    assert_eq!(super::job_chat_title("New Chat", "Un metronomo"), crate::chat_commands::titled("Un metronomo", crate::language::tr("Progetto locale")));
    assert_eq!(super::job_chat_title("Nuova chat", "Un metronomo"), crate::chat_commands::titled("Un metronomo", crate::language::tr("Progetto locale")));
    assert_eq!(super::job_chat_title("Foto per data", long), "Foto per data", "a real title stays");
    let admission = include_str!("owned/admission.rs");
    assert!(admission.contains("let title = job_chat_title(") && admission.contains("\"chat:title\""), "admission sets it and sends the event");
    // Live 2026-11-30 (dist-alpha-df00c486): a new chat's page learns its chat id only from the job's
    // response (Chat.svelte: `chatId.set(res.chat_id)`), which follows admission; Open WebUI drops an
    // event for another chat (`event.chat_id === $chatId`), so the header stayed «New Chat». The title is
    // told again with a live post once the page has had time to take its chat.
    assert!(admission.contains("self.set(turn, \"chat_title_pending\", json!(title))?;"), "admission keeps the title for later");
    let runtime = include_str!("../developer_runtime.rs");
    let post = &runtime[runtime.find("pub fn post_live").unwrap()..];
    let post = &post[..post.find("\n    }\n").unwrap()];
    assert!(post.contains("chat_title_pending") && post.contains("\"chat:title\"") && post.contains("TITLE_AGAIN_AFTER_S"), "{post}");
}

/// collaudo-finale g3 and i5, 2026-11-26: the delivery listed compiler objects among the files under
/// build/ (`build/*.rcgu.o`), the host's own copy of the cargo sources (`build/cargo/…`) and a compiled
/// test binary. Build by-products are not deliverables; what a run wrote there still is.
#[test]
fn build_by_products_are_not_listed_as_delivered_files() {
    let dir = std::env::temp_dir().join(format!("earendel-byproducts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for path in ["build/word_counter.main.d12cdd95c3dfd23b-cgu.0.rcgu.o", "build/word_counter.d", "build/libword.rlib", "build/libword.rmeta",
                 "build/cargo/Cargo.toml", "build/cargo/Cargo.lock", "build/cargo/src/main.rs", "build/Main.class", "build/test.txt", "build/run/totals.csv"] {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "x").unwrap();
    }
    // A compiled program beside build/app (rustc --test wrote build/tests): Mach-O, not a result.
    std::fs::write(dir.join("build/tests"), [0xcf, 0xfa, 0xed, 0xfe, 0x0c, 0x00, 0x00, 0x01]).unwrap();
    assert_eq!(super::build_outputs(&dir), vec!["build/run/totals.csv".to_string(), "build/test.txt".to_string()]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// collaudo-finale, 2026-11-26: the delivery's command was `python3 main.py --help` (the Light job and
/// i4), `./build/app` without the file it reads (g3, i5: every real run was `echo … > build/test.txt &&
/// ./build/app build/test.txt`), and `python3 main.py` without its CSV (h4: the run ended in `&& ls -R .`).
/// The command shown is one that ran, with its real arguments; a help run is not a use.
#[test]
fn the_command_shown_is_a_real_run_with_its_arguments_never_a_help() {
    let dir = std::env::temp_dir().join(format!("earendel-example-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for path in ["main.py", "gen.py", "data.csv", "build/test.txt", "build/t/runs.csv"] {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "x").unwrap();
    }
    let root = dir.clone();
    let exists = |p: &str| root.join(p).exists();
    let command = |line: &str, out: &str| json!({"phase": "command", "command": line, "ok": true, "exit_code": 0, "stdout_head": out, "with_stdin": false});
    // The last clean run that is not a help.
    let rows = vec![command("python3 main.py data.csv", "total 3"), command("python3 main.py --help", "usage: main.py [-h] csv")];
    let example = earendel_job::developer_tools::example_from_where(&Value::Array(rows), &exists).expect("the real run");
    assert_eq!(example["command"], "python3 main.py data.csv");
    let only_help = vec![command("python3 main.py -h", "usage: main.py [-h] csv"), command("./build/app --version", "app 0.1")];
    assert!(earendel_job::developer_tools::example_from_where(&Value::Array(only_help.clone()), &exists).is_none());
    assert!(super::chained_example(&only_help, &exists).is_none());
    // A run after the file it reads was written: the run itself, with its file, and what it printed.
    let rows = vec![command("echo \"Hello, hello! World\" > build/test.txt && ./build/app build/test.txt", "hello: 2")];
    let example = super::chained_example(&rows, &exists).expect("the run after the setup");
    assert_eq!((example["command"].as_str(), example["output"].as_str()), (Some("./build/app build/test.txt"), Some("hello: 2")));
    // A chain that ends by looking at what it wrote: the run without the look, and no «printed», since
    // the first line out may be the listing's.
    let rows = vec![command("mkdir -p build/t && cd build/t && python3 ../../gen.py && python3 ../../main.py runs.csv && ls -R .", "runs.csv")];
    let example = super::chained_example(&rows, &exists).expect("the run without the listing");
    assert_eq!(example["command"], "mkdir -p build/t && cd build/t && python3 ../../gen.py && python3 ../../main.py runs.csv");
    assert_eq!(example["output"], "");
    let shown = dir.to_string_lossy().to_string();
    let text = delivery_text(&json!({"runtime": "python"}), &json!("x"), &Value::Null, None, &example, Some(&shown), &Value::Null).unwrap();
    assert!(text.contains("python3 ../../main.py runs.csv\n```") && !text.contains("ha stampato"), "{text}");
    // The model's comments around a chain are not part of it.
    let rows = vec![command("# try it on the sample\nmkdir -p build/t && cd build/t && python3 ../../main.py runs.csv  # the real run", "km 105")];
    let example = super::chained_example(&rows, &exists).expect("the chain without its comments");
    assert_eq!((example["command"].as_str(), example["output"].as_str()), (Some("mkdir -p build/t && cd build/t && python3 ../../main.py runs.csv"), Some("km 105")));
    // A file written somewhere the run does not read from, or a help at the end of a chain, is not shown.
    assert!(super::chained_example(&[command("echo x > build/other.txt && ./build/app build/gone.txt", "x")], &exists).is_none());
    assert!(super::chained_example(&[command("mkdir -p build/t && python3 main.py --help", "usage")], &exists).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Audit 2026-11-29: six attached files reached the job as four, and the other two were named
/// nowhere. The person is told which files were not copied and how to send them.
#[test]
fn files_past_the_count_are_named_for_the_person() {
    let names: Vec<String> = ["a.csv", "b.csv", "c.csv", "d.csv", "e.csv", "foto.png"].iter().map(|n| n.to_string()).collect();
    let line = super::not_copied_line(&names, 4).unwrap();
    assert_eq!(line, "Non copio nel progetto 2 file: e.csv, foto.png. Un progetto riceve al massimo 4 file per richiesta: mettili in un solo archivio .zip (fino a 1 MB) e allegalo.");
    assert!(super::not_copied_line(&names[..5], 4).unwrap().starts_with("Non copio nel progetto 1 file: e.csv."));
    assert_eq!(super::not_copied_line(&names[..4], 4), None);
    assert_eq!(super::not_copied_line(&[], 4), None);
}

/// Founder decision 2026-11-29: a missing tool is offered for download only where the question card
/// exists (the app installs it at start). Without it (bench, bridge, these tests) the admission's own
/// error stands unchanged, and nothing is asked or installed.
#[test]
fn without_the_question_card_a_missing_tool_keeps_its_error() {
    assert!(earendel_job::person_questions::installed().is_none(), "no card in the host's unit tests");
    let env = ScriptedEnv { expire_below: 0.0, sets: Default::default() };
    let rt = Rt::new(&env);
    let missing = rt.check_prerequisites(&json!("node"), &json!({"node": null})).unwrap_err();
    let kept = rt.offer_missing_tools(&json!({}), &json!({}), &json!({}), &json!("node"), missing).unwrap_err();
    assert_eq!((kept.is("ValueError"), kept.message()), (true, "project_prerequisite_missing: node".to_string()));
}

/// Live test 2026-11-30, item 8 follow-up: a job asked for a chart, a GIF or a sound delivered only the
/// ZIP of its sources; the file the program made was nowhere in the chat. The files the job's run made
/// (pictures, videos, sounds, in the project folder or build/, written during the job) are handed to the
/// chat as files with their own type; older files, links, host folders and sources are not.
#[test]
fn the_pictures_sounds_and_videos_a_job_made_are_handed_to_the_chat() {
    let root = std::env::temp_dir().join(format!("earendel-media-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for dir in ["build/web-check", "node_modules/x", ".earendel", "out"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("old.png"), b"\x89PNG old").unwrap();
    let since = std::time::SystemTime::now();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for (name, bytes) in [("chart.jpg", &b"\xff\xd8\xff\xe0"[..]), ("build/ball.gif", b"GIF89a"), ("out/tone.wav", b"RIFF"), ("clip.mp4", b"\0\0\0 ftyp"),
                          ("main.py", b"print(1)"), ("build/web-check/screenshot.png", b"\x89PNG"), ("node_modules/x/logo.png", b"\x89PNG"), (".earendel/a.png", b"\x89PNG")] {
        std::fs::write(root.join(name), bytes).unwrap();
    }
    std::os::unix::fs::symlink("/etc/hosts", root.join("link.png")).unwrap();
    let found: Vec<(String, &str)> = super::produced_media(&root, since).into_iter().map(|(rel, _, kind)| (rel, kind)).collect();
    assert_eq!(found, vec![
        ("build/ball.gif".to_string(), "image/gif"),
        ("chart.jpg".to_string(), "image/jpeg"),
        ("clip.mp4".to_string(), "video/mp4"),
        ("out/tone.wav".to_string(), "audio/wav"),
    ]);
    let _ = std::fs::remove_dir_all(&root);
}

/// The classifier selects the action for each turn and the job appends the user's words to main.py.
/// Everything between those two seams is the host's router, saved branch, admission and receipts.
#[test]
fn conversations_edit_only_the_delivered_project_in_english_and_italian() {
    // Chat, first turn of the expected project (None means ordinary chat), English and Italian text.
    let steps = [
        ("a", Some(0), ["Create a Python app for inventory", "Crea una app Python per il magazzino"]),
        ("a", Some(0), ["Make the button blue", "Rendi blu il pulsante"]),
        ("a", Some(0), ["Add a test for empty input", "Aggiungi un test per l'input vuoto"]),
        ("a", Some(0), ["It crashes when the file is missing, fix it", "Se manca il file si blocca, correggilo"]),
        ("a", None, ["What language did you use?", "In che linguaggio lo hai scritto?"]),
        ("a", None, ["Thanks, that works", "Grazie, funziona"]),
        ("a", None, ["What is the capital of Peru?", "Qual è la capitale del Perù?"]),
        ("b", Some(7), ["Create a Python game about the moon", "Crea un gioco Python sulla Luna"]),
        ("a", Some(0), ["Change the title to Inventory", "Cambia il titolo in Magazzino"]),
        ("a", Some(9), ["Build a Python script to convert miles to kilometers", "Scrivi uno script Python per convertire miglia in chilometri"]),
        ("a", Some(9), ["Add a test for negative miles", "Aggiungi un test per le miglia negative"]),
    ];
    run_conversation(&steps, None);
}

#[test]
fn conversations_after_an_interrupted_job() {
    let changes = [
        (Some(0), ["Go on and finish it, please.", "Vai avanti e finiscilo, per favore."]),
        (Some(0), ["Please carry on and finish it.", "Continua."]),
        (Some(0), ["Continue", "Vai avanti"]),
        (Some(0), ["Finish it", "Finiscilo"]),
        (Some(0), ["Try again", "Riprova"]),
        (Some(0), ["Add a test for empty input", "Aggiungi un test per input vuoto"]),
        (None, ["Thanks!", "Grazie!"]),
        (None, ["What is the capital of Peru?", "Qual è la capitale del Perù?"]),
        (Some(1), ["Build a Python game about the moon", "Crea un gioco Python sulla Luna"]),
    ];
    for ending in [("cancelled", ""), ("cancelled", "dropped"), ("cancelled", "window_closed"), ("failed", "developer_failed"), ("failed", "interrupted"), ("failed", "engine_silent")] {
        for (project, words) in changes {
            let steps = [("a", Some(0), ["Create a Python app for inventory", "Crea una app Python per il magazzino"]),
                         ("a", project, words)];
            run_conversation(&steps, Some(ending));
        }
    }
}

type ConversationStep = (&'static str, Option<usize>, [&'static str; 2]);

struct Offline;
impl crate::chat_agent::ModelStream for Offline {
    fn start(&mut self, _: &Value, _: f64) -> Result<(), crate::chat_agent::StreamError> { panic!("unexpected model call") }
    fn next_chunk(&mut self) -> Result<Option<Value>, crate::chat_agent::StreamError> { unreachable!() }
}

fn run_conversation(steps: &[ConversationStep], ending: Option<(&str, &str)>) {
    use crate::chat_agent;
    for language in 0..2 {
        let dir = scratch("conversation");
        let base = std::fs::canonicalize(&dir).unwrap();
        let projects = base.join("projects").to_str().unwrap().to_owned();
        let routes_file = base.join("routes.json");
        let mut env = ChatFollowupEnv { projects: Some(projects.clone()), ..Default::default() };
        let empty_chat = json!({"history":{"currentId":null, "messages":{}}});
        env.chats.replace(json!({"a":empty_chat,"b":empty_chat}));
        let headers = json!({"authorization":"Bearer t", "x-earendel-window":WINDOW});
        let owner = std::path::Path::new(&projects).join(&pycompat::text::sha256_hex(b"fixture-user")[..24]);
        let mut expected = std::collections::BTreeMap::<String,String>::new();
        for (i, (chat, project, words)) in steps.iter().copied().enumerate() {
            let text = words[language];
            // Visit B, restart the host, then return to A.
            if i == 8 || (i == 1 && ending.is_some()) {
                let saved = base.join("chats.json");
                std::fs::write(&saved, serde_json::to_vec(&*env.chats.borrow()).unwrap()).unwrap();
                env = ChatFollowupEnv { projects: Some(projects.clone()), ..Default::default() };
                env.chats.replace(serde_json::from_slice(&std::fs::read(saved).unwrap()).unwrap());
                chat_agent::load_routes(routes_file.to_str().unwrap(), &mut env.routes.borrow_mut());
            }
            let assistant = format!("a{i}");
            let user_id = format!("u{i}");
            let previous = env.chats.borrow()[chat]["history"]["currentId"].clone();
            let user = json!({"role":"user", "id":user_id, "parentId":previous, "content":text});
            let mut body = json!({"id":assistant, "chat_id":chat, "model":"qwen3.6:35b-coding",
                "user_message":user, "messages":[user]});
            let mut history = Vec::new();
            let mut cursor = previous;
            while let Some(id) = cursor.as_str() {
                let message = env.chats.borrow()[chat]["history"]["messages"][id].clone();
                cursor = message["parentId"].clone();
                history.push(message);
            }
            history.reverse();
            if i == 1 && ending.is_some() {
                let records = owner.join(".earendel-jobs");
                let messages = &env.chats.borrow()[chat]["history"]["messages"];
                let found = ancestor_project(&py::path_value(&records.to_string_lossy()), &json!(chat), messages, &user,
                    &env.routes.borrow(), &|v| Ok(support_receipt(v))).unwrap();
                let root = owner.join(found["workspace_slug"].as_str().unwrap());
                body[chat_agent::DELIVERED_KEY] = crate::task_loop::completion::program_for_route(&root, &found).unwrap();
                // The host's text route cache is optional. The bound receipt survives a restart.
                env.routes.borrow_mut().clear();
            }
            let mut decisions = 0;
            let mut decide = |messages: Value, _: bool| {
                decisions += 1;
                assert!(messages.as_array().unwrap().last().unwrap()["content"].as_str().unwrap().contains(text));
                Ok(if project.is_some() {
                    json!({"route":"develop", "runtime":"python"})
                } else {
                    json!({"route":"chat", "reply":"answer"})
                })
            };
            let route = chat_agent::route_request(&mut body, false, Some(&json!(history)), Some(&mut decide),
                &mut env.routes.borrow_mut(), Some(&routes_file), &mut Offline).unwrap().unwrap();
            assert_eq!(route["route"], if project.is_some() { "develop" } else { "chat" }, "{text}");
            assert_eq!(decisions, 1, "{text}");
            assert_eq!(route["source"], "model", "{text}");
            env.turn.borrow_mut().clear();
            let handled = Rt::new(&env).dispatch(&obj_ref("loop"), &obj_ref("writer"), &body, &headers, &obj_ref("trace")).unwrap();
            assert_eq!(handled, project.is_some(), "{text}");
            if let Some(first) = project {
                let slug = format!("progetto-{}", &pycompat::text::sha256_hex(format!("a{first}").as_bytes())[..12]);
                assert_eq!(env.turn.borrow()["developer_receipt"]["workspace_slug"], slug, "{text}");
                let contract = env.turn.borrow()["developer_contract"].clone();
                let request = contract["request"].as_str().unwrap();
                let independent_after_stop = i == 1 && project == Some(0)
                    && ending.is_some_and(|(state, reason)| state == "cancelled" && reason != "window_closed")
                    && steps[i].2[0] == "Add a test for empty input";
                if independent_after_stop {
                    assert_eq!(request, text, "a new edit must not replay the cancelled brief");
                    assert!(contract["resume_context"].is_null(), "a cancelled plan must not become the new plan");
                } else {
                    assert!(request.contains(steps[first].2[language]), "missing original brief: {contract}");
                }
                for (_, other_first, words) in steps.iter().take(i) {
                    if *other_first != project {
                        assert!(!request.contains(words[language]), "foreign context in {contract}");
                    }
                }
                expected.entry(slug.clone()).or_default().push_str(&format!("# {text}\n"));
                if let Some((state, reason)) = ending {
                    if i == 0 {
                        let path = owner.join(".earendel-jobs").join(format!("{}.json", pycompat::text::sha256_hex(assistant.as_bytes())));
                        let mut receipt: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                        receipt["state"] = json!(state);
                        receipt["reason"] = json!(reason);
                        let root = owner.join(receipt["workspace_slug"].as_str().unwrap());
                        if state == "cancelled" {
                            std::fs::remove_file(root.join("main.py")).unwrap();
                            std::fs::create_dir_all(root.join("build")).unwrap();
                            expected.get_mut(&slug).unwrap().clear();
                        }
                        let journal = earendel_job::journal::Journal::start(&root, "original", json!({"request":request,"chat_id":chat}), &Default::default()).unwrap();
                        let plan = json!([{"step":"Check inventory totals","status":"doing"}]);
                        let call = journal.intent(1, "update_plan", &json!({"steps":plan}));
                        journal.result(&call, &json!({"ok":true,"plan":plan}), None, None);
                        std::fs::write(&path, receipt.to_string()).unwrap();
                    } else if project == Some(0) && !independent_after_stop {
                        assert_eq!(contract["continues"], true);
                        let context = &contract["resume_context"];
                        assert_eq!(context["last_plan"][0]["step"], "Check inventory totals");
                        assert!(context["files"].as_str().unwrap().contains(if state == "cancelled" { "build/" } else { "main.py" }));
                        assert_eq!(context["ending"], crate::task_loop::recall::project_ending(state, reason).unwrap());
                    }
                }
                if i == 2 {
                    // A retry of the completed edit serves the receipt without writing the file again.
                    env.turn.borrow_mut().clear();
                    assert!(Rt::new(&env).dispatch(&obj_ref("loop"), &obj_ref("writer"), &body, &headers, &obj_ref("trace")).unwrap());
                }
            } else {
                let mut chats = env.chats.borrow_mut();
                let messages = &mut chats[chat]["history"]["messages"];
                messages[&user_id] = user;
                messages[&assistant] = json!({"role":"assistant","id":assistant,"parentId":user_id,"content":"Answer."});
            }
            env.chats.borrow_mut()[chat]["history"]["currentId"] = json!(assistant);
            assert_eq!(std::fs::read_dir(&owner).unwrap().count(), expected.len() + 1, "{text}: projects and receipt directory");
            for (slug, contents) in &expected {
                let source = owner.join(slug).join("main.py");
                if contents.is_empty() { assert!(!source.exists(), "{text}"); }
                else { assert_eq!(std::fs::read_to_string(source).unwrap(), *contents, "{text}"); }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn interrupted_terminal_publisher_uses_the_stopped_jobs_own_receipt() {
    let dir = crate::task_loop::testing::scratch("terminal-publisher").canonicalize().unwrap();
    std::fs::write(dir.join("script.js"), "/* test */").unwrap();
    for (english, cancelled, reason, expected) in [
        (false, true, "", "fermato"), (false, false, "developer_failed", "errore"),
        (false, false, "local_model_unreachable", "modello"), (true, true, "", "stopped"),
        (true, false, "developer_failed", "error"), (true, false, "engine_silent", "model"),
    ] {
        let previous = crate::language::FORCED.with(|f| f.replace(Some(english)));
        let fields = json!({"chat_id":"c","message_id":"a","auth":{},"cancelled":cancelled,
                            "developer_project_root":dir,"developer_failure_reason":reason});
        let env = ChatFollowupEnv { turn: RefCell::new(fields.as_object().unwrap().clone()), ..Default::default() };
        let rt = Rt::new(&env);
        rt.terminal_message(&obj_ref("loop"), &obj_ref("turn"), &json!("Diagnostic detail.\n\n- diagnostic run: exit 1")).unwrap();
        let turn = env.turn.borrow();
        let declaration = &turn["declared"];
        assert_eq!(declaration["kwargs"]["guard"], obj_ref("turn"));
        assert_eq!(declaration["kwargs"]["terminal"], true);
        assert_eq!(turn["developer_terminal_ack"], true);
        let text = declaration["args"][3].as_str().unwrap();
        crate::language::FORCED.with(|f| f.set(previous));
        assert!(text.contains(expected) && text.contains("script.js") && text.contains("Diagnostic detail."), "{text}");
        // Result first (with why it ended, the detail's first paragraph), then the answer's one closed
        // line «What Arc did» holding the rest of the host's detail.
        assert_eq!(text.matches("<details>").count(), 1, "{text}");
        let (result, closed) = text.split_once("<details>").unwrap();
        assert!(result.contains(expected) && result.contains("script.js") && result.contains("Diagnostic detail."), "{text}");
        assert!(closed.contains("diagnostic run: exit 1") && !result.contains("diagnostic run"), "{text}");
        assert!(closed.contains(if english { "What Arc did" } else { "Cosa ha fatto Arc" }), "{text}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Live 2026-11-30: after Stop or an error, why the job ended and what the person can do next («use
/// Download…», the model's error and «Try again») were only inside the closed line. They are in sight above
/// it, in both languages; the runs, the notes and the job's story stay inside.
#[test]
fn after_stop_or_an_error_why_and_what_next_are_above_the_line() {
    let dir = crate::task_loop::testing::scratch("closing-in-sight").canonicalize().unwrap();
    std::fs::write(dir.join("main.py"), "print(1)\n").unwrap();
    for english in [false, true] {
        let previous = crate::language::FORCED.with(|f| f.replace(Some(english)));
        let failed = earendel_i18n::in_language(english, || {
            let text = failure_text("local_model_failed", &json!({}), &[json!({"phase": "check", "profile": "python_check", "path": "main.py", "ok": false, "exit_code": 1, "excerpt": "SyntaxError"})]).unwrap();
            incomplete_text(&text)
        });
        // The notice comes in the app's language, which may not be the request's.
        let notice = earendel_i18n::in_language(!english, || tr(earendel_core::reasoning::CANCELLED));
        let stopped = earendel_i18n::in_language(english, || {
            format!("{notice}\n\n{}", owned::stop_facts_text(Some(&json!({"written": true, "facts": [
                {"what": "python3 main.py", "by": "model", "ok": false, "exit_code": 1, "excerpt": "Traceback"}], "notes": []}))))
        });
        for (cancelled, reason, detail) in [(false, "local_model_failed", &failed), (true, "", &stopped)] {
            let fields = json!({"chat_id": "c", "message_id": "a", "auth": {}, "cancelled": cancelled,
                                "developer_project_root": dir, "developer_failure_reason": reason});
            let env = ChatFollowupEnv { turn: RefCell::new(fields.as_object().unwrap().clone()), ..Default::default() };
            let rt = Rt::new(&env);
            earendel_i18n::in_language(english, || rt.terminal_message(&obj_ref("loop"), &obj_ref("turn"), &json!(detail)).unwrap());
            let text = env.turn.borrow()["declared"]["args"][3].as_str().unwrap().to_string();
            let (head, inside) = text.split_once("<details>").unwrap();
            let paragraphs: Vec<&str> = detail.split("\n\n").collect();
            let (why, next) = if cancelled { (None, *paragraphs.last().unwrap()) } else { (Some(paragraphs[0]), *paragraphs.last().unwrap()) };
            if let Some(why) = why {
                assert!(head.contains(why), "why it ended is in sight: {text}");
            }
            assert!(head.contains(next) && !inside.contains(next), "what to do next is in sight, once: {text}");
            assert!(head.contains("main.py"), "{text}");
            assert!(!head.contains(notice), "the bare notice is not why it ended: {text}");
            for paragraph in paragraphs.iter().filter(|p| Some(**p) != why && **p != next && **p != notice) {
                assert!(inside.contains(paragraph) && !head.contains(paragraph), "«{paragraph}» stays inside: {text}");
            }
        }
        crate::language::FORCED.with(|f| f.set(previous));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Tester 2026-11-30 (B3): «find_duplicates.py, tests/test_find_duplicates.py» was read «findduplicates.py,
/// tests/testfind_duplicates.py»: Markdown took the underscores for emphasis. Every name, path and command the
/// answer writes is literal, in the body, the facts, the review line and the closed line; code stays code.
#[test]
fn file_names_with_underscores_stay_literal_in_the_answer() {
    let result = ["Done. How to use it: python3 find_duplicates.py FOLDER, tests in tests/test_find_duplicates.py".to_string()];
    let facts = ["Look at __init__.py and my_module/_private.py before using it".to_string()];
    let details = ["What ran:\n\n```\n$ python3 -m pytest tests/test_find_duplicates.py\n2 passed\n```\n\nRun `python3 find_duplicates.py .` from the folder.".to_string(),
                   "Sources: [progetto_x.zip](/api/v1/files/a_b/content?attachment=true)".to_string()];
    let undo = "2 files changed · +228 −0 · find_duplicates.py, tests/test_find_duplicates.py";
    let text = answer::message(&result, &facts, &details, "What Arc did", "", "", undo);
    for literal in ["find\\_duplicates.py", "tests/test\\_find\\_duplicates.py", "\\_\\_init\\_\\_.py", "my\\_module/\\_private.py", "[progetto\\_x.zip]"] {
        assert!(text.contains(literal), "{literal} in {text}");
    }
    // Inside code, in a link's address and in the line's HTML, nothing changes.
    for kept in ["$ python3 -m pytest tests/test_find_duplicates.py", "`python3 find_duplicates.py .`", "(/api/v1/files/a_b/content?attachment=true)", "<summary>What Arc did</summary>"] {
        assert!(text.contains(kept), "{kept} in {text}");
    }
    // Indented code, a bare web address and raw HTML stay as written.
    let raw = answer::message(&["See https://example.org/a_b and <code>my_file.py</code>.".to_string()], &[],
                              &["Output:\n\n    total_size = 3\n    done_ok".to_string()], "x", "", "", "");
    for kept in ["https://example.org/a_b", "<code>my_file.py</code>", "    total_size = 3", "    done_ok"] {
        assert!(raw.contains(kept), "{kept} in {raw}");
    }
    // Only underscores: the rest of the Markdown (a list, bold) is untouched.
    let bold = answer::message(&["**Done.** It is `ok`.".to_string()], &[], &[], "", "", "", "");
    assert_eq!(bold, "**Done.** It is `ok`.");
}


/// Tester 2026-11-30 (B1, B2): a Stop before any file was written had no «what to do next», and quitting
/// Earendel mid-job left only «Request cancelled.». Both close like a Stop, in both languages: why it ended
/// (the quit named as such), what is in the project folder and what to do next above the closed line.
#[test]
fn a_stop_before_any_file_and_a_quit_say_why_what_exists_and_what_next() {
    let dir = crate::task_loop::testing::scratch("closing-quit").canonicalize().unwrap();
    std::fs::create_dir_all(dir.join("build")).unwrap();
    for english in [false, true] {
        let previous = crate::language::FORCED.with(|f| f.replace(Some(english)));
        let notice = earendel_i18n::in_language(!english, || tr(earendel_core::reasoning::CANCELLED));
        let detail = earendel_i18n::in_language(english, || {
            format!("{notice}\n\n{}", owned::stop_facts_text(Some(&json!({"written": false, "facts": [], "notes": []}))))
        });
        for reason in ["", "window_closed"] {
            let fields = json!({"chat_id": "c", "message_id": "a", "auth": {}, "cancelled": true,
                                "developer_project_root": dir, "developer_failure_reason": reason});
            let env = ChatFollowupEnv { turn: RefCell::new(fields.as_object().unwrap().clone()), ..Default::default() };
            let rt = Rt::new(&env);
            earendel_i18n::in_language(english, || rt.terminal_message(&obj_ref("loop"), &obj_ref("turn"), &json!(detail)).unwrap());
            let text = env.turn.borrow()["declared"]["args"][3].as_str().unwrap().to_string();
            let (head, _) = text.split_once("<details>").unwrap();
            let why = match (reason, english) {
                ("", false) => "Hai fermato il lavoro.",
                ("", true) => "You stopped the work.",
                (_, false) => "Earendel è stato chiuso mentre Arc lavorava, e il lavoro si è fermato.",
                (_, true) => "Earendel was closed while Arc was working, so the work stopped.",
            };
            let next = if english { "Tell me what to do and I continue from the same project." } else { "Scrivimi cosa fare e continuo dallo stesso progetto." };
            assert!(head.contains(why), "why it ended: {text}");
            assert!(head.contains("build/"), "what is in the folder: {text}");
            assert_eq!(head.matches(next).count(), 1, "what to do next, once: {text}");
            assert!(!head.contains(&notice), "not the bare notice: {text}");
            assert!(text.contains(if english { "What Arc did" } else { "Cosa ha fatto Arc" }), "{text}");
        }
        crate::language::FORCED.with(|f| f.set(previous));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn open_level_leftovers_delivers_window_apps_without_claiming_a_bundle() {
    for (runtime, language, request) in [("python", "Python", "Make a Python window app."), ("shell", "Swift", "Make a Swift window app.")] {
        let contract = earendel_core::developer_intent::routed_contract(request, &json!({"runtime":runtime, "graphical":runtime == "shell"}));
        let mut contract = contract;
        contract["open_terminal"] = json!(true);
        let dir = scratch("window-source");
        let entry = if runtime == "shell" { "Clock.swift" } else { "clock.py" };
        std::fs::write(std::path::Path::new(&dir).join(entry), "").unwrap();
        let (what, how) = earendel_i18n::in_english(|| super::delivery_parts(&contract, None, &json!({"no_run":true}), Some(&dir)).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
        assert!(what.contains("window") && what.contains(language), "{what}");
        assert!(how.is_empty() && !what.contains("Desktop") && !what.contains("build/"), "{what} {how:?}");
    }
}

#[test]
fn open_level_leftovers_uses_the_project_interpreter_even_after_a_fenced_run() {
    let dir = scratch("open-python");
    let root = std::path::Path::new(&dir);
    for folder in [".venv/bin", "build/venv/bin"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        std::fs::write(root.join(folder).join("python"), "").unwrap();
        std::fs::write(root.join(folder).join("python3"), "").unwrap();
    }
    std::fs::write(root.join("main.py"), "").unwrap();
    std::fs::write(root.join("requirements.txt"), "pandas\n").unwrap();
    let run = json!({"command":"python3 main.py", "output":"total: 10"});
    let (what, how) = super::delivery_parts(&json!({"runtime":"python","open_terminal":true}), None, &run, Some(&dir)).unwrap();
    let directions = how.join("\n");
    assert!(what.contains(".venv/bin/python3 main.py"), "{what}");
    assert!(directions.contains(". .venv/bin/activate") && !directions.contains("build/venv") && !directions.contains("\npip install"), "{directions}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn open_level_leftovers_six_deliveries() {
    for (kind, runtime, role, entry, cargo, request, expected) in [
        ("script", "python", "development", "main.py", false, "Write a Python date script.", "python3 main.py"),
        ("service", "node", "backend", "main.js", false, "Build a Node service.", "npm start"),
        ("tool", "rust", "development", "Cargo.toml", true, "Write a Rust tool.", "cargo run"),
        ("page", "python", "frontend", "index.html", false, "Make an HTML page.", "browser"),
        ("window", "shell", "development", "Clock.swift", false, "Make a Swift window app.", "window"),
        ("data", "python", "development", "totals.py", false, "Read a CSV and print the total.", "python3 totals.py sales.csv"),
    ] {
        let dir = scratch("delivery-audit");
        let root = std::path::Path::new(&dir);
        std::fs::write(root.join(entry), "").unwrap();
        if kind == "service" {
            std::fs::write(root.join("package.json"), r#"{"scripts":{"start":"node main.js"}}"#).unwrap();
        }
        let mut contract = earendel_core::developer_intent::routed_contract(request, &json!({"runtime":runtime,"graphical":kind=="window"}));
        contract["role"] = json!(role);
        contract["open_terminal"] = json!(true);
        contract["cargo_run"] = json!(cargo);
        let run = if kind == "data" { json!({"command":"python3 totals.py sales.csv","output":"10"}) } else { Value::Null };
        let render = || super::delivery_parts(&contract, None, &run, Some(&dir)).unwrap();
        let (what, how) = earendel_i18n::in_english(render);
        let en = format!("{what}\n{}", how.join("\n"));
        let (what, how) = render();
        if let Some(out) = std::env::var_os("EARENDEL_OPEN_AUDIT_DIR") {
            std::fs::write(std::path::Path::new(&out).join(format!("{kind}-delivery.txt")), format!("{en}\n\n{what}\n{}", how.join("\n"))).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
        assert!(en.contains(expected) && !en.contains("./build/app"), "{kind}: {en}");
    }
}

#[test]
fn open_level_leftovers_preserves_the_observed_project_launch_command() {
    let exists = |path: &str| ["totals.py", "sales.csv", "Clock.swift", ".venv/bin/python3", "venv/bin/python"].contains(&path);
    for command in [".venv/bin/python3 totals.py sales.csv", "venv/bin/python totals.py sales.csv", "swift Clock.swift"] {
        let rows = [json!({"phase":"command","command":command,"backend":"open","exit_code":0,"ok":true,"stdout_head":"ready"})];
        assert_eq!(super::delivery_run(&rows, &exists)["command"], command);
        let rows = [json!({"phase":"command","command":command,"backend":"protected","exit_code":0,"ok":true,"stdout_head":"ready"})];
        assert_eq!(super::delivery_run(&rows, &exists)["no_run"], true);
    }
}

#[test]
fn open_level_leftovers_opens_the_bundle_the_job_actually_delivered() {
    let dir = scratch("window-bundle");
    let root = std::path::Path::new(&dir);
    std::fs::create_dir_all(root.join("build/Wall Clock.app/Contents")).unwrap();
    std::fs::write(root.join("build/Wall Clock.app/Contents/Info.plist"), "<plist/>").unwrap();
    let contract = json!({"runtime":"shell","request":"Build the clock in Swift.","open_terminal":true,"window_app":true});
    let (what, how) = earendel_i18n::in_english(|| super::delivery_parts(&contract, None, &json!({"no_run":true}), Some(&dir)).unwrap());
    assert!(what.contains("window") && how.join("\n").contains("open build/Wall\\ Clock.app"), "{what}, {how:?}");
    std::fs::remove_dir_all(root).unwrap();
}

/// Founder, 2026-11-30, the desktop coding assistant as the standard: while Arc works, its steps are
/// quiet grey lines in order, consecutive steps of one kind folded into one («Read 2 files», «Created
/// main.py +3 −0», «Ran 2 commands (1 failed)»), closed, opening on each step as text; in English and
/// in Italian, as the request is.
#[test]
fn the_live_steps_are_grey_lines_grouped_by_kind_in_both_languages() {
    let mut state = live::LiveState::new();
    let call = |tool: &str, args: Value, ok: bool, id: &str| json!({"name": format!("✓ {tool}"), "arguments": args, "output": "", "tool": tool, "ok": ok, "seconds": 0.0, "call_id": id});
    state.take(&json!("call"), &call("read_file", json!({"path": "a.py"}), true, "1")).unwrap();
    state.take(&json!("call"), &call("read_file", json!({"path": "b.py"}), true, "2")).unwrap();
    state.take(&json!("call"), &call("write_file", json!({"path": "main.py"}), true, "3")).unwrap();
    state.take(&json!("diff"), &json!({"call_id": "3", "files": [{"path": "main.py", "op": "added", "plus": 3, "minus": 0, "diff": "--- /dev/null\n+++ b/main.py\n@@ -0,0 +1,3 @@\n+a\n+b\n+c\n"}]})).unwrap();
    state.take(&json!("call"), &call("run_command", json!({"command": "python main.py"}), true, "4")).unwrap();
    state.take(&json!("call"), &call("run_command", json!({"command": "pytest"}), false, "5")).unwrap();
    state.take(&json!("call"), &call("ask_person", json!({"question": "Which folder?"}), true, "6")).unwrap();
    state.take(&json!("call"), &call("read_file", json!({"path": "a.py"}), true, "7")).unwrap();
    for (english, want) in [
        (true, vec!["Read 2 files", "Created main.py +3 −0", "Ran 2 commands (1 failed)", "Asked you a question", "Read a.py"]),
        (false, vec!["Ha letto 2 file", "Ha creato main.py +3 −0", "Ha eseguito 2 comandi (1 non riuscito)", "Ti ha fatto una domanda", "Ha letto a.py"]),
    ] {
        crate::language::FORCED.with(|f| f.set(Some(english)));
        let live = state.render("").unwrap();
        crate::language::FORCED.with(|f| f.set(None));
        let lines: Vec<&str> = live.match_indices("<summary>").map(|(i, _)| live[i + 9..].split("</summary>").next().unwrap()).collect();
        assert_eq!(lines, want, "{live}");
        assert!(!live.contains("tool_calls") && !live.contains("<details open"), "closed, no tool card: {live}");
        assert!(live.contains("$ pytest"), "a line opens on its command: {live}");
    }
}

/// Live 2026-11-30 (A-en-dark-3-steps.png): «1 step» said nothing. Every kind of step the job emits has
/// its own grey line in both languages; «N steps» is left for a tool no kind knows.
#[test]
fn every_kind_of_step_has_a_plain_grey_line_in_both_languages() {
    let mut state = live::LiveState::new();
    let call = |tool: &str, args: Value, id: &str| json!({"name": format!("✓ {tool}"), "arguments": args, "output": "", "tool": tool, "ok": true, "seconds": 0.0, "call_id": id});
    let mut thought = 0;
    let mut step = |state: &mut live::LiveState, tool: &str, args: Value| {
        thought += 1;
        // A thought between two steps keeps each group on its own line.
        state.take(&json!("turn"), &json!(thought.to_string())).unwrap();
        state.take(&json!("thinking"), &json!("Next.")).unwrap();
        state.take(&json!("call"), &call(tool, args, &thought.to_string())).unwrap();
    };
    step(&mut state, "read_skill", json!({"name": "python-cli"}));
    step(&mut state, "update_plan", json!({"steps": []}));
    step(&mut state, "ask_person", json!({"question": "Which folder?"}));
    step(&mut state, "check_web", json!({}));
    step(&mut state, "view_image", json!({"path": "shot.png"}));
    step(&mut state, "install_package", json!({"name": "pytest"}));
    step(&mut state, "finish", json!({}));
    step(&mut state, "something_new", json!({}));
    for (english, want) in [
        (true, vec!["Read the guide python-cli", "Updated the plan", "Asked you a question", "Checked the page", "Looked at an image",
                    "Asked for a package", "Delivered the work", "1 step"]),
        (false, vec!["Ha letto la guida python-cli", "Ha aggiornato il piano", "Ti ha fatto una domanda", "Ha controllato la pagina",
                     "Ha guardato un\u{2019}immagine", "Ha chiesto un pacchetto", "Ha consegnato il lavoro", "1 passo"]),
    ] {
        let live = earendel_i18n::in_language(english, || state.render("")).unwrap();
        let lines: Vec<&str> = live.match_indices("<details>\n<summary>").map(|(i, _)| live[i + 19..].split("</summary>").next().unwrap()).collect();
        assert_eq!(lines, want, "{live}");
    }
}

/// Two groups of one kind next to each other are one line: a thought that shows nothing (only control
/// markers) never splits «Ran 3 commands (1 failed)» in two.
#[test]
fn adjacent_groups_of_one_kind_are_one_line() {
    let mut state = live::LiveState::new();
    let call = |command: &str, ok: bool, id: &str| json!({"name": format!("✓ runs: {command}"), "arguments": {"command": command}, "output": "", "tool": "run_command", "ok": ok, "seconds": 0.0, "call_id": id});
    state.take(&json!("turn"), &json!("1")).unwrap();
    state.take(&json!("call"), &call("ls", true, "1")).unwrap();
    state.take(&json!("call"), &call("pytest", false, "2")).unwrap();
    state.take(&json!("turn"), &json!("2")).unwrap();
    state.take(&json!("thinking"), &json!("<|channel>thought")).unwrap();
    state.take(&json!("call"), &call("pytest -x", true, "3")).unwrap();
    let live = earendel_i18n::in_language(true, || state.render("")).unwrap();
    let lines: Vec<&str> = live.match_indices("<summary>").map(|(i, _)| live[i + 9..].split("</summary>").next().unwrap()).collect();
    assert_eq!(lines, ["Ran 3 commands (1 failed)"], "{live}");
}

/// Live 2026-11-30: «reads leggi _dati.py» — a step row's `\_` is an escape token, and Open WebUI draws
/// the text before it word by word with a space after each while the message streams. File names and
/// commands are literal text: no backslash where Markdown would read nothing anyway.
#[test]
fn a_step_row_keeps_file_names_whole() {
    let mut state = live::LiveState::new();
    state.take(&json!("call"), &json!({"name": "✓ reads leggi_dati.py · 0 s", "arguments": {"path": "leggi_dati.py"}, "output": "", "tool": "read_file", "ok": true, "seconds": 0.0, "call_id": "1"})).unwrap();
    state.take(&json!("call"), &json!({"name": "✓ runs: echo #1 snake_case_name", "arguments": {"command": "echo #1"}, "output": "", "tool": "run_command", "ok": true, "seconds": 0.0, "call_id": "2"})).unwrap();
    let live = earendel_i18n::in_language(true, || state.render("")).unwrap();
    assert!(live.contains("\n\n✓ reads leggi_dati.py · 0 s\n"), "{live}");
    assert!(live.contains("✓ runs: echo #1 snake_case_name"), "{live}");
    assert_eq!(live::plain("_a_ *b* x_y"), "\\_a\\_ \\*b\\* x_y", "emphasis still escaped");
}

/// Live 2026-11-30 (A-it-light-3-steps.png): an Italian request's job showed «Ran 1 command» over «esegue:
/// …». The live view is written by a task outside the job's language scope: it keeps the language it was
/// made in (the request's, answer::in_request_language) for its grey lines.
#[test]
fn the_live_view_keeps_the_language_of_the_request() {
    let mut state = earendel_i18n::in_language(false, live::LiveState::new);
    state.take(&json!("call"), &json!({"name": "✓ esegue: ls · 0 s", "arguments": {"command": "ls"}, "output": "", "tool": "run_command", "ok": true, "seconds": 0.0, "call_id": "1"})).unwrap();
    let live = earendel_i18n::in_language(true, || state.render("")).unwrap();
    assert!(live.contains("<summary>Ha eseguito 1 comando</summary>"), "{live}");
    let english = earendel_i18n::in_language(true, live::LiveState::new);
    assert_eq!(english.english, Some(true));
    assert_eq!(live::LiveState::new().english, crate::language::FORCED.with(|f| f.get()));
}
#[test]
fn assistant_notes_split_step_groups_and_stay_in_the_delivery_record() {
    for (english, note) in [(true, "I found the parser."), (false, "Ho trovato il parser.")] {
        let check = || {
            let mut state = live::LiveState::new();
            let step = |name| json!({"name":name, "tool":"run_command", "ok":true});
            state.take(&json!("call"), &step("first")).unwrap();
            let long = format!("{note} {} END", "123 ".repeat(140));
            let tagged = format!("<think>SECRET</think>{long}");
            for body in [" ", "<think>SECRET", &tagged, &long] {
                state.take(&json!("assistant_note"), &json!(body)).unwrap();
            }
            state.take(&json!("call"), &step("second")).unwrap();
            let shown = state.render("").unwrap();
            assert_eq!(shown.matches("<details>").count(), 2, "{shown}");
            assert!(shown.contains(&format!("</details>\n\n{note}")) && shown.contains("…\n\n<details>"), "{shown}");
            assert!(!shown.contains("END") && !shown.contains("SECRET"));
            let record = state.answer_blocks();
            assert_eq!(record.matches(note).count(), 1);
            assert!(!record.contains("SECRET"));
            assert!(record.find("first").unwrap() < record.find(note).unwrap());
            assert!(record.find("END").unwrap() < record.find("second").unwrap());
            assert!(state.job_line().contains(if english { "2 steps" } else { "2 passi" }));
        };
        earendel_i18n::in_language(english, check);
    }
}

#[test]
fn cargo_launcher_does_not_determine_the_delivered_interface() {
    for (request, window, kind) in [
        ("Build me a small native game for my Mac in Rust with Bevy.", false, "a project"),
        ("Create a Rust command-line utility to sum numbers.", false, "a command-line program"),
        ("Build a game that opens in its own window.", true, "an app with a window"),
        ("Prepare a Rust project.", false, "a project"),
    ] {
        let contract = json!({"runtime":"rust","open_terminal":true,"cargo_run":true,"request":request,"window_app":window});
        let (what, _) = earendel_i18n::in_english(|| super::delivery_parts(&contract, None, &Value::Null, Some(DIR)).unwrap());
        assert!(what.starts_with(&format!("It is {kind} in Rust.")), "{request}: {what}");
        assert!(what.contains("`cargo run`"), "{what}");
    }
}
mod owned_runner_concurrency;
#[path = "tests/cloud_admission.rs"]
mod cloud_admission;

#[test]
fn edit_after_stop_before_job_start_keeps_only_completed_briefs() {
    let seed = "Create a Python app for inventory";
    let stopped = "Replace its labels with numbers and erase the comments";
    let english = "Stopped before the answer: Arc had not written anything yet.";
    let italian = crate::task_loop::completion::STOPPED_EMPTY;
    for (current, reply, marker, inherit) in [
        ("Add a test for empty input", english, None, false),
        ("Add a test for empty input", italian, None, false),
        ("Add a test for empty input", "", None, false), // Stop notice still publishing
        ("Add a test for empty input", "Terminated", Some(true), false),
        ("Add a test for empty input", "Delivered.", None, true),
        ("Continue", english, None, true),
    ] {
        let root = std::fs::canonicalize(scratch("before-job-stop")).unwrap();
        let projects = root.join("projects").to_str().unwrap().to_string();
        let env = ChatFollowupEnv { projects: Some(projects), ..Default::default() };
        env.chats.replace(json!({"chat":{"history":{"currentId":null,"messages":{}}}}));
        let headers = json!({"authorization":"Bearer t", "x-earendel-window":WINDOW});
        let route = json!({"route":"develop","runtime":"python","source":"rule"});
        for (i, request, parent) in [(0, seed, None), (2, current, Some("stopped"))] {
            let uid = format!("u{i}");
            let aid = format!("a{i}");
            let user = json!({"id":uid,"parentId":parent,"role":"user","content":request});
            let body = json!({"id":aid,"chat_id":"chat","model":"qwen3.6:35b-coding","user_message":user,"messages":[user]});
            env.routes.borrow_mut().remember(request, route.clone());
            env.turn.borrow_mut().clear();
            assert!(Rt::new(&env).dispatch(&obj_ref("loop"), &obj_ref("writer"), &body, &headers, &obj_ref("trace")).unwrap());
            if i == 0 {
                let mut chats = env.chats.borrow_mut();
                let history = &mut chats["chat"]["history"];
                history["messages"]["u1"] = json!({"id":"u1","role":"user","content":stopped,"parentId":"a0"});
                history["messages"]["stopped"] = json!({"id":"stopped","role":"assistant","content":reply,"done":true,"parentId":"u1"});
                if let Some(value) = marker {
                    history["messages"]["stopped"][crate::task_loop::completion::STOP_BEFORE_ANSWER] = json!(value);
                }
                history["currentId"] = json!("stopped");
                env.routes.borrow_mut().remember(stopped, route.clone());
            } else {
                let turn = env.turn.borrow();
                assert_eq!(turn["developer_receipt"]["workspace_slug"], format!("progetto-{}", &pycompat::text::sha256_hex(b"a0")[..12]));
                let brief = turn["developer_contract"]["request"].as_str().unwrap();
                assert!(brief.contains(seed) && brief.contains(current), "{brief}");
                assert_eq!(brief.contains(stopped), inherit, "{brief}");
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn existing_writer_turn_enters_normal_admission_with_its_selected_local_model() {
    let dir = std::fs::canonicalize(scratch("writer-project-admission")).unwrap().to_string_lossy().into_owned();
    let env = ChatFollowupEnv { projects: Some(dir.clone()), strict_cloud_fixture: true, defer_worker: true, ..Default::default() };
    let mut body = cloud_admission::routed_body("Build my requested Python program.", "chat", "m");
    let model = json!("qwen3.5:9b");
    body["model"] = model.clone();
    body.as_object_mut().unwrap().remove(crate::cloud_projects::JOB_KEY);
    let headers = json!({"authorization":"Bearer t","x-earendel-window":WINDOW});
    env.chats.replace(json!({"chat":{"models":[model],"history":{"messages":{"u":body["user_message"],"m":{
        "id":"m","parentId":"u","role":"assistant","content":"","done":true,"output":[]}}}}}));
    let rt = Rt::new(&env);
    env.turn.borrow_mut().extend(json!({"workspace_handoff":true,"message_id":"m","chat_id":"chat","auth":{"authorization":"Bearer t"},
        "window_id":WINDOW,"stopped_event":obj_ref("stopped"),"file_contract":{"suffix":".txt"}}).as_object().unwrap().clone());
    let apply = |headers: &Value| rt.adopt_file_turn(&obj_ref("loop"), &obj_ref("writer"), &body, headers,
        &obj_ref("trace"), &obj_ref("turn")).unwrap();
    let mut other = headers.clone(); other["authorization"] = json!("Bearer someone-else");
    assert!(!apply(&other));
    assert!(apply(&headers));
    let replies = env.project_test_replies.borrow();
    assert_eq!(replies.last().unwrap()[0], json!(200), "{replies:?}");
    drop(replies);
    assert_eq!(env.turn.borrow()["developer_job_model"],model);
    assert_eq!(env.chats.borrow()["chat"]["history"]["messages"]["m"]["model"],model);
    assert_eq!(env.turn.borrow()["task"],obj_ref("queued-job"));
    assert!(env.project_hold_requests.borrow().is_empty());
    assert!(!apply(&headers));
    assert_eq!(env.project_test_replies.borrow().len(),1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn separate_cli_in_a_window_project_has_its_own_interface_at_admission() {
    let root = std::fs::canonicalize(scratch("project-helper-interface")).unwrap();
    let env = ChatFollowupEnv { projects: Some(root.join("projects").to_str().unwrap().into()), ..Default::default() };
    env.chats.replace(json!({"chat":{"history":{"currentId":null,"messages":{}}}}));
    let headers = json!({"authorization":"Bearer t", "x-earendel-window":WINDOW});
    let route = json!({"route":"develop","runtime":"python","source":"model","graphical":true});
    for (n, request, parent) in [
        (0,"Build a Python window app.", None),
        (1,"Alongside this game I need a separate Lua utility named chorus.lua. It should print two consecutive lines for each command-line argument, with the original argument on both lines, preserving spaces inside each argument. The only download I want for this request is chorus.lua.",Some("a0")),
    ] {
        let uid = format!("u{n}");
        let aid = format!("a{n}");
        let user = json!({"id":uid,"parentId":parent,"role":"user","content":request});
        let body = json!({"id":aid,"chat_id":"chat","model":"qwen3.6:35b-coding","user_message":user,"messages":[user]});
        env.routes.borrow_mut().remember(request, route.clone());
        env.turn.borrow_mut().clear();
        assert!(Rt::new(&env).dispatch(&obj_ref("loop"), &obj_ref("writer"), &body, &headers, &obj_ref("trace")).unwrap());
        let turn = env.turn.borrow();
        let contract = &turn["developer_contract"];
        assert_eq!(contract["window_app"] == true, n == 0, "{contract}");
        assert_eq!(contract["runtime"], if n == 0 {"python"} else {"lua"});
        if n == 1 {
            assert_eq!(contract["continues"],true);
            assert_eq!(turn["developer_receipt"]["workspace_slug"], format!("progetto-{}", &pycompat::text::sha256_hex(b"a0")[..12]));
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn workspace_admission_preserves_the_refusal_in_the_receipt_and_message() {
    let env = ChatFollowupEnv::default();
    let rt = Rt::new(&env);
    let turn = obj_ref("turn");
    rt.require_workspace_admission(&turn, &json!({"ok":true})).unwrap();
    assert!(env.turn.borrow().get("developer_failure_reason").is_none());
    for (reported, expected) in [
        ("workspace_busy", "workspace_busy"),
        ("sandbox_unavailable", "sandbox_unavailable"),
        ("sandbox_probe_failed", "sandbox_probe_failed"),
        ("", "project_confinement_unavailable"),
        ("/private/path/from/a/backend", "project_confinement_unavailable"),
    ] {
        let refusal = rt.require_workspace_admission(&turn, &json!({"ok":false, "reason":reported})).unwrap_err();
        assert_eq!(refusal.message(), expected);
        assert_eq!(env.turn.borrow()["developer_failure_reason"], expected);
        let text = super::broken_job_text(expected, "");
        assert_ne!(text, super::broken_job_text("unknown", ""));
    }
    assert_ne!(super::broken_job_text("workspace_busy", ""), super::broken_job_text("sandbox_probe_failed", ""));
}

/// rc.18 walk (2026-12-09): a command-line counter of a folder's logs, whose only run was
/// `python3 -m unittest … && python3 conteggio_log.py "/…/Registri server"`, was delivered as «It is a
/// service in Python» (the folder's name «server» made the router's guess «backend») and with «During the
/// checks `…` printed `None`» (the run picked had no output, and Python's None was printed for it).
#[test]
fn a_program_run_once_on_a_folder_is_a_command_line_program_and_never_prints_none() {
    let dir = std::env::temp_dir().join(format!("earendel-rc18-kind-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    std::fs::write(dir.join("conteggio_log.py"), "print('x')\n").unwrap();
    let line = r#"python3 -m unittest discover -s tests -v && python3 conteggio_log.py "/private/tmp/prove/Registri server""#;
    let rows = vec![json!({"phase": "command", "ok": true, "exit_code": 0, "command": line, "with_stdin": false, "backend": "open",
        "stdout_head": "File .log letti: 3\n\nData  ERROR  WARN\n2026-12-01  2  6\n"})];
    let exists = |p: &str| p == "conteggio_log.py" || p == "tests" || p == "tests/test_conteggio_log.py";
    let run = super::delivery_run(&rows, &exists);
    assert!(run["command"].as_str().is_some_and(|c| c.starts_with("python3 conteggio_log.py")), "{run}");
    let contract = json!({"runtime": "python", "role": "backend", "needs_launch": false, "open_terminal": true,
        "request": "Scrivimi un programmino da terminale che conti gli ERROR nei file .log della cartella /private/tmp/prove/Registri server"});
    for english in [false, true] {
        earendel_i18n::FORCED.with(|f| f.set(Some(english)));
        let (what, how) = super::delivery_parts(&contract, None, &run, Some(&dir.to_string_lossy())).unwrap();
        earendel_i18n::FORCED.with(|f| f.set(None));
        let all = format!("{what}\n{}", how.join("\n"));
        assert!(!all.contains("None"), "{all}");
        assert!(what.contains(if english { "a command-line program in Python" } else { "un programma da riga di comando in Python" }), "{what}");
    }
    // A service the job started and reached is still one.
    let started = json!({"command": "python3 server.py", "chain": true, "service": true});
    let (what, _) = super::delivery_parts(&contract, None, &started, Some(&dir.to_string_lossy())).unwrap();
    assert!(what.contains("È un servizio in Python"), "{what}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// rc.18 gate 2 (2026-12-10), rows 2 and 3: two command-line tools headlined «It is a project in Python».
/// Row 2 («a little terminal tool… Run it on that folder») ran `python3 sensor_stats.py <folder>` and
/// printed, but its routing role was neither backend nor frontend and «terminal tool» was not read as a
/// command line. Row 3 (a working-days counter «a cui passo le due date») printed only from runs chained
/// with `;` (`…; echo "exit=$?"`), which no quoted run accepts, so it had no command and no kind. The
/// commands are the gate's own, from the jobs' journals.
#[test]
fn a_tool_that_ran_and_printed_is_a_command_line_program_whatever_the_role() {
    let base = std::env::temp_dir().join(format!("earendel-rc18-gate2-{}", std::process::id()));
    let folder = "/private/tmp/claude-501/s/549689745493/scratchpad/gate2/sensor-readings";
    let row = |line: &str, exit: i64, out: &str| json!({"phase": "command", "ok": exit == 0, "exit_code": exit, "command": line,
        "with_stdin": false, "backend": "open", "stdout_head": out});
    // Row 2.
    let sensors = base.join("sensors");
    std::fs::create_dir_all(&sensors).unwrap();
    for f in ["sensor_stats.py", "leggi_dati.py"] {
        std::fs::write(sensors.join(f), "print('x')\n").unwrap();
    }
    let rows2 = vec![
        row(&format!("ls -la {folder}/"), 0, "total 24\n"),
        row(&format!("cat {folder}/attic.csv; echo ---; cat {folder}/cellar.csv"), 0, "timestamp,temperature_c\n"),
        row(&format!("python3 sensor_stats.py {folder}"), 0,
            "attic: 25 readings, min 12.40 °C, max 23.70 °C, average 17.68 °C\ncellar: 20 readings, min 6.10 °C, max 17.00 °C, average 12.15 °C\n"),
        row("python3 -c \"\nimport csv\nprint(1)\n\"", 0, "attic 25 12.4 23.7 17.683999999999997\n"),
    ];
    let exists2 = |p: &str| p == "sensor_stats.py" || p == "leggi_dati.py";
    let run2 = super::delivery_run(&rows2, &exists2);
    let request2 = format!("I keep temperature logs from three sensors as CSV files, one file per sensor, in {folder}. Could you write me a little terminal tool that prints, for each sensor, how many readings there are and the lowest, highest and average temperature? Run it on that folder so I can see the numbers.");
    // Row 3.
    let days = base.join("days");
    std::fs::create_dir_all(&days).unwrap();
    std::fs::write(days.join("giorni_lavorativi.py"), "print('x')\n").unwrap();
    let rows3 = vec![
        row("python3 -c \"\ndef easter(year):\n    return year\nprint(easter(2026))\n\"", 1, ""),
        row("python3 -c \"\nfrom datetime import date\nprint(date(2026, 4, 5))\n\"", 0, "2026 2026-04-05\n"),
        row("python3 giorni_lavorativi.py 2026-12-01 2027-01-15 && echo --- && python3 giorni_lavorativi.py 01/12/2026 15/01/2027 && echo --- && python3 giorni_lavorativi.py 2026-12-01 2027-01-15 --help 2>&1 | head -5", 1,
            "Dal 01/12/2026 al 15/01/2027 (estremi compresi):\nGiorni lavorativi: 30\n"),
        row("python3 giorni_lavorativi.py 01/12/2026 15/01/2027 && echo --- && python3 giorni_lavorativi.py 2026-12-01 2027-01-15 && echo --- && python3 giorni_lavorativi.py 31/03/2026 20/04/2026 && echo --- && python3 giorni_lavorativi.py 2026-01-01 2026-01-10 && echo --- && python3 giorni_lavorativi.py 2026-12-31 2026-12-01; echo \"exit=$?\" && echo --- && python3 giorni_lavorativi.py 32/12/2026 15/01/2027; echo \"exit=$?\"", 0,
            "Dal 01/12/2026 al 15/01/2027 (estremi compresi):\nGiorni lavorativi: 30\n"),
        row("python3 -c \"\nfrom giorni_lavorativi import feste_tra\nprint(30)\n\"", 0, "30\n"),
    ];
    let exists3 = |p: &str| p == "giorni_lavorativi.py";
    let run3 = super::delivery_run(&rows3, &exists3);
    let request3 = "Devo sapere quanti giorni lavorativi ci sono tra due date, contando solo dal lunedì al venerdì e saltando le feste nazionali italiane (anche quelle mobili come Pasquetta). Fammi un programmino in Python a cui passo le due date, e dimmi quanti giorni lavorativi ci sono dal 1 dicembre 2026 al 15 gennaio 2027, estremi compresi.";
    // Row 5 (runtime «generic»): `roman.py` ran only inside a `for` loop, so it had no run either, and the
    // «un progetto» fallback overwrote the kind its request asked for («a command-line converter»).
    let roman = base.join("roman");
    std::fs::create_dir_all(&roman).unwrap();
    std::fs::write(roman.join("roman.py"), "print('x')\n").unwrap();
    let rows5 = vec![
        row("python3 -c \"\nimport roman\nprint('round-trip failures:', [])\n\"", 0, "round-trip failures: []\n"),
        row("for n in MCMXCIV 2026 IC MMXXVI; do\n  if [[ \"$n\" == *[0-9]* ]]; then cmd=\"to-roman $n\"; else cmd=\"from-roman $n\"; fi\n  echo \"--- $cmd\"; python3 roman.py $cmd; echo \"exit=$?\"\ndone\nfor bad in IIII VX IC; do\n  echo \"--- from-roman $bad\"; python3 roman.py from-roman \"$bad\"; echo \"exit=$?\"\ndone", 0,
            "--- from-roman MCMXCIV\n1994\nexit=0\n--- to-roman 2026\nMMXXVI\nexit=0\n"),
    ];
    let exists5 = |p: &str| p == "roman.py";
    let run5 = super::delivery_run(&rows5, &exists5);
    let request5 = "Can you put together a command-line converter between Roman numerals and ordinary numbers, working in both directions, that refuses malformed numerals such as IIII, VX or IC instead of guessing? Afterwards tell me what it answers for MCMXCIV, 2026 and IC.";
    assert!(earendel_core::developer_intent::requests_cli(request5));
    // A program sent to the background while another command printed is not one that printed and ended.
    let served = vec![row("python3 server.py 8000 & sleep 1; curl -s localhost:8000", 0, "<html>hi</html>\n")];
    assert_eq!(super::delivery_run(&served, &|p: &str| p == "server.py").get("printed"), None);
    for role in [json!("development"), Value::Null] {
        for english in [false, true] {
            let kind = if english { "It is a command-line program in Python." } else { "È un programma da riga di comando in Python." };
            earendel_i18n::FORCED.with(|f| f.set(Some(english)));
            let contract2 = json!({"runtime": "python", "role": role, "needs_launch": false, "open_terminal": true, "request": request2});
            let (what2, how2) = super::delivery_parts(&contract2, None, &run2, Some(&sensors.to_string_lossy())).unwrap();
            let contract3 = json!({"runtime": "python", "role": role, "needs_launch": false, "open_terminal": true, "request": request3});
            let (what3, how3) = super::delivery_parts(&contract3, None, &run3, Some(&days.to_string_lossy())).unwrap();
            earendel_i18n::FORCED.with(|f| f.set(None));
            assert!(what2.starts_with(kind), "{role} {what2}");
            assert!(what2.contains(&format!("python3 sensor_stats.py {folder}")), "{what2}");
            assert!(what3.starts_with(kind), "{role} {what3}");
            // No run of row 3 is shown: its exit 0 is `echo`'s, and the parts beside it tried wrong dates.
            let all3 = format!("{what3}\n{}", how3.join("\n"));
            assert!(!all3.contains("giorni_lavorativi.py 2026-12-31") && !all3.contains("32/12/2026"), "{all3}");
            assert!(!how2.is_empty(), "{role}");
            let contract5 = json!({"runtime": "generic", "role": role, "needs_launch": false, "open_terminal": true, "request": request5});
            earendel_i18n::FORCED.with(|f| f.set(Some(english)));
            let (what5, how5) = super::delivery_parts(&contract5, None, &run5, Some(&roman.to_string_lossy())).unwrap();
            earendel_i18n::FORCED.with(|f| f.set(None));
            let kind5 = if english { "It is a command-line program." } else { "È un programma da riga di comando." };
            assert!(what5.starts_with(kind5), "{role} {what5}");
            assert!(!format!("{what5}\n{}", how5.join("\n")).contains("roman.py from-roman"), "{what5}");
        }
    }
    // A request for a terminal tool asks for a command line, as «da terminale» and «da riga di comando» do.
    for request in [request2.as_str(), "Mi scrivi un programmino da terminale che conti le righe?", "Uno strumento da riga di comando per rinominare foto."] {
        assert!(earendel_core::developer_intent::requests_cli(request), "{request}");
    }
    let _ = std::fs::remove_dir_all(&base);
}
