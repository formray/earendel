//! `_stream`: the Ollama chat stream as `urllib.request.urlopen` reads it.
//!
//! The request is the one urllib 3.12 sends (same header order and spelling, so a recorded
//! request replays byte for byte); the reply is read as `http.client` reads it (status line,
//! headers, then chunked, sized or close-delimited body) and iterated line by line. Errors map
//! to what the Python `except` clauses see: `URLError`/`TimeoutError`/`OSError` with their
//! `str()` (only "timed out" matters), `ValueError` for undecodable lines, and the
//! `http.client` exceptions that are neither (`BadStatusLine`, `IncompleteRead`) as [`Raise`].
//!
//! Difference kept on purpose: urllib follows a 301/302/303 redirect of the POST as a GET;
//! this reader treats every non-2xx status as `HTTPError` (Ollama never redirects).

use super::support::Raise;
use super::{ModelStream, StreamError};
use earendel_core::developer_context::pyobj;
use serde_json::Value;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// `MAX_LINE` of http.client: longer status or header lines raise `LineTooLong`.
const MAX_LINE: usize = 65536;

enum Body {
    Chunked { left: usize, done: bool },
    Sized(usize),
    Close,
}

pub struct OllamaHttp {
    base: String,
    reader: Option<(BufReader<TcpStream>, Body)>,
    probe_router: bool,
    tags: Option<Value>,
    turn: Option<String>,
}

impl OllamaHttp {
    /// `OLLAMA_URL` with trailing slashes removed (the module constant).
    pub fn new(base: &str) -> OllamaHttp {
        OllamaHttp { base: base.trim_end_matches('/').to_string(), reader: None, probe_router: false, tags: None, turn: None }
    }

    /// [`ModelStream::router_away`] and [`ModelStream::router_thinks`] ask the engine's `/api/ps`
    /// (the chat's routes).
    pub fn probing_router(mut self) -> OllamaHttp {
        self.probe_router = true;
        self
    }

    fn engine_tags(&mut self) -> &Value {
        self.tags.get_or_insert_with(|| {
            let request = crate::resident_model::io::HttpRequest::get(format!("{}/api/tags", self.base), 1.0);
            crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request)
                .ok().and_then(|reply| serde_json::from_slice(&reply).ok()).unwrap_or(Value::Null)
        })
    }

    /// An idle primer must distinguish a legacy listing from an unavailable engine.
    pub(super) fn has_model_listing(&mut self) -> bool {
        self.engine_tags()["models"].is_array()
    }

    /// Identify the queued classifier as part of this answer when the host polls the engine.
    pub fn for_turn(mut self, turn: Option<&str>) -> OllamaHttp {
        self.turn = turn.filter(|id| !id.is_empty()).map(str::to_owned);
        self
    }
}

fn os_error(error: &std::io::Error) -> StreamError {
    match error.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => StreamError::Os("timed out".into()),
        _ => StreamError::Os(error.to_string()),
    }
}

/// The request bytes urllib sends for `Request(url, data, {'Content-Type': ...}, 'POST')`.
#[cfg(test)]
pub fn request_bytes(host: &str, selector: &str, body: &[u8]) -> Vec<u8> {
    chat_post(host, selector, body, None)
}

fn chat_post(host: &str, selector: &str, body: &[u8], pass: Option<&str>) -> Vec<u8> {
    let gate = pass.map(|p| format!("{}: {p}\r\n", earendel_address::CLOUD_PASS_HEADER)).unwrap_or_default();
    let mut out = format!(
        "POST {selector} HTTP/1.1\r\nAccept-Encoding: identity\r\nContent-Length: {}\r\nHost: {host}\r\n\
         User-Agent: Python-urllib/3.12\r\nContent-Type: application/json\r\n{gate}Connection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

/// `(host, port, netloc, selector)` of an `http://` URL, as urllib splits it.
fn split_url(url: &str) -> Result<(String, u16, String, String), StreamError> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| StreamError::Os(format!("<urlopen error unknown url type: {}>", url.split(':').next().unwrap_or(""))))?;
    let (netloc, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let netloc = netloc.rsplit('@').next().unwrap_or(netloc);
    if netloc.is_empty() {
        return Err(StreamError::Os("<urlopen error no host given>".into()));
    }
    let (host, port) = if let Some(inner) = netloc.strip_prefix('[') {
        let end = inner.find(']').unwrap_or(inner.len());
        let after = &inner[(end + 1).min(inner.len())..];
        (inner[..end].to_string(), after.strip_prefix(':').unwrap_or(""))
    } else {
        match netloc.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p),
            None => (netloc.to_string(), ""),
        }
    };
    let port = if port.is_empty() {
        80
    } else {
        port.parse::<u16>().map_err(|_| StreamError::Raise(Raise::new("InvalidURL", format!("nonnumeric port: '{port}'"))))?
    };
    let selector = if path.is_empty() { "/".to_string() } else { path.split('#').next().unwrap_or("").to_string() };
    Ok((host, port, netloc.to_string(), selector))
}

