//! A host with more than 255 descriptors open passes its listener above the child's limit: the
//! sandboxed Node listened and wrote `READY` but kqueue refused to watch the descriptor, so it was
//! never woken for a connection (the full parallel test run failed `api_startup_failed` or timed out on
//! its second request). The child now has it as 3 and answers every request.
//!
//! A test binary of its own (2026-12-06): a descriptor's number is the lowest free one in the process,
//! and in the library's parallel run other tests close theirs between this test's filling and the
//! listener's creation, which then took 204 and failed the premise. Alone in its process, nothing else
//! frees a low number.

use earendel_host::developer_api::{Limits, OwnedApi};
use earendel_host::developer_preview::client;
use earendel_host::developer_preview::http::Reader;
use earendel_sandbox::leases::LoopbackLease;
use earendel_sandbox::workspace::HostConfig;
use earendel_sandbox::Workspace;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn python() -> String {
    ["/opt/homebrew/bin/python3", "/usr/bin/python3"].iter().find(|p| Path::new(p).exists()).expect("python3").to_string()
}

/// Status and body over a real connection.
fn request(lease: &LoopbackLease, path: &str) -> (u16, Vec<u8>) {
    let (host, port) = lease.endpoint();
    let socket = client::connect(&host, port, Duration::from_secs(4)).unwrap();
    client::send_request(&socket, &host, port, "GET", path, &[], None).unwrap();
    let mut reader = Reader::new(socket.clone());
    let mut response = client::read_response(&mut reader, "GET").unwrap();
    let body = response.read(&mut reader, 1 << 20).unwrap();
    (response.status, body)
}

#[test]
fn a_host_with_many_descriptors_open_still_serves() {
    let temp = Temp(std::env::temp_dir().join(format!("earendel-api-descriptors-{}", std::process::id())));
    std::fs::create_dir_all(&temp.0).unwrap();
    let mut ws = Workspace::new(&temp.0.canonicalize().unwrap().join("project"), &HostConfig { python: python(), support_dir: None }).unwrap();
    if ws.tools.node.is_none() || ws.tools.sandbox_exec.is_none() {
        return; // installed Node and sandbox required
    }
    ws.write_file("index.html", "<h1>Frontend</h1>").unwrap();
    ws.write_file(
        "server.mjs",
        "export async function handleRequest(req,res) {\n  let text=''; for await(const chunk of req) text+=chunk;\n  res.writeHead(req.url==='/api/error'?422:200,{'content-type':'application/json'});\n  res.end(JSON.stringify({path:req.url,body:text,method:req.method}));\n}",
    )
    .unwrap();
    let ws = Arc::new(Mutex::new(ws));
    // Hold descriptors until the next ones are numbered above 300, as in a busy host.
    let mut held = Vec::new();
    loop {
        let file = std::fs::File::open("/dev/null").unwrap();
        let fd = file.as_raw_fd();
        held.push(file);
        if fd > 300 {
            break;
        }
    }
    let api = OwnedApi::new(ws.clone());
    let lease = api.start(Limits::default()).expect("starts with its listener numbered above 300");
    assert!(lease.fileno() > 255, "the lease's listener is above the child's limit: {}", lease.fileno());
    assert_eq!(request(&lease, "/api/first").0, 200);
    assert_eq!(request(&lease, "/api/second").0, 200);
    api.stop().unwrap();
    drop(held);
}
