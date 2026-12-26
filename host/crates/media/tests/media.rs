//! The media readers on files made here (macOS `say`, `afconvert` and a Swift fixture maker), never a
//! person's files. AVFoundation and Vision run for real; whisper and the vision model are replaced by
//! fakes (no model runs in tests), and the engine client is checked against a fake engine.

use earendel_media::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

fn swiftc(source: &str, out: &Path) {
    let status = std::process::Command::new("swiftc")
        .args(["-O", "-parse-as-library", "-target", "arm64-apple-macosx13.0", "-o"])
        .arg(out)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join(source))
        .status()
        .expect("swiftc");
    assert!(status.success(), "swiftc {source}");
}

/// The helper and the fixture maker, compiled once per test run; EARENDEL_MEDIA_BIN set.
fn tools() -> &'static (PathBuf, PathBuf) {
    static TOOLS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
    TOOLS.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("media-tools");
        std::fs::create_dir_all(&dir).unwrap();
        let (helper, maker) = (dir.join("earendel-media"), dir.join("make_fixtures"));
        swiftc("swift/earendel-media.swift", &helper);
        swiftc("tests/make_fixtures.swift", &maker);
        std::env::set_var("EARENDEL_MEDIA_BIN", &helper);
        (helper, maker)
    })
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("media-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(program: &str, args: &[&std::ffi::OsStr]) {
    let status = std::process::Command::new(program).args(args).status().unwrap();
    assert!(status.success(), "{program} {args:?}");
}

/// A spoken Italian sentence as AIFF (macOS's own voice, offline).
fn spoken(dir: &Path) -> PathBuf {
    let file = dir.join("voce.aiff");
    run("say", &["-o".as_ref(), file.as_os_str(), "Buongiorno, questa è una prova di lettura dei file audio.".as_ref()]);
    file
}

/// A fake whisper: one segment per piece, saying where the piece began by its length, in Italian.
struct FakeSpeech {
    calls: Mutex<Vec<usize>>,
}

impl Speech for FakeSpeech {
    fn transcribe(&self, wav: &[u8]) -> Result<Value, String> {
        let samples = pcm(wav).ok_or("not a wav")?.len() / 2;
        let mut calls = self.calls.lock().unwrap();
        calls.push(samples);
        let n = calls.len();
        Ok(json!({"language": "italian", "segments": [
            {"start": 1.0, "end": 3.5, "text": format!(" pezzo {n}, prima frase ")},
            {"start": 4.0, "end": 4.5, "text": "[BLANK_AUDIO]"}
        ]}))
    }
}

struct FakeSight;

impl Sight for FakeSight {
    fn describe(&self, jpeg: &[u8]) -> Result<String, String> {
        assert!(jpeg.starts_with(&[0xFF, 0xD8]), "a JPEG");
        Ok("Uno schermo di un solo colore.".into())
    }
}

