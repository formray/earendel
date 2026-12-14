//! Downloading a missing model from the pinned registry into Earendel's own store, with the
//! manifest pinned by digest and every layer checked by SHA-256 before it is used.

mod common;

use common::{digest, scratch};
use earendel_engine::catalog::{Entry, Role};
use earendel_engine::pull::pull;
use earendel_engine::store::{Origin, Store};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

struct Registry {
    url: String,
    ranges: Arc<Mutex<Vec<String>>>,
}

/// An OCI registry stand-in: manifests by tag, blobs by digest behind a redirect, Range honoured.
fn registry(files: HashMap<String, Vec<u8>>) -> Registry {
    registry_cutting(files, None)
}

/// [`registry`] whose first whole-file answer for `cut` (a blob's key) declares the full length,
/// sends half and closes the connection cleanly: a CDN reset, a Wi-Fi drop.
fn registry_cutting(files: HashMap<String, Vec<u8>>, cut: Option<String>) -> Registry {
    let cut = Mutex::new(cut);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let ranges = Arc::new(Mutex::new(vec![]));
    let seen = ranges.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut range = None;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("range:") {
                    range = Some(v.trim().to_string());
                }
            }
            if let Some(rest) = path.strip_prefix("/v2/library/").filter(|p| p.contains("/blobs/")) {
                let digest = rest.rsplit('/').next().unwrap();
                write!(stream, "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/cdn/{digest}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                continue;
            }
            let key = path.strip_prefix("/cdn/").map(str::to_string).unwrap_or(path.clone());
            match files.get(&key) {
                Some(bytes) => {
                    if let Some(r) = &range {
                        seen.lock().unwrap().push(r.clone());
                        let start: usize = r.trim_start_matches("bytes=").trim_end_matches('-').parse().unwrap();
                        if start >= bytes.len() {
                            // What a real registry's CDN answers for a range past the end.
                            write!(stream, "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
                            continue;
                        }
                        let part = &bytes[start..];
                        write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n", part.len(), bytes.len() - 1, bytes.len()).unwrap();
                        stream.write_all(part).unwrap();
                    } else if cut.lock().unwrap().take_if(|c| *c == key).is_some() {
                        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
                        stream.write_all(&bytes[..bytes.len() / 2]).unwrap();
                    } else {
                        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
                        stream.write_all(bytes).unwrap();
                    }
                }
                None => {
                    write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                }
            }
        }
    });
    Registry { url: format!("http://127.0.0.1:{port}"), ranges }
}

struct Published {
    files: HashMap<String, Vec<u8>>,
    manifest: String,
    model: Vec<u8>,
    model_hex: String,
}

fn publish(model: &[u8], projector: &[u8]) -> Published {
    let params = br#"{"temperature":1}"#.to_vec();
    let (m, p, q) = (digest(model), digest(projector), digest(&params));
    let manifest = serde_json::to_vec(&json!({"schemaVersion": 2, "layers": [
        {"mediaType": "application/vnd.ollama.image.model", "digest": format!("sha256:{m}"), "size": model.len()},
        {"mediaType": "application/vnd.ollama.image.projector", "digest": format!("sha256:{p}"), "size": projector.len()},
        {"mediaType": "application/vnd.ollama.image.params", "digest": format!("sha256:{q}"), "size": params.len()},
    ]}))
    .unwrap();
    let mut files = HashMap::new();
    files.insert("/v2/library/qwen3.6/manifests/35b-a3b".to_string(), manifest.clone());
    files.insert(format!("sha256:{m}"), model.to_vec());
    files.insert(format!("sha256:{p}"), projector.to_vec());
    files.insert(format!("sha256:{q}"), params);
    Published { manifest: digest(&manifest), files, model: model.to_vec(), model_hex: m }
}

