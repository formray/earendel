//! Rust tests for the Python tests that patch internals the bridge cannot reach
//! (`patch.object(Workspace, 'import_copied_data' | '_atomic', ...)`), with the same names, plus
//! the controller paths they rely on.

use super::*;
use earendel_data::pyjson::Val;
use std::cell::RefCell;
use std::sync::Arc;

const WINDOW: &str = "11111111-1111-4111-8111-111111111111";
const OTHER_WINDOW: &str = "22222222-2222-4222-8222-222222222222";
const SQL: &str = "ALTER TABLE contacts ADD COLUMN canonical_email TEXT; UPDATE contacts SET canonical_email=lower(trim(email));";

struct Fixture {
    base: PathBuf,
    controller: ProjectSessions,
    project_id: Value,
    database: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn s(v: &str) -> Value {
    Value::String(v.into())
}

fn create_database(path: &Path, version: i64) {
    let script = format!(
        "PRAGMA user_version={version}; CREATE TABLE contacts(id INTEGER PRIMARY KEY,name TEXT,email TEXT); \
         INSERT INTO contacts VALUES(1,'Synthetic Ada',' ADA@example.invalid ');"
    );
    let status = std::process::Command::new("/usr/bin/sqlite3").arg(path).arg(script).status().expect("sqlite3");
    assert!(status.success());
}

fn fixture() -> Fixture {
    let base = std::env::temp_dir().join(format!("earendel-sessions-test-{}", crate::resident_model::io::uuid4_hex()));
    std::fs::create_dir_all(&base).unwrap();
    let base = base.canonicalize().unwrap();
    let original = base.join("original-project");
    std::fs::create_dir(&original).unwrap();
    std::fs::write(original.join("index.html"), "<title>Selected project</title>").unwrap();
    std::fs::write(original.join("app.mjs"), "export const original = true;").unwrap();
    let database = base.join("closed.sqlite");
    create_database(&database, 1);
    let host = HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let controller = ProjectSessions::new(&base.join("projects"), &base.join("native-access"), host, PathBuf::from("earendel-migrate"));
    controller.prepare().unwrap();
    let project = controller.import_selected(&s("account"), &s(WINDOW), &s(&original.to_string_lossy())).unwrap();
    let project_id = project["project_id"].clone();
    Fixture { base, controller, project_id, database }
}

/// Records every `stop` by resource id.
#[derive(Default)]
struct Recorder {
    stops: Mutex<Vec<Value>>,
}

impl Resources for Recorder {
    fn open(&self, _: &Path) -> Res<ResourceId> {
        Ok(s("workspace"))
    }
    fn new_api(&self, _: &ResourceId) -> Res<ResourceId> {
        Ok(s("api"))
    }
    fn start_api(&self, _: &ResourceId) -> Res<ResourceId> {
        Ok(s("lease"))
    }
    fn new_preview(&self, _: &ResourceId, _: Option<&ResourceId>) -> Res<ResourceId> {
        Ok(s("preview"))
    }
    fn start_preview(&self, _: &ResourceId) -> Res<Map<String, Value>> {
        Ok(Map::new())
    }
    fn stop(&self, resource: &ResourceId) -> Res<()> {
        self.stops.lock().unwrap().push(resource.clone());
        Ok(())
    }
}

impl Recorder {
    fn count(&self, id: &str) -> usize {
        self.stops.lock().unwrap().iter().filter(|v| v.as_str() == Some(id)).count()
    }
}

fn selected(f: &Fixture, resources: &dyn Resources, path: &Path) -> Res<Value> {
    f.controller
        .import_selected_data(resources, &s("account"), &s(WINDOW), &f.project_id, &s(&path.to_string_lossy()), &Value::Bool(true))
        .map(|v| v["selected_data"].clone())
}

fn binding(f: &Fixture) -> Option<Value> {
    f.controller.migration_binding(&s("account"), &f.project_id).unwrap()
}

fn workspace_root(f: &Fixture) -> PathBuf {
    let (workspace, _) = f.controller.project(&s("account"), &f.project_id).unwrap();
    workspace.root().to_path_buf()
}

fn promote(f: &Fixture, binding: &Value) {
    let root = workspace_root(f);
    let store = earendel_data::DataStore::new(&root).unwrap();
    let private = f.base.join("owned-stage");
    let _ = std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(&private);
    let version = binding["current"]["user_version"].as_i64().unwrap();
    let migration = store.prepare_migration(binding["data_id"].as_str().unwrap(), Some(SQL), &private, version, None).unwrap();
    let actual = earendel_data::run_stage_for_test(&migration, None, 30.0);
    assert!(actual.get("ok").is_some_and(Val::truthy));
    let execution = Val::dict(vec![
        ("ok", actual.get("ok").unwrap().clone()),
        ("exit_code", Val::int(0)),
        ("cancelled", Val::Bool(false)),
        ("timed_out", Val::Bool(false)),
        ("stdout", Val::str(earendel_data::pyjson::dumps(&actual, false))),
        ("stderr", Val::str("")),
    ]);
    store.promote(&migration, &execution, None).unwrap();
}

#[test]
fn test_stops_only_project_owned_resources_before_import_and_rollback() {
    let f = fixture();
    let resources = Arc::new(Recorder::default());
    let root = workspace_root(&f).to_string_lossy().into_owned();
    let owned = |name: &str| Owned { root: root.clone(), preview: Some(s(&format!("{name}-preview"))), api: Some(s(&format!("{name}-api"))) };
    let other = Owned {
        root: f.base.join("other-project").to_string_lossy().into_owned(),
        preview: Some(s("other-preview")),
        api: Some(s("other-api")),
    };
    {
        let mut state = f.controller.lock();
        state.set(("account".into(), WINDOW.into()), owned("selected"));
        state.set(("account".into(), OTHER_WINDOW.into()), other);
    }
    // `after_stop`: the project's own resources are stopped before the copy, the others never.
    let seen = Arc::new(Mutex::new(Vec::new()));
    {
        let seen = seen.clone();
        let recorder = resources.clone();
        f.controller.hooks.lock().unwrap().before_import = Some(Box::new(move || {
            seen.lock().unwrap().push((
                recorder.count("selected-preview"),
                recorder.count("selected-api"),
                recorder.count("other-preview"),
                recorder.count("other-api"),
            ));
        }));
    }
    let first = selected(&f, &*resources, &f.database).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![(1, 1, 0, 0)]);
    promote(&f, &first);
    f.controller.lock().set(("account".into(), WINDOW.into()), owned("selected"));
    f.controller.rollback_selected_data(&*resources, &s("account"), &s(WINDOW), &f.project_id).unwrap();
    assert_eq!(resources.count("selected-preview"), 2);
    assert_eq!(resources.count("selected-api"), 2);
    assert_eq!(resources.count("other-preview"), 0);
    assert_eq!(resources.count("other-api"), 0);
    let state = f.controller.lock();
    assert_eq!(state.previews.len(), 1);
    assert_eq!(state.previews[0].0 .1, OTHER_WINDOW);
}

