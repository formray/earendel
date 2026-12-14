//! Read Aloud's voice for the chat (`POST /voice/speak`, contract 1.14.0): the engine's speech
//! server (`POST /v1/audio/speech`, Kokoro through `earendel-tts`, which leaves out Markdown marks and
//! emoji). The engine starts it on the first request and stops it when idle; an app without the voice
//! answers 404 there, said here as 503.

use crate::resident_model::io::{urlopen, HttpRequest, Overrides};

/// How long one sentence or paragraph may take, the speech server's start included.
const SPEAK_TIMEOUT_S: f64 = 120.0;

pub struct EngineSpeaker;

impl earendel_chat::Speaker for EngineSpeaker {
    fn speak(&self, text: &str, voice: &str, speed: f64) -> Result<Vec<u8>, (u16, String)> {
        speak_at(&crate::chat_agent::ollama_url(), text, voice, speed)
    }
}

/// [`EngineSpeaker`] against the engine at `base`.
pub fn speak_at(base: &str, text: &str, voice: &str, speed: f64) -> Result<Vec<u8>, (u16, String)> {
    let body = serde_json::json!({"model": crate::chat_server::VOICE_MODEL, "input": text, "voice": voice, "speed": speed});
    let request = HttpRequest {
        method: Some("POST".into()),
        data: Some(body.to_string().into_bytes()),
        headers: vec![("Content-Type".into(), "application/json".into())],
        url: format!("{base}/v1/audio/speech"),
        timeout: Some(SPEAK_TIMEOUT_S),
        as_request: false,
        read_limit: None,
    };
    match urlopen(&Overrides::none(), &request) {
        Ok(audio) if audio.starts_with(b"RIFF") => Ok(audio),
        Ok(_) => Err((502, "The voice answered without audio.".into())),
        Err(e) => match &e.http {
            Some((_, 404, _, _)) => Err((503, "Read Aloud's voice is not installed in this app.".into())),
            Some((_, code, _, body)) => {
                let said: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
                let words = said["error"]["message"].as_str().or(said["error"].as_str()).unwrap_or("The voice could not read this.");
                Err((*code, words.to_string()))
            }
            None => Err((502, format!("The voice could not be reached: {}", e.message))),
        },
    }
}

/// Dictation for the chat (`POST /voice/transcribe`, contract 1.26.0): the engine's whisper.cpp
/// (`POST /v1/audio/transcriptions`), which decodes the recording as made (WebKit's webm/opus too)
/// and keeps its memory rule; an app without the voice answers 404 there, said here as 503.
pub struct EngineListener;

impl earendel_chat::Listener for EngineListener {
    fn transcribe(&self, audio: &[u8], media_type: &str, language: Option<&str>) -> Result<String, (u16, String)> {
        transcribe_at(&crate::chat_agent::ollama_url(), audio, media_type, language)
    }
}

/// [`EngineListener`] against the engine at `base`: the recording as the form's `file`, and
/// `language` when one is asked.
pub fn transcribe_at(base: &str, audio: &[u8], media_type: &str, language: Option<&str>) -> Result<String, (u16, String)> {
    let boundary = format!("earendel-{}", crate::resident_model::io::uuid4_hex());
    let mut form = Vec::new();
    if let Some(language) = language {
        form.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\n{language}\r\n").as_bytes());
    }
    let media = media_type.split(';').next().unwrap_or("").trim();
    let media = if media.is_empty() || media.contains(['\r', '\n']) { "application/octet-stream" } else { media };
    form.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"dictation\"\r\nContent-Type: {media}\r\n\r\n").as_bytes());
    form.extend(audio);
    form.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    let request = HttpRequest {
        method: Some("POST".into()),
        data: Some(form),
        headers: vec![("Content-Type".into(), format!("multipart/form-data; boundary={boundary}"))],
        url: format!("{base}/v1/audio/transcriptions"),
        timeout: Some(SPEAK_TIMEOUT_S),
        as_request: false,
        read_limit: None,
    };
    match urlopen(&Overrides::none(), &request) {
        Ok(raw) => {
            let said: serde_json::Value = serde_json::from_slice(&raw).unwrap_or_default();
            said["text"].as_str().map(String::from).ok_or((502, "The dictation answered without text.".into()))
        }
        Err(e) => match &e.http {
            Some((_, 404, _, _)) => Err((503, "Dictation is not installed in this app.".into())),
            Some((_, code, _, body)) => {
                let said: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
                let words = said["error"]["message"].as_str().or(said["error"].as_str()).unwrap_or("The dictation could not hear this.");
                Err((*code, words.to_string()))
            }
            None => Err((502, format!("The dictation could not be reached: {}", e.message))),
        },
    }
}

/// The engine's voice folder, as the engine finds it (earendel-engine's `voice_dir`):
/// `EARENDEL_VOICE_DIR`, else `voice/` beside the binaries (the app's Resources, where the host and
/// the engine both are).
pub fn voice_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("EARENDEL_VOICE_DIR")
        .filter(|d| !d.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("voice"))))
}