#[test]
fn downloads_verifies_and_resolves_from_the_own_store() {
    let p = publish(&vec![7u8; 300_000], b"projector bytes");
    let reg = registry(p.files.clone());
    let dir = scratch("pull");
    let store = Store::new(dir.join("own"), None);
    let entry = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b", &p.manifest);
    let mut events: Vec<Value> = vec![];
    pull(&entry, &store, &reg.url, &mut |e| events.push(e)).unwrap();
    let statuses: Vec<&str> = events.iter().map(|e| e["status"].as_str().unwrap()).collect();
    assert_eq!(statuses.first(), Some(&"pulling manifest"));
    // Every layer (weights, projector, params) is announced with its size before any byte.
    let first_bytes = events.iter().position(|e| e["completed"].as_u64().is_some_and(|c| c > 0)).unwrap();
    let announced = events[..first_bytes].iter().filter(|e| e["total"].as_u64().is_some()).count();
    assert_eq!(announced, 3, "{events:?}");
    assert!(statuses.contains(&"verifying sha256 digest"));
    assert_eq!(statuses.last(), Some(&"success"));
    let progress = events.iter().find(|e| e["digest"] == format!("sha256:{}", p.model_hex) && e["completed"].as_u64() == Some(300_000)).unwrap();
    assert_eq!(progress["total"].as_u64(), Some(300_000));
    let r = store.resolve(&entry).unwrap();
    assert_eq!(r.origin, Origin::Own);
    assert_eq!(std::fs::read(&r.model).unwrap(), p.model);
    assert!(r.projector.is_some());
}

#[test]
fn a_corrupt_layer_is_refused_and_not_kept() {
    let mut p = publish(&vec![1u8; 1000], b"proj");
    p.files.insert(format!("sha256:{}", p.model_hex), vec![2u8; 1000]);
    let reg = registry(p.files.clone());
    let dir = scratch("pull-bad");
    let store = Store::new(dir.join("own"), None);
    let entry = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b", &p.manifest);
    let err = pull(&entry, &store, &reg.url, &mut |_| {}).unwrap_err();
    assert!(err.contains("sha256") && err.contains("non corrisponde") && err.contains("Riprova"), "{err}");
    assert!(!dir.join("own/blobs").join(format!("sha256-{}", p.model_hex)).exists());
    assert!(store.resolve(&entry).is_err());
}

#[test]
fn a_manifest_other_than_the_pinned_one_is_refused() {
    let p = publish(b"m", b"p");
    let reg = registry(p.files.clone());
    let dir = scratch("pull-pin");
    let store = Store::new(dir.join("own"), None);
    let entry = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b", &"00".repeat(32));
    let err = pull(&entry, &store, &reg.url, &mut |_| {}).unwrap_err();
    assert!(err.contains("manifest"), "{err}");
    assert!(!dir.join("own/blobs").exists() || std::fs::read_dir(dir.join("own/blobs")).unwrap().next().is_none());
}

#[test]
fn a_partial_download_resumes() {
    let model = (0..200_000u32).map(|i| (i % 251) as u8).collect::<Vec<u8>>();
    let p = publish(&model, b"proj");
    let reg = registry(p.files.clone());
    let dir = scratch("pull-resume");
    let blobs = dir.join("own/blobs");
    std::fs::create_dir_all(&blobs).unwrap();
    std::fs::write(blobs.join(format!("sha256-{}.partial", p.model_hex)), &model[..50_000]).unwrap();
    let store = Store::new(dir.join("own"), None);
    let entry = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b", &p.manifest);
    pull(&entry, &store, &reg.url, &mut |_| {}).unwrap();
    assert!(reg.ranges.lock().unwrap().contains(&"bytes=50000-".to_string()));
    assert_eq!(std::fs::read(store.resolve(&entry).unwrap().model).unwrap(), model);
    let _ = std::io::stdout().flush();
    let _ = std::io::empty().read(&mut [0u8; 1]);
}

