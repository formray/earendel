//! The chat's photos (founder, 2026-12-11; until then the images model qwen3-vl:8b described each one). A model
//! that reads pictures (the engine lists it with `earendel_vision`: its projector is on disk) gets them on their
//! messages, in the one request that answers, again at every turn. Any other model (a cloud one, a level whose
//! projector has not arrived, a model chosen without one) has the last message's photos read first by Arc Light on
//! the Mac; that reading shows as a `view_file` step (contract §7) naming the model that read it, and the answer
//! gets the reading, never the photo. The rules are `earendel_chat_tools::vision`.

use earendel_chat::model::Role;
use earendel_chat::{TurnInput, TurnSink};
use earendel_chat_tools::vision::{self as v, Failure};
use serde_json::json;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// How this turn's model gets the conversation's photos.
#[derive(Debug, Clone, PartialEq)]
pub enum Photos {
    /// No photo in the conversation, or the last message's was read before (its question carries the reading).
    None,
    /// The model reads them itself: each user message carries its photos (`images`), unless a reading kept
    /// from an earlier turn stands for them.
    Straight,
    /// Read first by Arc Light: the reading (or the sentence saying why there is none) to add to the last message.
    Read(String),
}

/// Whether `model` gets the photos itself: a local model the engine lists with its projector on disk. A cloud
/// model never does: the picture stays on the Mac.
pub fn straight(tags: &serde_json::Value, model: &str) -> bool {
    !super::cloud::is_cloud(model) && v::listed_reading(tags, model)
}

/// The photos of `message` as the engine takes them (base64), each once.
pub fn images_of(sink: &TurnSink, message: &earendel_chat::model::Message) -> Vec<String> {
    let mut photos: Vec<String> = Vec::new();
    let st = sink.service().store_of(&sink.conversation_id);
    for a in message.attachments.iter().filter(|a| a.media_type.starts_with("image/")) {
        let Ok(found) = st.read(|c| earendel_chat::store::get_attachment(c, &a.attachment_id)) else { continue };
        let Ok(bytes) = std::fs::read(st.bytes_path(&found.sha256)) else { continue };
        let photo = v::base64(&bytes);
        if !photos.contains(&photo) {
            photos.push(photo);
        }
    }
    photos
}

/// How `model` gets this turn's photos ([`Photos`]); reading them with Arc Light first when it does not read
/// pictures itself.
pub fn photos(sink: &TurnSink, input: &TurnInput, port: u16, model: &str) -> Photos {
    let has_photo = |m: &earendel_chat::model::Message| m.role == Role::User && m.attachments.iter().any(|a| a.media_type.starts_with("image/"));
    if !input.history.iter().any(has_photo) {
        return Photos::None;
    }
    let tags: serde_json::Value = exchange(port, "GET", "/api/tags", &[]).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
    if straight(&tags, model) {
        return Photos::Straight;
    }
    let Some(last) = input.history.iter().rev().find(|m| m.role == Role::User) else { return Photos::None };
    let question = super::context::words_of(last);
    let photos = images_of(sink, last);
    if photos.is_empty() || v::read_already(&question) {
        return Photos::None;
    }
    let reader = crate::chat_agent::CHAT_MODELS[0];
    let step = sink.tool_start("view-file", "view_file", json!({"photos": photos.len()})).ok();
    let rows: serde_json::Value = exchange(port, "GET", "/earendel/downloads", &[]).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
    // The engine answers «not found» for Earendel's own downloads page: Ollama itself, chosen in model-engine.json.
    let ollama = !rows["models"].is_array() && not_found(port, "/earendel/downloads");
    // Arc Light without its projector yet is not asked either: the engine's «not yet» would pass for the reading.
    // No other model stands in (founder, 2026-12-11): the chat says which module is missing and that it comes.
    let said: Result<String, String> = if v::listed_reading(&tags, reader) {
        post(port, &v::request(reader, &photos, question.trim()))
            .and_then(|raw| v::description(&raw))
            // The step says which model read the photo (founder, 2026-12-11), by the name a person reads.
            .map(|text| format!("{}\n\n{text}", earendel_i18n::trf!("Letta da {} sul Mac.", title_of(&rows, reader))))
            .map_err(|f| f.sentence().to_string())
    } else if ollama {
        // No projector is listed and none arrives by itself (founder, 2026-12-11).
        Err(earendel_i18n::tr(v::OLLAMA_ENGINE).to_string())
    } else {
        // The module that will read it: the chat's own level's, else Arc Light's.
        let waited = if crate::chat_agent::CHAT_MODELS.contains(&model) { model } else { reader };
        let row = row_of(&rows, waited);
        Err(v::missing_module(&title_of(&rows, waited), row.and_then(|r| r["projector_bytes"].as_u64())))
    };
    if let Some(index) = step {
        let output = match &said {
            Ok(text) | Err(text) => text.clone(),
        };
        let _ = sink.tool_finish(index, said.is_ok(), Some(output));
    }
    Photos::Read(v::attach("", &said.unwrap_or_else(|why| why)))
}

