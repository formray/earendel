//! A minimal HTTP/1.1 server for the chat alone: tests and `earendel-host chat serve` (an
//! isolated instance on another port). The app serves the chat from the host's own loop.

use crate::api::{self, Body, Reply, Request};
use crate::service::ChatService;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub const HEAD_LIMIT: usize = 1024 * 1024;
pub const BODY_LIMIT: usize = 64 * 1024 * 1024;

pub async fn serve(listener: TcpListener, svc: ChatService) {
    loop {
        let Ok((socket, _)) = listener.accept().await else {
            continue;
        };
        let svc = svc.clone();
        tokio::spawn(async move {
            let _ = connection(socket, svc).await;
        });
    }
}

/// Reads one request (head and `Content-Length` body).
pub async fn read_request(socket: &mut TcpStream) -> std::io::Result<Option<Request>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > HEAD_LIMIT {
            return Ok(None);
        }
        let n = socket.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, target) = (
        first.next().unwrap_or("").to_string(),
        first.next().unwrap_or("").to_string(),
    );
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    if length > BODY_LIMIT {
        return Ok(Some(Request {
            method: "TOO_LARGE".into(),
            target,
            headers,
            body: vec![],
        }));
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < length {
        let n = socket.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(length);
    Ok(Some(Request {
        method,
        target,
        headers,
        body,
    }))
}

/// The reply's status line and headers, the blank line included (`Content-Length` for bytes; a
/// stream is written until the connection closes).
pub fn reply_head(reply: &Reply) -> String {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nConnection: close\r\n",
        reply.status,
        api::reason(reply.status)
    );
    for (k, v) in &reply.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Body::Bytes(bytes) = &reply.body {
        head.push_str(&format!("Content-Length: {}\r\n", bytes.len()));
    }
    head.push_str("\r\n");
    head
}

/// Writes `reply` (a stream: until its sender closes or the client goes away).
pub async fn write_reply(socket: &mut TcpStream, reply: Reply) -> std::io::Result<()> {
    let head = reply_head(&reply);
    match reply.body {
        Body::Bytes(bytes) => {
            socket.write_all(head.as_bytes()).await?;
            socket.write_all(&bytes).await?;
        }
        Body::Stream(mut rx) => {
            socket.write_all(head.as_bytes()).await?;
            socket.flush().await?;
            while let Some(chunk) = rx.recv().await {
                socket.write_all(&chunk).await?;
                socket.flush().await?;
            }
        }
    }
    socket.flush().await?;
    let _ = socket.shutdown().await;
    Ok(())
}

async fn connection(mut socket: TcpStream, svc: ChatService) -> std::io::Result<()> {
    let Some(req) = read_request(&mut socket).await? else {
        return Ok(());
    };
    let reply = if req.method == "TOO_LARGE" {
        Reply::error(413, "too_large", "the body is too large")
    } else if !api::is_chat(&req.target) {
        Reply::error(404, "not_found", "no such route")
    } else {
        svc.handle(req).await
    };
    write_reply(&mut socket, reply).await
}