#[test]
fn test_failed_import_and_reference_publication_preserve_selection_first_retry() {
    let f = fixture();
    let first = selected(&f, &NoResources, &f.database).unwrap();
    let broken = f.base.join("broken.sqlite");
    std::fs::write(&broken, b"not a database").unwrap();
    let error = selected(&f, &NoResources, &broken).unwrap_err();
    assert!(error.is("DataError"), "{error:?}");
    assert_eq!(binding(&f), Some(first.clone()));
    // `patch.object(Workspace, '_atomic', side_effect=OSError('injected disk failure'))`
    f.controller.hooks.lock().unwrap().atomic_fails = true;
    let error = selected(&f, &NoResources, &f.database).unwrap_err();
    assert!(error.is("OSError"), "{error:?}");
    f.controller.hooks.lock().unwrap().atomic_fails = false;
    assert_eq!(binding(&f), Some(first.clone()));
    let data = workspace_root(&f).join(".earendel/data");
    let directories: Vec<PathBuf> = std::fs::read_dir(&data).unwrap().map(|e| e.unwrap().path()).collect();
    let retry = selected(&f, &NoResources, &f.database).unwrap();
    assert_ne!(retry["data_id"], first["data_id"]);
    assert_eq!(binding(&f), Some(retry));
    assert!(directories.iter().all(|path| path.exists()));
}

#[test]
fn native_authority_rejects_account_window_and_key_mismatch() {
    let f = fixture();
    let key = Value::String(std::fs::read_to_string(&f.controller.key_path).unwrap());
    f.controller.authorize(&s("account"), &s(WINDOW), &key).unwrap();
    for (user, window, k) in [
        (s("account"), s(WINDOW), s("")),
        (s("account"), s(WINDOW), s(&"0".repeat(64))),
        (s("account"), s("other-window"), key.clone()),
        (s(""), s(WINDOW), key.clone()),
        (Value::Null, s(WINDOW), key.clone()),
        (s(&"u".repeat(129)), s(WINDOW), key.clone()),
    ] {
        let error = f.controller.authorize(&user, &window, &k).unwrap_err();
        assert_eq!(error.message, "native_selection_required");
    }
    std::fs::set_permissions(&f.controller.key_path, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    let again = ProjectSessions::new(&f.controller.base, &f.controller.key_path, f.controller.host.clone(), PathBuf::new());
    assert_eq!(again.prepare().unwrap_err().message, "unsafe_native_access");
}

#[test]
fn start_failure_retains_cleanup_authority_until_stop_succeeds() {
    struct Failing {
        stops: RefCell<usize>,
    }
    impl Resources for Failing {
        fn open(&self, _: &Path) -> Res<ResourceId> {
            Ok(s("ws"))
        }
        fn new_api(&self, _: &ResourceId) -> Res<ResourceId> {
            Ok(s("api"))
        }
        fn start_api(&self, _: &ResourceId) -> Res<ResourceId> {
            Ok(s("lease"))
        }
        fn new_preview(&self, _: &ResourceId, _: Option<&ResourceId>) -> Res<ResourceId> {
            Ok(s("preview"))
        }
        fn start_preview(&self, _: &ResourceId) -> Res<Map<String, Value>> {
            Err(SessError::new("PreviewError", "preview_index_missing"))
        }
        fn stop(&self, _: &ResourceId) -> Res<()> {
            *self.stops.borrow_mut() += 1;
            if *self.stops.borrow() == 1 {
                return Err(SessError::new("PreviewError", "preview_stop_pending"));
            }
            Ok(())
        }
    }
    let f = fixture();
    let failing = Failing { stops: RefCell::new(0) };
    let error = f.controller.start_preview(&failing, &s("account"), &s(WINDOW), &f.project_id).unwrap_err();
    // The cleanup error replaces the start error, and the entry stays for an explicit Stop.
    assert_eq!(error.message, "preview_stop_pending");
    assert_eq!(f.controller.lock().previews.len(), 1);
    f.controller.stop_window(&failing, &s(WINDOW), Some(&s("account"))).unwrap();
    assert!(f.controller.lock().previews.is_empty());
}

#[test]
fn paths_follow_pure_posix_path() {
    for (text, expected) in [("", "."), ("a//b/", "a/b"), ("//x", "//x"), ("///x", "/x"), ("/a/./b/../c", "/a/b/../c"), (".", ".")] {
        assert_eq!(paths::normalize(text), expected, "{text:?}");
    }
    assert_eq!(paths::name("/"), "");
    assert_eq!(paths::name("/a/.."), "..");
}

/// test_real_preview_revoked_before_edit_and_first_preview_recovery on the Rust preview port.
#[test]
fn real_preview_on_native_resources_is_revoked_by_project_stop() {
    use std::io::{Read, Write};
    let f = fixture();
    let native = NativeResources::new(f.controller.host.clone(), PathBuf::from("earendel-migrate"));
    let first = f.controller.start_preview(&native, &s("account"), &s(WINDOW), &f.project_id).unwrap();
    assert_eq!(first["api_connected"], Value::Bool(false));
    let url = first["url"].as_str().unwrap().to_string();
    let address = url.trim_start_matches("http://").trim_end_matches('/').to_string();
    let get = || -> std::io::Result<String> {
        let mut stream = std::net::TcpStream::connect(&address)?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(3)))?;
        stream.write_all(format!("GET / HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n").as_bytes())?;
        let mut out = String::new();
        stream.read_to_string(&mut out)?;
        Ok(out)
    };
    let body = get().unwrap();
    assert!(body.contains("<title>Selected project</title>"), "{body}");
    let root = workspace_root(&f);
    f.controller.stop_project(&native, &root.to_string_lossy()).unwrap();
    assert!(f.controller.lock().previews.is_empty());
    assert!(get().is_err() || get().unwrap().is_empty());
    let (mut workspace, _) = f.controller.project(&s("account"), &f.project_id).unwrap();
    workspace.write_file("index.html", "<html><title>Edited copy</title></html>").unwrap();
    let next = f.controller.start_preview(&native, &s("account"), &s(WINDOW), &f.project_id).unwrap();
    assert_ne!(first["source_fingerprint"], next["source_fingerprint"]);
    f.controller.stop_window(&native, &s(WINDOW), Some(&s("account"))).unwrap();
    assert!(f.controller.lock().previews.is_empty());
}