/// `model`'s row in the engine's `/earendel/downloads`.
fn row_of<'a>(rows: &'a serde_json::Value, model: &str) -> Option<&'a serde_json::Value> {
    rows["models"].as_array().into_iter().flatten().find(|r| r["name"] == model)
}

/// The name a person reads for `model` (its `/earendel/downloads` title: «Gemma 4 E4B»), else its id.
fn title_of(rows: &serde_json::Value, model: &str) -> String {
    row_of(rows, model).and_then(|r| r["title"].as_str()).filter(|t| !t.is_empty()).unwrap_or(model).to_string()
}

/// The photo readings an answer's `view_file` steps keep (the description, or why there is none).
pub fn readings(parts: &[earendel_chat::model::Part]) -> impl Iterator<Item = &str> {
    parts.iter().filter_map(|p| match p {
        earendel_chat::model::Part::ToolCall { name, output: Some(output), .. } if name == "view_file" => Some(output.as_str()),
        _ => None,
    })
}

/// The reading of the photos of the person's message at `at` in `history`, kept by the answer that
/// followed it, as it joined that message on its own turn (gate A3, 0.6.0-rc.5: a later question about
/// the photo had only the earlier answer's words; 0.5 kept the photo in the history). None when the
/// message has no photo or no reading was kept.
pub fn earlier_reading(history: &[earendel_chat::model::Message], at: usize) -> Option<String> {
    let message = history.get(at)?;
    if message.role != Role::User || !message.attachments.iter().any(|a| a.media_type.starts_with("image/")) {
        return None;
    }
    let said: Vec<&str> = history[at + 1..].iter().take_while(|m| m.role != Role::User).flat_map(|m| readings(&m.parts)).collect();
    (!said.is_empty()).then(|| v::attach("", &said.join("\n\n")))
}

/// `POST /api/chat` on the engine, the reply's body; the failure as the Python filter named it.
fn post(port: u16, body: &serde_json::Value) -> Result<Vec<u8>, Failure> {
    let data = serde_json::to_vec(body).map_err(|_| Failure::NoAnswer)?;
    exchange(port, "POST", "/api/chat", &data)
}

/// One request on the engine, the reply's body.
fn exchange(port: u16, method: &str, path: &str, data: &[u8]) -> Result<Vec<u8>, Failure> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).map_err(|_| Failure::NoAnswer)?;
    let limit = Some(Duration::from_secs(v::TIMEOUT_S));
    stream.set_read_timeout(limit).and_then(|_| stream.set_write_timeout(limit)).map_err(|_| Failure::NoAnswer)?;
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        data.len()
    );
    let timed = |e: std::io::Error| if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) { Failure::TimedOut } else { Failure::NoAnswer };
    stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(data)).map_err(timed)?;
    read_reply(&mut stream).map_err(timed)?
}

