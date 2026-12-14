//! A photo in the person's message, read by the chat's own model with its projector (founder, 2026-12-11:
//! every chat model reads pictures itself, no images model; until then qwen3-vl:8b, the port of
//! `scripts/see_image_filter.py`). Each photo of the person's last message is described first and the
//! description joins the message under a fixed marker, so later turns keep it as words; a failure is said
//! in a fixed sentence instead. The request to the engine is the host's (`chat_v1::vision`); the rules are here.

use earendel_i18n::tr;
use serde_json::{json, Value};

pub const MARKER: &str = "Foto allegata, letta sul Mac:";
pub const MARKER_EN: &str = "Photo attached, read on the Mac:";
pub const DESCRIBE: &str = "Descrivi con precisione ciò che si vede, incluso ogni testo. Solo i fatti visibili.";
pub const QUESTION: &str = "Domanda a cui rispondere con quei fatti:";
pub const TIMED_OUT: &str = "La foto non si è potuta leggere: tempo scaduto.";
pub const NO_ANSWER: &str = "La foto non si è potuta leggere: il modello non risponde.";
pub const INVALID: &str = "La foto non si è potuta leggere: risposta non valida.";
pub const EMPTY: &str = "La foto non si è potuta leggere: il modello non ha descritto nulla.";
/// What the reading is given, in seconds.
pub const TIMEOUT_S: u64 = 120;

/// Why a photo could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    TimedOut,
    NoAnswer,
    Invalid,
    Empty,
}

impl Failure {
    /// The sentence the model reads (and passes on) in place of the description.
    pub fn sentence(self) -> &'static str {
        match self {
            Failure::TimedOut => tr(TIMED_OUT),
            Failure::NoAnswer => tr(NO_ANSWER),
            Failure::Invalid => tr(INVALID),
            Failure::Empty => tr(EMPTY),
        }
    }
}

/// Whether the message already carries a reading (either language's marker).
pub fn read_already(text: &str) -> bool {
    text.contains(MARKER) || text.contains(MARKER_EN)
}

/// With the Ollama engine chosen (model-engine.json) no model is listed with a projector and none arrives by itself:
/// photos are not read (founder, 2026-12-11), and the chat says so without promising a download.
pub const OLLAMA_ENGINE: &str = "La foto non si è potuta leggere: con il motore Ollama Arc non legge le foto.";

/// What the chat says when no model on the Mac can read the photo yet (founder, 2026-12-11: no other model stands
/// in): reading photos needs `title`'s picture module (its projector), of `bytes` when the engine gives its size,
/// and it downloads by itself once there is a network.
pub fn missing_module(title: &str, bytes: Option<u64>) -> String {
    let size = bytes.filter(|b| *b > 0).map(|b| format!(" ({} MB)", (b as f64 / 1e6).round() as u64)).unwrap_or_default();
    earendel_i18n::trf!("La foto non si è potuta leggere: per leggere le foto serve il modulo delle immagini di {}{}, che si scarica da sé appena c'è rete.", title, size)
}

/// Whether the engine lists `model` as reading pictures (`earendel_vision`: its projector is on disk).
pub fn listed_reading(tags: &Value, model: &str) -> bool {
    tags["models"].as_array().into_iter().flatten().any(|m| m["name"] == model && m["earendel_vision"] == json!(true))
}

/// The request for these photos (base64) and the person's question, to `model` with its projector.
pub fn request(model: &str, images: &[String], question: &str) -> Value {
    let mut prompt = tr(DESCRIBE).to_string();
    if !question.is_empty() {
        prompt = format!("{prompt}\n{} {question}", tr(QUESTION));
    }
    json!({
        "model": model,
        "stream": false,
        // A description, not an answer: no reasoning first (the keyframes' rule). No window or keep_alive of its
        // own: the loaded model serves it as it is and stays as long as it would.
        "think": false,
        "messages": [{"role": "user", "content": prompt, "images": images}],
    })
}

/// The description in the engine's reply.
pub fn description(raw: &[u8]) -> Result<String, Failure> {
    let reply: Value = serde_json::from_slice(raw).map_err(|_| Failure::Invalid)?;
    let content = reply["message"]["content"].as_str().unwrap_or("").trim();
    if content.is_empty() {
        return Err(Failure::Empty);
    }
    Ok(content.to_string())
}

/// The reading as it joins the person's message: their words, then the marker and the description.
pub fn attach(question: &str, said: &str) -> String {
    let note = format!("{}\n{said}", tr(MARKER));
    let question = question.trim();
    if question.is_empty() {
        note
    } else {
        format!("{question}\n\n{note}")
    }
}

/// Standard base64 with padding.
pub fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
