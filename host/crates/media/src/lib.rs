//! Audio, video and pictures of text, read on this Mac for Arc (docs/design/file-readers.md).
//!
//! - Audio (mp3, m4a, wav, aac, flac, aiff, caf): decoded to 16 kHz mono PCM by AVFoundation in the
//!   helper, cut at quiet moments into pieces of [`CHUNK_SECONDS`], each transcribed by the engine's
//!   whisper.cpp (`POST /v1/audio/transcriptions`, `verbose_json`): segments with their times and the
//!   language whisper detected.
//! - Video (mp4, mov, m4v): its audio track the same way, plus up to [`MAX_FRAMES`] keyframes taken
//!   where the picture changes, each described by a chat model with its own projector (the loaded one).
//! - Scanned pages and images: macOS Vision's text recognition (Italian and English).
//!
//! The helper `earendel-media` (swift/earendel-media.swift) does what needs Apple's frameworks; it
//! runs as a child with a time limit, so a hostile file costs a process, never the host. A finished
//! reading is kept by the file's hash ([`cache_dir`]): a file is transcribed once.

use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

pub use earendel_i18n::pick;

/// The largest media file read (a two-hour 1080p video is about 2–4 GB).
pub const MAX_MEDIA_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Audio past this is not transcribed (noted in the reading).
pub const MAX_SECONDS: f64 = 4.0 * 3600.0;
/// One transcription request: whisper large-v3-turbo with the Core ML encoder runs at about 20x
/// real time on the M2 Max (LEARNINGS 2026-11-01), so a piece takes ~6 s, far inside the engine's
/// 120 s request limit, and progress moves every few seconds.
pub const CHUNK_SECONDS: f64 = 120.0;
/// A cut is placed at the quietest tenth of a second in the last stretch of a piece.
const CUT_WINDOW_SECONDS: f64 = 8.0;
pub const MAX_FRAMES: usize = 8;
/// Scanned pages read by OCR in one document (Vision takes ~0.3 s a page after its first load).
pub const MAX_OCR_PAGES: usize = 200;
/// What an OCR call may take before its first page: Vision's text model compiled for the Neural
/// Engine when macOS has dropped the compiled copy from ~/Library/Caches/<helper's name>/. Measured
/// on the M2 Max while a model job ran (2026-11-26): 50 to 90 s at load 8-100, more than 62 s at
/// load 263; 0.5 s once compiled. A helper killed while compiling caches nothing, so a limit under
/// the compile fails every retry: the limit is about three times the slowest measured.
pub const OCR_COLD_SECONDS: u64 = 300;
pub const RATE: usize = 16_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Audio,
    Video,
}

impl Kind {
    /// The kind a file name says (its extension), or None.
    pub fn of(name: &str) -> Option<Kind> {
        let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
        match extension.as_str() {
            "mp3" | "m4a" | "wav" | "aac" | "flac" | "aif" | "aiff" | "caf" | "m4b" => Some(Kind::Audio),
            "mp4" | "mov" | "m4v" => Some(Kind::Video),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Audio => "audio",
            Kind::Video => "video",
        }
    }
}

/// Select the requested filenames among intermediate files of the same kind. If the person
/// did not name an output for a kind, keep that kind's candidates.
pub fn preferred_outputs<'a>(request: &str, candidates: impl Iterator<Item = (&'a str, &'static str)>) -> std::collections::BTreeSet<&'a str> {
    let names: std::collections::BTreeSet<String> = request.split(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | '_' | '-' | '/'))
        .filter_map(|word| word.trim_end_matches('.').rsplit('/').next().filter(|n| n.contains('.')).map(str::to_lowercase)).collect();
    let files: Vec<_> = candidates.map(|(path, kind)| {
        let named = names.contains(&path.rsplit('/').next().unwrap_or(path).to_lowercase());
        (path, kind, named)
    }).collect();
    let named_kinds: std::collections::BTreeSet<_> = files.iter().filter(|(_, _, named)| *named).map(|(_, kind, _)| *kind).collect();
    files.into_iter().filter(|(_, kind, named)| *named || !named_kinds.contains(kind)).map(|(path, _, _)| path).collect()
}

