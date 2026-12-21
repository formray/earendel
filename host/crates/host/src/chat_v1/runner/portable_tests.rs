use super::{archive_bytes, handed_over_with_prior, Archive};
use earendel_chat::store::sha256_hex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Cursor;

fn snapshot(entries: &[(&str, &str, u32)], added: &[&str]) -> Value {
    let mut zip = earendel_sandbox::artifacts::ZipWriter::default();
    for &(path, text, mode) in entries {
        zip.add(path, text.as_bytes(), mode).unwrap();
    }
    let bytes = zip.finish();
    json!({"name":"project.zip", "payload":earendel_job::jobs_py::bytes_value(&bytes),
        "sha256":sha256_hex(&bytes), "delivered_files":entries.iter().map(|e|e.0).collect::<Vec<_>>(),
        "changed_files":added, "added_files":added})
}

fn download(result: &Value, prior: &[(&str, &str)]) -> BTreeMap<String, (String, u32)> {
    let dir = std::env::temp_dir().join(earendel_job::journal::new_job_id());
    std::fs::create_dir(&dir).unwrap();
    for f in result["changed_files"].as_array().unwrap() {
        std::fs::write(dir.join(f.as_str().unwrap()), "a later edit").unwrap();
    }
    let prior = prior
        .iter()
        .map(|(p, t)| (p.to_string(), sha256_hex(t.as_bytes())))
        .collect();
    let (loose, scope) =
        handed_over_with_prior(&dir, result, &json!({}), "Finish my application", vec![], false, &prior);
    let bytes = scope.as_ref().and_then(|a| archive_bytes(&dir, result, a));
    std::fs::remove_dir_all(dir).unwrap();
    assert!(
        loose.is_empty(),
        "a source with local dependencies is not a standalone program"
    );
    let (bytes, count) = bytes.expect("the project must be downloadable");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(count, zip.len());
    (0..count)
        .map(|i| {
            let f = zip.by_index(i).unwrap();
            let mode = f.unix_mode().unwrap() & 0o777;
            (f.name().to_owned(), (std::io::read_to_string(f).unwrap(), mode))
        })
        .collect()
}

#[test]
fn add_a_local_service_to_an_existing_page_without_leaking_other_work() {
    let page = "<h1>Rainfall</h1>";
    let service = "const page = readFileSync(join(__dirname, 'rain.html'));";
    let result = snapshot(
        &[
            ("rain.html", page, 0o644),
            ("serve.js", service, 0o644),
            ("other.html", "unrelated", 0o644),
            ("private.txt", "local", 0o644),
        ],
        &["serve.js"],
    );
    let got = download(&result, &[("rain.html", page), ("other.html", "unrelated")]);
    assert_eq!(got.len(), 2);
    assert_eq!(got["serve.js"].0, service);
    assert_eq!(got["rain.html"].0, page);
}

#[test]
fn local_modules_follow_imports_and_only_reuse_matching_versions() {
    let old = "from units import cm\ndef width(): return cm(4)\n";
    let units = "def cm(n): return n*100";
    let result = snapshot(
        &[
            ("measure.py", "from ruler import width\nprint(width())", 0o644),
            ("ruler.py", old, 0o644),
            ("units.py", units, 0o644),
            ("other.py", "irrelevant", 0o644),
        ],
        &["measure.py"],
    );
    let got = download(&result, &[("ruler.py", old), ("units.py", units)]);
    assert_eq!(got.len(), 3);
    assert_eq!(got["units.py"].0, units);
    let got = download(&result, &[("ruler.py", old), ("units.py", "different")]);
    assert_eq!(got.len(), 2);
    assert!(!got.contains_key("units.py"));
}

#[test]
fn sealed_native_application_keeps_its_resources_and_mode() {
    let sdk = "pub fn launch() {}";
    let mut result = snapshot(
        &[
            (
                "main.rs",
                "mod earendel_macos; fn main(){earendel_macos::launch()}",
                0o644,
            ),
            ("earendel_macos.rs", sdk, 0o644),
            ("build/Snow.app/Contents/MacOS/Snow", "binary", 0o755),
            ("build/Snow.app/Contents/Info.plist", "metadata", 0o644),
            ("notes.txt", "unrelated", 0o644),
        ],
        &["main.rs"],
    );
    result["host_support"] = json!({"path":"earendel_macos.rs","workspace_sha256":sha256_hex(sdk.as_bytes())});
    let got = download(&result, &[]);
    assert_eq!(got.len(), 4);
    assert_eq!(got["build/Snow.app/Contents/MacOS/Snow"].1, 0o755);
    assert_eq!(got["earendel_macos.rs"].0, sdk);
}