/// S4 row 23 (2026-10-29): Progetti locali listed only imported folders, so "Copia nome per la
/// chat" could not be used for any project Arc made.
#[test]
fn projects_arc_made_are_listed_next_to_imported_ones() {
    let f = fixture();
    let owner = f.controller.owner(&s("account")).unwrap();
    let made = owner.join("progetto-0123456789ab");
    std::fs::create_dir_all(made.join(".earendel")).unwrap();
    std::fs::write(made.join("main.rs"), "fn main() {}").unwrap();
    std::fs::write(made.join(".earendel/ARC.md"), "# ARC.md").unwrap();
    // An owned project can be selected for cloud consent before its first source is written.
    std::fs::create_dir_all(owner.join("progetto-ba9876543210/build")).unwrap();
    let projects = f.controller.list_projects(&s("account")).unwrap()["projects"].as_array().unwrap().clone();
    let ids: Vec<&str> = projects.iter().map(|p| p["project_id"].as_str().unwrap()).collect();
    assert!(ids.contains(&f.project_id.as_str().unwrap()), "{ids:?}");
    assert!(ids.contains(&"progetto-0123456789ab"), "{ids:?}");
    assert!(ids.contains(&"progetto-ba9876543210"), "{ids:?}");
    let arc = projects.iter().find(|p| p["project_id"] == json!("progetto-0123456789ab")).unwrap();
    assert_eq!((&arc["file_count"], &arc["excluded_count"]), (&json!(1), &json!(0)));
    let name = arc["name"].as_str().unwrap();
    assert!(name.starts_with("Arc · ") && name.ends_with("main.rs"), "{name}");
    // The kind lets the window suggest a request that fits: the fixture has a page, this a .rs.
    assert_eq!(arc["kind"], "rust");
    let imported = projects.iter().find(|p| p["project_id"] == f.project_id).unwrap();
    assert_eq!(imported["kind"], "web");
    // Where each comes from (0.4.0, coordinator 2026-12-04): the window turns static analysis off on
    // a project Arc made, which has no owner receipt to analyse.
    let empty = projects.iter().find(|p| p["project_id"] == json!("progetto-ba9876543210")).unwrap();
    assert_eq!((&imported["imported"], &arc["imported"], &empty["imported"]), (&json!(true), &json!(false), &json!(false)));
    assert!(f.controller.list_projects(&s("another")).unwrap()["projects"].as_array().unwrap().is_empty());
}