/// Pictures Vision reads text from.
pub const IMAGE_SUFFIXES: [&str; 9] = [".png", ".jpg", ".jpeg", ".heic", ".tif", ".tiff", ".bmp", ".gif", ".webp"];

pub fn is_image(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    IMAGE_SUFFIXES.iter().any(|s| lower.ends_with(s))
}

/// `EARENDEL_MEDIA_BIN`, or `earendel-media` beside the running program.
pub fn helper() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("EARENDEL_MEDIA_BIN").filter(|p| !p.is_empty()) {
        return Some(path.into());
    }
    let beside = std::env::current_exe().ok()?.parent()?.join("earendel-media");
    beside.is_file().then_some(beside)
}

/// The helper's JSON answer, or its short reason (`unreadable`, `no_audio`, `timed_out`, ...).
fn run(args: &[&std::ffi::OsStr], seconds: u64) -> Result<Value, String> {
    let program = helper().ok_or_else(|| "no_helper".to_string())?;
    let mut child = earendel_child::command(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| "no_helper".to_string())?;
    let mut stdout = child.stdout.take().expect("piped");
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.by_ref().take(16 * 1024 * 1024).read_to_end(&mut out);
        out
    });
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timed_out".into());
            }
        }
    }
    let out = reader.join().unwrap_or_default();
    let value: Value = serde_json::from_slice(&out).map_err(|_| "unreadable".to_string())?;
    match value["error"].as_str() {
        Some(reason) => Err(reason.to_string()),
        None => Ok(value),
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probe {
    pub duration: f64,
    pub audio: bool,
    pub video: bool,
    pub width: u64,
    pub height: u64,
}

pub fn probe(path: &Path) -> Result<Probe, String> {
    let v = run(&["probe".as_ref(), path.as_os_str()], 30)?;
    Ok(Probe {
        duration: v["duration"].as_f64().unwrap_or(0.0),
        audio: v["audio"].as_bool().unwrap_or(false),
        video: v["video"].as_bool().unwrap_or(false),
        width: v["width"].as_u64().unwrap_or(0),
        height: v["height"].as_u64().unwrap_or(0),
    })
}

/// The first audio track as a 16 kHz mono WAV file at `out`, at most [`MAX_SECONDS`]; its seconds.
/// AVFoundation decodes about 100x real time; the limit allows 20x.
pub fn decode_audio(path: &Path, out: &Path, duration: f64) -> Result<f64, String> {
    let seconds = (duration.min(MAX_SECONDS) / 20.0) as u64 + 30;
    let v = run(&["audio".as_ref(), path.as_os_str(), out.as_os_str(), MAX_SECONDS.to_string().as_ref()], seconds)?;
    Ok(v["duration"].as_f64().unwrap_or(0.0))
}

/// Keyframes as JPEG files in `dir`: (seconds, path), in time order.
pub fn keyframes(path: &Path, dir: &Path, max: usize, duration: f64) -> Result<Vec<(f64, PathBuf)>, String> {
    let seconds = 60 + (duration / 60.0) as u64;
    let v = run(&["frames".as_ref(), path.as_os_str(), dir.as_os_str(), max.to_string().as_ref()], seconds)?;
    Ok(v["frames"].as_array().into_iter().flatten().filter_map(|f| Some((f["t"].as_f64()?, PathBuf::from(f["path"].as_str()?)))).collect())
}

/// Accurate Vision can time out compiling its model on a cold Mac. Its fast recognizer
/// uses a separate path and recovered the same printed scan in under one second.
fn run_ocr(args: &[&std::ffi::OsStr], pages: usize) -> Result<Value, String> {
    let mut accurate = run(args, OCR_COLD_SECONDS + pages as u64);
    let blank = |page: &Value| page["text"].as_str().unwrap_or("").trim().is_empty();
    match &accurate {
        Ok(reply) if !reply["pages"].as_array().is_some_and(|items| items.iter().any(blank)) => return accurate,
        Err(reason) if reason == "no_helper" => return accurate,
        _ => {}
    }
    let mut fast_args = args.to_vec();
    fast_args.push("fast".as_ref());
    let Ok(fast) = run(&fast_args, 10 + pages as u64) else { return accurate };
    let Ok(reply) = &mut accurate else { return Ok(fast) };
    if let (Some(original), Some(recovered)) = (reply["pages"].as_array_mut(), fast["pages"].as_array()) {
        for page in original.iter_mut().filter(|item| blank(item)) {
            if let Some(found) = recovered.iter().find(|item| item["page"] == page["page"] && !blank(item)) {
                page["text"] = found["text"].clone();
            }
        }
    }
    accurate
}

/// The text Vision reads in one image.
pub fn ocr_image(path: &Path) -> Result<String, String> {
    let v = run_ocr(&["ocr".as_ref(), path.as_os_str()], 1)?;
    Ok(v["pages"][0]["text"].as_str().unwrap_or("").to_string())
}

/// Warms the OCR once per process, in the background: a cold OCR compiles macOS Vision's text model for the
/// Neural Engine first (45 to 67 s, live rc.20, 2026-12-11), which the first job's view_image would otherwise wait
/// for. Returns at once; a failure says nothing (the next real OCR reports its own).
pub fn warm_ocr_in_background() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("ocr-warm".into()).spawn(|| {
            let start = std::time::Instant::now();
            if ocr_image_bytes(include_bytes!("warm.png")).is_ok() {
                eprintln!("[earendel-media] OCR warmed in {:.1} s", start.elapsed().as_secs_f64());
            }
        });
    });
}