#[test]
fn scoped_archive_uses_sealed_output_even_if_the_working_tree_changes() {
    let mut result = snapshot(
        &[
            ("viewer.js", "original", 0o644),
            ("public.html", "content", 0o644),
            ("other.py", "unrelated", 0o644),
        ],
        &["viewer.js", "public.html"],
    );
    let got = download(&result, &[]);
    assert_eq!(got["viewer.js"].0, "original");
    assert_eq!(got.len(), 2);
    result["sha256"] = json!("0".repeat(64));
    let scope = Archive::Only(vec!["viewer.js".to_string()]);
    assert!(archive_bytes(std::path::Path::new("."), &result, &scope).is_none());
}

#[test]
fn loose_source_uses_checked_version_or_fails_closed() {
    let dir = std::env::temp_dir().join(earendel_job::journal::new_job_id());
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("birds.py"), "later edit").unwrap();
    let mut result = snapshot(&[("birds.py", "print(42)", 0o644)], &["birds.py"]);
    let read = |r: &Value| super::single_file(&dir, r, &json!({}), "Make a Python script");
    let actual = read(&result).unwrap();
    result["sha256"] = json!("0".repeat(64));
    let corrupted = read(&result);
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(actual.data, b"print(42)");
    assert!(corrupted.is_none());
}

#[test]
fn named_report_ignores_later_edits_to_the_workspace() {
    let dir = std::env::temp_dir().join(earendel_job::journal::new_job_id());
    std::fs::create_dir(&dir).unwrap();
    let since = std::time::UNIX_EPOCH;
    std::fs::write(dir.join("sales.csv"), "later edit").unwrap();
    let result = snapshot(&[("sales.csv", "region,total\nEU,80\n", 0o644)], &["sales.csv"]);
    let made = super::made_files(&dir, since, "Give me sales.csv as a CSV file", &result);
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].data, b"region,total\nEU,80\n");
}

#[test]
fn edit_keeps_companions_but_does_not_publish_unrelated_workspace_files() {
    let mut result = snapshot(
        &[
            ("view.html", "<link href='style.css'>", 0o644),
            ("style.css", "p{color:red}", 0o644),
            ("private.csv", "private", 0o644),
            ("invoice.py", "other", 0o644),
        ],
        &["style.css"],
    );
    result["added_files"] = json!([]);
    let got = download(
        &result,
        &[("view.html", "<link href='style.css'>"), ("style.css", "p{color:blue}")],
    );
    assert_eq!(got.len(), 2);
    assert!(got.contains_key("view.html"));
    assert!(got.contains_key("style.css"));
}

#[test]
fn desktop_window_opens_as_an_app_even_when_the_router_guesses_a_source_zip() {
    let result = snapshot(&[
        ("main.swift", "source", 0o644),
        ("build/Fern - Earendel.app/Contents/Info.plist", "metadata", 0o644),
        ("build/Fern - Earendel.app/Contents/MacOS/Fern - Earendel", "compiled", 0o755),
        ("build/Fern - Earendel.app/Contents/_CodeSignature/CodeResources", "resources", 0o644),
    ], &["main.swift"]);
    let dir = std::path::Path::new(".");
    let args = json!({"graphical":true, "save_to_desktop":true,"delivery":"project_zip"});
    let request = "Vorrei un’app nativa per Mac sulla Scrivania da aprire con un doppio clic.";
    let task = super::project_task(&args, "generic");
    let (_, scope) = handed_over_with_prior(dir, &result, &task, request, vec![], false, &BTreeMap::new());
    let (bytes, count) = archive_bytes(dir, &result, &scope.unwrap()).unwrap();
    assert_eq!(count, 3);
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(zip.by_name("Fern.app/Contents/MacOS/Fern - Earendel").unwrap().unix_mode().unwrap() & 0o777, 0o755);
    assert!(zip.by_name("main.swift").is_err());
    let sources = "Create a native Mac app and save a ZIP with the project sources on the Desktop.";
    let (_, scope) = handed_over_with_prior(dir, &result, &task, sources, vec![], false, &BTreeMap::new());
    assert!(!matches!(scope, Some(Archive::Bundle(_))));
}

#[test]
fn desktop_handoff_exports_a_sealed_bundle_without_any_installer() {
    let result = snapshot(
        &[
            ("main.rs", "fn main(){}", 0o644),
            ("install.command", "copy", 0o644),
            ("build/Fern.app/Contents/Info.plist", "metadata", 0o644),
            ("build/Fern.app/Contents/MacOS/Fern", "exe", 0o755),
        ],
        &["main.rs", "install.command"],
    );
    let dir = std::path::Path::new(".");
    let (_, scope) = handed_over_with_prior(
        dir,
        &result,
        &json!({"desktop":true}),
        "Put the app on my desktop",
        vec![],
        false,
        &BTreeMap::new(),
    );
    let (bytes, count) = archive_bytes(dir, &result, &scope.unwrap()).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(count, 2);
    assert!(zip.by_name("install.command").is_err());
    assert_eq!(
        zip.by_name("Fern.app/Contents/MacOS/Fern")
            .unwrap()
            .unix_mode()
            .unwrap()
            & 0o777,
        0o755
    );
}