/// 0.4.0 (coordinator, 2026-12-04): Preview, Import data and Inspect data are on for every selected
/// project, but a project Arc made has no `.earendel/import.json` and each answered
/// `project_not_found`. They work on it as on an imported one; a made-up id is still not found.
#[test]
fn preview_and_data_work_on_a_project_arc_made() {
    let f = fixture();
    let user = s("account");
    let owner = f.controller.owner(&user).unwrap();
    let made = owner.join("progetto-0123456789ab");
    std::fs::create_dir_all(&made).unwrap();
    std::fs::write(made.join("index.html"), "<title>Arc page</title>").unwrap();
    let id = s("progetto-0123456789ab");
    let resources = Recorder::default();
    let preview = f.controller.start_preview(&resources, &user, &s(WINDOW), &id);
    assert!(preview.is_ok(), "preview: {:?}", preview.err().map(|e| e.message));
    assert_eq!(f.controller.migration_binding(&user, &id).unwrap(), None, "inspect before any data");
    let imported = f
        .controller
        .import_selected_data(&resources, &user, &s(WINDOW), &id, &s(&f.database.to_string_lossy()), &Value::Bool(true))
        .unwrap();
    assert!(imported["selected_data"].is_object(), "{imported}");
    assert!(f.controller.inspect_selected_data(&user, &id).unwrap()["selected_data"].is_object());
    // Rollback reaches the copied data and answers as on the imported project in the same state
    // (a copy no migration changed has nothing to go back to).
    selected(&f, &resources, &f.database).unwrap();
    let arc = f.controller.rollback_selected_data(&resources, &user, &s(WINDOW), &id).unwrap_err().message;
    let imported = f.controller.rollback_selected_data(&resources, &user, &s(WINDOW), &f.project_id).unwrap_err().message;
    assert_eq!((arc.as_str(), imported.as_str()), ("previous_unavailable", "previous_unavailable"));
    let missing = s("progetto-ffffffffffff");
    for result in [
        f.controller.start_preview(&resources, &user, &s(WINDOW), &missing).map(|_| ()),
        f.controller.migration_binding(&user, &missing).map(|_| ()),
        f.controller.rollback_selected_data(&resources, &user, &s(WINDOW), &missing).map(|_| ()),
    ] {
        assert!(result.unwrap_err().message == "project_not_found");
    }
    // Another account never reaches this folder.
    assert!(f.controller.migration_binding(&s("another"), &id).unwrap_err().message == "project_not_found");
}

#[test]
fn project_choices_only_show_owned_roots_and_import_names() {
    let f = fixture();
    let user = s("account");
    let owner = f.controller.owner(&user).unwrap();
    let imported = json!({"project_id": f.project_id, "name": "original-project"});
    let arc_id = "progetto-0123456789ab";
    std::fs::create_dir(owner.join(arc_id)).unwrap();
    let outside = f.base.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, owner.join("progetto-aaaaaaaaaaaa")).unwrap();
    let data = f.controller.project_choices(&user).unwrap();
    let rows = data["projects"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.contains(&imported));
    assert!(rows.contains(&json!({"project_id": arc_id, "name": arc_id})));
    assert_eq!(f.controller.project_choices(&s("another")).unwrap(), json!({"projects":[]}));
}

/// Live 2026-11-30 (de314b63): Background activity's heading read «MAIN.JS, PACKAGE.JSON E ALTRI 2» in
/// the English app. The name of a project Arc made counts its other files in the app's language.
#[test]
fn an_arc_project_s_name_counts_its_other_files_in_the_app_s_language() {
    let f = fixture();
    let owner = f.controller.owner(&s("account")).unwrap();
    let made = owner.join("progetto-a1b2c3d4e5f6");
    std::fs::create_dir_all(made.join("public")).unwrap();
    for file in ["main.js", "package.json", "public/index.html", "README.md"] {
        std::fs::write(made.join(file), "x").unwrap();
    }
    let name = |english: bool| {
        crate::language::FORCED.with(|v| v.set(Some(english)));
        let projects = f.controller.list_projects(&s("account")).unwrap()["projects"].as_array().unwrap().clone();
        crate::language::FORCED.with(|v| v.set(None));
        projects.iter().find(|p| p["project_id"] == json!("progetto-a1b2c3d4e5f6")).unwrap()["name"].as_str().unwrap().to_string()
    };
    let english = name(true);
    assert!(english.ends_with(" · README.md, main.js and 2 more"), "{english}");
    let italian = name(false);
    assert!(italian.ends_with(" · README.md, main.js e altri 2"), "{italian}");
}

/// An Arc job on the project as the journal records it: baseline, the change, the end manifest.
fn journaled_job(root: &Path, path: &str, text: &str) -> String {
    let manifest = |root: &Path| -> earendel_job::journal::Manifest {
        let ws = Workspace::new(root, &HostConfig { python: "/usr/bin/python3".into(), support_dir: None }).unwrap();
        ws.list_files().unwrap().iter().map(|r| (r.path.clone(), r.sha256.clone())).collect()
    };
    let id = earendel_job::journal::new_job_id();
    let journal = earendel_job::journal::Journal::start(root, &id, json!({"request": "cambia"}), &manifest(root)).unwrap();
    std::fs::write(root.join(path), text).unwrap();
    journal.end("delivered", &Value::Null, Some(&manifest(root)));
    id
}

#[test]
fn review_and_restore_of_the_last_job_belong_to_the_account_and_refuse_outside_changes() {
    let f = fixture();
    let resources = Recorder::default();
    let root = workspace_root(&f);
    let job_id = journaled_job(&root, "app.mjs", "export const original = false;");
    let review = f.controller.review_last_job(&s("account"), &f.project_id).unwrap();
    assert_eq!((review["job_id"].clone(), review["project_id"].clone()), (s(&job_id), f.project_id.clone()));
    assert_eq!(review["files"][0]["path"], s("app.mjs"));
    // Another account does not see the project; a malformed id is refused before any lookup.
    assert_eq!(f.controller.review_last_job(&s("other"), &f.project_id).unwrap_err().message, "project_not_found");
    assert_eq!(f.controller.review_last_job(&s("account"), &s("../x")).unwrap_err().message, "invalid_project");
    let restore = |id: &str| f.controller.restore_last_job(&resources, &s("account"), &s(WINDOW), &f.project_id, &s(id));
    assert_eq!(restore("../../x").unwrap_err().message, "invalid_project_request");
    // A change outside Arc after the job: refused, with the paths, nothing touched.
    std::fs::write(root.join("app.mjs"), "export const mine = 1;").unwrap();
    let refused = restore(&job_id).unwrap_err();
    assert!(refused.is("RestoreRefused"));
    let body: Value = serde_json::from_str(&refused.message).unwrap();
    assert_eq!(body, json!({"reason": "changed_outside_arc", "paths": ["app.mjs"]}));
    assert_eq!(std::fs::read_to_string(root.join("app.mjs")).unwrap(), "export const mine = 1;");
    std::fs::write(root.join("app.mjs"), "export const original = false;").unwrap();
    let restored = restore(&job_id).unwrap();
    assert_eq!(restored["restored"], json!([{"path": "app.mjs", "op": "reverted"}]));
    assert_eq!(std::fs::read_to_string(root.join("app.mjs")).unwrap(), "export const original = true;");
}