/// [`ocr_image`] of an image held in memory.
pub fn ocr_image_bytes(bytes: &[u8]) -> Result<String, String> {
    let work = Work::new()?;
    let file = work.0.join("image");
    std::fs::write(&file, bytes).map_err(|_| "cannot_write".to_string())?;
    ocr_image(&file)
}

/// The text Vision reads on these pages (1-based) of a PDF, drawn at about 200 dpi: (page, text).
/// A call that compiles Vision's model takes about a minute (see [`OCR_COLD_SECONDS`]), later ones
/// ~0.3 s a page.
pub fn ocr_pdf(path: &Path, pages: &[usize]) -> Result<Vec<(usize, String)>, String> {
    let pages: Vec<String> = pages.iter().take(MAX_OCR_PAGES).map(|p| p.to_string()).collect();
    if pages.is_empty() {
        return Ok(Vec::new());
    }
    let v = run_ocr(&["ocr-pdf".as_ref(), path.as_os_str(), pages.join(",").as_ref()], pages.len())?;
    Ok(v["pages"].as_array().into_iter().flatten().filter_map(|p| Some((p["page"].as_u64()? as usize, p["text"].as_str()?.to_string()))).collect())
}

/// A bounded snapshot for the native viewer. Never run a PDF parser in the host.
pub fn pdf_page(path: &Path, page: u32) -> Result<Value, String> {
    let v = run(&["pdf-page".as_ref(), path.as_os_str(), page.to_string().as_ref()], 30)?;
    if v["ok"] != true || v["page"] != page || v["pages"].as_u64().unwrap_or(0) < u64::from(page)
        || !v["png"].as_str().is_some_and(|s| s.starts_with("iVBORw0KGgo")) {
        return Err("unreadable".into());
    }
    Ok(json!({"ok":true,"page":page,"pages":v["pages"],"png":v["png"]}))
}

/// [`ocr_pdf`] of a PDF held in memory (written to a private temporary file for the helper).
pub fn ocr_pdf_bytes(bytes: &[u8], pages: &[usize]) -> Result<Vec<(usize, String)>, String> {
    let work = Work::new()?;
    let file = work.0.join("scan.pdf");
    std::fs::write(&file, bytes).map_err(|_| "cannot_write".to_string())?;
    ocr_pdf(&file, pages)
}

/// A private scratch folder, removed with what is in it when dropped.
struct Work(PathBuf);

