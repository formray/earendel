use super::{archive_bytes, handed_over, Archive, Made};
use serde_json::json;

/// Run a real job from its initial inventory through the sealed payload and the
/// chat's automatic attachment. The outputs of the command are deterministic.
#[test]
fn automatic_zip_includes_new_binary_outputs_but_not_earlier_assets() {
    use earendel_job::{
        bridge::block_on,
        developer_job::{ClassAttrs, Host, Job, Kind},
        developer_jobs::JobsConfig,
        job_runner::{PortTransport, RunnerCancel, RustWs},
    };
    use std::{fs, io::{Cursor, Read}, os::unix::fs::PermissionsExt};
    let request = "Build a terminal tool and its binary resources.";
    let config = earendel_sandbox::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    for (level, existing) in [("protected", false), ("open", true)] {
        let dir = std::env::temp_dir().join(earendel_job::journal::new_job_id());
        fs::create_dir(&dir).unwrap();
        if existing {
            fs::write(dir.join("unrelated.py"), b"pass").unwrap();
            fs::write(dir.join("private.dat"), b"\xffprivate").unwrap();
            fs::create_dir(dir.join("bin")).unwrap();
            fs::write(dir.join("bin/boot.bin"), b"\xffprevious").unwrap();
        }
        let ws = RustWs::open_at(&dir, &config, None, Default::default(), level).unwrap();
        let host = Host {
            workspace: &ws, cancel: &RunnerCancel(Default::default()), transport: &PortTransport::new(0),
            generator: None, reviewer: None, chat: None, notify: None, briefer: None,
            progress_observer: None, live_sink: None, vision: None, review_v2_generate: None,
            overrides: Default::default(), connectors: None, engine_probe: None, thinking_supported: None,
            chat_turn_module: None, chat_turn_default: None, web: None, today: None,
        };
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(),
            json!({"request":request,"runtime":"python","role":"development","needs_launch":false,"limit_s":3600}),
            json!("fixture-model"), serde_json::Value::Null);
        block_on(job.init(&host, serde_json::Value::Null)).unwrap();
        job.init_tool_loop(20);
        job.note_start_files(&host).unwrap();
        let expected = [
            ("main.py", b"print('OK')\n".as_slice(), 0o644),
            ("check", b"#!/bin/sh\nprintf '%s\\n' OK\n", 0o755),
            ("bin/image.bin", b"\xff\x01\x00\x02", 0o644),
            ("bin/boot.bin", b"\xfe\xff\xfe\xff", 0o644),
        ];
        fs::create_dir_all(dir.join("bin")).unwrap();
        for (path, data, mode) in expected {
            fs::write(dir.join(path), data).unwrap();
            fs::set_permissions(dir.join(path), fs::Permissions::from_mode(mode)).unwrap();
        }
        let done = block_on(job.deliver(&host, 2)).unwrap().1.unwrap();
        fs::write(dir.join("bin/image.bin"), b"changed after sealing").unwrap();
        let (loose, scope) = handed_over(&dir, &done, &json!({"language":"python"}), request, vec![], false);
        assert!(loose.is_empty());
        let (bytes, count) = archive_bytes(&dir, &done, &scope.unwrap()).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert_eq!(count, expected.len(), "{level} {:?}, changed {}", zip.file_names().collect::<Vec<_>>(), done["changed_files"]);
        assert_eq!(zip.len(), expected.len());
        for (path, data, mode) in expected {
            let mut file = zip.by_name(path).unwrap();
            let mut body = Vec::new();
            file.read_to_end(&mut body).unwrap();
            assert_eq!(body, data, "{path}");
            assert_eq!(file.unix_mode().unwrap() & 0o777, mode, "{path}");
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn new_binary_assets_do_not_widen_a_download_to_hidden_settings_or_project_memory() {
    let mut result = source_snapshot(&[
        ("main.py", b"A"), ("bin/data.bin", b"\xff"), (".env", b"private"), ("ARC.md", b"notes"),
    ]);
    result["changed_files"] = json!(["main.py", "bin/data.bin"]);
    result["added_files"] = result["changed_files"].clone();
    assert_eq!(super::archive_scope(&result), Archive::Only(vec!["main.py".into(), "bin/data.bin".into()]));
}

#[test]
fn a_folded_workspace_zip_is_not_the_only_member_of_the_chat_download() {
    let task = json!({"language":"python", "delivery":"project_zip"});
    let mut result = source_snapshot(&[("main.py", b"A"), ("bin/data.bin", b"\xff")]);
    result["name"] = json!("release.zip");
    result["project_archive"] = json!("release.zip");
    result["changed_files"] = json!(["release.zip"]);
    result["added_files"] = json!(["release.zip"]);
    let dir = std::path::Path::new(".");
    let (_, scope) = handed_over(dir, &result, &task, "Package this project as a ZIP.", vec![], false);
    assert_eq!(scope, Some(Archive::Project));
    assert_eq!(archive_bytes(dir, &result, &scope.unwrap()).unwrap().1, 2);
}

#[test]
fn native_project_carries_the_structured_delivery_choice_to_the_download() {
    // This request deliberately gives the text matcher no English or Italian ZIP cues.
    let request = "Entrega el código como archivo comprimido.";
    let result = source_snapshot(&[("testimony.py", b"print(2026)")]);
    let task = super::project_task(&json!({"delivery":"project_zip"}), "python");
    let contract = super::jr::contract_for(&task, request).unwrap();
    assert_eq!(contract["delivery"], "project_zip");
    let (loose, archive) = handed_over(std::path::Path::new("."), &result, &task, request, vec![], false);
    assert!(loose.is_empty());
    assert_eq!(archive, Some(Archive::Project));
    for delivery in [json!("auto"), json!("../../bad"), json!(null), json!({"type":"project_zip"})] {
        let task = super::project_task(&json!({"delivery":delivery}), "python");
        assert!(!super::asks_for_project_zip(&task, request));
    }
}

#[test]
fn explicit_attachment_format_survives_auto_routing() {
    let task = super::project_task(&json!({"delivery":"auto"}), "python");
    for ask in [
        "Mi prepari uno script Python e me lo mandi come allegato ZIP? Deve leggere un log.",
        "Write a terminal program and send it to me as a ZIP attachment.",
        "Prepara uno script Python da inviare. Allegamelo in formato ZIP.",
        "Mandami lo ZIP di un piccolo programma Python per leggere i colori.",
    ] {
        assert!(super::asks_for_project_zip(&task, ask), "{ask}");
    }
    for ask in [
        "Leggi l'allegato ZIP e costruisci un programma Python.",
        "Scrivi uno script Python che usa il file ZIP allegato come input.",
        "Write a script that reads a ZIP attachment.",
        "Create a script. Do not send it as a ZIP attachment.",
    ] {
        assert!(!super::asks_for_project_zip(&task, ask), "{ask}");
    }
}

#[test]
fn a_requested_zip_keeps_the_job_snapshot_even_for_one_source() {
    let dir = std::env::temp_dir().join(earendel_job::journal::new_job_id());
    std::fs::create_dir(&dir).unwrap();
    let source = "print(2 * 17)\n";
    std::fs::write(dir.join("double.py"), source).unwrap();
    let mut snapshot = earendel_sandbox::artifacts::ZipWriter::default();
    snapshot.add("double.py", source.as_bytes(), 0o644).unwrap();
    let bytes = snapshot.finish();
    let result = json!({"name":"project.zip", "payload":earendel_job::jobs_py::bytes_value(&bytes),
        "delivered_files":["double.py"], "changed_files":["double.py"], "added_files":["double.py"]});
    let task = json!({"language":"python"});
    for ask in [
        "Mi fai uno script Python che raddoppia un numero? Mandamelo in uno ZIP.",
        "Create a downloadable ZIP with only `double.py`, a Python script that doubles 17.",
        "Vorrei uno ZIP con il singolo modulo Python 3 `double.py`. Raddoppia 17.",
        "Prepara uno ZIP scaricabile chiamato doppio.zip con il solo file double.py. Usa Python 3.",
        "Can you give me a ZIP containing only `double.py`? Double 17 in Python.",
    ] {
        let (files, archive) = handed_over(&dir, &result, &task, ask, vec![], false);
        assert_eq!(archive, Some(Archive::Project), "{ask}");
        assert!(files.is_empty());
        let (payload, count) = archive_bytes(&dir, &result, &archive.unwrap()).unwrap();
        assert_eq!(count, 1);
        assert_eq!(payload, bytes);
    }

    for ask in [
        "Write a Python script that extracts a ZIP and lists its files.",
        "Crea un programma Python che salva i risultati in uno ZIP.",
        "Create a Python program. Don't send the project ZIP.",
    ] {
        let (files, archive) = handed_over(&dir, &result, &task, ask, vec![], false);
        assert_eq!(archive, None, "{ask}");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "double.py");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_explicit_container_for_one_new_file_never_takes_old_sources() {
    let dir = std::env::temp_dir().join(earendel_job::journal::new_job_id());
    std::fs::create_dir(&dir).unwrap();
    for name in ["fresh.js", "old.js", "ARC.md"] {
        std::fs::write(dir.join(name), name).unwrap();
    }
    let result = json!({"delivered_files":["old.js", "ARC.md", "fresh.js"],
        "changed_files":["fresh.js"], "added_files":["fresh.js"]});
    let ask = "A downloadable ZIP, please. One Node script called `fresh.js` that counts cards.";
    let (files, scope) = handed_over(
        &dir,
        &result,
        &json!({"language":"node"}),
        ask,
        vec![],
        false,
    );
    assert!(files.is_empty());
    let (bytes, count) = archive_bytes(&dir, &result, &scope.expect(ask)).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    assert_eq!((zip.len(), count), (1, 1));
    assert_eq!(
        std::io::read_to_string(zip.by_name("fresh.js").unwrap()).unwrap(),
        "fresh.js"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_explicit_source_zip_accompanies_the_report_and_keeps_only_this_jobs_files() {
    let dir = std::env::temp_dir().join(earendel_job::journal::new_job_id());
    std::fs::create_dir(&dir).unwrap();
    let added = ["main.py", "calc.py", "summary.csv"];
    for name in added.into_iter().chain(["earlier.py"]) {
        std::fs::write(dir.join(name), name).unwrap();
    }
    let result = json!({"delivered_files":["main.py","calc.py","summary.csv","earlier.py"],
        "changed_files":added, "added_files":added});
    let report = || {
        vec![Made {
            name: "summary.csv".into(),
            media: "text/csv",
            data: b"summary.csv".to_vec(),
            fact: String::new(),
        }]
    };
    for ask in [
        "Build a Python program with separate modules. Write summary.csv. Deliver the sources as a ZIP.",
        "Preparami un piccolo progetto Python. Allega summary.csv e dammi uno zip con i sorgenti.",
    ] {
        let (files, archive) = handed_over(&dir, &result, &json!({"language":"python"}), ask, report(), true);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "summary.csv");
        let archive = archive.expect(ask);
        assert!(matches!(archive, Archive::Only(_)));
        let (bytes, count) = archive_bytes(&dir, &result, &archive).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!((zip.len(), count), (added.len(), added.len()));
        for name in added {
            assert_eq!(std::io::read_to_string(zip.by_name(name).unwrap()).unwrap(), name);
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn asking_for_an_existing_zip_still_takes_the_download_path() {
    for ask in [
        "Mandami di nuovo lo ZIP del progetto.",
        "Send me the existing project ZIP.",
    ] {
        let saved = crate::chat_agent::asks_for_the_delivered_file(ask, &["old.py".into()]);
        assert!(saved.is_some_and(|(_, _, zip)| zip), "{ask}");
        assert!(!earendel_core::developer_intent::project_archive_request(
            ask
        ));
    }
}

fn source_snapshot(members: &[(&str, &[u8])]) -> serde_json::Value {
    let mut snapshot = earendel_sandbox::artifacts::ZipWriter::default();
    let mut paths = Vec::new();
    for &(path, bytes) in members {
        snapshot.add(path, bytes, 0o755).unwrap();
        paths.push(path);
    }
    json!({"name":"project.zip", "payload":earendel_job::jobs_py::bytes_value(&snapshot.finish()),
        "delivered_files":paths, "changed_files":paths, "added_files":paths})
}

#[test]
fn an_explicit_single_source_zip_skips_only_identical_nested_copies_in_the_snapshot() {
    let dir = std::env::temp_dir().join(earendel_job::journal::new_job_id());
    std::fs::create_dir(&dir).unwrap();
    for (runtime, name, request) in [
        ("python", "Rate.py", "Mi prepari uno ZIP con un solo script Python chiamato `Rate.py`?"),
        ("python", "totals.py", "Preparami un programma Python 3 in uno ZIP scaricabile con il solo file totals.py. Legge valori JSON."),
        ("node", "rate.js", "Give me a ZIP containing only `rate.js`, a Node script."),
    ] {
        let copy = format!("tmp/extracted/{name}");
        let mut result = source_snapshot(&[(&copy, b"original"), (name, b"original")]);
        if runtime == "node" {
            result = source_snapshot(&[(name, b"original"), (&copy, b"original"), ("other/rate.js", b"original")]);
        }
        // A separate archive made by the job is not a member of its final snapshot.
        for key in ["added_files", "changed_files"] {
            result[key].as_array_mut().unwrap().push(json!("bundle.zip"));
        }
        let snapshot = result.clone();
        std::fs::create_dir_all(dir.join("tmp/extracted")).unwrap();
        for path in [name, &copy] {
            std::fs::write(dir.join(path), "later edit").unwrap();
        }
        let (files, archive) = handed_over(&dir, &result, &json!({"language":runtime}), request, vec![], false);
        assert!(files.is_empty());
        let (bytes, count) = archive_bytes(&dir, &result, &archive.expect(request)).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!((zip.len(), count), (1, 1), "{request}");
        let member = zip.by_name(name).unwrap();
        assert_eq!(member.unix_mode().unwrap() & 0o777, 0o755);
        assert_eq!(std::io::read_to_string(member).unwrap(), "original");
        assert_eq!(result, snapshot);
        for path in [name, &copy] {
            assert_eq!(std::fs::read_to_string(dir.join(path)).unwrap(), "later edit");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ambiguous_or_edited_projects_keep_the_entire_snapshot() {
    let dir = std::path::Path::new(".");
    let request = "Give me a ZIP containing only `rate.py`, a Python script.";
    let original = source_snapshot(&[("rate.py", b"A"), ("lib/rate.py", b"A")]);
    let unchanged = |result: &serde_json::Value, ask: &str, language: &str| {
        let (_, archive) = handed_over(dir, result, &json!({"language":language}), ask, vec![], false);
        let (bytes, _) = archive_bytes(dir, result, &archive.expect(ask)).unwrap();
        assert_eq!(earendel_job::jobs_py::bytes_value(&bytes), result["payload"], "{ask}");
    };
    for ask in [
        "Create a Python project with rate.py. Give me the project ZIP.",
        "Give me a ZIP containing only `prorate.py`, a Python script.",
        "Give me a ZIP containing only `lib/rate.py`, a Python script.",
        "Give me a ZIP with one Python script rate.py and a copy in lib/rate.py.",
        "Give me a ZIP with one Python script rate.py. Include a second copy in lib.",
        "Build a Python project with rate.py using only the standard library. Deliver the sources as a ZIP.",
        "Build a Python project with rate.py. It reads a single input file. Deliver the sources as a ZIP.",
    ] {
        unchanged(&original, ask, "python");
    }
    unchanged(&original, request, "node");
    for extra in [("lib/rate.py", &b"B"[..]), ("lib/fee.py", b"A"), ("../rate.py", b"A")] {
        unchanged(&source_snapshot(&[("rate.py", b"A"), extra]), request, "python");
    }
    unchanged(&source_snapshot(&[("rate.py", b"A"), ("lib/rate.py", b"A"), ("other/rate.py", b"B")]), request, "python");
    let mut edited = original.clone();
    edited["added_files"] = json!(["lib/rate.py"]);
    unchanged(&edited, request, "python");
    edited["added_files"] = serde_json::Value::Null;
    unchanged(&edited, request, "python");
    let mut hidden = original;
    hidden["payload"] = source_snapshot(&[("rate.py", b"A"), ("lib/rate.py", b"A"), ("config", b"B")])["payload"].clone();
    unchanged(&hidden, request, "python");
}

#[test]
fn a_single_named_source_uses_the_same_rule_for_an_incremental_chat_download() {
    let dir = std::env::temp_dir().join(earendel_job::journal::new_job_id());
    std::fs::create_dir_all(dir.join("inspection")).unwrap();
    for path in ["fee.py", "inspection/fee.py", "older.py"] {
        std::fs::write(dir.join(path), "example").unwrap();
    }
    let changes = ["fee.py", "inspection/fee.py"];
    let result = json!({"name":"project.zip", "delivered_files":["older.py","fee.py","inspection/fee.py"],
        "added_files":changes, "changed_files":changes});
    let task = json!({"language":"python"});
    let fetch = |ask: &str| {
        let (_, scope) = handed_over(&dir, &result, &task, ask, vec![], false);
        let (bytes, count) = archive_bytes(&dir, &result, &scope.expect(ask)).unwrap();
        let zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let paths = zip.file_names().map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(count, paths.len());
        paths
    };
    let ask = "Vorrei uno ZIP con il solo script Python 3 `fee.py`.";
    assert_eq!(fetch(ask), ["fee.py"]);
    assert_eq!(fetch("Include both copies of fee.py in a Python project ZIP."), changes);
    std::fs::write(dir.join("inspection/fee.py"), "different").unwrap();
    assert_eq!(fetch(ask), changes);
    assert_eq!(std::fs::read_to_string(dir.join("older.py")).unwrap(), "example");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mismatched_member_lists_never_hide_a_file_in_the_snapshot() {
    let dir = std::path::Path::new(".");
    let request = "Give me a ZIP containing only `rate.py`, a Python script.";
    let mut result = source_snapshot(&[("rate.py", b"A"), ("lib/rate.py", b"A"), ("config", b"B")]);
    result["delivered_files"] = json!(["rate.py", "lib/rate.py", "lib/rate.py"]);
    let (_, archive) = handed_over(dir, &result, &json!({"language":"python"}), request, vec![], false);
    let (bytes, _) = archive_bytes(dir, &result, &archive.unwrap()).unwrap();
    assert_eq!(earendel_job::jobs_py::bytes_value(&bytes), result["payload"]);
}

#[test]
fn a_single_changed_and_named_zip_labels_only_the_host_download() {
    use super::{archive_download_name, Snapshot};
    use std::time::UNIX_EPOCH;
    let mut result = source_snapshot(&[("site/index.html", b"<p>News</p>"), ("site/base.css", b"p{}")]);
    result["finish_summary"] = json!("I attached `news-reader.zip`.");
    let before = Snapshot::new();
    let mut after = Snapshot::from([("news-reader.zip".to_owned(), (127, UNIX_EPOCH))]);
    assert_eq!(archive_download_name(&result, &before, &after, true), "news-reader.zip");
    assert_eq!(archive_download_name(&result, &before, &after, false), "project.zip");
    assert_eq!(archive_download_name(&result, &after, &after, true), "project.zip");
    let old = after.clone();
    after.get_mut("news-reader.zip").unwrap().0 += 1;
    assert_eq!(archive_download_name(&result, &old, &after, true), "news-reader.zip");
    let (bytes, count) = archive_bytes(std::path::Path::new("."), &result, &Archive::Project).unwrap();
    assert_eq!(count, 2);
    assert_eq!(earendel_job::jobs_py::bytes_value(&bytes), result["payload"]);
    after.insert("second.zip".into(), (200, UNIX_EPOCH));
    assert_eq!(archive_download_name(&result, &before, &after, true), "project.zip");
}

#[test]
fn zip_labels_ignore_unsafe_names_false_claims_and_existing_export_names() {
    use super::{archive_download_name, Snapshot};
    use std::time::UNIX_EPOCH;
    let before = Snapshot::new();
    let files = |name: &str| Snapshot::from([(name.to_owned(), (127, UNIX_EPOCH))]);
    let mut result = json!({"name":"progetto.zip"});
    for bad in ["sub/news.zip", "foo\\path.zip", ".hidden.zip", "notes\n.zip", "mis\u{202e}lead.zip", "secrets.zip", " odd.zip"] {
        result["finish_summary"] = json!(format!("Here is {bad}."));
        assert_eq!(archive_download_name(&result, &before, &files(bad), true), "progetto.zip", "{bad:?}");
    }
    let after = files("news.zip");
    for claim in ["I attached another.zip.", "site/news.zip", "more-news.zip", "news.zipx", ".news.zip"] {
        result["finish_summary"] = json!(claim);
        assert_eq!(archive_download_name(&result, &before, &after, true), "progetto.zip", "{claim}");
    }
    result["finish_summary"] = json!("See news.zip.");
    result["name"] = json!("verified.zip");
    assert_eq!(archive_download_name(&result, &before, &after, true), "verified.zip");
    result["name"] = json!("project.zip");
    result["project_archive"] = json!("project.zip");
    assert_eq!(archive_download_name(&result, &before, &after, true), "project.zip");
}

#[test]
fn the_summary_cannot_promise_a_different_zip_than_the_chat_attached() {
    let claim = json!({"finish_summary":"I attached report.zip. Everything is ready."});
    let file = |name: &str| super::AttachmentRef {
        name: name.into(), size: 12, attachment_id: "01".into(), media_type: "application/octet-stream".into(),
    };
    for name in ["actual.py", "project.zip"] {
        let summary = super::handoff_summary(&claim, true, &[file(name)]);
        assert!(!summary.contains("report.zip"), "{summary}");
        assert!(summary.contains(name));
    }
    let input = "The program reads a ZIP as input.";
    assert_eq!(super::handoff_summary(&json!({"finish_summary":input}), true, &[file("read.py")]), input);
}

#[test]
fn the_sealed_zip_replaces_only_the_colliding_workspace_download() {
    use super::{project_download, Snapshot};
    let mut result = source_snapshot(&[("index.html", b"<p>Current</p>")]);
    result["finish_summary"] = json!("Download the site as local.zip.");
    let before = Snapshot::new();
    let after = Snapshot::from([("local.zip".into(), (200, std::time::UNIX_EPOCH))]);
    let outputs = || ["local.zip", "data.zip", "report.csv"].into_iter().map(|name| Made {
        name: name.into(), media: "application/octet-stream", data: b"other bytes".to_vec(), fact: name.into(),
    }).collect::<Vec<_>>();
    let mut files = outputs();
    let label = project_download(&result, &before, &after, true, Some(&Archive::Project), &mut files);
    assert_eq!(label, "local.zip");
    assert_eq!(files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["data.zip", "report.csv"]);
    for (request, scope) in [(true, None), (false, Some(Archive::Project))] {
        let mut files = outputs();
        project_download(&result, &before, &after, request, scope.as_ref(), &mut files);
        assert_eq!(files.len(), 3);
    }
}