/// Hermes study, point 6, through the controller: the undo that skips a file changed outside Arc,
/// its redo, and the options' validation.
#[test]
fn the_undo_can_skip_changed_files_and_be_redone() {
    let f = fixture();
    let resources = Recorder::default();
    let root = workspace_root(&f);
    let job_id = journaled_job(&root, "app.mjs", "export const original = false;");
    let undo = |body: Value| f.controller.restore_job(&resources, &s("account"), &s(WINDOW), &f.project_id, &body);
    assert_eq!(undo(json!({"project_id": f.project_id, "job_id": job_id, "skip_changed": "si"})).unwrap_err().message, "invalid_project_request");
    assert_eq!(undo(json!({"project_id": f.project_id, "job_id": job_id, "last_job_id": "../x"})).unwrap_err().message, "invalid_project_request");
    let restored = undo(json!({"project_id": f.project_id, "job_id": job_id, "skip_changed": true})).unwrap();
    assert_eq!((restored["project_id"].clone(), restored["skipped"].clone()), (f.project_id.clone(), json!([])));
    assert_eq!(std::fs::read_to_string(root.join("app.mjs")).unwrap(), "export const original = true;");
    let review = f.controller.review_last_job(&s("account"), &f.project_id).unwrap();
    assert_eq!(review["redo"]["job_id"], s(&job_id));
    let redo = |id: &str| f.controller.redo_job(&resources, &s("account"), &s(WINDOW), &f.project_id, &s(id));
    assert_eq!(redo("../x").unwrap_err().message, "invalid_project_request");
    let refused = redo("altro").unwrap_err();
    assert_eq!(serde_json::from_str::<Value>(&refused.message).unwrap()["reason"], "nothing_to_redo");
    let redone = redo(&job_id).unwrap();
    assert_eq!(redone["redone"], json!(["app.mjs"]));
    assert_eq!(std::fs::read_to_string(root.join("app.mjs")).unwrap(), "export const original = false;");
    assert!(super::keys_within(&json!({"project_id": 1, "job_id": 2, "skip_changed": true}), &["project_id", "job_id"], &["skip_changed", "last_job_id"]));
    assert!(!super::keys_within(&json!({"project_id": 1, "job_id": 2, "other": true}), &["project_id", "job_id"], &["skip_changed", "last_job_id"]));
    assert!(!super::keys_within(&json!({"project_id": 1}), &["project_id", "job_id"], &["skip_changed"]));
}

#[test]
fn import_writes_the_recipe_into_the_copy_and_the_person_can_view_and_edit_it() {
    let f = fixture();
    let root = workspace_root(&f);
    // The fixture has only index.html and app.mjs: no manifest, so no commands, but a recipe.
    assert!(root.join(".earendel/recipe.json").is_file());
    assert!(root.join(".earendel/RECIPE.md").is_file());
    let shown = f.controller.recipe(&s("account"), &f.project_id).unwrap();
    assert_eq!(shown["project_id"], f.project_id);
    assert_eq!(shown["recipe"]["commands"], json!({}));
    assert!(shown["text"].as_str().unwrap().starts_with("# Ricetta del progetto"));

    let edited = f
        .controller
        .edit_recipe(&Recorder::default(), &s("account"), &s(WINDOW), &f.project_id, &json!({"test": "node --test"}))
        .unwrap();
    assert_eq!(edited["recipe"]["commands"]["test"]["line"], "node --test");
    assert_eq!(edited["recipe"]["commands"]["test"]["source"], "persona");
    assert!(edited["text"].as_str().unwrap().contains("`node --test`"));
    let stored = std::fs::read_to_string(root.join(".earendel/recipe.json")).unwrap();
    assert!(stored.contains("node --test"));
    // Another account never sees or edits it; a bad edit changes nothing.
    assert!(f.controller.recipe(&s("other-account"), &f.project_id).is_err());
    let refused = f.controller.edit_recipe(&Recorder::default(), &s("account"), &s(WINDOW), &f.project_id, &json!({"deploy": "x"}));
    assert_eq!(refused.unwrap_err().message, "invalid_recipe_step");
    assert_eq!(std::fs::read_to_string(root.join(".earendel/recipe.json")).unwrap(), stored);
}

/// final27c, 2026-11-02: a Python project Arc made was told "Modifica il frontend o il backend Node".
#[test]
fn project_kind_follows_the_files() {
    use super::project_kind;
    assert_eq!(project_kind(["main.py", "testo.txt", "test_main.py"]), "python");
    assert_eq!(project_kind(["index.html", "app.mjs"]), "web");
    assert_eq!(project_kind(["package.json", "server.mjs"]), "node");
    assert_eq!(project_kind(["Cargo.toml", "src/main.rs"]), "rust");
    assert_eq!(project_kind(["notes.txt"]), "other");
    assert_eq!(project_kind(std::iter::empty::<&str>()), "other");
}

