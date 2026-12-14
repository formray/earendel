//! The top-bar Controls over the person's defaults: `Settings.system_prompt` and `Settings.params`
//! (today's Settings › General › System Prompt and Advanced Parameters) under a chat's own
//! (`Conversation.system_prompt`, `.params`), merged as today's Open WebUI chat merges them
//! (`params.system ?? settings.system`, `{...settings.params, ...chat params}`); a refused parameter
//! named in `error.field`; the System Prompt's variables rendered with the values today's chat puts
//! in; the person's defaults and an old import's Controls brought over from Open WebUI.

mod common;

use common::*;
use earendel_chat::controls::{self, Now, Vars};
use earendel_chat::import;
use earendel_chat::model::ChatParams;
use rusqlite::Connection;
use serde_json::{json, Value};

fn vars() -> Vars {
    // Friday 4 December 2026, 09:05:07 in Rome.
    Vars {
        now: Now { year: 2026, month: 12, day: 4, weekday: 5, hour: 9, minute: 5, second: 7 },
        zone: "Europe/Rome".into(),
        language: "it".into(),
        name: "Giulia".into(),
        ..Vars::default()
    }
}

fn params(v: Value) -> ChatParams {
    serde_json::from_value(v).unwrap()
}

#[test]
fn the_chats_own_parameters_win_name_by_name_over_the_persons() {
    let person = params(json!({"temperature": 0.2, "top_k": 20, "stop": ["A"]}));
    let chat = params(json!({"temperature": 0.9, "seed": 7}));
    assert_eq!(controls::merged_params(&person, &chat), params(json!({"temperature": 0.9, "top_k": 20, "stop": ["A"], "seed": 7})));
    assert_eq!(controls::merged_params(&ChatParams::default(), &ChatParams::default()), ChatParams::default());
}

#[test]
fn the_chats_own_prompt_wins_and_a_blank_one_is_none() {
    assert_eq!(controls::system_prompt(Some("Persona."), Some("Chat.")), Some("Chat."));
    assert_eq!(controls::system_prompt(Some("Persona."), None), Some("Persona."));
    assert_eq!(controls::system_prompt(Some("Persona."), Some("  ")), Some("Persona."), "a blank chat prompt is none");
    assert_eq!(controls::system_prompt(Some(" "), None), None);
}

#[test]
fn the_date_time_weekday_and_name_variables_are_the_ones_todays_chat_puts_in() {
    let rendered = controls::render(
        "{{USER_NAME}} | {{CURRENT_DATE}} | {{CURRENT_TIME}} | {{CURRENT_DATETIME}} | {{CURRENT_WEEKDAY}} | {{CURRENT_TIMEZONE}} | {{USER_LANGUAGE}}",
        &vars(),
    );
    assert_eq!(rendered, "Giulia | 2026-12-04 | 09:05:07 | 2026-12-04 09:05:07 | Friday | Europe/Rome | it-IT");
    let english = Vars { language: "en".into(), ..vars() };
    assert_eq!(controls::render("{{USER_LANGUAGE}}", &english), "en-US");
}

#[test]
fn an_empty_profile_field_reads_as_todays_chat_reads_it() {
    // The page fills email and location with «Unknown»; the server's own template writes Python's
    // `str(None)` for the profile fields nobody filled, and nothing for groups.
    let rendered = controls::render("{{USER_EMAIL}}/{{USER_LOCATION}}/{{USER_BIO}}/{{USER_GENDER}}/{{USER_BIRTH_DATE}}/{{USER_AGE}}/[{{USER_GROUPS}}]", &vars());
    assert_eq!(rendered, "Unknown/Unknown/None/None/None/None/[]");
    let nameless = Vars { name: String::new(), ..vars() };
    assert_eq!(controls::render("{{USER_NAME}}", &nameless), "Unknown");
}

#[test]
fn profile_fields_given_are_rendered_and_the_age_follows_the_birthday() {
    let v = Vars {
        email: Some("giulia@example.org".into()),
        location: Some("Roma".into()),
        bio: Some("Fisica".into()),
        gender: Some("female".into()),
        birth_date: Some((1990, 12, 5)),
        ..vars()
    };
    let rendered = controls::render("{{USER_EMAIL}} {{USER_LOCATION}} {{USER_BIO}} {{USER_GENDER}} {{USER_BIRTH_DATE}} {{USER_AGE}}", &v);
    assert_eq!(rendered, "giulia@example.org Roma Fisica female 1990-12-05 35", "the birthday is tomorrow: still 35");
    let after = Vars { birth_date: Some((1990, 12, 4)), ..v };
    assert_eq!(controls::render("{{USER_AGE}}", &after), "36");
}