/// One line of at most `MAX_LINE + 1` bytes, as `fp.readline(_MAXLINE + 1)`.
fn read_raw_line(reader: &mut BufReader<TcpStream>) -> Result<Vec<u8>, StreamError> {
    let mut line = Vec::new();
    loop {
        let available = match reader.fill_buf() {
            Ok(buf) => buf,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(os_error(&e)),
        };
        if available.is_empty() {
            return Ok(line);
        }
        let room = MAX_LINE + 1 - line.len();
        let take = available.iter().take(room).position(|&b| b == b'\n').map(|i| i + 1);
        let n = take.unwrap_or(available.len().min(room));
        line.extend_from_slice(&available[..n]);
        reader.consume(n);
        if take.is_some() || line.len() > MAX_LINE {
            return Ok(line);
        }
    }
}

impl OllamaHttp {
    fn open(&mut self, payload: &Value, timeout: f64) -> Result<(), StreamError> {
        self.reader = None;
        let (host, port, netloc, selector) = split_url(&format!("{}/api/chat", self.base))?;
        let cloud = crate::cloud_gate::names_cloud(payload);
        let pass = if cloud {
            if self.base != earendel_address::url() {
                return Err(StreamError::Os("Cloud routing requires the Earendel engine on loopback".into()));
            }
            Some(earendel_address::cloud_pass().ok_or_else(|| StreamError::Os("Earendel engine authentication is unavailable".into()))?)
        } else {
            None
        };
        let body = pycompat::json::dumps(payload).into_bytes();
        let limit = if timeout > 0.0 && timeout.is_finite() { Some(Duration::from_secs_f64(timeout)) } else { None };
        let addresses: Vec<_> = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| StreamError::Os(format!("<urlopen error {e}>")))?
            .collect();
        let mut last = StreamError::Os("<urlopen error getaddrinfo returns an empty list>".into());
        let mut stream = None;
        for address in addresses {
            let attempt = match limit {
                Some(limit) => TcpStream::connect_timeout(&address, limit),
                None => TcpStream::connect(address),
            };
            match attempt {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(e) => {
                    last = match os_error(&e) {
                        StreamError::Os(text) => StreamError::Os(format!("<urlopen error {text}>")),
                        other => other,
                    }
                }
            }
        }
        let mut stream = stream.ok_or(last)?;
        let _ = stream.set_read_timeout(limit);
        let _ = stream.set_write_timeout(limit);
        stream
            .write_all(&chat_post(&netloc, &selector, &body, pass.as_deref()))
            .map_err(|e| StreamError::Os(format!("<urlopen error {}>", match os_error(&e) { StreamError::Os(t) => t, _ => String::new() })))?;
        let mut reader = BufReader::new(stream);
        // http.client.HTTPResponse.begin(): skip 100 Continue, then the real status.
        let (status, reason, headers) = loop {
            let line = read_raw_line(&mut reader)?;
            if line.len() > MAX_LINE {
                return Err(StreamError::Raise(Raise::new("LineTooLong", "got more than 65536 bytes when reading status line")));
            }
            if line.is_empty() {
                // RemoteDisconnected is a ConnectionResetError (an OSError).
                return Err(StreamError::Os("Remote end closed connection without response".into()));
            }
            let text = String::from_utf8_lossy(&line).to_string();
            let mut words = text.trim_end_matches(['\r', '\n']).splitn(3, ' ');
            let version = words.next().unwrap_or("");
            let code = words.next().unwrap_or("");
            let reason = words.next().unwrap_or("").trim().to_string();
            if !version.starts_with("HTTP/") {
                return Err(StreamError::Raise(Raise::new("BadStatusLine", pyobj::repr(&Value::String(text.clone())))));
            }
            let status: u16 = match code.parse() {
                Ok(s) if (100..=999).contains(&s) && code.len() == 3 => s,
                _ => return Err(StreamError::Raise(Raise::new("BadStatusLine", pyobj::repr(&Value::String(text.clone()))))),
            };
            let mut headers: Vec<(String, String)> = Vec::new();
            loop {
                let line = read_raw_line(&mut reader)?;
                if line.len() > MAX_LINE {
                    return Err(StreamError::Raise(Raise::new("LineTooLong", "header line")));
                }
                if line.is_empty() || line == b"\r\n" || line == b"\n" {
                    break;
                }
                let text = String::from_utf8_lossy(&line).to_string();
                if let Some((name, value)) = text.split_once(':') {
                    headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
                }
            }
            if status != 100 {
                break (status, reason, headers);
            }
        };
        let header = |name: &str| headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
        if !(200..300).contains(&status) {
            return Err(StreamError::Os(format!("HTTP Error {status}: {reason}")));
        }
        let body = if header("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
            Body::Chunked { left: 0, done: false }
        } else if status == 204 || status == 304 {
            Body::Sized(0)
        } else {
            match header("content-length").and_then(|v| v.parse::<i64>().ok()) {
                Some(n) if n >= 0 => Body::Sized(n as usize),
                _ => Body::Close,
            }
        };
        self.reader = Some((reader, body));
        Ok(())
    }

    /// `HTTPResponse.readline()`: one line of the body, `b''` at its end.
    fn body_line(&mut self) -> Result<Vec<u8>, StreamError> {
        let Some((reader, body)) = self.reader.as_mut() else { return Ok(Vec::new()) };
        match body {
            Body::Close => {
                let mut line = Vec::new();
                reader.read_until(b'\n', &mut line).map_err(|e| os_error(&e))?;
                Ok(line)
            }
            Body::Sized(left) => {
                if *left == 0 {
                    return Ok(Vec::new());
                }
                let mut line = Vec::new();
                let mut limited = reader.by_ref().take(*left as u64);
                limited.read_until(b'\n', &mut line).map_err(|e| os_error(&e))?;
                *left -= line.len();
                Ok(line)
            }
            Body::Chunked { left, done } => {
                let mut line = Vec::new();
                loop {
                    if *done {
                        return Ok(line);
                    }
                    if *left == 0 {
                        // _read_next_chunk_size; a missing or bad size line is IncompleteRead.
                        let size_line = read_raw_line(reader)?;
                        let text = String::from_utf8_lossy(&size_line).to_string();
                        let text = text.split(';').next().unwrap_or("").trim().to_string();
                        let size = usize::from_str_radix(&text, 16)
                            .map_err(|_| StreamError::Raise(Raise::new("IncompleteRead", "IncompleteRead(0 bytes read)")))?;
                        if size == 0 {
                            // Trailer lines up to the blank one.
                            loop {
                                let trailer = read_raw_line(reader)?;
                                if trailer.is_empty() || trailer == b"\r\n" || trailer == b"\n" {
                                    break;
                                }
                            }
                            *done = true;
                            return Ok(line);
                        }
                        *left = size;
                    }
                    let available = match reader.fill_buf() {
                        Ok(buf) => buf,
                        Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                        Err(e) => return Err(os_error(&e)),
                    };
                    if available.is_empty() {
                        return Err(StreamError::Raise(Raise::new("IncompleteRead", "IncompleteRead(0 bytes read)")));
                    }
                    let room = available.len().min(*left);
                    let newline = available[..room].iter().position(|&b| b == b'\n');
                    let n = newline.map(|i| i + 1).unwrap_or(room);
                    line.extend_from_slice(&available[..n]);
                    reader.consume(n);
                    *left -= n;
                    if *left == 0 {
                        // The CRLF after the chunk data (_safe_read(2)).
                        let mut crlf = [0u8; 2];
                        reader.read_exact(&mut crlf).map_err(|_| StreamError::Raise(Raise::new("IncompleteRead", "IncompleteRead(0 bytes read, 2 more expected)")))?;
                    }
                    if newline.is_some() {
                        return Ok(line);
                    }
                }
            }
        }
    }
}

