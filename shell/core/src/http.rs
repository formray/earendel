//! A small HTTP/1.1 client for the host on loopback: one request per connection
//! (`Connection: close`), bearer token, JSON bodies. The host is hand-rolled on tokio and answers
//! with `Content-Length` (chunked is read too). No TLS, no redirects, no proxy: only 127.0.0.1.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// Where the host listens: always loopback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub port: u16,
}

impl Endpoint {
    pub fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_slice(&self.body).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// Nothing listens on the port: the host is not running.
    Refused,
    /// The connection opened but the exchange failed (timeout, reset).
    Io(String),
    /// The answer was not HTTP.
    Malformed,
}

pub struct Request<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub token: Option<&'a str>,
    pub body: Option<&'a [u8]>,
    pub timeout: Duration,
    /// More headers (the shell's confirmation key). The shell never sends `Origin` or
    /// `Sec-Fetch-Site`: a request from it is not a page's.
    pub headers: Vec<(&'static str, String)>,
}

impl<'a> Request<'a> {
    pub fn get(path: &'a str, token: Option<&'a str>) -> Request<'a> {
        Request { method: "GET", path, token, body: None, timeout: Duration::from_secs(5), headers: Vec::new() }
    }

    pub fn post(path: &'a str, token: Option<&'a str>, body: &'a [u8]) -> Request<'a> {
        Request { method: "POST", path, token, body: Some(body), timeout: Duration::from_secs(10), headers: Vec::new() }
    }

    pub fn patch(path: &'a str, token: Option<&'a str>, body: &'a [u8]) -> Request<'a> {
        Request { method: "PATCH", ..Request::post(path, token, body) }
    }
}

pub fn send(endpoint: Endpoint, req: &Request) -> Result<Reply, HttpError> {
    let addr = SocketAddr::from(([127, 0, 0, 1], endpoint.port));
    let mut stream = TcpStream::connect_timeout(&addr, req.timeout.min(Duration::from_secs(3))).map_err(|e| match e.kind() {
        std::io::ErrorKind::ConnectionRefused => HttpError::Refused,
        _ => HttpError::Io(e.to_string()),
    })?;
    stream.set_read_timeout(Some(req.timeout)).map_err(|e| HttpError::Io(e.to_string()))?;
    stream.set_write_timeout(Some(req.timeout)).map_err(|e| HttpError::Io(e.to_string()))?;
    let mut head = format!("{} {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\nAccept: application/json\r\n", req.method, req.path, endpoint.port);
    if let Some(token) = req.token {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    for (name, value) in &req.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(body) = req.body {
        // A body is JSON unless a header of the request says what it is (a recording for dictation).
        if !req.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("Content-Type")) {
            head.push_str("Content-Type: application/json\r\n");
        }
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).map_err(|e| HttpError::Io(e.to_string()))?;
    if let Some(body) = req.body {
        stream.write_all(body).map_err(|e| HttpError::Io(e.to_string()))?;
    }
    let mut raw = Vec::new();
    // A host that closes without Content-Length ends the body at EOF; one with it may keep the
    // socket open a moment, so stop as soon as the declared length is in.
    let mut buf = [0u8; 16 * 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if complete(&raw) {
                    break;
                }
            }
            Err(e) if raw.is_empty() => return Err(HttpError::Io(e.to_string())),
            Err(_) => break,
        }
    }
    parse(&raw)
}

fn split_head(raw: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    Some((&raw[..at], &raw[at + 4..]))
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

fn complete(raw: &[u8]) -> bool {
    let Some((head, body)) = split_head(raw) else { return false };
    let head = String::from_utf8_lossy(head);
    if let Some(len) = header(&head, "Content-Length").and_then(|v| v.parse::<usize>().ok()) {
        return body.len() >= len;
    }
    if header(&head, "Transfer-Encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        return body.ends_with(b"0\r\n\r\n");
    }
    false
}

/// Parses one complete answer.
pub fn parse(raw: &[u8]) -> Result<Reply, HttpError> {
    let (head, body) = split_head(raw).ok_or(HttpError::Malformed)?;
    let head = String::from_utf8_lossy(head);
    let status_line = head.lines().next().ok_or(HttpError::Malformed)?;
    let mut parts = status_line.split_whitespace();
    if !parts.next().is_some_and(|v| v.starts_with("HTTP/1.")) {
        return Err(HttpError::Malformed);
    }
    let status = parts.next().and_then(|s| s.parse::<u16>().ok()).ok_or(HttpError::Malformed)?;
    let body = if header(&head, "Transfer-Encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        dechunk(body).ok_or(HttpError::Malformed)?
    } else if let Some(len) = header(&head, "Content-Length").and_then(|v| v.parse::<usize>().ok()) {
        body.get(..len).ok_or(HttpError::Malformed)?.to_vec()
    } else {
        body.to_vec()
    };
    Ok(Reply { status, body })
}

fn dechunk(mut rest: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let at = rest.windows(2).position(|w| w == b"\r\n")?;
        let size_text = std::str::from_utf8(&rest[..at]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        rest = &rest[at + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(rest.get(..size)?);
        rest = rest.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_content_length() {
        let r = parse(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}extra").unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, b"{}");
    }

    #[test]
    fn parses_chunked() {
        let r = parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap();
        assert_eq!(r.body, b"abcde");
    }

    #[test]
    fn refuses_non_http() {
        assert_eq!(parse(b"garbage\r\n\r\n"), Err(HttpError::Malformed));
        assert_eq!(parse(b"HTTP/1.1 200 OK\r\n"), Err(HttpError::Malformed));
    }

    /// What `send` wrote on the wire, answered with an empty 200.
    fn written(req: &Request) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = s.read(&mut buf).unwrap();
                seen.extend_from_slice(&buf[..n]);
            }
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap();
            String::from_utf8_lossy(&seen).to_string()
        });
        send(Endpoint { port }, req).unwrap();
        server.join().unwrap()
    }

    #[test]
    fn a_body_is_json_unless_the_request_says_what_it_is() {
        let json = written(&Request::post("/x", None, b"{}"));
        assert!(json.contains("Content-Type: application/json\r\n"), "{json}");
        let mut audio = Request::post("/voice", None, b"RIFF");
        audio.headers.push(("Content-Type", "audio/webm;codecs=opus".into()));
        let head = written(&audio);
        assert!(head.contains("Content-Type: audio/webm;codecs=opus\r\n"), "{head}");
        assert_eq!(head.matches("Content-Type").count(), 1, "one type only: {head}");
        assert!(head.contains("Content-Length: 4\r\n"), "{head}");
    }

    #[test]
    fn refused_when_nothing_listens() {
        // Bind then drop: the port is free and nothing listens on it.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(send(Endpoint { port }, &Request::get("/", None)), Err(HttpError::Refused));
    }
}
