//! The hand-written HTTP/1.1 of the task module, byte for byte: request heads up to 1 MiB,
//! bodies by Content-Length (32 MiB) or chunked (32 MiB decoded), responses always
//! `Connection: close`, and the WebSocket tunnel.
//!
//! Python reads with `StreamReader.read(n)` (whatever has arrived, at most `n`); the limits are
//! checked at the same points. `asyncio.wait_for(x, t)` with `t <= 0` times out without running
//! `x` (3.12), and so does [`within`].

use super::view::{content_length, header, header_map, Headers};
use super::{web, Fail, Res, CONNECT_TIMEOUT, HOP, LOCAL_HOSTS};
use serde_json::Value;
use std::future::Future;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

pub const HEAD_LIMIT: usize = 1024 * 1024;
pub const BODY_LIMIT: i128 = 32 * 1024 * 1024;

/// `asyncio.wait_for(future, seconds)`: `Err(TimeoutError)` past the limit.
pub async fn within<T>(seconds: f64, future: impl Future<Output = Res<T>>) -> Res<T> {
    if seconds <= 0.0 || seconds.is_nan() {
        return Err(Fail::timeout());
    }
    let limit = Duration::from_secs_f64(seconds.min(1e9));
    match tokio::time::timeout(limit, future).await {
        Ok(result) => result,
        Err(_) => Err(Fail::timeout()),
    }
}

fn io_fail(error: std::io::Error) -> Fail {
    Fail::from_io(&error)
}

/// `StreamReader.read(n)`: up to `n` bytes, empty at EOF.
pub async fn read_some<R: AsyncRead + Unpin>(reader: &mut R, n: usize) -> Res<Vec<u8>> {
    let mut buf = vec![0u8; n.max(1)];
    let got = reader.read(&mut buf).await.map_err(io_fail)?;
    buf.truncate(got);
    Ok(buf)
}

fn find(data: &[u8], needle: &[u8]) -> Option<usize> {
    data.windows(needle.len()).position(|w| w == needle)
}

/// What `read_head` returns: the head text, or the bytes read before EOF (Python then hands
/// `bytes` to code expecting `str`, which raises TypeError on use).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    Text(String),
    Partial(Vec<u8>),
}

impl Head {
    /// `not head`
    pub fn is_empty(&self) -> bool {
        match self {
            Head::Text(t) => t.is_empty(),
            Head::Partial(b) => b.is_empty(),
        }
    }
    /// The head as `str`, or the TypeError Python raises on the first `str` operation.
    pub fn text(&self) -> Res<&str> {
        match self {
            Head::Text(t) => Ok(t),
            Head::Partial(_) => Err(Fail::type_error("a bytes-like object is required, not 'str'")),
        }
    }
}

/// `bytes.decode("iso-8859-1")`
pub fn latin1(data: &[u8]) -> String {
    data.iter().map(|&b| b as char).collect()
}

/// `text.encode("iso-8859-1")`
pub fn encode_latin1(text: &str) -> Res<Vec<u8>> {
    text.chars()
        .map(|c| if (c as u32) < 256 { Ok(c as u32 as u8) } else { Err(Fail::new("UnicodeEncodeError", "'latin-1' codec can't encode character")) })
        .collect()
}

pub async fn read_head<R: AsyncRead + Unpin>(reader: &mut R) -> Res<(Head, Vec<u8>)> {
    let mut data = Vec::new();
    while find(&data, b"\r\n\r\n").is_none() {
        let chunk = read_some(reader, 4096).await?;
        if chunk.is_empty() {
            return Ok((Head::Partial(data), Vec::new()));
        }
        data.extend_from_slice(&chunk);
        if data.len() > HEAD_LIMIT {
            return Err(Fail::value("header troppo lungo"));
        }
    }
    let at = find(&data, b"\r\n\r\n").unwrap_or(0);
    let rest = data[at + 4..].to_vec();
    Ok((Head::Text(latin1(&data[..at])), rest))
}