/// `bytes.strip()`: ASCII whitespace.
fn strip_bytes(line: &[u8]) -> &[u8] {
    let space = |b: &u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c);
    let start = line.iter().position(|b| !space(b)).unwrap_or(line.len());
    let end = line.iter().rposition(|b| !space(b)).map(|i| i + 1).unwrap_or(start);
    &line[start..end.max(start)]
}

impl ModelStream for OllamaHttp {
    fn start(&mut self, payload: &Value, timeout: f64) -> Result<(), StreamError> {
        if let Some(turn) = &self.turn {
            let mut tagged = payload.clone();
            tagged["options"]["earendel_wait_turn"] = Value::String(turn.clone());
            return self.open(&tagged, timeout);
        }
        self.open(payload, timeout)
    }

    fn compact_router(&mut self) -> bool {
        self.probe_router && self.engine_tags()["compact_router"] == true
    }

    /// The engine's `/api/tags` within a second says one model is in memory (it says so there, not in
    /// `/api/ps`); no answer is two.
    fn one_model(&mut self) -> bool {
        self.engine_tags()["memory_mode"] == "one"
    }

    /// The engine answers `/api/version` within 3 s: alive (working or loading), so a busy route call
    /// is asked again. Not `/api/ps`, which looks at the model server and can wait while a model maps.
    fn engine_alive(&mut self) -> bool {
        let request = crate::resident_model::io::HttpRequest::get(format!("{}/api/version", self.base), 3.0);
        crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request).is_ok()
    }

    fn pause(&mut self, seconds: f64) {
        std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
    }

    /// No answer from `/api/ps` within a second: no thinking call.
    fn router_thinks(&mut self) -> bool {
        if !self.probe_router {
            return false;
        }
        let request = crate::resident_model::io::HttpRequest::get(format!("{}/api/ps", self.base), 1.0);
        crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request).is_ok_and(|r| super::router_thinks_in_ps(&r))
    }

    /// No answer from `/api/ps` within a second: the classifier is asked, as before.
    fn router_away(&mut self) -> bool {
        if !self.probe_router {
            return false;
        }
        let request = crate::resident_model::io::HttpRequest::get(format!("{}/api/ps", self.base), 1.0);
        crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request).is_ok_and(|r| super::router_stands_in(&r))
    }

    fn next_chunk(&mut self) -> Result<Option<Value>, StreamError> {
        loop {
            let line = self.body_line()?;
            if line.is_empty() {
                self.reader = None;
                return Ok(None);
            }
            let line = strip_bytes(&line);
            if line.is_empty() {
                continue;
            }
            // line.decode('utf-8') then json.loads: both failures are ValueErrors.
            let text = std::str::from_utf8(line).map_err(|_| StreamError::Value)?;
            let units: Vec<u32> = text.chars().map(|c| c as u32).collect();
            return pyobj::loads_units(&units, &pyobj::Loads::default()).map(Some).map_err(|e| match e.kind {
                "ValueError" | "JSONDecodeError" => StreamError::Value,
                kind => StreamError::Raise(Raise::new(kind, e.msg)),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_http_request_is_urllibs() {
        let bytes = request_bytes("127.0.0.1:11434", "/api/chat", b"{\"a\": 1}");
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            "POST /api/chat HTTP/1.1\r\nAccept-Encoding: identity\r\nContent-Length: 8\r\nHost: 127.0.0.1:11434\r\n\
             User-Agent: Python-urllib/3.12\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"a\": 1}"
        );
        let (host, port, netloc, selector) = split_url("http://localhost:1/base/api/chat").ok().unwrap();
        assert_eq!((host.as_str(), port, netloc.as_str(), selector.as_str()), ("localhost", 1, "localhost:1", "/base/api/chat"));
    }
}