#[test]
fn without_a_registry_nothing_is_downloaded() {
    // Downloads off (the default): a model already on disk is reported present, a missing one is
    // refused with a reason, and no network is touched.
    let dir = scratch("pull-off");
    let ollama = common::FakeOllama::new(&dir.join("ollama"));
    let light = ollama.model_v2("qwen3.5", "9b", b"L", None, json!({}));
    let store = Store::new(dir.join("own"), Some(dir.join("ollama")));
    let present = Entry::new("qwen3.5:9b", Role::Light, "qwen3.5", "9b", &light.manifest);
    assert!(pull(&present, &store, "", &mut |_| {}).is_ok());
    let missing = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b", &"cd".repeat(32));
    let err = pull(&missing, &store, "", &mut |_| {}).unwrap_err();
    assert!(err.contains("not on disk") && err.contains("allow_pull"), "{err}");
}

/// Audit 2026-11-29: a connection that closed cleanly mid-file (no read error, just the end) was
/// taken for a corrupt file: the partial was deleted and the error was a checksum one, so nothing
/// resumed and the setup's retry started from zero. The partial stays, the error says the network,
/// and the next pull resumes from it with Range.
#[test]
fn a_connection_closed_mid_file_keeps_the_partial_and_resumes() {
    let p = publish(&vec![9u8; 400_000], b"projector bytes");
    let reg = registry_cutting(p.files.clone(), Some(format!("sha256:{}", p.model_hex)));
    let dir = scratch("pull-cut");
    let store = Store::new(dir.join("own"), None);
    let entry = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b", &p.manifest);
    let err = pull(&entry, &store, &reg.url, &mut |_| {}).unwrap_err();
    assert!(err.contains("non raggiungibile") && !err.contains("checksum"), "{err}");
    let partial = dir.join("own/blobs").join(format!("sha256-{}.partial", p.model_hex));
    assert_eq!(std::fs::metadata(&partial).map(|m| m.len()).ok(), Some(200_000), "the half that arrived is kept");
    pull(&entry, &store, &reg.url, &mut |_| {}).unwrap();
    assert_eq!(*reg.ranges.lock().unwrap(), vec!["bytes=200000-".to_string()]);
    assert_eq!(std::fs::read(store.resolve(&entry).unwrap().model).unwrap(), p.model);
}

#[test]
fn no_network_and_bad_checksums_say_so_clearly() {
    let dir = scratch("pull-net");
    let store = Store::new(dir.join("own"), None);
    let missing = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b", &"cd".repeat(32));
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed = format!("http://127.0.0.1:{}", probe.local_addr().unwrap().port());
    drop(probe);
    let err = pull(&missing, &store, &closed, &mut |_| {}).unwrap_err();
    assert!(err.contains("non raggiungibile") && err.contains("connessione a internet"), "{err}");
}

#[test]
fn a_paused_download_keeps_its_partial_file_and_resumes_from_it() {
    use std::sync::atomic::AtomicBool;
    let model = (0..3_000_000u32).map(|i| (i % 251) as u8).collect::<Vec<u8>>();
    let p = publish(&model, b"proj");
    let reg = registry(p.files.clone());
    let dir = scratch("pull-pause");
    let blobs = dir.join("own/blobs");
    std::fs::create_dir_all(&blobs).unwrap();
    let partial = blobs.join(format!("sha256-{}.partial", p.model_hex));
    std::fs::write(&partial, &model[..50_000]).unwrap();
    let store = Store::new(dir.join("own"), None);
    let entry = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b", &p.manifest);
    let paused = AtomicBool::new(true);
    let err = earendel_engine::pull::pull_until(&entry, &store, &reg.url, &mut |_| {}, &paused).unwrap_err();
    assert!(err.contains("in pausa"), "{err}");
    assert_eq!(std::fs::metadata(&partial).unwrap().len(), 50_000, "the bytes already downloaded are kept");
    paused.store(false, std::sync::atomic::Ordering::SeqCst);
    earendel_engine::pull::pull_until(&entry, &store, &reg.url, &mut |_| {}, &paused).unwrap();
    assert!(reg.ranges.lock().unwrap().contains(&"bytes=50000-".to_string()));
    assert_eq!(std::fs::read(store.resolve(&entry).unwrap().model).unwrap(), model);
}