#[test]
fn chat_and_person_variables_without_a_value_leave_nothing_behind() {
    // Open WebUI's `{{chat.variables.x}}` and `{{user.variables.x}}` without a value (the chat's form,
    // the person's list: tests/variables.rs) render as the empty text today gives them.
    let rendered = controls::render(
        "a{{chat.variables.tone}}b{{ chat.variables.lang | select:options=[\"it\",\"en\"] }}c{{user.variables.team}}d{{chat.variables.}}e",
        &vars(),
    );
    assert_eq!(rendered, "abcd{{chat.variables.}}e", "a placeholder Open WebUI does not match stays as it is");
    assert_eq!(controls::render("{{{chat.variables.x}}}", &vars()), "{}", "the search goes on from the next character");
    // Python's `re.sub` with Open WebUI's two patterns gives these (computed 2026-12-04).
    for (template, today) in [
        ("{{chat.variables.a }}", ""),
        ("{{ chat.variables.a x}}", "{{ chat.variables.a x}}"),
        ("{{chat.variables.a|}}", ""),
        ("{{chat.variables.a | b } }}", "{{chat.variables.a | b } }}"),
        ("{{chat.variables.a}", "{{chat.variables.a}"),
        ("{{\tuser.variables.k\n}}", ""),
        ("x{{chat.variables.a{b}}y", "xy"),
        ("{{chat.variables.é}}", ""),
        ("{{chat.variables.a|b}}}", "}"),
        ("{{ {{chat.variables.a}}", "{{ "),
    ] {
        assert_eq!(controls::render(template, &vars()), today, "{template:?}");
    }
}

#[test]
fn the_prompt_the_model_reads_is_rendered_and_none_when_it_says_nothing() {
    assert_eq!(controls::rendered_prompt(Some("Chiamami {{USER_NAME}}."), &vars()).as_deref(), Some("Chiamami Giulia."));
    assert_eq!(controls::rendered_prompt(Some("{{chat.variables.x}}"), &vars()), None);
    assert_eq!(controls::rendered_prompt(None, &vars()), None);
}

