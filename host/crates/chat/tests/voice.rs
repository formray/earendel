//! The voice of the new chat (contract 1.26.0): dictation (`POST /voice/transcribe`), which voice
//! sides this Mac has (`GET /system` → `voice`) and the call's diagnostics (`POST /voice/log`). Read
//! Aloud (`POST /voice/speak`) is in message_actions.rs.

mod common;

use common::*;
use earendel_chat::model::VoiceAvailability;
use earendel_chat::service::{Config, Listener};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct FakeListener {
    heard: Mutex<Vec<(Vec<u8>, String, Option<String>)>>,
    refuse: Option<(u16, String)>,
}

impl Listener for FakeListener {
    fn transcribe(&self, audio: &[u8], media_type: &str, language: Option<&str>) -> Result<String, (u16, String)> {
        self.heard.lock().unwrap().push((audio.to_vec(), media_type.to_string(), language.map(String::from)));
        match &self.refuse {
            Some(r) => Err(r.clone()),
            None => Ok("  Ciao Arc, scrivi una pagina.  ".into()),
        }
    }
}

async fn transcribe(svc: &earendel_chat::ChatService, query: &str, audio: &[u8], media: &str) -> (u16, Value) {
    call_raw(svc, "POST", &format!("/voice/transcribe{query}"), audio.to_vec(), vec![("Content-Type".into(), media.into())]).await
}

/// 6a's parity row 2.14: the composer's microphone. The recording goes as it is (WebKit records
/// webm/opus; the engine decodes it), the language is the request's, else the person's dictation
/// language (`EarendelVoiceLanguage`, «auto»: none, whisper recognises it), and a refusal is said in
/// words, as Read Aloud's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dictation_turns_the_recording_into_text() {
    let (svc, _) = service("transcribe-none");
    let (status, v) = transcribe(&svc, "", b"\x1aE\xdf\xa3webm", "audio/webm").await;
    assert_eq!((status, v["error"]["code"].as_str()), (503, Some("voice_unavailable")), "{v}");

    let listener = Arc::new(FakeListener::default());
    let (svc, _) = service_with("transcribe", Config { listener: Some(listener.clone()), ..Config::default() });
    let (status, v) = transcribe(&svc, "", b"\x1aE\xdf\xa3webm", "audio/webm;codecs=opus").await;
    assert_eq!((status, v), (200, json!({"text": "Ciao Arc, scrivi una pagina."})));
    call(&svc, "PATCH", "/preferences", json!({"EarendelVoiceLanguage": "it"})).await;
    transcribe(&svc, "", b"RIFFwav", "audio/wav").await;
    transcribe(&svc, "?language=en", b"RIFFwav", "audio/wav").await;
    transcribe(&svc, "?language=auto", b"RIFFwav", "audio/wav").await;
    let heard: Vec<(String, Option<String>)> = listener.heard.lock().unwrap().iter().map(|h| (h.1.clone(), h.2.clone())).collect();
    assert_eq!(
        heard,
        [
            ("audio/webm;codecs=opus".to_string(), None),
            ("audio/wav".to_string(), Some("it".to_string())),
            ("audio/wav".to_string(), Some("en".to_string())),
            ("audio/wav".to_string(), None),
        ],
        "the request's language, else the person's, «auto» none"
    );
    assert_eq!(listener.heard.lock().unwrap()[0].0, b"\x1aE\xdf\xa3webm", "the recording as it came");

    for (query, audio) in [("", &b""[..]), ("?language=fr", &b"RIFFwav"[..])] {
        let (status, v) = transcribe(&svc, query, audio, "audio/wav").await;
        assert_eq!((status, v["error"]["code"].as_str()), (400, Some("invalid")), "{query} {v}");
    }
    assert_eq!(listener.heard.lock().unwrap().len(), 4, "a refused request does not reach the voice");

    for (refusal, code) in [((415, "Formato audio non supportato."), "voice_failed"), ((503, "La voce si sta ancora scaricando (40%): per ora scrivi il messaggio."), "voice_unavailable")] {
        let listener = Arc::new(FakeListener { refuse: Some((refusal.0, refusal.1.into())), ..FakeListener::default() });
        let (svc, _) = service_with(&format!("transcribe-{}", refusal.0), Config { listener: Some(listener), ..Config::default() });
        let (status, v) = transcribe(&svc, "", b"RIFFwav", "audio/wav").await;
        assert_eq!((status, v["error"]["code"].as_str(), v["error"]["message"].as_str()), (refusal.0, Some(code), Some(refusal.1)));
    }
}