impl Work {
    fn new() -> Result<Work, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("earendel-media-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).map_err(|_| "cannot_write".to_string())?;
        let _ = std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        Ok(Work(dir))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// --- PCM pieces ----------------------------------------------------------------------------------

/// The samples of a 16-bit WAV (the bytes after its `data` chunk header).
pub fn pcm(wav: &[u8]) -> Option<&[u8]> {
    if wav.len() < 12 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12;
    while at + 8 <= wav.len() {
        let size = u32::from_le_bytes(wav[at + 4..at + 8].try_into().ok()?) as usize;
        if &wav[at..at + 4] == b"data" {
            let end = (at + 8).saturating_add(size).min(wav.len());
            return Some(&wav[at + 8..end & !1]);
        }
        at += 8 + size + (size & 1);
    }
    None
}

/// A 16 kHz mono 16-bit WAV of `samples` (little-endian bytes).
pub fn wav(samples: &[u8]) -> Vec<u8> {
    let n = samples.len() as u32;
    let mut out = Vec::with_capacity(44 + samples.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + n).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(RATE as u32).to_le_bytes());
    out.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(samples);
    out
}

/// Pieces of at most `chunk` seconds as sample ranges, each cut at the quietest tenth of a second
/// in its last [`CUT_WINDOW_SECONDS`], so a word is rarely split; together they cover every sample.
pub fn pieces(samples: &[u8], chunk: f64) -> Vec<(usize, usize)> {
    let total = samples.len() / 2;
    let size = ((chunk * RATE as f64) as usize).max(RATE);
    let window = ((CUT_WINDOW_SECONDS * RATE as f64) as usize).min(size / 2);
    let step = RATE / 10;
    let energy = |from: usize| -> u64 {
        (from..(from + step).min(total)).map(|i| i16::from_le_bytes([samples[2 * i], samples[2 * i + 1]]).unsigned_abs() as u64).sum()
    };
    let mut out = Vec::new();
    let mut start = 0;
    while total - start > size {
        let end = start + size;
        let mut best = (u64::MAX, end);
        let mut at = end - window;
        while at + step <= end {
            let e = energy(at);
            if e < best.0 {
                best = (e, at + step / 2);
            }
            at += step;
        }
        out.push((start, best.1));
        start = best.1;
    }
    if start < total || out.is_empty() {
        out.push((start, total));
    }
    out
}

// --- Speech and sight ----------------------------------------------------------------------------

/// Transcribes one WAV piece: whisper's `verbose_json` (`language`, `segments` with `start`, `end`,
/// `text` in seconds from the piece's start).
pub trait Speech: Sync {
    fn transcribe(&self, wav: &[u8]) -> Result<Value, String>;
}

/// Describes one keyframe (JPEG bytes) in a sentence or two.
pub trait Sight: Sync {
    fn describe(&self, jpeg: &[u8]) -> Result<String, String>;
}

/// The engine on loopback: its whisper.cpp for speech, a chat model with its projector for frames.
pub struct Engine {
    pub port: u16,
    pub timeout: Duration,
    /// The model that describes keyframes (a job's own); `None`: [`seeing_model`] from the engine's lists.
    pub model: Option<String>,
}

impl Default for Engine {
    fn default() -> Engine {
        let port = earendel_address::port();
        Engine { port, timeout: Duration::from_secs(150), model: None }
    }
}

/// The model that reads a keyframe when none is given (founder, 2026-12-11: every chat model reads pictures itself
/// with its projector, no images model): of the engine's models that read pictures (`earendel_vision` in `/api/tags`),
/// the one already in memory (`/api/ps`), so nothing loads beside it; none loaded: the first. None reads pictures: `None`.
pub fn seeing_model(tags: &Value, ps: &Value) -> Option<String> {
    let names = |v: &Value, seeing: bool| -> Vec<String> {
        v["models"].as_array().into_iter().flatten().filter(|m| !seeing || m["earendel_vision"] == json!(true)).filter_map(|m| m["name"].as_str().map(str::to_string)).collect()
    };
    let seeing = names(tags, true);
    let loaded = names(ps, false);
    seeing.iter().find(|m| loaded.contains(m)).or(seeing.first()).cloned()
}

/// One HTTP/1.1 GET on loopback, as JSON (Null when it does not answer).
fn get_json(port: u16, path: &str) -> Value {
    request(port, "GET", path, "application/json", b"", Duration::from_secs(5)).ok().and_then(|(_, b)| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

/// One HTTP/1.1 POST on loopback: (status, body).
pub fn post(port: u16, path: &str, content_type: &str, body: &[u8], timeout: Duration) -> std::io::Result<(u16, Vec<u8>)> {
    request(port, "POST", path, content_type, body, timeout)
}

fn request(port: u16, method: &str, path: &str, content_type: &str, body: &[u8], timeout: Duration) -> std::io::Result<(u16, Vec<u8>)> {
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(5))?;
    s.set_read_timeout(Some(timeout))?;
    write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())?;
    s.write_all(body)?;
    let mut r = BufReader::new(s);
    let mut status = String::new();
    r.read_line(&mut status)?;
    let (mut length, mut chunked) = (None, false);
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                length = v.trim().parse::<u64>().ok();
            } else if k.trim().eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            }
        }
    }
    let mut payload = Vec::new();
    if chunked {
        loop {
            let mut size = String::new();
            r.read_line(&mut size)?;
            let n = usize::from_str_radix(size.trim().split(';').next().unwrap_or("0"), 16).unwrap_or(0);
            if n == 0 {
                break;
            }
            let mut part = vec![0; n + 2];
            r.read_exact(&mut part)?;
            payload.extend_from_slice(&part[..n]);
        }
    } else {
        match length {
            Some(n) => r.take(n).read_to_end(&mut payload)?,
            None => r.read_to_end(&mut payload)?,
        };
    }
    let code = status.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    Ok((code, payload))
}

