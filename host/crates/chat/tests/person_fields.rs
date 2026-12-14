//! The person's profile fields a System Prompt reads (contract 1.34.0): `email`, `bio`, `gender` and
//! `birth_date` on `Settings.person`, as today's Settings › Account keeps them for `{{USER_EMAIL}}`,
//! `{{USER_BIO}}`, `{{USER_GENDER}}`, `{{USER_BIRTH_DATE}}` and `{{USER_AGE}}`; brought by the import.

mod common;

use common::*;
use earendel_chat::import;
use rusqlite::Connection;
use serde_json::{json, Value};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_profile_fields_are_kept_bounded_and_left_out_when_empty() {
    let (svc, _) = service("person-fields");
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    for key in ["email", "bio", "gender", "birth_date"] {
        assert!(s["person"].get(key).is_none(), "{key} left out when not set: {s}");
    }

    let long = "x".repeat(300);
    let person = json!({"name": "Giulia", "email": " g@example.org ", "bio": format!("Linea uno\nlinea due {long}"),
                        "gender": "donna", "birth_date": "1990-02-28"});
    let (status, s) = call(&svc, "PATCH", "/settings", json!({"person": person})).await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["person"]["email"], "g@example.org");
    assert_eq!(s["person"]["gender"], "donna");
    assert_eq!(s["person"]["birth_date"], "1990-02-28");
    let bio = s["person"]["bio"].as_str().unwrap();
    assert!(bio.starts_with("Linea uno linea due xxx") && bio.ends_with('…'), "one line, bounded as `about`: {bio}");
    assert_eq!(bio.chars().count(), earendel_chat::model::ABOUT_CHARS + 1);

    // A date that is not a real calendar day, or not YYYY-MM-DD, is refused by name; nothing changes.
    for bad in [json!("1990-02-30"), json!("1990-2-1"), json!("01/02/1990"), json!("1990-13-01"), json!(19900201)] {
        let (status, body) = call(&svc, "PATCH", "/settings", json!({"person": {"name": "Giulia", "birth_date": bad}})).await;
        assert_eq!((status, &body["error"]["field"]), (400, &json!("birth_date")), "{bad}: {body}");
    }
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["person"]["birth_date"], "1990-02-28");
    let (status, _) = call(&svc, "PATCH", "/settings", json!({"person": {"name": "Giulia", "birth_date": "2024-02-29"}})).await;
    assert_eq!(status, 200, "a leap day is a real day");

    // An empty text clears a field, as with the name; `person` is replaced whole.
    let (_, s) = call(&svc, "PATCH", "/settings", json!({"person": {"name": "Giulia", "email": "", "bio": "  ", "gender": "donna", "birth_date": ""}})).await;
    assert_eq!(s["person"], json!({"name": "Giulia", "call_name": "", "about": "", "gender": "donna"}), "{s}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_presentation_keeps_the_profile_fields() {
    let (svc, _) = service("person-fields-onboarding");
    call(&svc, "PATCH", "/settings", json!({"person": {"name": "Giulia", "gender": "donna", "birth_date": "1990-02-28"}})).await;
    let (status, body) = call(&svc, "POST", "/onboarding", json!({"name": "Giulia R.", "call_name": "", "about": "", "language": "it"})).await;
    assert_eq!(status, 200, "{body}");
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!((&s["person"]["name"], &s["person"]["gender"], &s["person"]["birth_date"]), (&json!("Giulia R."), &json!("donna"), &json!("1990-02-28")), "{s}");
}

fn webui_db(dir: &std::path::Path, email: &str) -> std::path::PathBuf {
    let db = dir.join("webui.db");
    let c = Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE chat (id TEXT PRIMARY KEY, user_id TEXT, title TEXT, created_at BIGINT, updated_at BIGINT, archived BOOLEAN,
           chat JSON, pinned BOOLEAN, folder_id TEXT);
         CREATE TABLE folder (id TEXT, parent_id TEXT, user_id TEXT, name TEXT, is_expanded BOOLEAN, created_at BIGINT, updated_at BIGINT);
         CREATE TABLE file (id TEXT PRIMARY KEY, filename TEXT, meta JSON, path TEXT);
         CREATE TABLE user (id TEXT PRIMARY KEY, name TEXT, email TEXT, role TEXT, settings JSON, info JSON, created_at BIGINT,
           bio TEXT, gender TEXT, date_of_birth DATE);",
    )
    .unwrap();
    c.execute("INSERT INTO user VALUES ('u2', 'Ospite', 'o@example.org', 'user', NULL, NULL, 1600000000, 'Not the person.', 'x', '1970-01-01')", []).unwrap();
    c.execute("INSERT INTO user VALUES ('u1', 'Giulia', ?1, 'admin', NULL, NULL, 1700000000, 'Scrivo romanzi.', 'donna', '1990-02-28')", [email]).unwrap();
    db
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_import_brings_the_admins_profile_where_nothing_is_set() {
    let dir = temp_dir("person-fields-src");
    let db = webui_db(&dir, "giulia@example.org");
    let (svc, _) = service("person-fields-import");
    call(&svc, "PATCH", "/settings", json!({"person": {"name": "Giulia", "gender": "scelto qui"}})).await;
    import::open_webui(&svc, &db, None, &dir.join("copy"), false).unwrap();
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["person"]["email"], "giulia@example.org", "{s}");
    assert_eq!(s["person"]["bio"], "Scrivo romanzi.");
    assert_eq!(s["person"]["birth_date"], "1990-02-28");
    assert_eq!(s["person"]["gender"], "scelto qui", "a field set here is kept");
    assert_eq!(s["person"]["name"], "Giulia");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_address_setup_made_for_the_chat_account_is_not_the_persons() {
    // Earendel's setup made the Open WebUI account `<slug>@earendel.local` (scripts/mac-setup.sh):
    // a login, not an address the person gave.
    let dir = temp_dir("person-fields-setup-src");
    let db = webui_db(&dir, "giulia@earendel.local");
    let (svc, _) = service("person-fields-setup");
    import::open_webui(&svc, &db, None, &dir.join("copy"), false).unwrap();
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert!(s["person"].get("email").is_none(), "{s}");
    assert_eq!(s["person"]["bio"], "Scrivo romanzi.");
}