/// Heavy comes from the registry, which had no disk check (its 40 GB could fill the disk): the
/// download does not start and says so in the setup window's sentence, nothing written.
#[test]
fn a_registry_download_that_would_fill_the_disk_does_not_start() {
    use std::sync::atomic::AtomicBool;
    let model = (0..200_000u32).map(|i| (i % 251) as u8).collect::<Vec<u8>>();
    let p = publish(&model, b"proj");
    let reg = registry(p.files.clone());
    let dir = scratch("pull-disk");
    let store = Store::new(dir.join("own"), None);
    let entry = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b", &p.manifest);
    let err = earendel_engine::pull::pull_with_disk(&entry, &store, &reg.url, &mut |_| {}, &AtomicBool::new(false), Some(10.0)).unwrap_err();
    assert!(err.starts_with("Spazio insufficiente per Arc Heavy") && err.contains("sul disco ne restano 10") && err.contains("premi Riprova"), "{err}");
    assert!(!dir.join("own/blobs").exists() || std::fs::read_dir(dir.join("own/blobs")).unwrap().next().is_none(), "nothing written");
    earendel_engine::pull::pull_with_disk(&entry, &store, &reg.url, &mut |_| {}, &AtomicBool::new(false), Some(500.0)).unwrap();
}

/// Audit 2026-11-29: a partial file that already held the whole layer (the download stopped
/// between the last byte and the rename) asked the registry for `bytes=<size>-`, which a real
/// server refuses with 416: the pull failed the same way on every retry, forever. A complete
/// partial is checked and renamed with no request; a complete one with the wrong bytes is thrown
/// away and downloaded again from zero.
#[test]
fn a_partial_that_already_holds_the_whole_layer_is_finished_without_a_request() {
    let model = (0..120_000u32).map(|i| (i % 251) as u8).collect::<Vec<u8>>();
    let p = publish(&model, b"proj");
    let reg = registry(p.files.clone());
    let dir = scratch("pull-whole-partial");
    let blobs = dir.join("own/blobs");
    std::fs::create_dir_all(&blobs).unwrap();
    std::fs::write(blobs.join(format!("sha256-{}.partial", p.model_hex)), &model).unwrap();
    let store = Store::new(dir.join("own"), None);
    let entry = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b", &p.manifest);
    pull(&entry, &store, &reg.url, &mut |_| {}).unwrap();
    assert!(reg.ranges.lock().unwrap().is_empty(), "{:?}", reg.ranges.lock().unwrap());
    assert_eq!(std::fs::read(store.resolve(&entry).unwrap().model).unwrap(), model);

    let dir = scratch("pull-whole-partial-bad");
    let blobs = dir.join("own/blobs");
    std::fs::create_dir_all(&blobs).unwrap();
    std::fs::write(blobs.join(format!("sha256-{}.partial", p.model_hex)), vec![0u8; model.len()]).unwrap();
    let store = Store::new(dir.join("own"), None);
    pull(&entry, &store, &reg.url, &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(store.resolve(&entry).unwrap().model).unwrap(), model);
}

#[test]
fn cancelling_while_a_partial_registry_layer_is_checked_keeps_it_for_resume() {
    use std::sync::atomic::AtomicBool;
    let data = vec![13; 2 << 20];
    let p = publish(&data, b"proj");
    let reg = registry(p.files.clone());
    let dir = scratch("stop-resume-check");
    let store = Store::new(dir.join("own"), None);
    let blobs = dir.join("own/blobs");
    std::fs::create_dir_all(&blobs).unwrap();
    let part = blobs.join(format!("sha256-{}.partial", p.model_hex));
    std::fs::write(&part, &data).unwrap();
    let entry = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b", &p.manifest);
    let stop = AtomicBool::new(false);
    let result = earendel_engine::pull::pull_with_disk(&entry, &store, &reg.url, &mut |event| {
        if event["status"] == "verifying partial file" { stop.store(true, std::sync::atomic::Ordering::SeqCst); }
    }, &stop, Some(500.0));
    assert_eq!(result.unwrap_err(), earendel_engine::pull::PAUSED);
    assert!(part.is_file());
}