/// Whether the engine answers `path` with 404 (a page it does not have).
fn not_found(port: u16, path: &str) -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_secs(5)) else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let head = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    let mut first = [0u8; 16];
    stream.write_all(head.as_bytes()).is_ok() && stream.read(&mut first).is_ok_and(|n| String::from_utf8_lossy(&first[..n]).split_whitespace().nth(1) == Some("404"))
}

/// An HTTP reply's body, read by its Content-Length or its chunks (never waiting for the engine to
/// close the connection), else to the end.
fn read_reply(stream: &mut impl Read) -> std::io::Result<Result<Vec<u8>, Failure>> {
    let mut raw = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    let split = loop {
        if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Ok(Err(if raw.is_empty() { Failure::NoAnswer } else { Failure::Invalid }));
        }
        raw.extend_from_slice(&buf[..n]);
    };
    let headers = String::from_utf8_lossy(&raw[..split]).to_ascii_lowercase();
    let mut body = raw[split + 4..].to_vec();
    if !headers.split_whitespace().nth(1).unwrap_or("").starts_with('2') {
        return Ok(Err(Failure::NoAnswer));
    }
    let length = headers.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok());
    let chunked = headers.contains("transfer-encoding: chunked");
    loop {
        if length.is_some_and(|len| body.len() >= len) {
            body.truncate(length.unwrap_or(0));
            return Ok(Ok(body));
        }
        if chunked {
            if let Some(whole) = unchunk(&body) {
                return Ok(Ok(whole));
            }
        }
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Ok(if chunked { unchunk(&body).ok_or(Failure::Invalid) } else if length.is_some() { Err(Failure::Invalid) } else { Ok(body) });
        }
        body.extend_from_slice(&buf[..n]);
    }
}

fn unchunk(mut body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let end = body.windows(2).position(|w| w == b"\r\n")?;
        let size = usize::from_str_radix(std::str::from_utf8(&body[..end]).ok()?.split(';').next()?.trim(), 16).ok()?;
        body = &body[end + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(body.get(..size)?);
        body = body.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    /// A cloud model never gets a photo, even one the engine lists as reading pictures: the picture stays on the
    /// Mac and Arc Light reads it. A local model gets it only when listed with its projector.
    #[test]
    fn only_a_local_model_listed_with_its_projector_gets_the_photo_itself() {
        let tags = serde_json::json!({"models": [{"name": "cloud/anthropic/claude", "earendel_vision": true}, {"name": "qwen3.5:9b", "earendel_vision": true}, {"name": "qwen3.8:27b"}]});
        assert!(!super::straight(&tags, "cloud/anthropic/claude"));
        assert!(super::straight(&tags, "qwen3.5:9b"));
        assert!(!super::straight(&tags, "qwen3.8:27b"), "its projector has not arrived");
        assert!(!super::straight(&serde_json::json!({}), "qwen3.5:9b"));
    }

    /// A connection the engine keeps open after the reply: reading it past the reply would block.
    struct Open(std::io::Cursor<Vec<u8>>);
    impl std::io::Read for Open {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.0.read(buf)? {
                0 => Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "the reader waited past the reply")),
                n => Ok(n),
            }
        }
    }

    #[test]
    fn the_reply_is_read_by_its_length_or_its_chunks_without_waiting_for_the_close() {
        let open = |raw: &[u8]| Open(std::io::Cursor::new(raw.to_vec()));
        let sized = super::read_reply(&mut open(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello")).unwrap();
        assert_eq!(sized, Ok(b"hello".to_vec()));
        let chunked = super::read_reply(&mut open(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n")).unwrap();
        assert_eq!(chunked, Ok(b"hello".to_vec()));
        let refused = super::read_reply(&mut open(b"HTTP/1.1 500 Internal\r\nContent-Length: 2\r\n\r\n{}")).unwrap();
        assert_eq!(refused, Err(super::Failure::NoAnswer));
    }

    #[test]
    fn a_chunked_reply_is_read_whole() {
        assert_eq!(super::unchunk(b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n").as_deref(), Some(&b"hello world"[..]));
        assert_eq!(super::unchunk(b"zz\r\n"), None);
    }
}