#[test]
fn every_audio_format_decodes_to_16k_mono_pcm() {
    tools();
    let dir = scratch("formats");
    let aiff = spoken(&dir);
    let mut made = vec![aiff.clone()];
    for (name, format, data) in [("voce.m4a", "m4af", "aac"), ("voce.flac", "flac", "flac"), ("voce.wav", "WAVE", "LEI16"), ("voce.aac", "adts", "aac"), ("voce.caf", "caff", "ima4")] {
        let out = dir.join(name);
        run("afconvert", &["-f".as_ref(), format.as_ref(), "-d".as_ref(), data.as_ref(), aiff.as_os_str(), out.as_os_str()]);
        made.push(out);
    }
    let expected = probe(&aiff).unwrap().duration;
    assert!(expected > 2.0, "{expected}");
    for file in made {
        let started = Instant::now();
        let out = dir.join("out.wav");
        let seconds = decode_audio(&file, &out, expected).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let bytes = std::fs::read(&out).unwrap();
        let samples = pcm(&bytes).unwrap();
        assert!((seconds - expected).abs() < 0.1, "{}: {seconds} vs {expected}", file.display());
        assert_eq!(samples.len(), (seconds * 32000.0).round() as usize, "{}", file.display());
        assert_eq!(&bytes[22..28], &[1, 0, 0x80, 0x3E, 0, 0], "mono, 16 kHz");
        eprintln!("decoded {} in {:?}", file.file_name().unwrap().to_string_lossy(), started.elapsed());
    }
    let text = dir.join("note.mp3");
    std::fs::write(&text, b"not audio at all, only text").unwrap();
    assert!(decode_audio(&text, &dir.join("x.wav"), 1.0).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Seconds of a tone, then of silence, as PCM bytes.
fn tone_then_silence(tone: f64, silence: f64) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..(tone * RATE as f64) as usize {
        let v = ((i as f64 * 440.0 * std::f64::consts::TAU / RATE as f64).sin() * 8000.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend(std::iter::repeat_n(0u8, 2 * (silence * RATE as f64) as usize));
    out
}

#[test]
fn long_audio_is_cut_in_quiet_moments_and_covered_whole() {
    // 115 s of sound and 2 s of silence, three times: cuts must fall in the silences.
    let mut samples = Vec::new();
    for _ in 0..3 {
        samples.extend(tone_then_silence(115.0, 2.0));
    }
    let ranges = pieces(&samples, CHUNK_SECONDS);
    assert_eq!(ranges.len(), 3, "{ranges:?}");
    assert_eq!(ranges[0].0, 0);
    assert_eq!(ranges.last().unwrap().1, samples.len() / 2);
    for pair in ranges.windows(2) {
        assert_eq!(pair[0].1, pair[1].0, "contiguous");
        let cut = pair[0].1 as f64 / RATE as f64 % 117.0;
        assert!((115.0..117.0).contains(&cut), "cut at {cut} s into a 117 s block is in its silence");
    }
    assert!(ranges.iter().all(|(a, b)| (b - a) as f64 / RATE as f64 <= CHUNK_SECONDS));
    // A short recording is one piece; an empty one too.
    assert_eq!(pieces(&tone_then_silence(3.0, 0.0), CHUNK_SECONDS), vec![(0, 3 * RATE)]);
    assert_eq!(pieces(&[], CHUNK_SECONDS), vec![(0, 0)]);
    let back = wav(&samples[..64]);
    assert_eq!(pcm(&back), Some(&samples[..64]));
}

#[test]
fn an_audio_file_reads_as_a_transcript_with_times_language_and_progress() {
    tools();
    let dir = scratch("transcript");
    // 4 min 10 s: the spoken sentence at the start, then a tone, written as a WAV file.
    let voice = spoken(&dir);
    let decoded = dir.join("voice16.wav");
    decode_audio(&voice, &decoded, 10.0).unwrap();
    let mut samples = pcm(&std::fs::read(&decoded).unwrap()).unwrap().to_vec();
    samples.extend(tone_then_silence(246.0, 1.0));
    let file = dir.join("riunione.wav");
    std::fs::write(&file, wav(&samples)).unwrap();
    let cache = dir.join("cache");
    let speech = FakeSpeech { calls: Mutex::new(Vec::new()) };
    let steps = Mutex::new(Vec::new());
    let started = Instant::now();
    let reading = read_cached_in(&cache, &file, Kind::Audio, &speech, None, &|s| steps.lock().unwrap().push(s)).unwrap();
    eprintln!("read a {:.0} s file in {:?} (fake whisper)", reading.duration, started.elapsed());
    assert_eq!(*steps.lock().unwrap(), vec![Step::Transcribed(1, 3), Step::Transcribed(2, 3), Step::Transcribed(3, 3)]);
    assert_eq!(reading.language.as_deref(), Some("italian"));
    assert_eq!(reading.segments.len(), 3, "the blank segment is dropped: {:?}", reading.segments);
    // Each piece's times are moved by where it starts.
    let starts: Vec<f64> = reading.segments.iter().map(|s| s.start).collect();
    assert_eq!(starts[0], 1.0);
    assert!(starts[1] > 110.0 && starts[1] < 122.0, "{starts:?}");
    let text = earendel_i18n::in_english(|| reading.text("riunione.wav"));
    assert!(text.starts_with("riunione.wav: audio recording, 04:1"), "{text}");
    assert!(text.contains("language Italian. Transcript (whisper, on this Mac) with times:\n[00:01] pezzo 1, prima frase\n[01:5"), "{text}");
    let italian = reading.text("riunione.wav");
    assert!(italian.contains("lingua italiano") || earendel_i18n::english(), "{italian}");
    // The second read comes from the cache: whisper is not called again.
    let again = read_cached_in(&cache, &file, Kind::Audio, &speech, None, &|_| {}).unwrap();
    assert_eq!(again, reading);
    assert_eq!(speech.calls.lock().unwrap().len(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn speech_that_never_answers_is_said_in_the_reading_and_not_cached() {
    tools();
    let dir = scratch("nospeech");
    let file = spoken(&dir);
    struct Down;
    impl Speech for Down {
        fn transcribe(&self, _: &[u8]) -> Result<Value, String> {
            Err("speech_unavailable".into())
        }
    }
    let reading = read_cached_in(&dir.join("cache"), &file, Kind::Audio, &Down, None, &|_| {}).unwrap();
    assert_eq!(reading.missing, vec!["speech_unavailable".to_string()]);
    assert!(earendel_i18n::in_english(|| reading.text("voce.aiff")).ends_with("(transcription failed: the speech engine did not answer)"));
    assert!(std::fs::read_dir(dir.join("cache")).map_or(true, |d| d.count() == 0), "a failed reading is not kept");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_video_reads_as_its_transcript_and_keyframes_at_scene_changes() {
    let (_, maker) = tools();
    let dir = scratch("video");
    let voice = spoken(&dir);
    let m4a = dir.join("voce.m4a");
    run("afconvert", &["-f".as_ref(), "m4af".as_ref(), "-d".as_ref(), "aac".as_ref(), voice.as_os_str(), m4a.as_os_str()]);
    let video = dir.join("clip.mov");
    run(maker.to_str().unwrap(), &["video".as_ref(), video.as_os_str(), m4a.as_os_str(), "6".as_ref()]);
    let speech = FakeSpeech { calls: Mutex::new(Vec::new()) };
    let started = Instant::now();
    let reading = read(&video, Kind::Video, &speech, Some(&FakeSight), &|_| {}).unwrap();
    eprintln!("read a 6 s video in {:?} (fake whisper and vision)", started.elapsed());
    assert_eq!((reading.width, reading.height), (320, 240));
    // Three plain colours in turn: a frame at the start and one after each change, no more.
    let times: Vec<f64> = reading.frames.iter().map(|f| f.0).collect();
    assert_eq!(times.len(), 3, "{times:?}");
    assert!(times[0] < 1.0 && (1.5..2.6).contains(&times[1]) && (3.5..4.6).contains(&times[2]), "{times:?}");
    assert_eq!(speech.calls.lock().unwrap().len(), 1);
    let text = earendel_i18n::in_english(|| reading.text("clip.mov"));
    assert!(text.starts_with("clip.mov: video 320x240, 00:06, language Italian. Transcript (whisper) and keyframes"), "{text}");
    assert!(text.contains("\n[00:01] pezzo 1, prima frase\n[00:0"), "speech and frames in time order: {text}");
    assert!(text.contains("[frame] Uno schermo di un solo colore."), "{text}");
    // A file that is not a video is refused, not read.
    let fake = dir.join("finto.mp4");
    std::fs::write(&fake, b"0123456789 not a movie").unwrap();
    assert!(read(&fake, Kind::Video, &speech, Some(&FakeSight), &|_| {}).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn vision_reads_text_in_an_image_and_in_a_scanned_pdf() {
    let (_, maker) = tools();
    let dir = scratch("ocr");
    let image = dir.join("fattura.png");
    run(maker.to_str().unwrap(), &["image".as_ref(), image.as_os_str(), "Fattura numero 4512|Totale: 1.234,50 euro".as_ref()]);
    let started = Instant::now();
    let text = ocr_image(&image).unwrap();
    eprintln!("OCR of one image in {:?} (includes Vision's first load)", started.elapsed());
    assert_eq!(text, "Fattura numero 4512\nTotale: 1.234,50 euro");
    let scan = dir.join("verbale.pdf");
    run(maker.to_str().unwrap(), &["scan".as_ref(), scan.as_os_str(), "Verbale della riunione|Presenti: Rossi e Bianchi".as_ref(), "Seconda pagina|Scadenza 15 marzo 2027".as_ref()]);
    let started = Instant::now();
    let pages = ocr_pdf_bytes(&std::fs::read(&scan).unwrap(), &[1, 2, 9]).unwrap();
    eprintln!("OCR of two scanned pages in {:?}", started.elapsed());
    assert_eq!(pages, vec![(1, "Verbale della riunione\nPresenti: Rossi e Bianchi".to_string()), (2, "Seconda pagina\nScadenza 15 marzo 2027".to_string())]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A fake engine on loopback: answers one request with whisper's verbose_json, keeping the request.
fn fake_engine(reply: Value) -> (u16, std::thread::JoinHandle<Vec<u8>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut r = BufReader::new(stream.try_clone().unwrap());
        let mut head = Vec::new();
        let mut length = 0;
        loop {
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = v.trim().parse().unwrap();
            }
            head.extend_from_slice(line.as_bytes());
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; length];
        r.read_exact(&mut body).unwrap();
        head.extend(body);
        let text = reply.to_string();
        let mut stream = stream;
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{text}", text.len()).unwrap();
        head
    });
    (port, handle)
}

#[test]
fn the_engine_client_asks_for_segments_and_the_vision_model_for_a_short_description() {
    let (port, request) = fake_engine(json!({"text": "ciao", "language": "italian", "segments": [{"start": 0.0, "end": 1.0, "text": "ciao"}]}));
    let engine = Engine { port, timeout: Duration::from_secs(5), model: None };
    let piece = wav(&[0u8; 3200]);
    let answer = engine.transcribe(&piece).unwrap();
    assert_eq!(answer["segments"][0]["text"], "ciao");
    let sent = request.join().unwrap();
    let sent = String::from_utf8_lossy(&sent);
    assert!(sent.starts_with("POST /v1/audio/transcriptions HTTP/1.1"), "{sent}");
    assert!(sent.contains("name=\"response_format\"\r\n\r\nverbose_json"), "{sent}");
    assert!(sent.contains("filename=\"piece.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFF"), "{sent}");
    let (port, request) = fake_engine(json!({"message": {"role": "assistant", "content": " Una schermata\n con un grafico. "}}));
    let engine = Engine { port, timeout: Duration::from_secs(5), model: Some("qwen3.6:35b-coding".into()) };
    assert_eq!(engine.describe(&[0xFF, 0xD8, 0xFF]).unwrap(), "Una schermata con un grafico.");
    let sent = String::from_utf8_lossy(&request.join().unwrap()).to_string();
    let body: Value = serde_json::from_str(&sent[sent.find("\r\n\r\n").unwrap() + 4..]).unwrap();
    // Since 2026-12-11 (founder) the model that reads the frame is a chat model with its own projector, here the
    // one given (until then the images model qwen3-vl:8b at 256K). No window or keep_alive of its own: the loaded
    // model serves it as it is, and stays as long as it would.
    assert_eq!(body["model"], "qwen3.6:35b-coding");
    assert!(body["options"].get("num_ctx").is_none() && body.get("keep_alive").is_none(), "{body}");
    assert_eq!(body["messages"][0]["images"][0], "/9j/");
    // Nobody listening: a short reason, no panic.
    let closed = Engine { port: 9, timeout: Duration::from_secs(1), model: None };
    assert_eq!(closed.transcribe(&piece).unwrap_err(), "speech_unavailable");
}

#[test]
fn kinds_follow_the_extension() {
    assert_eq!(Kind::of("Riunione.M4A"), Some(Kind::Audio));
    assert_eq!(Kind::of("nota.mp3"), Some(Kind::Audio));
    assert_eq!(Kind::of("clip.MOV"), Some(Kind::Video));
    assert_eq!(Kind::of("clip.mp4"), Some(Kind::Video));
    assert_eq!(Kind::of("relazione.pdf"), None);
    assert!(is_image("scan.HEIC") && !is_image("scan.pdf"));
    assert_eq!(clock(65.4), "01:05");
    assert_eq!(clock(3725.0), "1:02:05");
}

#[test]
fn a_keyframe_is_described_with_no_output_cap() {
    // A model that thinks first (qwen3-vl did) ends inside its thinking under a cap (200 before 2026-12-11), with no answer.
    let body = earendel_media::frame_request("qwen3.5:9b", &[0xFF, 0xD8, 0xFF]);
    assert_eq!(body["model"], "qwen3.5:9b");
    assert!(body["options"].get("num_predict").is_none(), "{body}");
    assert_eq!(body["messages"][0]["images"].as_array().unwrap().len(), 1);
}

/// With no model given (the chat's attachment route), a keyframe is read by the model already in memory that has its
/// projector (`earendel_vision` in the engine's `/api/tags`), so nothing loads beside it; none loaded: the first that
/// reads pictures. An old images model the engine no longer marks is no one's eyes (2026-12-11).
#[test]
fn a_keyframe_is_read_by_the_loaded_model_that_reads_pictures() {
    let tags = json!({"models": [{"name": "qwen3.5:9b", "earendel_vision": true}, {"name": "qwen3.6:35b-coding", "earendel_vision": true},
        {"name": "qwen3-vl:8b"}, {"name": "qwen3-embedding:4b"}]});
    let ps = |names: &[&str]| json!({"models": names.iter().map(|n| json!({"name": n})).collect::<Vec<_>>()});
    assert_eq!(seeing_model(&tags, &ps(&["qwen3-embedding:4b", "qwen3.6:35b-coding"])).as_deref(), Some("qwen3.6:35b-coding"));
    assert_eq!(seeing_model(&tags, &ps(&[])).as_deref(), Some("qwen3.5:9b"));
    assert_eq!(seeing_model(&tags, &ps(&["qwen3-vl:8b"])).as_deref(), Some("qwen3.5:9b"));
    assert_eq!(seeing_model(&json!({"models": [{"name": "qwen3-vl:8b"}]}), &ps(&["qwen3-vl:8b"])), None);
}

#[test]
fn pdf_preview_is_bounded_selects_one_real_page_and_rejects_unknown_pages() {
    let (helper, maker) = tools();
    let dir = scratch("pdf-page");
    let file = dir.join("pages.pdf");
    run(maker.to_str().unwrap(), &["scan".as_ref(), file.as_os_str(), "Page 1|First".as_ref(), "Page 2|Last".as_ref()]);
    let render = |n: &str| {
        let out = std::process::Command::new(helper).arg("pdf-page").arg(&file).arg(n).output().unwrap();
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let first = render("1");
    assert_eq!(first["pages"], 2, "{:?}", first["error"]);
    assert_eq!(first["page"], 1);
    let png = first["png"].as_str().unwrap();
    assert!(png.starts_with("iVBORw0KGgo") && png.len() < 16 * 1024 * 1024);
    use base64::Engine as _;
    let bitmap = dir.join("first.png");
    std::fs::write(&bitmap, base64::engine::general_purpose::STANDARD.decode(png).unwrap()).unwrap();
    run(maker.to_str().unwrap(), &["check-page-margin".as_ref(), bitmap.as_os_str()]);
    let second = render("2");
    assert_eq!(second["page"], 2);
    assert_ne!(first["png"], second["png"]);
    for bad in ["0","3","-1"] {
        assert!(render(bad)["error"].is_string());
    }
    std::fs::write(&file, b"not a PDF").unwrap();
    assert!(render("1")["error"].is_string());
}