impl Speech for Engine {
    fn transcribe(&self, wav: &[u8]) -> Result<Value, String> {
        let boundary = format!("earendelmedia{:x}", Instant::now().elapsed().as_nanos() ^ std::process::id() as u128);
        let mut body = Vec::new();
        let _ = write!(body, "--{boundary}\r\nContent-Disposition: form-data; name=\"response_format\"\r\n\r\nverbose_json\r\n");
        let _ = write!(body, "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"piece.wav\"\r\nContent-Type: audio/wav\r\n\r\n");
        body.extend_from_slice(wav);
        let _ = write!(body, "\r\n--{boundary}--\r\n");
        let (code, payload) = post(self.port, "/v1/audio/transcriptions", &format!("multipart/form-data; boundary={boundary}"), &body, self.timeout).map_err(|_| "speech_unavailable".to_string())?;
        let v: Value = serde_json::from_slice(&payload).map_err(|_| "speech_unavailable".to_string())?;
        if code != 200 {
            return Err(v["error"]["message"].as_str().or(v["detail"].as_str()).unwrap_or("speech_unavailable").to_string());
        }
        Ok(v)
    }
}

/// The request for one keyframe: short and generic (AGENTS.md §6).
pub fn frame_prompt() -> &'static str {
    pick(
        "Descrivi in una o due frasi che cosa mostra questo fotogramma di un video e copia il testo leggibile.",
        "Describe in one or two sentences what this video frame shows and copy any readable text.",
    )
}

/// The engine request that describes one keyframe, by `model` with its projector.
pub fn frame_request(model: &str, jpeg: &[u8]) -> Value {
    json!({
        "model": model,
        "stream": false,
        "think": false,
        // No window and no keep_alive of its own: the loaded model serves the frame as it is and stays as long as
        // it would (a duration would end a level kept in memory). No output cap: a model that thinks first ends
        // inside its thinking with an empty answer under one (qwen3-vl, 2026-12-11).
        "options": {"temperature": 0},
        "messages": [{"role": "user", "content": frame_prompt(), "images": [base64::engine::general_purpose::STANDARD.encode(jpeg)]}],
    })
}