/// final27c, 2026-11-02: Ricetta on a project Arc made answered «La copia del progetto non è
/// disponibile» (project_not_found: no import metadata), while Annulla on the same project worked.
#[test]
fn projects_arc_made_have_a_recipe_the_person_can_view_and_edit() {
    let f = fixture();
    let owner = f.controller.owner(&s("account")).unwrap();
    let made = owner.join("progetto-2b3e8820e107");
    std::fs::create_dir_all(made.join(".earendel")).unwrap();
    std::fs::write(made.join("main.py"), "print('ciao')\n").unwrap();
    std::fs::write(made.join("test_main.py"), "def test_ok():\n    assert True\n").unwrap();
    let id = s("progetto-2b3e8820e107");
    let shown = f.controller.recipe(&s("account"), &id).unwrap();
    assert_eq!(shown["project_id"], id);
    assert!(shown["text"].as_str().unwrap().starts_with("# Ricetta del progetto"));
    let edited = f
        .controller
        .edit_recipe(&Recorder::default(), &s("account"), &s(WINDOW), &id, &json!({"test": "python3 -m pytest -q"}))
        .unwrap();
    assert_eq!(edited["recipe"]["commands"]["test"]["line"], "python3 -m pytest -q");
    assert!(std::fs::read_to_string(made.join(".earendel/recipe.json")).unwrap().contains("pytest"));
    // Another account still never reaches it.
    assert_eq!(f.controller.recipe(&s("other-account"), &id).unwrap_err().message, "project_not_found");
}

#[test]
fn imported_cargo_project_gets_its_cargo_commands() {
    let base = std::env::temp_dir().join(format!("earendel-sessions-recipe-{}", crate::resident_model::io::uuid4_hex()));
    let original = base.join("crate");
    std::fs::create_dir_all(original.join("src")).unwrap();
    std::fs::write(original.join("Cargo.toml"), "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    std::fs::write(original.join("src/main.rs"), "fn main() {}\n").unwrap();
    let base = base.canonicalize().unwrap();
    let host = HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let controller = ProjectSessions::new(&base.join("projects"), &base.join("native-access"), host, PathBuf::from("earendel-migrate"));
    controller.prepare().unwrap();
    let project = controller.import_selected(&s("account"), &s(WINDOW), &s(&base.join("crate").to_string_lossy())).unwrap();
    // The import reply keeps its shape (the native window and the Python host read it).
    let mut keys: Vec<&String> = project.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["excluded_count", "file_count", "name", "project_id"]);
    let shown = controller.recipe(&s("account"), &project["project_id"]).unwrap();
    assert_eq!(shown["recipe"]["commands"]["test"]["line"], "cargo test --offline");
    let _ = std::fs::remove_dir_all(&base);
}

/// Review 2026-11-29: what an import leaves out was shown as a bare count, so a real source left out
/// went unseen. The reply names every path left out with its reason; a lock file is copied.
#[test]
fn an_import_names_what_it_left_out_and_why() {
    let base = std::env::temp_dir().join(format!("earendel-sessions-too-large-{}", crate::resident_model::io::uuid4_hex()));
    let original = base.join("web");
    std::fs::create_dir_all(original.join("node_modules/x")).unwrap();
    std::fs::write(original.join("app.js"), "export const x = 1;\n").unwrap();
    std::fs::write(original.join("package-lock.json"), vec![b'a'; 200 * 1024]).unwrap();
    std::fs::write(original.join("logo.png"), b"\x89PNG").unwrap();
    std::fs::write(original.join("node_modules/x/index.js"), "x").unwrap();
    let base = base.canonicalize().unwrap();
    let host = HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let controller = ProjectSessions::new(&base.join("projects"), &base.join("native-access"), host, PathBuf::from("earendel-migrate"));
    controller.prepare().unwrap();
    let project = controller.import_selected(&s("account"), &s(WINDOW), &s(&base.join("web").to_string_lossy())).unwrap();
    assert_eq!((&project["file_count"], &project["excluded_count"]), (&json!(2), &json!(2)), "{project}");
    assert_eq!(project["excluded"], json!([{"path": "logo.png", "reason": "binary"}, {"path": "node_modules", "reason": "dependencies"}]), "{project}");
    let _ = std::fs::remove_dir_all(&base);
}

/// Audit 2026-11-29: an import of more than 128 files was refused (`source_limit`), and the copy
/// opened right after it was strict. Thousands of files import, and every later opening of the copy
/// (the preview, the undo, the recipe: strict level) lists all of them.
#[test]
fn an_import_of_thousands_of_files_opens_with_all_of_them() {
    let base = std::env::temp_dir().join(format!("earendel-sessions-limit-{}", crate::resident_model::io::uuid4_hex()));
    let original = base.join("big");
    std::fs::create_dir_all(&original).unwrap();
    for i in 0..2500 {
        std::fs::write(original.join(format!("f{i:04}.js")), "export const x = 1;\n").unwrap();
    }
    let base = base.canonicalize().unwrap();
    let host = HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let controller = ProjectSessions::new(&base.join("projects"), &base.join("native-access"), host.clone(), PathBuf::from("earendel-migrate"));
    controller.prepare().unwrap();
    let project = controller.import_selected(&s("account"), &s(WINDOW), &s(&base.join("big").to_string_lossy())).unwrap();
    assert_eq!(project["file_count"], json!(2500), "{project}");
    let (workspace, _) = controller.project(&s("account"), &project["project_id"]).unwrap();
    assert_eq!(workspace.list_files().unwrap().len(), 2500);
    let _ = std::fs::remove_dir_all(&base);
}