/// The client shows the microphone, the call and Read Aloud only where this Mac has them: the host
/// says so before anyone presses them (the engine's voice manifest; none known: neither).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_system_says_which_voice_sides_this_mac_has() {
    let (svc, _) = service("voice-sides-none");
    let (status, v) = call(&svc, "GET", "/system", Value::Null).await;
    assert_eq!((status, &v["voice"]), (200, &json!({"dictation": false, "speech": false})), "{v}");

    let sides = Config { voice: Some(Box::new(|| VoiceAvailability { dictation: true, speech: false })), ..Config::default() };
    let (svc, _) = service_with("voice-sides", sides);
    let (_, v) = call(&svc, "GET", "/system", Value::Null).await;
    assert_eq!(v["voice"], json!({"dictation": true, "speech": false}));
}

fn log_lines(path: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(path).unwrap_or_default().lines().map(String::from).collect()
}

/// A call's numbers in `<support>/voice.log`, as the shell's bridge wrote them (VoiceLog.swift): only
/// the known keys, numbers as numbers, flags as 1/0, a short input name, never what the person said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_calls_numbers_go_to_the_voice_log_and_nothing_else() {
    let (svc, _) = service("voice-log-none");
    let (status, v) = call(&svc, "POST", "/voice/log", json!({"event": "open"})).await;
    assert_eq!((status, v["error"]["code"].as_str()), (503, Some("voice_unavailable")), "{v}");

    let dir = temp_dir("voice-log-file");
    let path = dir.join("voice.log");
    let (svc, _) = service_with("voice-log", Config { voice_log: Some(path.clone()), ..Config::default() });
    let line = json!({
        "event": "level", "rms": -42.26, "peak": -10, "gain": 2.0, "sent": true, "speaking": true, "muted": 0,
        "label": "MacBook \"Pro\" Microphone\n", "what": "play", "name": "Built-in!", "said": "the secret words",
    });
    let (status, _) = call(&svc, "POST", "/voice/log", line).await;
    assert_eq!(status, 204);
    let lines = log_lines(&path);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let (stamp, rest) = lines[0].split_at(23);
    assert!(stamp.len() == 23 && stamp.as_bytes()[4] == b'-' && stamp.as_bytes()[10] == b' ' && stamp.as_bytes()[19] == b'.', "{stamp}");
    assert_eq!(rest, " level rms=-42.3 peak=-10 gain=2 speaking=1 input=\"MacBook Pro Microphone\" what=play name=Builtin");
    assert!(!lines[0].contains("secret"), "never what the person said");

    for bad in [json!({"event": "transcript", "rms": -40}), json!({"rms": -40}), json!(["open"])] {
        let (status, v) = call(&svc, "POST", "/voice/log", bad.clone()).await;
        assert_eq!((status, v["error"]["code"].as_str()), (400, Some("invalid")), "{bad}");
    }
    assert_eq!(log_lines(&path).len(), 1, "a body that is not ours writes nothing");

    // Past 512 KiB the log moves to voice.log.1, so a long call never fills the disk.
    std::fs::write(&path, vec![b'x'; 512 * 1024 + 1]).unwrap();
    call(&svc, "POST", "/voice/log", json!({"event": "stop"})).await;
    assert_eq!(std::fs::metadata(dir.join("voice.log.1")).unwrap().len(), 512 * 1024 + 1);
    let lines = log_lines(&path);
    assert!(lines.len() == 1 && lines[0].ends_with(" stop"), "{lines:?}");
}