impl Sight for Engine {
    fn describe(&self, jpeg: &[u8]) -> Result<String, String> {
        let model = match &self.model {
            Some(m) => m.clone(),
            None => seeing_model(&get_json(self.port, "/api/tags"), &get_json(self.port, "/api/ps")).ok_or_else(|| "vision_unavailable".to_string())?,
        };
        let body = frame_request(&model, jpeg);
        let (code, payload) = post(self.port, "/api/chat", "application/json", body.to_string().as_bytes(), self.timeout).map_err(|_| "vision_unavailable".to_string())?;
        let v: Value = serde_json::from_slice(&payload).map_err(|_| "vision_unavailable".to_string())?;
        let text = v["message"]["content"].as_str().unwrap_or("").trim().to_string();
        if code != 200 || text.is_empty() {
            return Err("vision_unavailable".into());
        }
        Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}

// --- A reading -----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub kind: Kind,
    pub duration: f64,
    /// whisper's name for the language spoken most ("italian"), None without speech.
    pub language: Option<String>,
    pub segments: Vec<Segment>,
    /// Keyframes: (seconds, description).
    pub frames: Vec<(f64, String)>,
    pub width: u64,
    pub height: u64,
    /// What was left out and why (`audio_cut`, `speech_unavailable`, `vision_unavailable`, ...).
    pub missing: Vec<String>,
    pub seconds_taken: f64,
}

/// What a long reading reports while it runs: pieces or frames done of all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Transcribed(usize, usize),
    Described(usize, usize),
}

/// "1:05" or "1:02:05".
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

fn language_name(language: &str) -> String {
    match language {
        "italian" | "it" => pick("italiano", "Italian").to_string(),
        "english" | "en" => pick("inglese", "English").to_string(),
        other => other.to_string(),
    }
}

/// A segment whisper fills when nobody speaks ("[BLANK_AUDIO]", "(musica)").
fn filler(text: &str) -> bool {
    let t = text.trim();
    t.is_empty() || ((t.starts_with('[') && t.ends_with(']')) || (t.starts_with('(') && t.ends_with(')'))) && t.len() < 40
}

impl Reading {
    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.kind.name(), "duration": self.duration, "language": self.language,
            "segments": self.segments.iter().map(|s| json!([s.start, s.end, s.text])).collect::<Vec<_>>(),
            "frames": self.frames.iter().map(|(t, d)| json!([t, d])).collect::<Vec<_>>(),
            "width": self.width, "height": self.height, "missing": self.missing, "seconds_taken": self.seconds_taken,
        })
    }

    pub fn from_json(v: &Value) -> Option<Reading> {
        let kind = match v["kind"].as_str()? {
            "audio" => Kind::Audio,
            "video" => Kind::Video,
            _ => return None,
        };
        Some(Reading {
            kind,
            duration: v["duration"].as_f64()?,
            language: v["language"].as_str().map(str::to_string),
            segments: v["segments"].as_array()?.iter().filter_map(|s| Some(Segment { start: s[0].as_f64()?, end: s[1].as_f64()?, text: s[2].as_str()?.to_string() })).collect(),
            frames: v["frames"].as_array()?.iter().filter_map(|f| Some((f[0].as_f64()?, f[1].as_str()?.to_string()))).collect(),
            width: v["width"].as_u64().unwrap_or(0),
            height: v["height"].as_u64().unwrap_or(0),
            missing: v["missing"].as_array().into_iter().flatten().filter_map(|m| m.as_str().map(str::to_string)).collect(),
            seconds_taken: v["seconds_taken"].as_f64().unwrap_or(0.0),
        })
    }

    /// The reading as text for a model: a header line, then one line per segment and keyframe in
    /// time order, each opened by its time.
    pub fn text(&self, name: &str) -> String {
        let mut head = match self.kind {
            Kind::Audio => format!("{name}: {}, {}", pick("registrazione audio", "audio recording"), clock(self.duration)),
            Kind::Video if self.width > 0 => format!("{name}: video {}x{}, {}", self.width, self.height, clock(self.duration)),
            Kind::Video => format!("{name}: video, {}", clock(self.duration)),
        };
        if let Some(language) = &self.language {
            head.push_str(&format!(", {} {}", pick("lingua", "language"), language_name(language)));
        }
        head.push_str(match self.kind {
            Kind::Audio => pick(". Trascrizione (whisper, sul Mac) con i tempi:", ". Transcript (whisper, on this Mac) with times:"),
            Kind::Video => pick(
                ". Trascrizione (whisper) e fotogrammi chiave (descritti dal modello), con i tempi:",
                ". Transcript (whisper) and keyframes (described by the model), with times:",
            ),
        });
        let mut lines: Vec<(f64, String)> = self.segments.iter().map(|s| (s.start, format!("[{}] {}", clock(s.start), s.text))).collect();
        let frame = pick("fotogramma", "frame");
        lines.extend(self.frames.iter().map(|(t, d)| (*t, format!("[{}] [{frame}] {d}", clock(*t)))));
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = vec![head];
        if self.segments.is_empty() && !self.missing.iter().any(|m| m == "speech_unavailable") {
            out.push(pick("(nessun parlato riconosciuto)", "(no speech recognised)").to_string());
        }
        out.extend(lines.into_iter().map(|(_, l)| l));
        for missing in &self.missing {
            out.push(match missing.as_str() {
                "audio_cut" => pick("(trascritte solo le prime 4 ore)", "(only the first 4 hours transcribed)").to_string(),
                "speech_unavailable" => pick("(trascrizione non riuscita: il motore vocale non ha risposto)", "(transcription failed: the speech engine did not answer)").to_string(),
                "speech_partial" => pick("(alcuni tratti non sono stati trascritti)", "(some stretches could not be transcribed)").to_string(),
                "vision_unavailable" => pick("(fotogrammi non descritti: il modello non ha risposto)", "(frames not described: the model did not answer)").to_string(),
                "no_audio" => pick("(il video non ha audio)", "(the video has no sound)").to_string(),
                other => format!("({other})"),
            });
        }
        out.join("\n")
    }
}