/// A request body: chunked, or Content-Length (32 MiB at most).
pub async fn read_body<R: AsyncRead + Unpin>(reader: &mut R, headers: &Headers, rest: Vec<u8>) -> Res<Vec<u8>> {
    if pycompat::text::lower(header(headers, "transfer-encoding")).contains("chunked") {
        return read_chunked(reader, rest).await;
    }
    let length = content_length(headers);
    if length > BODY_LIMIT {
        return Err(Fail::value("corpo troppo lungo"));
    }
    let mut rest = rest;
    while (rest.len() as i128) < length {
        let chunk = read_some(reader, (length - rest.len() as i128) as usize).await?;
        if chunk.is_empty() {
            break;
        }
        rest.extend_from_slice(&chunk);
    }
    Ok(web::head(&rest, length).to_vec())
}

/// Exactly `length` bytes of body (`rest` is what came with the head); fewer when the client stops.
pub async fn read_exact_body<R: AsyncRead + Unpin>(reader: &mut R, rest: Vec<u8>, length: usize) -> Res<Vec<u8>> {
    let mut body = rest;
    while body.len() < length {
        let chunk = read_some(reader, length - body.len()).await?;
        if chunk.is_empty() {
            break;
        }
        body.extend_from_slice(&chunk);
    }
    body.truncate(length);
    Ok(body)
}

pub async fn read_response_body<R: AsyncRead + Unpin>(reader: &mut R, headers: &Headers, rest: Vec<u8>) -> Res<Vec<u8>> {
    if pycompat::text::lower(header(headers, "transfer-encoding")).contains("chunked") {
        return read_chunked(reader, rest).await;
    }
    let mut rest = rest;
    if headers.contains_key("content-length") {
        let length = content_length(headers);
        while (rest.len() as i128) < length {
            let want = (length - rest.len() as i128).min(1 << 30) as usize;
            let chunk = read_some(reader, want).await?;
            if chunk.is_empty() {
                break;
            }
            rest.extend_from_slice(&chunk);
        }
        return Ok(web::head(&rest, length).to_vec());
    }
    loop {
        let chunk = read_some(reader, 65536).await?;
        if chunk.is_empty() {
            return Ok(rest);
        }
        rest.extend_from_slice(&chunk);
    }
}

/// Chunked transfer coding; a truncated stream returns what arrived (Python's reader does).
pub async fn read_chunked<R: AsyncRead + Unpin>(reader: &mut R, data: Vec<u8>) -> Res<Vec<u8>> {
    let mut data = data;
    let mut out: Vec<u8> = Vec::new();
    loop {
        while find(&data, b"\r\n").is_none() {
            let chunk = read_some(reader, 4096).await?;
            if chunk.is_empty() {
                return Ok(out);
            }
            data.extend_from_slice(&chunk);
        }
        let at = find(&data, b"\r\n").unwrap_or(0);
        let line = data[..at].to_vec();
        data = data[at + 2..].to_vec();
        let field = line.split(|&b| b == b';').next().unwrap_or(b"");
        let field: &[u8] = if field.is_empty() { b"0" } else { field };
        let size = web::py_int_bytes(field, 16).ok_or_else(|| {
            Fail::value(format!("invalid literal for int() with base 16: {}", crate::task_loop::view::py_str(&Value::String(latin1(field)))))
        })?;
        if size == 0 {
            return Ok(out);
        }
        while (data.len() as i128) < size + 2 {
            let want = (size + 2 - data.len() as i128).min(1 << 30) as usize;
            let chunk = read_some(reader, want).await?;
            if chunk.is_empty() {
                out.extend_from_slice(&data);
                return Ok(out);
            }
            data.extend_from_slice(&chunk);
        }
        out.extend_from_slice(web::head(&data, size));
        data = web::tail(&data, size + 2).to_vec();
        if out.len() as i128 > BODY_LIMIT {
            return Err(Fail::value(crate::language::tr("risposta troppo lunga")));
        }
    }
}

/// The upstream request: hop-by-hop, Host and Content-Length replaced, always `Connection: close`.
pub fn encode_request(method: &str, path: &str, headers: &Headers, body: Option<&[u8]>, host: &str) -> Res<Vec<u8>> {
    let mut kept = Vec::new();
    for (name, value) in headers {
        if HOP.contains(&name.as_str()) || name == "host" || name == "content-length" {
            continue;
        }
        kept.push(format!("{name}: {}", super::view::py_str(value)));
    }
    kept.push(format!("Host: {host}"));
    kept.push("Connection: close".into());
    if let Some(body) = body {
        kept.push(format!("Content-Length: {}", body.len()));
    }
    let mut lines = vec![format!("{method} {path} HTTP/1.1")];
    lines.extend(kept);
    lines.push(String::new());
    lines.push(String::new());
    let mut out = encode_latin1(&lines.join("\r\n"))?;
    out.extend_from_slice(body.unwrap_or(b""));
    Ok(out)
}

