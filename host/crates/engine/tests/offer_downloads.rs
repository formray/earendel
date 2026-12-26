//! The catalog's downloads (offer_downloads.rs) against a fake server on loopback: a whole file,
//! a resumed one (`Range` → 206), one whose bytes are not the catalog's (discarded), a cancel.
//! A few kilobytes only: no model is downloaded.

use earendel_engine::offer_downloads::fetch;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("offer-dl-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Serves `data` at any path, honouring `Range: bytes=N-`; records the ranges asked.
fn serve(data: Vec<u8>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut range = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if line.to_ascii_lowercase().starts_with("range:") {
                    range = line[6..].trim().to_string();
                }
            }
            log.lock().unwrap().push(range.clone());
            let from = range.strip_prefix("bytes=").and_then(|r| r.trim_end_matches('-').parse::<usize>().ok()).unwrap_or(0);
            let body = &data[from..];
            let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
            let mut out = stream;
            let _ = write!(out, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = out.write_all(body);
        }
    });
    (base, seen)
}

#[test]
fn a_file_arrives_whole_and_verified() {
    let data: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
    let (base, _) = serve(data.clone());
    let dir = scratch("whole");
    let path = dir.join("m.gguf");
    let mut last = 0;
    fetch(&format!("{base}/x"), &path, data.len() as u64, &sha(&data), &mut |d| last = d, &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), data);
    assert_eq!(std::fs::read_to_string(dir.join("m.gguf.sha256")).unwrap(), sha(&data));
    assert_eq!(last, data.len() as u64, "progress up to the last byte");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stopped_download_resumes_where_it_was() {
    let data: Vec<u8> = (0..40_000u32).map(|i| (i % 199) as u8).collect();
    let (base, seen) = serve(data.clone());
    let dir = scratch("resume");
    let path = dir.join("m.gguf");
    std::fs::write(dir.join("m.gguf.part"), &data[..12_345]).unwrap();
    fetch(&format!("{base}/x"), &path, data.len() as u64, &sha(&data), &mut |_| {}, &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), data);
    assert_eq!(seen.lock().unwrap().as_slice(), ["bytes=12345-"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bytes_that_are_not_the_catalogs_are_discarded_and_a_cancel_stops() {
    let data = vec![7u8; 10_000];
    let (base, _) = serve(data.clone());
    let dir = scratch("bad");
    let path = dir.join("m.gguf");
    let err = fetch(&format!("{base}/x"), &path, data.len() as u64, &"0".repeat(64), &mut |_| {}, &AtomicBool::new(false)).unwrap_err();
    assert!(err.contains("SHA-256"), "{err}");
    assert!(!path.exists() && !dir.join("m.gguf.part").exists(), "nothing kept");
    let err = fetch(&format!("{base}/x"), &path, 5_000, &sha(&data), &mut |_| {}, &AtomicBool::new(false)).unwrap_err();
    assert!(err.contains("più byte"), "a larger file than the catalog's: {err}");
    let err = fetch(&format!("{base}/x"), &path, data.len() as u64, &sha(&data), &mut |_| {}, &AtomicBool::new(true)).unwrap_err();
    assert_eq!(err, "annullato");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A model found on Hugging Face (not in the catalog): downloaded at its commit, checked by its
/// SHA-256, then listed among the found models with its projector, ready for «Usa per».
#[test]
fn a_found_model_is_downloaded_checked_and_listed() {
    let data: Vec<u8> = (0..30_000u32).map(|i| (i % 97) as u8).collect();
    let (base, _) = serve(data.clone());
    let models = scratch("found");
    let downloads = Arc::new(earendel_engine::offer_downloads::OfferDownloads::default());
    let spec = serde_json::json!({"repo": "org/Some-GGUF", "revision": "a".repeat(40), "file": "Q4/some-Q4_K_M.gguf", "size_bytes": data.len(), "sha256": sha(&data),
                                  "mmproj": {"file": "mmproj-some.gguf", "size_bytes": data.len(), "sha256": sha(&data)}});
    downloads.start_found(&spec, &models, &base).unwrap();
    for _ in 0..100 {
        if downloads.progress("org/Some-GGUF/Q4/some-Q4_K_M.gguf").is_some_and(|p| p.state == "installed") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let found = earendel_engine::offer_downloads::found(&models);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0]["repo"].clone(), found[0]["file"].clone()), (serde_json::json!("org/Some-GGUF"), serde_json::json!("some-Q4_K_M.gguf")));
    assert!(found[0]["mmproj_path"].as_str().unwrap().ends_with("mmproj-some.gguf"));
    assert_eq!(downloads.found_transfers(), vec![serde_json::json!({
        "key":"org/Some-GGUF/Q4/some-Q4_K_M.gguf", "state":"installed", "projector":"mmproj-some.gguf",
        "done":2 * data.len(), "total":2 * data.len(), "error":null
    })]);
    let bad = serde_json::json!({"repo": "../x", "revision": "a".repeat(40), "file": "m.gguf", "size_bytes": 1, "sha256": "0".repeat(64)});
    assert!(downloads.start_found(&bad, &models, &base).is_err(), "a bad repository name never reaches a URL");
    let _ = std::fs::remove_dir_all(&models);
}

#[test]
fn projector_choice_belongs_to_one_file_in_one_repository() {
    use earendel_engine::offer_downloads::{found, remove, OfferDownloads};
    use serde_json::json;
    let models = scratch("projector-choice");
    let dir = models.join("offers/org--Some-GGUF");
    let data = b"fixture";
    let (base, _) = serve(data.to_vec());
    let downloads = Arc::new(OfferDownloads::default());
    let install = |name: &str, projector: Option<&str>| {
        let part = |file: &str| json!({"file":file, "size_bytes":data.len(), "sha256":sha(data)});
        let mut spec = part(name);
        spec["repo"] = json!("org/Some-GGUF");
        spec["revision"] = json!("a".repeat(40));
        spec["mmproj"] = json!(projector.map(part));
        downloads.start_found(&spec, &models, &base).unwrap();
        let key = format!("org/Some-GGUF/{name}");
        for _ in 0..250 {
            if downloads.progress(&key).is_some_and(|p| p.state == "installed") { return; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{key}: {:?}", downloads.progress(&key));
    };
    let same_name = earendel_engine::offers::OFFERS[0].file;
    install("one.gguf", Some("mmproj-a.gguf"));
    install("two.gguf", Some("mmproj-b.gguf"));
    install(same_name, None);
    let rows = found(&models);
    assert!(rows.iter().all(|row| row["sha256"] == sha(data)), "keep verified file identity for the picker");
    assert_eq!(rows.len(), 3, "{rows:?}");
    let row = |file: &str| rows.iter().find(|r| r["file"] == file).unwrap();
    assert_eq!(row("one.gguf")["mmproj_path"], json!(dir.join("mmproj-a.gguf")));
    assert_eq!(row("two.gguf")["mmproj_path"], json!(dir.join("mmproj-b.gguf")));
    assert!(row(same_name)["mmproj_path"].is_null());
    install("two.gguf", None);
    assert!(found(&models).iter().find(|r| r["file"] == "two.gguf").unwrap()["mmproj_path"].is_null());
    std::fs::write(dir.join("mmproj-a.gguf.sha256"), "0".repeat(64)).unwrap();
    assert_eq!(found(&models).len(), 2, "a different projector cannot silently replace the chosen one");
    for file in ["two.gguf", same_name, "one.gguf"] {
        remove(&models, &dir.join(file), &Default::default()).unwrap();
    }
    assert!(!dir.exists(), "selection receipts are removed too");
    std::fs::remove_dir_all(models).unwrap();
}

#[test]
fn old_downloads_keep_an_unambiguous_projector_only() {
    let models = scratch("legacy-projectors");
    let dir = models.join("offers/org--Old-GGUF");
    std::fs::create_dir_all(&dir).unwrap();
    let add = |name: &str| {
        std::fs::write(dir.join(name), b"fixture").unwrap();
        std::fs::write(dir.join(name).with_extension("gguf.sha256"), sha(b"fixture")).unwrap();
    };
    add("old.gguf");
    add("mmproj-a.gguf");
    assert_eq!(earendel_engine::offer_downloads::found(&models)[0]["mmproj_path"], serde_json::json!(dir.join("mmproj-a.gguf")));
    add("mmproj-b.gguf");
    assert!(earendel_engine::offer_downloads::found(&models)[0]["mmproj_path"].is_null());
    std::fs::remove_dir_all(models).unwrap();
}

/// A GGUF v3 header with an architecture, its block count, its MTP layers and these tensors.
fn gguf_header(path: &std::path::Path, arch: &str, blocks: u32, nextn: u32, tensors: &[String]) {
    let mut b = b"GGUF".to_vec();
    b.extend(3u32.to_le_bytes());
    b.extend((tensors.len() as u64).to_le_bytes());
    b.extend(3u64.to_le_bytes());
    let key = |b: &mut Vec<u8>, k: &str| {
        b.extend((k.len() as u64).to_le_bytes());
        b.extend(k.as_bytes());
    };
    key(&mut b, "general.architecture");
    b.extend(8u32.to_le_bytes());
    b.extend((arch.len() as u64).to_le_bytes());
    b.extend(arch.as_bytes());
    for (k, v) in [("block_count", blocks), ("nextn_predict_layers", nextn)] {
        key(&mut b, &format!("{arch}.{k}"));
        b.extend(4u32.to_le_bytes());
        b.extend(v.to_le_bytes());
    }
    for (i, name) in tensors.iter().enumerate() {
        key(&mut b, name);
        b.extend(1u32.to_le_bytes());
        b.extend(1u64.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend((i as u64 * 32).to_le_bytes());
    }
    b.extend(vec![0u8; 256]);
    std::fs::write(path, &b).unwrap();
    std::fs::write(path.with_extension("gguf.sha256"), sha(&b)).unwrap();
}

/// 2026-11-29: the found models listed ggml-org's separate MTP heads beside their models (the
/// catalog names only the models' files), and Settings › Models measured each «model»; measuring
/// `mtp-Qwen3.5-4B-Q8_0.gguf` crashed llama-server. A head is not a model to list.
#[test]
fn the_found_models_never_list_a_separate_mtp_head() {
    let models = scratch("found-heads");
    let dir = models.join("offers").join("org--Some-GGUF");
    std::fs::create_dir_all(&dir).unwrap();
    let blocks = |range: std::ops::Range<u32>| range.map(|i| format!("blk.{i}.attn_norm.weight")).collect::<Vec<_>>();
    gguf_header(&dir.join("Some-Q8_0.gguf"), "qwen35", 32, 0, &blocks(0..32));
    gguf_header(&dir.join("mtp-Some-Q8_0.gguf"), "qwen35", 33, 1, &[vec!["token_embd.weight".to_string()], blocks(32..33)].concat());
    gguf_header(&dir.join("mtp-gemma-Q8_0.gguf"), "gemma4-assistant", 4, 4, &blocks(0..4));
    // A whole model with its own MTP layer stays.
    gguf_header(&dir.join("Whole-MTP-Q8_0.gguf"), "qwen35moe", 41, 1, &blocks(0..41));
    let mut files: Vec<String> = earendel_engine::offer_downloads::found(&models).iter().map(|f| f["file"].as_str().unwrap().to_string()).collect();
    files.sort();
    assert_eq!(files, vec!["Some-Q8_0.gguf", "Whole-MTP-Q8_0.gguf"]);
    let _ = std::fs::remove_dir_all(&models);
}

#[test]
fn cancelling_while_a_partial_catalog_file_is_checked_keeps_it_for_resume() {
    let dir = scratch("stop-resume-check");
    let path = dir.join("m.gguf");
    let part = dir.join("m.gguf.part");
    let data = vec![11; 2 << 20];
    std::fs::write(&part, &data).unwrap();
    let stop = AtomicBool::new(false);
    let result = fetch("http://127.0.0.1:1", &path, data.len() as u64, &sha(&data), &mut |n| {
        if n > 0 { stop.store(true, std::sync::atomic::Ordering::SeqCst); }
    }, &stop);
    assert_eq!(result.unwrap_err(), "annullato");
    assert!(part.is_file() && !path.exists());
}

#[test]
fn ranked_qwen_mtp_download_selects_the_measured_registry_weights() {
    use earendel_engine::{catalog::Catalog, offers::catalog_for};
    let catalog = Catalog::pinned();
    let choices = catalog.choices(Some(64.0));
    let choice = choices.iter().find(|row| row["rank"] == 4).unwrap();
    let file = choice["file"].as_str().expect("ranked MTP must have a download action");
    let offers = catalog_for(Some(45.0), &|_| None, true);
    let offer = offers["offers"].as_array().unwrap().iter().find(|row| row["file"] == file).unwrap();
    assert_eq!(offer["sha256"], "e143bcc4e3375b59b1cde199d897c54f2e4ca0c75eeee1c559d64b80b445570a");
    assert_eq!(choice["title"], offer["name"]);
    assert_eq!(choice["disk_bytes"], offer["size_bytes"]);
    assert_eq!(offer["source"], "https://ollama.com/library/qwen3.6:35b-a3b-mtp-q8_0");
    assert_eq!(offer["mtp"], true);
    let plain = offers["offers"].as_array().unwrap().iter().find(|row| row["name"] == "Qwen3.6 35B-A3B").unwrap();
    assert_ne!(plain["file"], choice["file"]);
    assert!(plain.get("mtp").is_none());
    assert!(plain["source"].as_str().unwrap().starts_with("https://huggingface.co/"));
    assert_eq!(offer["fits"], true);
    assert_eq!(offer["size_bytes"], 38_705_794_976_u64);
}

#[test]
fn ranked_qwen_download_requests_the_registry_blob_and_refuses_a_truncated_reply() {
    use earendel_engine::offer_downloads::{installed, OfferDownloads};
    let offer = earendel_engine::offers::OFFERS.iter().find(|o| o.file == "Qwen3.6-35B-A3B-MTP-Q8_0.gguf").unwrap();
    let models = scratch("registry-qwen");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let registry = format!("http://{}", listener.local_addr().unwrap());
    let (send, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let mut request = String::new();
        reader.read_line(&mut request).unwrap();
        for line in reader.lines() {
            if line.unwrap().is_empty() { break; }
        }
        client.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nGGUF").unwrap();
        send.send(request).unwrap();
    });
    let downloads = Arc::new(OfferDownloads::default());
    downloads.start(offer.file, &models, "http://127.0.0.1:1", &registry).unwrap();
    let request = received.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(request.split_whitespace().nth(1), Some("/v2/library/qwen3.6/blobs/sha256:e143bcc4e3375b59b1cde199d897c54f2e4ca0c75eeee1c559d64b80b445570a"));
    for _ in 0..100 {
        if downloads.progress(offer.file).is_some_and(|p| p.state == "failed") { break; }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(downloads.progress(offer.file).unwrap().state, "failed");
    assert!(downloads.found_transfers().is_empty(), "catalog downloads have their own progress");
    assert!(installed(&models, offer).is_none());
    std::fs::remove_dir_all(models).unwrap();
}

#[test]
fn retry_after_a_projector_failure_reuses_only_verified_model_bytes() {
    use earendel_engine::offer_downloads::OfferDownloads;
    let key = "test/Qwen/model.gguf";
    let model = b"model";
    let projector = b"projector";
    let spec = serde_json::json!({"repo": "test/Qwen", "revision": "b".repeat(40),
        "file": "model.gguf", "size_bytes": model.len(), "sha256": sha(model),
        "mmproj": {"file": "mmproj-test.gguf", "size_bytes": projector.len(), "sha256": sha(projector)}});
    for case in ["valid", "truncated", "stale_marker", "wrong_marker"] {
        let models = scratch(&format!("retry-projector-{case}"));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let requests = seen.clone();
        let server = std::thread::spawn(move || {
            let mut first_projector = true;
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let line = lines.next().unwrap().unwrap();
                let path = line.split_whitespace().nth(1).unwrap();
                let file = path.rsplit('/').next().unwrap();
                for header in lines { if header.unwrap().is_empty() { break; } }
                requests.lock().unwrap().push(file.to_owned());
                let (body, done): (&[u8], bool) = if file == "model.gguf" {
                    (model, false)
                } else if first_projector {
                    first_projector = false;
                    (b"", false)
                } else {
                    (projector, true)
                };
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                stream.write_all(body).unwrap();
                if done { break; }
            }
        });
        let downloads = Arc::new(OfferDownloads::default());
        let start = |expected| {
            downloads.start_found(&spec, &models, &base).unwrap();
            for _ in 0..250 {
                if downloads.progress(key).is_some_and(|p| p.state == expected) { return; }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("{case}: expected {expected}, got {:?}", downloads.progress(key));
        };
        start("failed");
        assert!(earendel_engine::offer_downloads::found(&models).is_empty(), "a missing requested projector keeps the model pending");
        let transfers = downloads.found_transfers();
        assert_eq!(transfers[0]["state"], "failed");
        assert!(transfers[0]["error"].is_string());
        let file = models.join("offers/test--Qwen/model.gguf");
        assert_eq!(std::fs::read(&file).unwrap(), model);
        match case {
            "truncated" => std::fs::write(&file, b"mo").unwrap(),
            "stale_marker" => std::fs::write(&file, b"other").unwrap(),
            "wrong_marker" => std::fs::write(file.with_extension("gguf.sha256"), sha(b"other")).unwrap(),
            _ => {}
        }
        start("installed");
        assert_eq!(earendel_engine::offer_downloads::found(&models).len(), 1);
        server.join().unwrap();
        let mut expected = vec!["model.gguf", "mmproj-test.gguf"];
        if case != "valid" { expected.push("model.gguf"); }
        expected.push("mmproj-test.gguf");
        assert_eq!(*seen.lock().unwrap(), expected, "{case}");
        assert_eq!(std::fs::read(&file).unwrap(), model);
        assert_eq!(std::fs::read_to_string(file.with_extension("gguf.sha256")).unwrap(), sha(model));
        std::fs::remove_dir_all(models).unwrap();
    }
}

fn split_request() -> serde_json::Value {
    use serde_json::json;
    let part = |file: &str, data: &[u8]| json!({"file":file, "size_bytes":data.len(), "sha256":sha(data)});
    let one = part("quants/q8/Big-Q8_0-00001-of-00002.gguf", b"first shard");
    let two = part("quants/q8/Big-Q8_0-00002-of-00002.gguf", b"another shard");
    let mut body = one.clone();
    body["parts"] = json!([one, two]);
    body["repo"] = json!("org/Big-GGUF");
    body["revision"] = json!("a".repeat(40));
    body["mmproj"] = part("vision/mmproj-F16.gguf", b"vision");
    body
}

#[test]
fn split_request_rejects_malformed_or_ambiguous_sets_before_starting_any_transfer() {
    use earendel_engine::offer_downloads::OfferDownloads;
    use serde_json::{json, Value};
    let models = scratch("split-request");
    let downloads = Arc::new(OfferDownloads::default());
    let reject = |body: Value| {
        assert!(downloads.start_found(&body, &models, "http://127.0.0.1:1").is_err(), "{body}");
        assert!(downloads.found_transfers().is_empty());
    };
    for (field, value) in [
        ("/parts", Value::Null), ("/parts", json!([split_request()["parts"][0]])),
        ("/parts/0/size_bytes", json!(1)), ("/parts/0/sha256", json!("1".repeat(64))),
        ("/parts/1/file", json!("quants/Q4/Big-Q8_0-00002-of-00002.gguf")),
        ("/parts/1/file", json!("quants/q8/Big-Q8_0-00001-of-00002.gguf")),
        ("/parts/1/file", json!("quants/q8/Big-Q8_0-00002-of-00003.gguf")),
        ("/parts/1/size_bytes", json!(u64::MAX)), ("/parts/1/sha256", json!("bad")),
        ("/mmproj/size_bytes", json!(u64::MAX)), ("/mmproj/file", json!("mmproj-00001-of-00002.gguf")),
        ("/mmproj/file", json!("text.gguf")), ("/mmproj", json!(true)),
    ] {
        let mut bad = split_request();
        *bad.pointer_mut(field).unwrap() = value;
        reject(bad);
    }
    let mut bad = split_request();
    bad["parts"].as_array_mut().unwrap().reverse();
    reject(bad);
    let mut single = split_request();
    single.as_object_mut().unwrap().remove("parts");
    reject(single.clone());
    for name in [
        "x-1-of-2.gguf", "x-00001-of-00001.gguf", "x-00001-of-00129.gguf", "x-00000-of-00002.gguf",
        "x-00002-of-00002.gguf", "/a.gguf", "a//b.gguf", "./a.gguf", "../a.gguf", "%2e%2e/a.gguf",
        "a?b.gguf", "a#b.gguf", "a\\b.gguf", "x/mtp-head.gguf", "imatrix.gguf", "adapter_model.gguf",
    ] {
        single["file"] = json!(name);
        reject(single.clone());
    }
    assert!(!models.join("offers").exists());
    std::fs::remove_dir_all(models).unwrap();
}

#[test]
fn split_download_requires_every_receipt_and_resumes_as_one_transfer_after_restart() {
    use earendel_engine::offer_downloads::{found, remove, OfferDownloads};
    use serde_json::json;
    let models = scratch("split-download");
    let spec = split_request();
    let key = format!("org/Big-GGUF/{}", spec["file"].as_str().unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let store = models.clone();
    let server = std::thread::spawn(move || {
        // First the second shard fails verification, then a clean retry and a repair.
        let spec = split_request();
        for (file, bytes) in [
            (&spec["parts"][0], &b"first shard"[..]), (&spec["parts"][1], b"wrong bytes!!"),
            (&spec["parts"][1], b"another shard"), (&spec["mmproj"], b"vision"),
            (&spec["parts"][1], b"another shard"),
        ] {
            let (mut client, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(client.try_clone().unwrap()).lines();
            let first = reader.next().unwrap().unwrap();
            let expected = format!("/org/Big-GGUF/resolve/{}/{}", "a".repeat(40), file["file"].as_str().unwrap());
            assert_eq!(first.split_whitespace().nth(1).unwrap(), expected);
            for header in reader { if header.unwrap().is_empty() { break; } }
            assert!(found(&store).is_empty(), "no partial row while fetching {expected}");
            write!(client, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
            client.write_all(bytes).unwrap();
        }
    });
    let download = |state: &str| {
        let downloads = Arc::new(OfferDownloads::default());
        downloads.start_found(&spec, &models, &base).unwrap();
        for _ in 0..300 {
            if downloads.progress(&key).is_some_and(|p| p.state == state) { break; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let p = downloads.progress(&key).unwrap();
        assert_eq!(p.state, state, "{p:?}");
        assert_eq!(p.total, 30);
        assert_eq!(downloads.found_transfers().len(), 1);
        if state == "installed" { assert_eq!(p.done, 30); }
    };
    download("failed");
    assert!(found(&models).is_empty());
    download("installed");
    let rows = found(&models);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["repo"], "org/Big-GGUF");
    assert_eq!(row["size_bytes"], 24);
    let first = PathBuf::from(row["path"].as_str().unwrap());
    let second = first.with_file_name("Big-Q8_0-00002-of-00002.gguf");
    let projector = first.with_file_name("mmproj-F16.gguf");
    assert_eq!(row["mmproj_path"], json!(projector));
    assert_eq!(std::fs::read(&projector).unwrap(), b"vision");
    assert!(remove(&models, &second, &Default::default()).is_err());
    std::fs::write(&second, b"wrong bytes!!").unwrap();
    assert!(found(&models).is_empty(), "same size but changed since verification");
    download("installed");
    server.join().unwrap();
    assert_eq!(std::fs::read(&second).unwrap(), b"another shard");
    let marker = second.with_extension("gguf.sha256");
    std::fs::write(&marker, "b".repeat(64)).unwrap();
    assert!(found(&models).is_empty(), "stale receipt");
    std::fs::write(&marker, sha(b"another shard")).unwrap();
    assert_eq!(found(&models), rows);
    std::fs::remove_file(&second).unwrap();
    assert!(found(&models).is_empty(), "missing part");
    assert_eq!(remove(&models, &first, &Default::default()).unwrap(), 17);
    assert!(!projector.exists());
    std::fs::remove_dir_all(models).unwrap();
}

#[test]
fn split_folders_with_equal_basenames_are_independently_inspectable_assignable_and_removable() {
    use earendel_engine::{model_search, offer_downloads::{found, remove, OfferDownloads}, role_files};
    use serde_json::json;
    let models = scratch("split-dirs");
    // Minimal GGUF v3 header for the inspector and role-file reader. No inference.
    let mut b = b"GGUF".to_vec();
    b.extend(3u32.to_le_bytes());
    b.extend(0u64.to_le_bytes());
    b.extend(6u64.to_le_bytes());
    let string = |b: &mut Vec<u8>, s: &str| {
        b.extend((s.len() as u64).to_le_bytes());
        b.extend(s.as_bytes());
    };
    string(&mut b, "general.architecture");
    b.extend(8u32.to_le_bytes());
    string(&mut b, "llama");
    for (k, v) in [("llama.block_count", 2u32), ("llama.attention.head_count_kv", 2),
                   ("llama.attention.key_length", 32), ("llama.context_length", 2048), ("split.count", 2)] {
        string(&mut b, k);
        b.extend(4u32.to_le_bytes());
        b.extend(v.to_le_bytes());
    }
    let (base, seen) = serve(b.clone());
    let downloads = Arc::new(OfferDownloads::default());
    for dir in ["one", "two"] {
        let part = |i: u8| json!({"file":format!("{dir}/Big-0000{i}-of-00002.gguf"), "size_bytes":b.len(), "sha256":sha(&b)});
        let mut body = part(1);
        body["parts"] = json!([part(1), part(2)]);
        body["repo"] = json!("org/Big-GGUF");
        body["revision"] = json!("a".repeat(40));
        let key = format!("org/Big-GGUF/{}", body["file"].as_str().unwrap());
        downloads.start_found(&body, &models, &base).unwrap();
        for _ in 0..300 {
            if downloads.progress(&key).is_some_and(|p| p.state == "installed") { break; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(downloads.progress(&key).unwrap().state, "installed");
    }
    assert_eq!(seen.lock().unwrap().len(), 4);
    let rows = found(&models);
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0]["path"], rows[1]["path"]);
    for row in rows {
        assert!(row["mmproj_path"].is_null());
        let body = json!({"gguf":row["path"]});
        let inspected = model_search::inspect(&body, "f16", Some(64u64 << 30), None).unwrap();
        assert_eq!(inspected["architecture"], "llama");
        let file = role_files::read(&json!({"roles":{"heavy":body}})).pop().unwrap().1;
        let bytes = 2 * b.len() as u64;
        assert_eq!(role_files::check(&file, "f16", 1, 2048).unwrap().bytes, bytes);
        let protected = [file.gguf.canonicalize().unwrap()].into_iter().collect();
        assert!(remove(&models, &file.gguf, &protected).is_err());
        assert_eq!(remove(&models, &file.gguf, &Default::default()).unwrap(), bytes);
        assert!(!file.gguf.parent().unwrap().exists());
    }
    assert!(found(&models).is_empty());
    std::fs::remove_dir_all(models).unwrap();
}

/// bug060 A2 (founder, 2026-12-09): «Your models» listed Qwen4 35B-A3B as three files (parts 00001-3 of 3), parts
/// 2 and 3 «the GGUF file does not say its architecture», each with a delete button. A catalog model's files are
/// its library row, never a found model; a split model found on the Mac is one row, its first part, with the bytes
/// of every part, and removing it removes every part.
#[test]
fn a_split_model_is_one_found_row_and_leaves_whole() {
    let models = scratch("found-split");
    // Heavy's Qwen4 35B-A3B, as Earendel keeps it.
    let qwen4 = models.join("offers").join("ggml-org--Qwen4-35B-A3B-GGUF");
    std::fs::create_dir_all(&qwen4).unwrap();
    for name in ["Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf", "Qwen4-35B-A3B-Q8_0-00002-of-00003.gguf", "Qwen4-35B-A3B-Q8_0-00003-of-00003.gguf"] {
        std::fs::write(qwen4.join(name), b"part").unwrap();
        std::fs::write(qwen4.join(name).with_extension("gguf.sha256"), sha(b"part")).unwrap();
    }
    // A split model the person found and downloaded.
    let big = models.join("offers").join("org--Big-GGUF");
    std::fs::create_dir_all(&big).unwrap();
    let parts = ["Big-Q8_0-00001-of-00002.gguf", "Big-Q8_0-00002-of-00002.gguf"];
    for (name, bytes) in parts.iter().zip([&b"first"[..], &b"second part"[..]]) {
        std::fs::write(big.join(name), bytes).unwrap();
        std::fs::write(big.join(name).with_extension("gguf.sha256"), sha(bytes)).unwrap();
    }
    let found = earendel_engine::offer_downloads::found(&models);
    let files: Vec<&str> = found.iter().map(|f| f["file"].as_str().unwrap()).collect();
    assert_eq!(files, vec!["Big-Q8_0-00001-of-00002.gguf"], "{found:?}");
    assert_eq!(found[0]["size_bytes"], 16, "both parts' bytes");
    let freed = earendel_engine::offer_downloads::remove(&models, &big.join(parts[0]), &Default::default()).unwrap();
    assert_eq!(freed, 16);
    assert!(!big.exists(), "every part and marker gone, then the folder");
    let _ = std::fs::remove_dir_all(&models);
}
