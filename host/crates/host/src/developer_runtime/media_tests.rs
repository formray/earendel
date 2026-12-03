//! The pictures, sounds and videos a job made, handed to the chat: uploaded to a fake Open WebUI and
//! attached to the answer in the shape the chat page draws (live test 2026-11-30, item 8 «redo»).

use super::*;
use std::cell::RefCell;

/// A fake Open WebUI: `POST /api/v1/files/` stores the upload under a new id, `GET
/// /api/v1/files/<id>/content` gives it back. An upload of a file named in `refuse` answers 500.
struct FakeChat {
    stored: RefCell<Vec<(String, String, String, Vec<u8>)>>,
    refuse: Option<&'static str>,
}

/// The part of a multipart body between `marker` and the next CRLF.
fn field<'a>(body: &'a str, marker: &str) -> &'a str {
    let start = body.find(marker).map(|i| i + marker.len()).unwrap_or(body.len());
    let rest = &body[start..];
    &rest[..rest.find(['\r', '"']).unwrap_or(rest.len())]
}

impl Env for FakeChat {
    fn exchange(&self, _: &Value, method: &str, path: &str, _: &Value, body: Option<Vec<u8>>, _: Option<f64>, _: Option<f64>) -> R<(Value, Value)> {
        match method {
            "POST" => {
                assert_eq!(path, "/api/v1/files/?process=false");
                let raw = body.expect("a multipart body");
                let text = String::from_utf8_lossy(&raw).to_string();
                let name = field(&text, "filename=\"").to_string();
                let kind = field(&text, "Content-Type: ").to_string();
                if self.refuse == Some(name.as_str()) {
                    return Ok((json!(500), json!("{\"detail\": \"disk full\"}")));
                }
                let head = text.find("\r\n\r\n").unwrap() + 4;
                let tail = raw.len() - raw.windows(4).rev().position(|w| w == b"\r\n--").map(|p| p + 4).unwrap();
                let id = format!("f{}", self.stored.borrow().len() + 1);
                self.stored.borrow_mut().push((id.clone(), name, kind, raw[head..tail].to_vec()));
                Ok((json!(200), json!(json!({"id": id}).to_string())))
            }
            "GET" => {
                let id = path.trim_start_matches("/api/v1/files/").trim_end_matches("/content");
                let stored = self.stored.borrow();
                let (_, _, _, data) = stored.iter().find(|row| row.0 == id).expect("a stored file");
                Ok((json!(200), py::bytes_value(data)))
            }
            other => panic!("unexpected {other} {path}"),
        }
    }
    fn call(&self, _: &Value, _: Option<&str>, _: Vec<Value>, _: Map<String, Value>, _: Mode, _: Option<f64>) -> R<Value> {
        Ok(Value::Null)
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
    fn set_item(&self, _: &Value, _: &str, _: Value) -> R<()> {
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
        unimplemented!()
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
}

fn project(name: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("earendel-media-{name}-{}", uuid4_hex()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// Live test 2026-11-30, item 8 «redo» (build de314b63): the job's chart.jpg was uploaded and attached
/// (message files `chart.jpg` image/jpeg, then `progetto.zip`), yet the chat showed only the ZIP's chip.
/// Open WebUI 0.11.4's ResponseMessage draws a file whose `content_type` is `image/…` as a picture with
/// `src = file.url`, and the card had no `url`: the picture fell back to the placeholder and no chip was
/// drawn. A picture now reaches the message as the picture itself (its content URL) and as a chip the
/// person clicks and downloads; a sound or video with its player source and chip; a refused upload is left
/// out without sinking the others; the files come before the archive.
#[test]
fn a_chart_the_job_made_reaches_the_chat_as_a_picture_and_a_chip_before_the_archive() {
    let root = project("handover");
    let since = std::time::SystemTime::now() - std::time::Duration::from_secs(5);
    std::fs::write(root.join("chart.jpg"), b"\xff\xd8\xff\xe0 chart").unwrap();
    std::fs::write(root.join("tone.wav"), b"RIFF tone").unwrap();
    std::fs::write(root.join("broken.png"), b"\x89PNG broken").unwrap();
    std::fs::write(root.join("main.py"), b"print(1)").unwrap();
    let env = FakeChat { stored: RefCell::new(Vec::new()), refuse: Some("broken.png") };
    let rt = Rt::new(&env);
    let turn = json!({"auth": {"authorization": "Bearer t"}, "deadline": monotonic() + 60.0});
    let (made, facts) = rt.hand_over_media(&Value::Null, &turn, &root, since, "Make a JPEG chart and a WAV tone", None).unwrap();

    let stored: Vec<(String, String, Vec<u8>)> = env.stored.borrow().iter().map(|(_, n, k, d)| (n.clone(), k.clone(), d.clone())).collect();
    assert_eq!(stored, vec![
        ("chart.jpg".to_string(), "image/jpeg".to_string(), b"\xff\xd8\xff\xe0 chart".to_vec()),
        ("tone.wav".to_string(), "audio/wav".to_string(), b"RIFF tone".to_vec()),
    ], "the bytes on disk, with their own type; the refused picture is not there");
    assert_eq!(made, vec![
        json!({"type": "image", "id": "f1", "name": "chart.jpg", "size": 10, "content_type": "image/jpeg", "url": "/api/v1/files/f1/content"}),
        json!({"type": "file", "id": "f1", "name": "chart.jpg", "size": 10}),
        json!({"type": "audio", "id": "f2", "name": "tone.wav", "size": 9, "content_type": "audio/wav", "url": "/api/v1/files/f2/content"}),
        json!({"type": "file", "id": "f2", "name": "tone.wav", "size": 9, "content_type": "audio/wav"}),
    ]);
    assert_eq!(facts, vec!["chart.jpg (JPEG, 10 B)", "tone.wav (WAV, 9 B)"], "each file named once in «Files created», with what its bytes are");

    let archive = json!({"type": "file", "id": "z1", "name": "progetto.zip", "size": 3, "content_type": "application/zip"});
    let files = message_files(&made, true, &[], &archive, false);
    let explicit = project_files(&archive, &made);
    assert_eq!(explicit[0], archive);
    assert_eq!(&explicit.as_array().unwrap()[1..], made.as_slice());
    // Founder, 2026-11-30: the files made are the result; the ZIP is linked in the answer's details.
    assert_eq!(files.as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect::<Vec<_>>(),
               vec!["chart.jpg", "chart.jpg", "tone.wav", "tone.wav"], "the produced files, no ZIP beside them");
    assert_eq!(message_files(&made, true, &[], &archive, true).as_array().unwrap().len(), 4, "a run-only answer carries no archive");
    assert_eq!(message_files(&[], false, &[], &archive, false), json!([archive]), "a project with no file made is its ZIP");
    assert_eq!(message_files(&made[2..], false, &[], &archive, false), json!([made[2], made[3], archive]),
               "a project that also made a sound (not what was asked): the sound and the project's ZIP");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn video_and_audio_deliveries_include_an_inline_source_and_a_downloadable_chip() {
    for (name, kind, player) in [("circle_animation.mp4", "video/mp4", "video"), ("tone.wav", "audio/wav", "audio")] {
        let card = json!({"type": "file", "id": "stored", "name": name, "size": 91_558, "content_type": kind});
        assert_eq!(media_entries(&card), vec![
            json!({"type": player, "id": "stored", "name": name, "size": 91_558, "content_type": kind,
                   "url": "/api/v1/files/stored/content"}),
            card,
        ]);
    }
}

/// The checks at finish for a produced file are facts, not a test suite: it exists, what its bytes are
/// (not only its extension), that it is not empty and, for a picture, its size in pixels. A file whose
/// bytes are not what its name says is said so; the host does not judge the picture.
#[test]
fn a_produced_file_is_described_by_its_bytes() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 4, 176, 0, 0, 2, 238]);
    png.resize(2048, 0);
    assert_eq!(media_fact("chart.png", "image/png", &png), "chart.png (PNG, 1200 × 750, 2.0 KB)");
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 17, 8, 2, 238, 4, 176];
    jpeg.resize(37478, 0);
    assert_eq!(media_fact("chart.jpg", "image/jpeg", &jpeg), "chart.jpg (JPEG, 1200 × 750, 36.6 KB)");
    let gif = b"GIF89a\x40\x01\xf0\x00rest".to_vec();
    assert_eq!(media_fact("ball.gif", "image/gif", &gif), "ball.gif (GIF, 320 × 240, 14 B)");
    assert_eq!(media_fact("clip.mp4", "video/mp4", b"\0\0\0\x18ftypisom"), "clip.mp4 (MP4, 12 B)");
    assert_eq!(media_fact("chart.jpg", "image/jpeg", b"<html>not a picture</html>"), format!("chart.jpg ({}, 26 B)", trf!("i suoi byte non sono un {}", "JPEG")));
}

/// The delivery's line about the produced files: their facts when there are some; for a request that
/// asked for a picture, sound or video and got none, that it was not made (never silence and a ZIP).
#[test]
fn the_delivery_says_which_files_were_made_or_that_none_was() {
    let facts = vec!["chart.jpg (JPEG, 1200 × 750, 36.6 KB)".to_string()];
    assert_eq!(media_notice(&facts, "Make a JPEG chart of these numbers: Jan 12."),
               Some(trf!("File creati: {}. Usa Scarica per salvarli sul Mac.", "chart.jpg (JPEG, 1200 × 750, 36.6 KB)")));
    assert_eq!(media_notice(&[], "Make a JPEG chart of these numbers: Jan 12."),
               Some(tr("Nessuna immagine, suono o video è stato creato nella cartella del progetto.").to_string()));
    assert_eq!(media_notice(&[], "Write a Python script that renames photos by date."), None);
}

/// Live test 2026-11-30, item 19: a database, an archive or a binary file a job made is handed to the chat
/// as a chip to download, with what its bytes are; asked for and not made, the delivery says so.
#[test]
fn a_database_or_archive_the_job_made_is_handed_over_as_a_chip() {
    let root = std::env::temp_dir().join(format!("earendel-made-file-{}", uuid4_hex()));
    std::fs::create_dir_all(&root).unwrap();
    let since = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    let mut sqlite = b"SQLite format 3\0".to_vec();
    sqlite.extend_from_slice(&[0u8; 84]);
    std::fs::write(root.join("library.db"), &sqlite).unwrap();
    std::fs::write(root.join("haiku.zip"), b"PK\x03\x04rest").unwrap();
    std::fs::write(root.join("main.py"), b"print(1)").unwrap();
    let found: Vec<(String, &str)> = produced_media(&root, since).into_iter().map(|(r, _, k)| (r, k)).collect();
    assert_eq!(found, vec![("haiku.zip".to_string(), "application/zip"), ("library.db".to_string(), "application/vnd.sqlite3")]);
    let card = json!({"type": "file", "id": "f", "name": "library.db", "size": 100, "content_type": "application/vnd.sqlite3"});
    assert_eq!(media_entries(&card), vec![card.clone()]);
    assert_eq!(media_fact("library.db", "application/vnd.sqlite3", &sqlite), "library.db (SQLite, 100 B)");
    assert!(media_fact("library.db", "application/vnd.sqlite3", b"CREATE TABLE").contains(&trf!("i suoi byte non sono un {}", "SQLite")));
    let asked = "Create a SQLite database of a small library: books, members, loans, with some sample rows, and tell me how to open it.";
    assert!(hands_over("application/vnd.sqlite3", asked) && !hands_over("image/png", "Build a Flask app for my recipes"));
    assert!(!hands_over("application/vnd.sqlite3", "Build a Flask app for my recipes"));
    assert_eq!(media_notice(&[], asked), Some(tr("Nessun file del tipo chiesto è stato creato nella cartella del progetto.").to_string()));
    let _ = std::fs::remove_dir_all(&root);
}

/// Live 2026-11-30: «Write an SRT subtitle file…» delivered video_subtitles.srt only inside the ZIP. A
/// document of the kind the request names, and a project's one source file, are stored in the chat with
/// their bytes and handed over as chips; a file that is not there is left out.
#[test]
fn a_named_document_is_stored_in_the_chat_as_its_own_chip() {
    let root = project("document");
    std::fs::write(root.join("video_subtitles.srt"), b"1\n00:00:00,000 --> 00:00:06,000\nWelcome.\n").unwrap();
    let env = FakeChat { stored: RefCell::new(Vec::new()), refuse: None };
    let rt = Rt::new(&env);
    let turn = json!({"auth": {"authorization": "Bearer t"}, "deadline": monotonic() + 60.0});
    let wanted = answer::named_documents(&json!(["write_srt.py", "video_subtitles.srt"]), "Write an SRT subtitle file for a 30-second video.");
    let (made, facts) = rt.hand_over_named(&Value::Null, &turn, &root, &[wanted, vec!["gone.txt".to_string()]].concat()).unwrap();
    let stored: Vec<(String, String)> = env.stored.borrow().iter().map(|(_, n, k, _)| (n.clone(), k.clone())).collect();
    assert_eq!(stored, vec![("video_subtitles.srt".to_string(), "text/plain".to_string())]);
    assert_eq!(made, vec![json!({"type": "file", "id": "f1", "name": "video_subtitles.srt", "size": 41, "content_type": "text/plain"})]);
    assert_eq!(facts, vec!["video_subtitles.srt (SRT, 41 B)"]);
    let _ = std::fs::remove_dir_all(&root);
}

/// Acceptance 2026-11-30, case 7: «Write a Python script that renames every .jpg in a folder to its date
/// taken…» attached the job's eight sample pictures (`2021-11-24.jpg`, `corrupt.jpg`…) beside the script.
/// Pictures a job makes to try its program are not what was asked: a picture, a sound or a video goes to
/// the chat only when the request asks for one, as a database or an archive already did.
#[test]
fn sample_pictures_a_script_was_tried_on_are_not_handed_over() {
    for script in ["Write a Python script that renames every .jpg in a folder to its date taken, and save it as a file.",
                   "Scrivi uno script Python che rinomini ogni .jpg di una cartella con la data dello scatto e salvalo come file."] {
        assert!(!hands_over("image/jpeg", script), "{script}");
    }
    for (kind, asked) in [
        ("image/png", "Make a PNG chart of monthly sales: Jan 120, Feb 135, Mar 90, Apr 160, May 175, with a title and axis labels."),
        ("image/jpeg", "Make a JPEG chart of these numbers: Jan 12, Feb 18, Mar 9, Apr 22."),
        ("image/gif", "Make an animated GIF of a bouncing ball."),
        ("image/svg+xml", "Draw me an SVG logo: a blue circle with a white star inside."),
        ("image/png", "Make a diagram of a login flow: user, form, server, database, as an image."),
        ("video/mp4", "Make a 5-second MP4 animation of a circle growing and shrinking."),
        ("audio/wav", "Make a WAV file with a two-second 440 Hz beep."),
        ("image/png", "Make a QR code PNG that opens https://example.org."),
        ("image/png", "Make a 512 by 512 app icon PNG with a gradient and the letter E."),
        ("image/jpeg", "Crea un grafico JPEG di questi numeri: gen 12, feb 18, mar 9, apr 22."),
        ("image/gif", "Crea una GIF animata di una palla che rimbalza."),
        ("image/png", "Crea un grafico PNG delle vendite mensili: gen 120, feb 135, mar 90, apr 160, mag 175, con titolo ed etichette degli assi."),
        ("image/svg+xml", "Disegnami un logo SVG: un cerchio blu con una stella bianca all'interno."),
        ("image/png", "Crea un codice QR in PNG che apra https://example.org."),
        ("image/png", "Crea come immagine un diagramma del flusso di accesso: utente, modulo, server, database."),
        ("image/png", "Crea un'icona per app in PNG di 512 per 512 pixel con un gradiente e la lettera E."),
        ("video/mp4", "Crea un'animazione MP4 di 5 secondi con un cerchio che si ingrandisce e si rimpicciolisce."),
        ("audio/wav", "Crea un file WAV con un segnale acustico a 440 Hz della durata di due secondi."),
    ] {
        assert!(hands_over(kind, asked), "{asked}");
    }
}

#[test]
fn media_delivery_attaches_both_named_outputs_before_any_intermediate_clips() {
    let root = project("two-output-files");
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/live/fixtures/acceptance-20261130");
    let video = std::fs::read(fixtures.join("28/circle_animation.mp4")).unwrap();
    let audio = std::fs::read(fixtures.join("29/beep.wav")).unwrap();
    // A renderer often writes one clip per scene before concatenation. They can fill the chip limit.
    for n in 0..10 { std::fs::write(root.join(format!("clip-{n}.mp4")), &video).unwrap(); }
    std::fs::write(root.join("semaforo.mp4"), &video).unwrap();
    std::fs::write(root.join("tono.wav"), &audio).unwrap();
    let env = FakeChat { stored: RefCell::new(Vec::new()), refuse: None };
    let rt = Rt::new(&env);
    let turn = json!({"auth": {"authorization":"Bearer t"}, "deadline":monotonic() + 60.0});
    let request = "Genera semaforo.mp4 con tre secondi di colori e un tono, e tono.wav con il suono. Usa ffmpeg sul Mac e consegnami entrambi i file.";
    let (made, _) = rt.hand_over_media(&Value::Null, &turn, &root, std::time::UNIX_EPOCH, request, None).unwrap();
    let files = message_files(&made, answer::file_asked(request), &[], &json!({"name":"progetto.zip"}), false);
    let entries: Vec<_> = files.as_array().unwrap().iter().map(|f| (f["name"].as_str(), f["type"].as_str())).collect();
    assert_eq!(entries, vec![(Some("semaforo.mp4"), Some("video")), (Some("semaforo.mp4"), Some("file")),
                             (Some("tono.wav"), Some("audio")), (Some("tono.wav"), Some("file"))]);
    let stored = env.stored.borrow();
    assert_eq!(stored[0].3, video);
    assert_eq!(stored[1].3, audio);
    assert!(!hands_over("audio/wav", "Genera un archivio ZIP con traccia.wav e video.mp4"), "the ZIP was requested");
    assert!(!hands_over("video/mp4", "Build an app that converts MP4 to WAV"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_downloadable_html_chip_carries_its_offline_dependency() {
    let root = project("offline-page");
    std::fs::create_dir(root.join("pages")).unwrap();
    let relative = "pages/scene.html";
    let source = b"<!doctype html><script src='../vendor/three-r128/three.min.js'></script><script>document.title=new THREE.Scene().type;</script>";
    std::fs::write(root.join(relative), source).unwrap();
    let env = FakeChat { stored: RefCell::new(Vec::new()), refuse: None };
    let rt = Rt::new(&env);
    let turn = json!({"auth": {}, "deadline": monotonic() + 60.0});
    let (cards, facts) = rt.hand_over_named(&Value::Null, &turn, &root, &[relative.to_string()]).unwrap();
    let saved = env.stored.borrow();
    let [(id, name, _, bytes)] = saved.as_slice() else { panic!("expected one attachment") };
    assert!(std::str::from_utf8(bytes).unwrap().contains("data:text/javascript;base64,"), "download still needs the project's library");
    assert_eq!(cards[0]["id"], json!(id));
    assert_eq!(name, "scene.html");
    assert_eq!(cards[0]["size"], json!(bytes.len()));
    assert_eq!(facts, vec![answer::document_fact(name, bytes)]);
    assert_eq!(std::fs::read(root.join(relative)).unwrap(), source);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_primary_file_snapshot_is_uploaded_and_read_back_with_its_own_type() {
    let folder = project("single-output");
    let file = folder.join("counts.csv");
    let original = b"team,count\r\nred,2\r\n";
    std::fs::write(&file, original).unwrap();
    let snapshot = || json!({"name":"counts.csv", "declared_output":"exports/counts.csv",
                              "payload":earendel_job::jobs_py::bytes_value(&std::fs::read(&file).unwrap())});
    let env = FakeChat { stored: RefCell::new(Vec::new()), refuse: None };
    let rt = Rt::new(&env);
    let turn = json!({"auth": {"authorization":"Bearer t"}, "deadline":monotonic() + 60.0});
    let first = rt.upload(&Value::Null, &turn, &snapshot()).unwrap();
    std::fs::write(&file, b"team,count\nred,9\n").unwrap();
    let second = rt.upload(&Value::Null, &turn, &snapshot()).unwrap();
    assert_ne!(first["id"], second["id"]);
    for (card, bytes) in [(&first, original.as_slice()), (&second, b"team,count\nred,9\n".as_slice())] {
        assert_eq!(card["name"], "counts.csv");
        assert_eq!(card["content_type"], "text/csv");
        let receipt = json!({"state":"verified_build","delivered":{"output":"exports/counts.csv"},"file":card});
        assert!(super::owned::replay_headline(&receipt).contains("counts.csv"));
        let path = format!("/api/v1/files/{}/content", card["id"].as_str().unwrap());
        let (status, downloaded) = rt.exchange(&Value::Null, "GET", &path, &turn["auth"], None, None).unwrap();
        assert_eq!(status, 200);
        assert_eq!(py::bytes_like(&downloaded).unwrap(), bytes);
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_declared_project_archive_is_not_uploaded_again_as_a_separate_output() {
    let root = project("archive-chips");
    for name in ["bundle.zip", "data.zip"] {
        std::fs::write(root.join(name), b"PK\x03\x04payload").unwrap();
    }
    let env = FakeChat { stored: RefCell::new(Vec::new()), refuse: None };
    let rt = Rt::new(&env);
    let turn = json!({"auth":{"authorization":"Bearer t"},"deadline":monotonic() + 60.0});
    let (made, _) = rt.hand_over_media(&Value::Null, &turn, &root, std::time::UNIX_EPOCH,
        "Create a ZIP archive.", Some("bundle.zip")).unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0]["name"], "data.zip");
    std::fs::remove_dir_all(root).unwrap();
}