/// An answer of the module itself (no reason phrase, as Python writes it).
pub fn reply(status: i64, body: &[u8], content_type: &str) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())
        .into_bytes();
    out.extend_from_slice(body);
    out
}

/// `reply(status, json_text)` with the default JSON content type.
pub fn reply_json(status: i64, body: &str) -> Vec<u8> {
    reply(status, body.as_bytes(), "application/json")
}

/// An upstream answer passed on: its headers (lowercased), Content-Length, `Connection: close`.
pub fn forward_response(status: i128, headers: &Headers, payload: &[u8], length: Option<&str>) -> Res<Vec<u8>> {
    let mut kept = Vec::new();
    for (name, value) in headers {
        if HOP.contains(&name.as_str()) || name == "content-length" {
            continue;
        }
        kept.push(format!("{name}: {}", super::view::py_str(value)));
    }
    kept.push(format!("Content-Length: {}", length.map(str::to_string).unwrap_or_else(|| payload.len().to_string())));
    kept.push("Connection: close".into());
    let reason = if status < 400 { "OK" } else { "Error" };
    let text = format!("HTTP/1.1 {status} {reason}\r\n{}\r\n\r\n", kept.join("\r\n"));
    let mut out = encode_latin1(&text)?;
    out.extend_from_slice(payload);
    Ok(out)
}

/// `upstream()`: the local chat server from `EARENDEL_CHAT_UPSTREAM`. A remote host is refused
/// as Python does (`SystemExit`: the process ends).
pub fn upstream() -> Res<(String, u16)> {
    let raw = std::env::var("EARENDEL_CHAT_UPSTREAM").unwrap_or_else(|_| "http://127.0.0.1:47322".into());
    let parsed = web::urlparse(&raw)?;
    let hostinfo = parsed.netloc.rsplit_once('@').map(|(_, h)| h.to_string()).unwrap_or(parsed.netloc.clone());
    let (hostname, port) = if let Some(rest) = hostinfo.strip_prefix('[') {
        let (h, after) = rest.split_once(']').unwrap_or((rest, ""));
        (h.to_string(), after.strip_prefix(':').unwrap_or("").to_string())
    } else {
        match hostinfo.split_once(':') {
            Some((h, p)) => (h.to_string(), p.to_string()),
            None => (hostinfo.clone(), String::new()),
        }
    };
    let host = pycompat::text::lower(&hostname);
    let host = if host.is_empty() { "127.0.0.1".to_string() } else { host };
    if !LOCAL_HOSTS.contains(&host.as_str()) {
        eprintln!("{}", crate::language::tr("Il modulo parla solo con la chat su questo Mac."));
        std::process::exit(1);
    }
    let port = if port.is_empty() {
        0
    } else {
        match web::py_int(&port, 10) {
            Some(p) if p.to_string() == port || port.chars().all(|c| c.is_ascii_digit()) => {
                if !(0..=65535).contains(&p) {
                    return Err(Fail::value("Port out of range 0-65535"));
                }
                p as u16
            }
            _ => return Err(Fail::value(format!("Port could not be cast to integer value as '{port}'"))),
        }
    };
    Ok((host, if port == 0 { 47322 } else { port }))
}

/// One upstream exchange.
#[derive(Debug, Clone, PartialEq)]
pub struct Exchanged {
    pub status: i128,
    pub headers: Headers,
    pub payload: Vec<u8>,
}

impl Exchanged {
    pub fn bare(status: i128) -> Exchanged {
        Exchanged { status, headers: Headers::new(), payload: Vec::new() }
    }
}

async fn connect(host: &str, port: u16) -> Res<TcpStream> {
    TcpStream::connect((host, port)).await.map_err(io_fail)
}