/// Reads one audio or video file. `progress` is told each piece transcribed and frame described.
pub fn read(path: &Path, kind: Kind, speech: &dyn Speech, sight: Option<&dyn Sight>, progress: &dyn Fn(Step)) -> Result<Reading, String> {
    let started = Instant::now();
    let size = std::fs::metadata(path).map_err(|_| "unreadable".to_string())?.len();
    if size > MAX_MEDIA_BYTES {
        return Err("too_large".into());
    }
    let info = probe(path)?;
    if kind == Kind::Video && !info.video && !info.audio {
        return Err("unreadable".into());
    }
    let mut reading = Reading { kind, duration: info.duration, language: None, segments: Vec::new(), frames: Vec::new(), width: info.width, height: info.height, missing: Vec::new(), seconds_taken: 0.0 };
    let work = Work::new()?;
    if info.audio {
        let file = work.0.join("audio.wav");
        decode_audio(path, &file, info.duration)?;
        if info.duration > MAX_SECONDS + 1.0 {
            reading.missing.push("audio_cut".into());
        }
        let bytes = std::fs::read(&file).map_err(|_| "unreadable".to_string())?;
        let _ = std::fs::remove_file(&file);
        let samples = pcm(&bytes).ok_or_else(|| "unreadable".to_string())?;
        transcribe(samples, speech, &mut reading, progress);
    } else if kind == Kind::Video {
        reading.missing.push("no_audio".into());
    } else {
        return Err("no_audio".into());
    }
    if kind == Kind::Video && info.video {
        if let Some(sight) = sight {
            let dir = work.0.join("frames");
            let frames = keyframes(path, &dir, MAX_FRAMES, info.duration).unwrap_or_default();
            let mut failed = false;
            for (i, (t, file)) in frames.iter().enumerate() {
                match std::fs::read(file).map_err(|_| "unreadable".to_string()).and_then(|jpeg| sight.describe(&jpeg)) {
                    Ok(text) => reading.frames.push((*t, text)),
                    Err(_) => failed = true,
                }
                progress(Step::Described(i + 1, frames.len()));
            }
            if failed {
                reading.missing.push("vision_unavailable".into());
            }
        }
    }
    reading.seconds_taken = (started.elapsed().as_secs_f64() * 10.0).round() / 10.0;
    Ok(reading)
}