#[test]
fn now_is_read_from_local_seconds() {
    // 2026-12-04 09:05:07 as seconds of the local clock (UTC epoch + the zone's offset).
    let now = Now::from_local_seconds(1_796_342_400 + 9 * 3600 + 5 * 60 + 7);
    assert_eq!(now, Now { year: 2026, month: 12, day: 4, weekday: 5, hour: 9, minute: 5, second: 7 });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_persons_defaults_are_kept_on_settings() {
    let (svc, _) = service("controls-settings");
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!((s.get("system_prompt"), &s["params"]), (None, &json!({})), "none set: {s}");

    let given = json!({"temperature": 0.3, "num_predict": 400, "stop": ["FINE"]});
    let (status, s) = call(&svc, "PATCH", "/settings", json!({"system_prompt": "Rispondi breve.", "params": given})).await;
    assert_eq!(status, 200, "{s}");
    assert_eq!((&s["system_prompt"], &s["params"]), (&json!("Rispondi breve."), &given));
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!((&s["system_prompt"], &s["params"]), (&json!("Rispondi breve."), &given), "kept");

    // `params` replaces the whole set; a blank prompt, or null, clears it.
    let (_, s) = call(&svc, "PATCH", "/settings", json!({"params": {"seed": 1}, "system_prompt": "  "})).await;
    assert_eq!((s.get("system_prompt"), &s["params"]), (None, &json!({"seed": 1})), "{s}");
    let (_, s) = call(&svc, "PATCH", "/settings", json!({"system_prompt": "x"})).await;
    assert_eq!(s["params"], json!({"seed": 1}), "a patch without params leaves them");
    let (_, s) = call(&svc, "PATCH", "/settings", json!({"system_prompt": null, "params": {}})).await;
    assert_eq!((s.get("system_prompt"), &s["params"]), (None, &json!({})), "{s}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_parameter_is_named_in_the_error() {
    let (svc, _) = service("controls-refused");
    let conv = conversation(&svc).await;
    for (bad, field) in [
        (json!({"params": {"num_ctx": 4096}}), "num_ctx"),
        (json!({"params": {"temperature": "hot"}}), "temperature"),
        (json!({"params": {"top_p": 0.9, "top_k": 1.5}}), "top_k"),
        (json!({"params": {"stop": "FINE"}}), "stop"),
        (json!({"params": [1]}), "params"),
        (json!({"system_prompt": 3}), "system_prompt"),
    ] {
        for path in ["/settings".to_string(), format!("/conversations/{conv}")] {
            let (status, body) = call(&svc, "PATCH", &path, bad.clone()).await;
            assert_eq!((status, &body["error"]["code"], &body["error"]["field"]), (400, &json!("invalid"), &json!(field)), "{path} {bad} -> {body}");
        }
    }
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["params"], json!({}), "unchanged by a refused patch");
}

fn webui_db(dir: &std::path::Path) -> std::path::PathBuf {
    let db = dir.join("webui.db");
    let c = Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE chat (id TEXT PRIMARY KEY, user_id TEXT, title TEXT, created_at BIGINT, updated_at BIGINT, archived BOOLEAN,
           chat JSON, pinned BOOLEAN, folder_id TEXT);
         CREATE TABLE folder (id TEXT, parent_id TEXT, user_id TEXT, name TEXT, is_expanded BOOLEAN, created_at BIGINT, updated_at BIGINT);
         CREATE TABLE file (id TEXT PRIMARY KEY, filename TEXT, meta JSON, path TEXT);
         CREATE TABLE user (id TEXT PRIMARY KEY, name TEXT, email TEXT, role TEXT, settings JSON, info JSON, created_at BIGINT);",
    )
    .unwrap();
    // The chat's own prompt is `params.system`; its top-level `system` is the person's default the
    // page copied when the chat was made, which today's page never reads back.
    let chat = json!({"system": "Person's default, copied.", "params": {"temperature": 0.6},
                      "history": {"currentId": "m1", "messages": {"m1": {"id": "m1", "parentId": null, "role": "user", "content": "Hi", "timestamp": 1700000500}}}});
    c.execute("INSERT INTO chat VALUES ('C', 'u1', 'Chat C', 1700000500, 1700000500, 0, ?1, 0, NULL)", [chat.to_string()]).unwrap();
    let person = json!({"ui": {"system": "Sono Giulia, rispondi in italiano.", "params": {"temperature": "0.4", "max_tokens": 900, "num_ctx": 8192}}});
    let other = json!({"ui": {"system": "Not the person's.", "params": {}}});
    c.execute("INSERT INTO user VALUES ('u2', 'Ospite', 'o@example.org', 'user', ?1, NULL, 1600000000)", [other.to_string()]).unwrap();
    c.execute("INSERT INTO user VALUES ('u1', 'Giulia', 'g@example.org', 'admin', ?1, NULL, 1700000000)", [person.to_string()]).unwrap();
    db
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_import_brings_the_persons_defaults_and_reads_a_chats_own_prompt_only() {
    let dir = temp_dir("controls-import-src");
    let db = webui_db(&dir);
    let (svc, _) = service("controls-import");
    import::open_webui(&svc, &db, None, &dir.join("copy"), false).unwrap();
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!((&s["system_prompt"], &s["params"]), (&json!("Sono Giulia, rispondi in italiano."), &json!({"temperature": 0.4, "num_predict": 900})), "the admin's: {s}");
    let (_, list) = call(&svc, "GET", "/conversations", Value::Null).await;
    let c = list["conversations"].as_array().unwrap().iter().find(|c| c["title"] == "Chat C").unwrap().clone();
    assert_eq!((c.get("system_prompt"), &c["params"]), (None, &json!({"temperature": 0.6})), "no prompt of its own: {c}");

    // The person's own 0.6.0 choices are never overwritten by a later import.
    call(&svc, "PATCH", "/settings", json!({"system_prompt": "Scelto qui.", "params": {"seed": 2}})).await;
    import::open_webui(&svc, &db, None, &dir.join("copy2"), false).unwrap();
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!((&s["system_prompt"], &s["params"]), (&json!("Scelto qui."), &json!({"seed": 2})));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_imported_before_the_controls_gets_its_own_once() {
    let dir = temp_dir("controls-backfill-src");
    let db = webui_db(&dir);
    let c = Connection::open(&db).unwrap();
    let with_prompt = json!({"params": {"system": "Rispondi in rima.", "top_k": 30},
                             "history": {"currentId": "m1", "messages": {"m1": {"id": "m1", "parentId": null, "role": "user", "content": "Hi", "timestamp": 1700000600}}}});
    c.execute("INSERT INTO chat VALUES ('D', 'u1', 'Chat D', 1700000600, 1700000600, 0, ?1, 0, NULL)", [with_prompt.to_string()]).unwrap();
    drop(c);
    let state = temp_dir("controls-backfill");
    let open = || earendel_chat::ChatService::open(&state, earendel_chat::service::Config::default(), std::sync::Arc::new(Scripted { release: Default::default() })).unwrap();
    let svc = open();
    import::open_webui(&svc, &db, None, &dir.join("copy"), false).unwrap();
    // The store as 1.30 imports left it: the Controls only in `extra`, schema version 5 (without the
    // variables column migration 7 adds, nor the messages' refs of 8, skills of 9 and reasoning of 10).
    svc.store()
        .conn()
        .execute_batch("UPDATE conversations SET system_prompt = NULL, params = NULL; ALTER TABLE conversations DROP COLUMN variables; ALTER TABLE messages DROP COLUMN refs; ALTER TABLE messages DROP COLUMN skills; ALTER TABLE messages DROP COLUMN reasoning; PRAGMA user_version = 5;")
        .unwrap();
    drop(svc);
    let svc = open();
    let (_, list) = call(&svc, "GET", "/conversations", Value::Null).await;
    let of = |title: &str| list["conversations"].as_array().unwrap().iter().find(|c| c["title"] == title).unwrap().clone();
    let d = of("Chat D");
    assert_eq!((&d["system_prompt"], &d["params"]), (&json!("Rispondi in rima."), &json!({"top_k": 30})), "{d}");
    let c = of("Chat C");
    assert_eq!((c.get("system_prompt"), &c["params"]), (None, &json!({"temperature": 0.6})), "{c}");
    // A chat made here is left alone.
    let mine = conversation(&svc).await;
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{mine}"), Value::Null).await;
    assert_eq!(snap["conversation"]["params"], json!({}));
}