/// Audit 2026-11-29: with no limit on how many files an import copies, choosing the home folder or a
/// volume would copy everything in it. Such a folder is refused at once with its reason.
#[test]
fn a_folder_that_holds_far_more_than_a_project_is_refused() {
    for selected in ["/", "/Users", "/Volumes/Data", "/Users/someone", "/Applications", &earendel_sandbox::workspace::home()] {
        assert!(not_a_project_folder(selected), "{selected}");
    }
    for selected in ["/Users/someone/code/app", "/Volumes/Data/projects/web", "/private/tmp/x/y"] {
        assert!(!not_a_project_folder(selected), "{selected}");
    }
    let base = std::env::temp_dir().join(format!("earendel-sessions-home-{}", crate::resident_model::io::uuid4_hex()));
    std::fs::create_dir_all(&base).unwrap();
    let base = base.canonicalize().unwrap();
    let host = HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let controller = ProjectSessions::new(&base.join("projects"), &base.join("native-access"), host, PathBuf::from("earendel-migrate"));
    controller.prepare().unwrap();
    let error = controller.import_selected(&s("account"), &s(WINDOW), &s(&earendel_sandbox::workspace::home())).unwrap_err();
    assert!(error.is("ProjectImportError") && error.message == "not_a_project_folder", "{error:?}");
    let _ = std::fs::remove_dir_all(&base);
}

/// Coordinator, 2026-12-04 (1.18.0): a project a job of the new chat made (`<projects>/chat/<name>`)
/// is listed with the account's own and opens with the same actions, by the id `chat/<name>`,
/// only when the chat's job table names that folder and only for the local person.
#[test]
fn a_new_chats_project_is_listed_and_opens_with_the_same_actions() {
    let mut f = fixture();
    let chat = f.controller.base.join("chat");
    let made = chat.join("hello-4ac1e5");
    std::fs::create_dir_all(made.join(".earendel")).unwrap();
    std::fs::write(made.join("index.html"), "<title>Hello</title>").unwrap();
    // A folder no job of the chat names: never listed, never opened.
    std::fs::create_dir_all(chat.join("stray-000000")).unwrap();
    std::fs::write(chat.join("stray-000000/index.html"), "x").unwrap();
    let jobs = vec![
        super::chat_projects::ChatJob { dir: made.clone(), conversation: "c1".into() },
        super::chat_projects::ChatJob { dir: made.clone(), conversation: "c2".into() },
        super::chat_projects::ChatJob { dir: made.clone(), conversation: "c1".into() },
    ];
    f.controller.chat = Box::new(move || Some(super::chat_projects::ChatProjects { person: "account".into(), jobs: jobs.clone() }));

    let projects = f.controller.list_projects(&s("account")).unwrap()["projects"].as_array().unwrap().clone();
    let row = projects.iter().find(|p| p["project_id"] == json!("chat/hello-4ac1e5")).unwrap_or_else(|| panic!("{projects:?}"));
    assert_eq!(row["conversations"], json!(["c1", "c2"]), "which chats made it, each once");
    assert_eq!(row["imported"], json!(false), "made by Arc: no static analysis");
    assert_eq!((&row["file_count"], &row["kind"]), (&json!(1), &json!("web")));
    assert!(!projects.iter().any(|p| p["project_id"] == json!("chat/stray-000000")), "{projects:?}");
    assert!(projects.iter().any(|p| p["project_id"] == f.project_id), "the imported one stays");
    let choices = f.controller.project_choices(&s("account")).unwrap()["projects"].as_array().unwrap().clone();
    assert!(choices.iter().any(|p| p["project_id"] == json!("chat/hello-4ac1e5")), "{choices:?}");

    let id = s("chat/hello-4ac1e5");
    assert_eq!(f.controller.recipe(&s("account"), &id).unwrap()["project_id"], id);
    let recorder = Recorder::default();
    f.controller.start_preview(&recorder, &s("account"), &s(WINDOW), &id).unwrap();
    f.controller.stop_window(&recorder, &s(WINDOW), Some(&s("account"))).unwrap();
    assert_eq!(f.controller.inspect_selected_data(&s("account"), &id).unwrap()["selected_data"], Value::Null);

    let refused = |user: &str, id: &str| f.controller.recipe(&s(user), &s(id)).unwrap_err().message;
    assert_eq!(refused("account", "chat/made-up-123456"), "project_not_found");
    assert_eq!(refused("account", "chat/stray-000000"), "project_not_found");
    assert_eq!(refused("other-account", "chat/hello-4ac1e5"), "project_not_found");
    for bad in ["chat/../chat/hello-4ac1e5", "chat/", "chat/a/b", "chat/.hidden", "chat/Hello"] {
        assert_eq!(refused("account", bad), "invalid_project", "{bad}");
        assert_eq!(f.controller.start_preview(&recorder, &s("account"), &s(WINDOW), &s(bad)).unwrap_err().message, "invalid_project", "{bad}");
    }
    assert!(f.controller.list_projects(&s("other-account")).unwrap()["projects"].as_array().unwrap().is_empty());
}