/// `exchange(method, path, headers, body, timeout)` over TCP: 504 when the chat cannot be
/// reached or a phase exceeds `timeout`, 502 when it closes without answering.
pub async fn exchange_tcp(method: &str, path: &str, headers: &Headers, body: Option<&[u8]>, timeout: f64) -> Res<Exchanged> {
    let (host, port) = upstream()?;
    if let Some(message) = crate::chat_server::upstream_refusal() {
        return Ok(port_taken(&message));
    }
    let stream = match within(CONNECT_TIMEOUT, connect(&host, port)).await {
        Ok(s) => s,
        Err(e) if e.is_any(&["TimeoutError", "OSError"]) => return Ok(Exchanged::bare(504)),
        Err(e) => return Err(e),
    };
    let mut stream = stream;
    let result = exchange_on(&mut stream, method, path, headers, body, timeout, &format!("{host}:{port}")).await;
    let _ = stream.shutdown().await;
    match result {
        Err(e) if e.kind == "TimeoutError" => Ok(Exchanged::bare(504)),
        other => other,
    }
}

async fn exchange_on(stream: &mut TcpStream, method: &str, path: &str, headers: &Headers, body: Option<&[u8]>, timeout: f64, host: &str) -> Res<Exchanged> {
    let request = encode_request(method, path, headers, body, host)?;
    within(timeout, async { stream.write_all(&request).await.map_err(io_fail) }).await?;
    let (head, rest) = within(timeout, read_head(stream)).await?;
    if head.is_empty() {
        return Ok(Exchanged::bare(502));
    }
    let text = head.text()?;
    let mut parts = text.splitn(3, ' ');
    parts.next();
    let code = parts.next().ok_or_else(|| Fail::new("IndexError", "list index out of range"))?;
    let status = web::py_int(code, 10).ok_or_else(|| Fail::value(format!("invalid literal for int() with base 10: '{code}'")))?;
    let response_headers = header_map(text);
    let payload = within(timeout, read_response_body(stream, &response_headers, rest)).await?;
    Ok(Exchanged { status, headers: response_headers, payload })
}

/// 503 instead of the chat when another program holds the chat port (`chat_server::owner`): the
/// header lets `mac-setup.sh` show the message instead of waiting.
pub fn port_taken(message: &str) -> Exchanged {
    let mut headers = Headers::new();
    headers.insert("content-type".into(), Value::from("text/plain; charset=utf-8"));
    headers.insert("x-earendel-chat".into(), Value::from("port-taken"));
    Exchanged { status: 503, headers, payload: message.as_bytes().to_vec() }
}

/// The upgrade request with `Host` pointed at the chat server.
pub fn rewrite_host(head: &str, host: &str, port: u16) -> String {
    head.split("\r\n")
        .map(|line| if pycompat::text::lower(line).starts_with("host:") { format!("Host: {host}:{port}") } else { line.to_string() })
        .collect::<Vec<_>>()
        .join("\r\n")
}

/// WebSocket upgrade: the head goes on with `Host` rewritten, then bytes flow both ways. When one
/// side ends, the other connection is closed too (Python closes each writer at its source's EOF).
pub async fn tunnel<C>(client: &mut C, head: &str, rest: &[u8]) -> Res<()>
where
    C: AsyncRead + AsyncWrite + Unpin,
{
    let (host, port) = upstream()?;
    if let Some(message) = crate::chat_server::upstream_refusal() {
        return Err(Fail::new("OSError", message));
    }
    let mut up = connect(&host, port).await?;
    let mut first = encode_latin1(&rewrite_host(head, &host, port))?;
    first.extend_from_slice(b"\r\n\r\n");
    first.extend_from_slice(rest);
    up.write_all(&first).await.map_err(io_fail)?;
    let (mut up_read, mut up_write) = up.into_split();
    let (mut client_read, mut client_write) = tokio::io::split(client);
    let to_up = async {
        let mut buf = vec![0u8; 65536];
        loop {
            match client_read.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if up_write.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            }
        }
    };
    let to_client = async {
        let mut buf = vec![0u8; 65536];
        loop {
            match up_read.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if client_write.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            }
        }
    };
    // Either direction ending closes both connections (Python: `dest.close()`, and the closed
    // transport ends the other pipe).
    tokio::select! {
        _ = to_up => {}
        _ = to_client => {}
    }
    drop(up_read);
    drop(up_write);
    let _ = client_write.flush().await;
    Ok(())
}