fn transcribe(samples: &[u8], speech: &dyn Speech, reading: &mut Reading, progress: &dyn Fn(Step)) {
    let ranges = pieces(samples, CHUNK_SECONDS);
    let mut spoken: Vec<(String, f64)> = Vec::new();
    let mut failed = 0;
    for (i, (from, to)) in ranges.iter().enumerate() {
        let offset = *from as f64 / RATE as f64;
        let length = (*to - *from) as f64 / RATE as f64;
        match speech.transcribe(&wav(&samples[2 * from..2 * to])) {
            Ok(v) => {
                let mut said = 0.0;
                for s in v["segments"].as_array().into_iter().flatten() {
                    let text = s["text"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
                    if filler(&text) {
                        continue;
                    }
                    let start = s["start"].as_f64().unwrap_or(0.0).clamp(0.0, length);
                    let end = s["end"].as_f64().unwrap_or(start).clamp(start, length);
                    said += end - start;
                    reading.segments.push(Segment { start: offset + start, end: offset + end, text });
                }
                // Without segments (an engine that gave text only) the piece is one line.
                if v["segments"].as_array().is_none_or(|s| s.is_empty()) {
                    let text = v["text"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
                    if !filler(&text) {
                        said = length;
                        reading.segments.push(Segment { start: offset, end: offset + length, text });
                    }
                }
                if let Some(language) = v["language"].as_str().filter(|l| !l.is_empty()) {
                    match spoken.iter_mut().find(|(l, _)| l == language) {
                        Some(entry) => entry.1 += said,
                        None => spoken.push((language.to_lowercase(), said)),
                    }
                }
            }
            Err(_) => failed += 1,
        }
        progress(Step::Transcribed(i + 1, ranges.len()));
    }
    if failed == ranges.len() {
        reading.missing.push("speech_unavailable".into());
    } else if failed > 0 {
        reading.missing.push("speech_partial".into());
    }
    if !reading.segments.is_empty() {
        reading.language = spoken.into_iter().filter(|(_, s)| *s > 0.0).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(l, _)| l);
    }
}

/// `EARENDEL_MEDIA_CACHE`, else the app's `media` folder.
pub fn cache_dir() -> PathBuf {
    std::env::var_os("EARENDEL_MEDIA_CACHE").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| earendel_i18n::support_dir().join("media"))
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|_| "unreadable".to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer).map_err(|_| "unreadable".to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The cache's format: a change to how a reading is made starts new entries.
const CACHE_VERSION: u32 = 1;

/// [`read`] once per file content: a complete reading is kept by the file's hash and given back
/// as it is; one with a part missing because a model did not answer is made again next time.
pub fn read_cached(path: &Path, kind: Kind, speech: &dyn Speech, sight: Option<&dyn Sight>, progress: &dyn Fn(Step)) -> Result<Reading, String> {
    read_cached_in(&cache_dir(), path, kind, speech, sight, progress)
}

pub fn read_cached_in(cache: &Path, path: &Path, kind: Kind, speech: &dyn Speech, sight: Option<&dyn Sight>, progress: &dyn Fn(Step)) -> Result<Reading, String> {
    let sha = sha256_file(path)?;
    let entry = cache.join(format!("{}-{}-v{CACHE_VERSION}.json", &sha[..32], kind.name()));
    if let Some(reading) = std::fs::read(&entry).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| Reading::from_json(&v)) {
        return Ok(reading);
    }
    let reading = read(path, kind, speech, sight, progress)?;
    let lacks_model = reading.missing.iter().any(|m| m.ends_with("_unavailable") || m == "speech_partial") || (kind == Kind::Video && sight.is_none());
    if !lacks_model && std::fs::create_dir_all(cache).is_ok() {
        let temporary = entry.with_extension(format!("tmp{}", std::process::id()));
        if std::fs::write(&temporary, reading.to_json().to_string()).is_ok() {
            let _ = std::fs::rename(&temporary, &entry);
        }
    }
    Ok(reading)
}