/// Giuseppe 2026-12-10: an added folder that is a repository is worked on in place, on a branch of
/// Earendel's own, and the person's checkout (branch, history, uncommitted work) is left alone.
#[test]
fn an_added_repository_is_a_worktree_on_an_earendel_branch_not_a_copy() {
    let base = std::env::temp_dir().join(format!("earendel-sessions-in-place-{}", crate::resident_model::io::uuid4_hex()));
    let theirs = base.join("their-app");
    std::fs::create_dir_all(&theirs).unwrap();
    let base = base.canonicalize().unwrap();
    let theirs = theirs.canonicalize().unwrap();
    let git = |dir: &Path, args: &[&str]| {
        let out = std::process::Command::new(crate::git::binary().expect("git on this Mac")).args(args).current_dir(dir).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    git(&theirs, &["init", "-b", "main"]);
    std::fs::write(theirs.join("app.js"), "export const x = 1;\n").unwrap();
    git(&theirs, &["add", "-A"]);
    git(&theirs, &["-c", "user.email=a@b", "-c", "user.name=A", "commit", "-m", "first"]);
    std::fs::write(theirs.join("app.js"), "export const x = 2; // unsaved\n").unwrap();
    let head = git(&theirs, &["rev-parse", "--short", "HEAD"]);
    let host = HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let controller = ProjectSessions::new(&base.join("projects"), &base.join("native-access"), host, PathBuf::from("earendel-migrate"));
    controller.prepare().unwrap();
    let project = controller.import_selected(&s("account"), &s(WINDOW), &s(&theirs.to_string_lossy())).unwrap();
    assert_eq!(project["git"]["branch"], "earendel/their-app", "{project}");
    assert_eq!(project["git"]["head"], head.as_str());
    assert_eq!(project["git"]["uncommitted_left"], 1);
    assert_eq!(project["file_count"], 1);
    let (workspace, _) = controller.project(&s("account"), &project["project_id"]).unwrap();
    let root = workspace.root().to_path_buf();
    assert_eq!(std::fs::read_to_string(root.join("app.js")).unwrap(), "export const x = 1;\n", "from their last commit");
    assert!(root.join(".git").is_file(), "a worktree of their repository, not a copy");
    assert_eq!(git(&root, &["branch", "--show-current"]), "earendel/their-app");
    assert_eq!(git(&theirs, &["branch", "--show-current"]), "main");
    assert_eq!(std::fs::read_to_string(theirs.join("app.js")).unwrap(), "export const x = 2; // unsaved\n");
    // A subfolder of a repository is not its top level: copied as before.
    std::fs::create_dir_all(theirs.join("sub")).unwrap();
    std::fs::write(theirs.join("sub/a.js"), "a\n").unwrap();
    let copied = controller.import_selected(&s("account"), &s(WINDOW), &s(&theirs.join("sub").to_string_lossy())).unwrap();
    assert!(copied.get("git").is_none(), "{copied}");
    let _ = std::fs::remove_dir_all(&base);
}

/// The sidebar's projects (2026-12-10): a chat job's project is named by the person's request
/// (`.earendel/project.json`, written when the job made the folder), not «write-a-python-prog-ab12cd»;
/// the file is the host's, never one of the project's files. A damaged or foreign name is not shown:
/// the folder's name (choices) and Arc's (the list) stay, as before.
#[test]
fn a_chat_projects_name_is_the_one_its_request_gave_it() {
    let mut f = fixture();
    let chat = f.controller.base.join("chat");
    let named = chat.join("scrivi-un-programma-python-ab12cd");
    let damaged = chat.join("damaged-000000");
    for dir in [&named, &damaged] {
        std::fs::create_dir_all(dir.join(".earendel")).unwrap();
        std::fs::write(dir.join("main.py"), "print(1)").unwrap();
    }
    std::fs::write(named.join(".earendel/project.json"), r#"{"name": "Scrivi un programma Python che però…"}"#).unwrap();
    std::fs::write(damaged.join(".earendel/project.json"), r#"{"name": "two\nlines"}"#).unwrap();
    let jobs = vec![
        super::chat_projects::ChatJob { dir: named.clone(), conversation: "c1".into() },
        super::chat_projects::ChatJob { dir: damaged.clone(), conversation: "c2".into() },
    ];
    f.controller.chat = Box::new(move || Some(super::chat_projects::ChatProjects { person: "account".into(), jobs: jobs.clone() }));

    let listed = f.controller.list_projects(&s("account")).unwrap()["projects"].as_array().unwrap().clone();
    let row = |id: &str| listed.iter().find(|p| p["project_id"] == json!(id)).cloned().unwrap_or_else(|| panic!("{listed:?}"));
    // A name from before defined names (a cut request) shows its short name; the old name is the tip's request.
    assert_eq!(row("chat/scrivi-un-programma-python-ab12cd")["name"], json!("Programma Python"));
    assert_eq!(row("chat/scrivi-un-programma-python-ab12cd")["request"], json!("Scrivi un programma Python che però…"));
    assert_eq!(row("chat/scrivi-un-programma-python-ab12cd")["file_count"], json!(1), "the name file is not one of its files");
    assert!(row("chat/damaged-000000")["name"].as_str().unwrap().starts_with("Arc · "), "{:?}", row("chat/damaged-000000"));
    let choices = f.controller.project_choices(&s("account")).unwrap()["projects"].as_array().unwrap().clone();
    let choice = |id: &str| choices.iter().find(|p| p["project_id"] == json!(id)).map(|p| p["name"].clone()).unwrap_or_else(|| panic!("{choices:?}"));
    assert_eq!(choice("chat/scrivi-un-programma-python-ab12cd"), json!("Programma Python"));
    let request = choices.iter().find(|p| p["project_id"] == json!("chat/scrivi-un-programma-python-ab12cd")).unwrap()["request"].clone();
    assert_eq!(request, json!("Scrivi un programma Python che però…"));
    assert_eq!(choice("chat/damaged-000000"), json!("damaged-000000"));
}