/// Which voice sides the app ships (`GET /system` → `voice`): the engine's manifest `voice.json`
/// in `dir` (written by bundle-voice.sh), a side with a `program` being there.
pub fn sides_in(dir: &std::path::Path) -> earendel_chat::model::VoiceAvailability {
    let v: serde_json::Value = std::fs::read(dir.join("voice.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let side = |key: &str| v[key]["program"].as_str().is_some_and(|p| !p.is_empty());
    earendel_chat::model::VoiceAvailability { dictation: side("stt"), speech: side("tts") }
}

/// [`sides_in`] the engine's voice folder.
pub fn sides() -> earendel_chat::model::VoiceAvailability {
    voice_dir().map(|d| sides_in(&d)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};

    /// A loopback engine answering every request with `status` and `body`; each request's path and
    /// bytes as they came.
    fn engine(status: u16, body: &'static [u8]) -> (String, std::sync::Arc<std::sync::Mutex<Vec<(String, Vec<u8>)>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut len) = (String::new(), 0usize);
                let _ = reader.read_line(&mut first);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut got = vec![0; len];
                let _ = reader.read_exact(&mut got);
                let path = first.split(' ').nth(1).unwrap_or("").to_string();
                kept.lock().unwrap().push((path, got));
                let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        (base, seen)
    }

    #[test]
    fn the_engine_reads_the_text_with_the_voice_asked() {
        let (base, seen) = engine(200, b"RIFF----WAVEfmt ");
        assert_eq!(speak_at(&base, "Ciao.", "if_sara", 1.25).unwrap(), b"RIFF----WAVEfmt ");
        let (path, body) = seen.lock().unwrap()[0].clone();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(path, "/v1/audio/speech");
        assert_eq!(body, serde_json::json!({"model": "earendel", "input": "Ciao.", "voice": "if_sara", "speed": 1.25}));
    }

    #[test]
    fn a_refusal_keeps_its_status_and_words_and_no_voice_is_unavailable() {
        let (base, _) = engine(503, br#"{"error":{"message":"Not enough memory for the voice now."}}"#);
        assert_eq!(speak_at(&base, "Hi.", "af_heart", 1.0), Err((503, "Not enough memory for the voice now.".into())));
        let (base, _) = engine(404, br#"{"error":"voice is not installed"}"#);
        assert_eq!(speak_at(&base, "Hi.", "af_heart", 1.0).unwrap_err().0, 503);
        let (base, _) = engine(200, b"{}");
        assert_eq!(speak_at(&base, "Hi.", "af_heart", 1.0).unwrap_err().0, 502, "no audio is not audio");
        assert_eq!(speak_at("http://127.0.0.1:9", "Hi.", "af_heart", 1.0).unwrap_err().0, 502);
    }

    /// The engine reads a form (`/v1/audio/transcriptions`, earendel_engine::voice): the recording as
    /// `file`, as it came, and `language` only when one is asked.
    #[test]
    fn the_engine_transcribes_the_recording_sent_as_a_form() {
        let (base, seen) = engine(200, br#"{"text":" Ciao Arc. "}"#);
        let webm = b"\x1aE\xdf\xa3 opus frames";
        assert_eq!(transcribe_at(&base, webm, "audio/webm;codecs=opus", Some("it")).unwrap(), " Ciao Arc. ");
        transcribe_at(&base, b"RIFF----WAVE", "audio/wav", None).unwrap();
        let got = seen.lock().unwrap().clone();
        assert_eq!(got[0].0, "/v1/audio/transcriptions");
        let form = String::from_utf8_lossy(&got[0].1).to_string();
        assert!(form.contains("name=\"file\"") && form.contains("name=\"language\"\r\n\r\nit\r\n"), "{form}");
        assert!(got[0].1.windows(webm.len()).any(|w| w == webm), "the recording as it came");
        assert!(!String::from_utf8_lossy(&got[1].1).contains("name=\"language\""), "no language: whisper recognises it");
    }

    #[test]
    fn a_dictation_refusal_keeps_its_status_and_words() {
        let (base, _) = engine(503, "{\"error\":{\"message\":\"La voce si sta ancora scaricando (40%): per ora scrivi il messaggio.\"}}".as_bytes());
        assert_eq!(transcribe_at(&base, b"RIFF", "audio/wav", None), Err((503, "La voce si sta ancora scaricando (40%): per ora scrivi il messaggio.".into())));
        let (base, _) = engine(415, "{\"error\":{\"message\":\"Formato audio non supportato.\"}}".as_bytes());
        assert_eq!(transcribe_at(&base, b"????", "audio/ogg", None), Err((415, "Formato audio non supportato.".into())));
        let (base, _) = engine(404, br#"{"error":"voice is not installed"}"#);
        assert_eq!(transcribe_at(&base, b"RIFF", "audio/wav", None).unwrap_err().0, 503);
        let (base, _) = engine(200, b"{}");
        assert_eq!(transcribe_at(&base, b"RIFF", "audio/wav", None).unwrap_err().0, 502, "no text is no transcription");
        assert_eq!(transcribe_at("http://127.0.0.1:9", b"RIFF", "audio/wav", None).unwrap_err().0, 502);
    }

    /// Which sides the app ships, from the engine's voice manifest (`voice/voice.json` beside the
    /// engine, bundle-voice.sh), never from Open WebUI's folder.
    #[test]
    fn the_voice_manifest_says_which_sides_this_mac_has() {
        let dir = std::env::temp_dir().join(format!("earendel-voice-sides-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(sides_in(&dir), earendel_chat::model::VoiceAvailability { dictation: false, speech: false }, "no manifest: neither");
        std::fs::write(dir.join("voice.json"), r#"{"idle_seconds": 300, "stt": {"name": "whisper", "program": "bin/whisper-server"}, "tts": {"name": "kokoro", "program": ""}}"#).unwrap();
        assert_eq!(sides_in(&dir), earendel_chat::model::VoiceAvailability { dictation: true, speech: false });
        std::fs::write(dir.join("voice.json"), r#"{"stt": {"program": "bin/whisper-server"}, "tts": {"program": "bin/earendel-tts"}}"#).unwrap();
        assert_eq!(sides_in(&dir), earendel_chat::model::VoiceAvailability { dictation: true, speech: true });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
