//! Connectors against fake services on loopback: an MCP server over Streamable HTTP, an OAuth
//! authorization server, and an MCP server over stdio. No internet, no Keychain (`Memory`).

use super::keychain::{Memory, TokenStore};
use super::mcp_client::{sse_messages, Client, HttpWire, StdioWire};
use super::*;
use earendel_job::connector_tool::Connectors as _;
use std::io::{BufRead, BufReader, Read, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------
// A small HTTP server

#[derive(Debug, Clone)]
struct Seen {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
    fn form(&self) -> Vec<(String, String)> {
        url::form_urlencoded::parse(self.body.as_bytes()).into_owned().collect()
    }
}

/// (status, extra headers, content type, body)
type Answer = (u16, Vec<(String, String)>, &'static str, String);

struct Fake {
    base: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Fake {
    fn start(handler: impl Fn(&Seen, &str) -> Answer + Send + Sync + 'static) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let (record, own) = (seen.clone(), base.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                if let Some(request) = read_request(&stream) {
                    record.lock().unwrap().push(request.clone());
                    let (status, headers, kind, body) = handler(&request, &own);
                    let mut out = format!("HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
                    for (k, v) in headers {
                        out.push_str(&format!("{k}: {v}\r\n"));
                    }
                    out.push_str("\r\n");
                    out.push_str(&body);
                    let _ = (&stream).write_all(out.as_bytes());
                }
            }
        });
        Fake { base, seen }
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

fn read_request(stream: &TcpStream) -> Option<Seen> {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let mut parts = first.split_whitespace();
    let (method, path) = (parts.next()?.to_string(), parts.next()?.to_string());
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (k, v) = line.split_once(':')?;
        headers.push((k.trim().to_string(), v.trim().to_string()));
    }
    let length = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse::<usize>().ok()).unwrap_or(0);
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).ok()?;
    Some(Seen { method, path, headers, body: String::from_utf8_lossy(&body).into_owned() })
}

fn json_answer(value: Value) -> Answer {
    (200, Vec::new(), "application/json", value.to_string())
}

// ---------------------------------------------------------------------------------------------
// A fake MCP service

const TOKEN: &str = "tok-1";

fn tools_page(cursor: Option<&str>) -> Value {
    match cursor {
        None => json!({"tools": [
            {"name": "get_issue", "description": "Read one issue.", "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]},
             "annotations": {"readOnlyHint": true}},
            {"name": "create_issue", "description": "Create an issue.", "inputSchema": {"type": "object"}}
        ], "nextCursor": "p2"}),
        Some(_) => json!({"tools": [{"name": "list_issues", "description": "List issues.", "annotations": {"readOnlyHint": true}}]}),
    }
}

/// Answers MCP with `token` as the only credential; tools/call answers as SSE.
fn mcp_service(token: &'static str) -> Fake {
    mcp_service_listing(token, None)
}

/// [`mcp_service`] listing `tools` in one page instead of the three test tools.
fn mcp_service_listing(token: &'static str, tools: Option<Vec<Value>>) -> Fake {
    Fake::start(move |request, _| {
        let expected = format!("Bearer {token}");
        if request.header("authorization") != Some(expected.as_str()) {
            return (401, vec![("WWW-Authenticate".into(), "Bearer".into())], "application/json", "{}".into());
        }
        let message = request.json();
        let method = message["method"].as_str().unwrap_or("");
        if method != "initialize" && request.header("mcp-session-id") != Some("s1") {
            return (400, Vec::new(), "application/json", "{}".into());
        }
        let id = message["id"].clone();
        match method {
            "initialize" => (
                200,
                vec![("Mcp-Session-Id".into(), "s1".into())],
                "application/json",
                json!({"jsonrpc": "2.0", "id": id, "result": {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake"}}}).to_string(),
            ),
            "notifications/initialized" => (202, Vec::new(), "application/json", String::new()),
            "tools/list" => {
                let page = match &tools {
                    Some(tools) => json!({"tools": tools}),
                    None => tools_page(message["params"]["cursor"].as_str()),
                };
                json_answer(json!({"jsonrpc": "2.0", "id": id, "result": page}))
            }
            "tools/call" => {
                let name = message["params"]["name"].as_str().unwrap_or("");
                let text = format!("{name} {}", message["params"]["arguments"]);
                let event = json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": text}]}});
                let note = json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {}});
                (200, Vec::new(), "text/event-stream", format!("event: message\ndata: {note}\n\nevent: message\ndata: {event}\n\n"))
            }
            _ => json_answer(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "no"}})),
        }
    })
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("earendel-connectors-{name}-{}-{}", std::process::id(), oauth::random_token(6)));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn token_connector(url: &str) -> Connector {
    Connector {
        id: "tracker".into(),
        title: "Tracker".into(),
        description: "Un servizio finto.".into(),
        transport: Transport::Http { url: url.into() },
        auth: Auth::Token,
        token_help: None,
        app: None,
    }
}

fn service(dir: &Path, catalog: Vec<Connector>) -> (Service, Arc<Memory>) {
    let store = Arc::new(Memory::default());
    (Service::new(dir, Box::new(store.clone()), catalog, "http://127.0.0.1:47321/earendel/connectors/callback", false), store)
}

fn file_text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------

#[test]
fn nothing_is_offered_or_sent_until_the_person_connects_a_service() {
    let scratch = Scratch::new("off");
    let (service, _) = service(&scratch.0, catalog(&scratch.0));
    let listing = service.listing();
    let ids: Vec<&str> = listing["connectors"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["github", "linear", "atlassian", "sentry", "notion"]);
    assert!(listing["connectors"].as_array().unwrap().iter().all(|c| c["state"] == json!("off") && c["enabled"] == json!(false)));
    assert_eq!(listing["pending"], json!([]));
    assert!(service.chat_tools().is_empty());
    assert!(service.readable().is_empty(), "a job gets no connector_read");
    let refused = service.call("linear", "get_issue", &json!({}), Origin::Chat).unwrap_err();
    assert_eq!(refused.reason, "off");
    assert!(!scratch.0.join("connectors-egress.jsonl").exists(), "nothing left the Mac");
}

/// Live on b17 (2026-12-04): the English Connectors page showed «Jira e Confluence».
#[test]
fn the_english_listing_names_every_service_in_english() {
    let scratch = Scratch::new("english");
    let (service, _) = service(&scratch.0, catalog(&scratch.0));
    let listing = earendel_i18n::in_language(true, || service.listing());
    let atlassian = listing["connectors"].as_array().unwrap().iter().find(|c| c["id"] == json!("atlassian")).unwrap();
    assert_eq!(atlassian["title"], json!("Jira and Confluence"));
    assert_eq!(service.listing()["connectors"][2]["title"], json!("Jira e Confluence"), "Italian keeps its name");
}

#[test]
fn the_real_catalog_uses_https_and_github_runs_locally_with_its_token_in_the_environment() {
    let support = Path::new("/Users/x/Library/Application Support/Earendel");
    for connector in catalog(support) {
        match &connector.transport {
            Transport::Http { url } => {
                assert!(url.starts_with("https://"), "{url}");
                assert_eq!(connector.auth, Auth::OAuth, "{}", connector.id);
            }
            Transport::Stdio { program, token_env, hosts, .. } => {
                assert_eq!(connector.id, "github");
                assert!(program.starts_with(support.join("connectors")));
                assert_eq!(token_env, "GITHUB_PERSONAL_ACCESS_TOKEN");
                assert!(hosts.iter().all(|(host, port)| host.ends_with("github.com") && *port == 443), "{hosts:?}");
            }
            Transport::Local { args, env, own, ports, .. } => {
                assert_eq!((connector.auth, connector.app.as_deref()), (Auth::None, Some(connector.id.as_str())));
                assert!(own.starts_with(support.join("connectors").join(&connector.id)));
                assert_eq!(&args[..2], ["-I", "-B"], "Earendel's Python, isolated from the person's environment");
                match connector.id.as_str() {
                    "blender" => {
                        assert_eq!(ports, &[desktop::BLENDER_PORT]);
                        assert!(env.contains(&("BLENDER_MCP_HOST".to_string(), "127.0.0.1".to_string())));
                    }
                    "unity" => {
                        assert_eq!((ports.first(), ports.last(), ports.len()), (Some(&6400), Some(&6499), 100), "the editor's bridge ports only");
                        assert!(env.contains(&("DISABLE_TELEMETRY".to_string(), "true".to_string())));
                    }
                    other => panic!("an unexpected app connector: {other}"),
                }
            }
        }
    }
}

#[test]
fn the_client_pages_through_tools_keeps_the_session_and_reads_sse_answers() {
    let fake = mcp_service(TOKEN);
    let wire = HttpWire::new(&format!("{}/mcp", fake.base), Some(TOKEN.into()), Duration::from_secs(5), false);
    let mut client = Client::connect(Box::new(wire)).unwrap();
    let names: Vec<String> = client.list_tools().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["get_issue", "create_issue", "list_issues"]);
    let result = client.call_tool("get_issue", &json!({"id": "ENG-1"})).unwrap();
    assert_eq!(result["content"][0]["text"], json!("get_issue {\"id\":\"ENG-1\"}"));
    let seen = fake.seen();
    assert_eq!(seen[0].json()["method"], json!("initialize"));
    assert_eq!(seen[1].json()["method"], json!("notifications/initialized"));
    assert!(seen[1..].iter().all(|s| s.header("mcp-session-id") == Some("s1")));
    assert!(seen[1..].iter().all(|s| s.header("mcp-protocol-version") == Some("2025-06-18")));
    assert!(seen.iter().all(|s| s.header("accept").is_some_and(|a| a.contains("text/event-stream"))));
    let (sent, received) = client.bytes();
    assert_eq!(sent, seen.iter().map(|s| s.body.len() as u64).sum::<u64>(), "bytes out as the server received them");
    assert!(received > 0);
}

#[test]
fn a_rejected_credential_is_unauthorized() {
    let fake = mcp_service("another");
    let wire = HttpWire::new(&format!("{}/mcp", fake.base), Some(TOKEN.into()), Duration::from_secs(5), false);
    assert_eq!(Client::connect(Box::new(wire)).err(), Some(McpError::Unauthorized));
}

#[test]
fn sse_events_join_their_data_lines() {
    let messages = sse_messages("event: message\ndata: {\"a\":\ndata: 1}\n\n: comment\ndata: {\"b\": 2}\n");
    assert_eq!(messages, vec![json!({"a": 1}), json!({"b": 2})]);
}

#[test]
fn reads_run_at_once_writes_wait_for_the_person_and_jobs_never_write() {
    let scratch = Scratch::new("policy");
    let fake = mcp_service(TOKEN);
    let (service, store) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    service.set_token("tracker", TOKEN).unwrap();
    assert_eq!(store.get("tracker").as_deref(), Some("{\"access_token\":\"tok-1\"}"), "the credential is in the store");
    assert_eq!(service.listing()["connectors"][0]["state"], json!("connected"));
    assert_eq!(service.listing()["connectors"][0]["tools_read"], json!(2));
    assert_eq!(service.listing()["connectors"][0]["tools_write"], json!(1));

    // The chat sees the search and the call, never the service's tools.
    let names: Vec<String> = service.chat_tools().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, [SEARCH_TOOL, USE_TOOL]);

    // A job reads, and only reads.
    let readable = service.readable();
    assert_eq!(readable[0]["tools"].as_array().unwrap().len(), 2);
    let read = service.read("tracker", "get_issue", &json!({"id": "ENG-1"}));
    assert_eq!(read["ok"], json!(true), "{read}");
    assert!(read["text"].as_str().unwrap().contains("ENG-1"));
    let write = service.read("tracker", "create_issue", &json!({}));
    assert_eq!(write["reason"], json!("tool_off"), "a write is off by default");

    // A write is off until the person ticks it on the page.
    assert_eq!(service.call("tracker", "create_issue", &json!({"title": "x"}), Origin::Chat).unwrap_err().reason, "tool_off");
    assert_eq!(service.listing()["pending"], json!([]), "a tool that is off asks nothing");
    service.set_tool("tracker", "create_issue", true).unwrap();
    assert_eq!(service.read("tracker", "create_issue", &json!({}))["reason"], json!("write_not_allowed"), "ticked, still never from a job");

    // The chat's first write waits; the person's yes lets it through.
    let waiting = service.call("tracker", "create_issue", &json!({"title": "x"}), Origin::Chat).unwrap_err();
    assert_eq!(waiting.reason, "confirmation_needed");
    let again = service.call("tracker", "create_issue", &json!({"title": "x"}), Origin::Chat).unwrap_err();
    assert_eq!(again.pending, waiting.pending, "the same write asks once");
    let listing = service.listing();
    assert_eq!(listing["pending"].as_array().unwrap().len(), 1);
    assert_eq!(listing["pending"][0]["tool"], json!("create_issue"));
    let calls_before = fake.seen().iter().filter(|s| s.json()["params"]["name"] == json!("create_issue")).count();
    assert_eq!(calls_before, 0, "nothing was sent before the confirmation");
    assert_eq!(listing["pending"][0]["arguments"], json!("{\"title\":\"x\"}"), "the card shows what would be sent");
    assert_eq!(listing["pending"][0]["chat_id"], json!(""), "a call with no chat names none");
    assert!(listing["pending"][0]["seconds_left"].as_u64().is_some_and(|s| s > 0 && s <= 30 * 60), "{listing}");
    // A chat's write names that chat: the app shows the card there (final26, points 33 and 40).
    let from_chat = service.call_from(Some("chat-tracker"), "tracker", "create_issue", &json!({"title": "z"}), Origin::Chat).unwrap_err();
    let row = service.listing()["pending"].as_array().unwrap().iter().find(|p| Some(p["id"].as_str().unwrap()) == from_chat.pending.as_deref()).unwrap().clone();
    assert_eq!(row["chat_id"], json!("chat-tracker"), "{row}");
    service.answer_pending(from_chat.pending.as_deref().unwrap(), false).unwrap();
    // A yes allows exactly that call, once: other arguments ask again, and so does a second time.
    service.answer_pending(waiting.pending.as_deref().unwrap(), true).unwrap();
    assert!(!service.writes_confirmed("tracker"), "one yes never opens every write");
    let other = service.call("tracker", "create_issue", &json!({"title": "y"}), Origin::Chat).unwrap_err();
    assert_eq!(other.reason, "confirmation_needed");
    let done = service.call("tracker", "create_issue", &json!({"title": "x"}), Origin::Chat).unwrap();
    assert!(done["content"][0]["text"].as_str().unwrap().starts_with("create_issue"));
    let twice = service.call("tracker", "create_issue", &json!({"title": "x"}), Origin::Chat).unwrap_err();
    assert_eq!(twice.reason, "confirmation_needed", "the yes was used up");
    let refused = service.listing()["pending"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    for id in &refused {
        service.answer_pending(id, false).unwrap();
    }
    assert_eq!(service.listing()["pending"], json!([]));
    assert_eq!(service.answer_pending(&refused[0], true).unwrap_err().reason, "not_found", "an answered card is gone");
    // A card's answer whose reply was lost: sent again with the card's answer id, it gets the
    // answer taken (audit 2026-11-29); another id, or none, is still «not found».
    service.set_writes("tracker", false).unwrap();
    service.call("tracker", "create_issue", &json!({"title": "k"}), Origin::Chat).unwrap_err();
    let keyed = service.listing()["pending"][0]["id"].as_str().unwrap().to_string();
    let first = routes::app(&service, "POST", &format!("/earendel/connectors/pending/{keyed}"), br#"{"allow": false, "answer_id": "w-1"}"#);
    assert_eq!(first.code, 200);
    let again = routes::app(&service, "POST", &format!("/earendel/connectors/pending/{keyed}"), br#"{"allow": true, "answer_id": "w-1"}"#);
    assert_eq!(again.code, 200, "the repeat is not a 404");
    let body: Value = serde_json::from_str(&again.body).unwrap();
    assert_eq!((body["allowed"].clone(), body["repeat"].clone()), (json!(false), json!(true)), "the answer taken counts: {body}");
    assert_eq!(service.pending_answer(&keyed), Some(false));
    assert_eq!(routes::app(&service, "POST", &format!("/earendel/connectors/pending/{keyed}"), br#"{"allow": true, "answer_id": "w-2"}"#).code, 404);
    assert_eq!(routes::app(&service, "POST", &format!("/earendel/connectors/pending/{keyed}"), br#"{"allow": true}"#).code, 404);
    // The switch on the page allows every write of that service without asking.
    service.set_writes("tracker", true).unwrap();
    service.call("tracker", "create_issue", &json!({"title": "z"}), Origin::Chat).unwrap();

    // Egress: one line per exchange with the service, never the content or the credential.
    let egress = file_text(&scratch.0.join("connectors-egress.jsonl"));
    let lines: Vec<Value> = egress.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.iter().map(|l| l["tool"].as_str().unwrap()).collect::<Vec<_>>(), ["tools/list", "get_issue", "create_issue", "create_issue"]);
    assert!(lines.iter().all(|l| l["bytes_out"].as_u64().unwrap() > 0 && l["ok"] == json!(true)));
    for text in [egress, file_text(&scratch.0.join("connectors.json"))] {
        assert!(!text.contains(TOKEN), "a credential in a file: {text}");
        assert!(!text.contains("ENG-1"), "content in a file: {text}");
    }
}

#[test]
fn the_chat_prompt_names_the_services_and_never_carries_their_tools() {
    let scratch = Scratch::new("names");
    let fake = mcp_service(TOKEN);
    let (service, _) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    service.set_token("tracker", TOKEN).unwrap();
    let offered = Value::Array(service.chat_tools()).to_string();
    assert!(offered.contains("Servizi collegati: Tracker."), "{offered}");
    for tool_text in ["get_issue", "create_issue", "list_issues", "Read one issue", "List issues"] {
        assert!(!offered.contains(tool_text), "{tool_text} in the prompt: {offered}");
    }
}

#[test]
fn the_search_returns_the_schema_of_the_tool_that_fits() {
    let scratch = Scratch::new("search");
    let fake = mcp_service(TOKEN);
    let (service, _) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    service.set_token("tracker", TOKEN).unwrap();
    let found = service.search_tools("read one issue", None);
    let first = &found["trovati"][0];
    assert_eq!(first["nome"], json!("tracker__get_issue"), "{found}");
    assert_eq!(first["servizio"], json!("Tracker"));
    assert_eq!(first["modifica_dati"], json!(false));
    assert_eq!(first["parametri"], service.tools("tracker").unwrap()[0]["inputSchema"], "the service's own schema");
    // The exact name, with or without the service, finds that tool first.
    assert_eq!(service.search_tools("list_issues", None)["trovati"][0]["nome"], json!("tracker__list_issues"));
    assert_eq!(service.search_tools("tracker__list_issues", None)["trovati"][0]["nome"], json!("tracker__list_issues"));
    // The service named in the request narrows to it; an unknown one finds nothing.
    assert_eq!(service.search_tools("tracker issues", None)["trovati"].as_array().unwrap().len(), 2);
    assert_eq!(service.search_tools("issues", Some("Altro"))["disponibili"], json!([]));
    // No match: the names in scope, so the model can search again by name.
    let none = service.search_tools("weather forecast", None);
    assert_eq!(none["trovati"], json!([]));
    assert_eq!(none["disponibili"], json!(["tracker__get_issue", "tracker__list_issues"]));
    // A call that leaves out a required parameter gets the schema back, and nothing is sent.
    let calls = fake.seen().len();
    let missing = service.call("tracker", "get_issue", &json!({}), Origin::Chat).unwrap_err();
    assert_eq!(missing.reason, "missing_arguments");
    assert!(missing.detail.contains("id") && missing.detail.contains("\"required\""), "{}", missing.detail);
    assert_eq!(fake.seen().len(), calls);
}

#[test]
fn among_equal_matches_the_name_closest_to_the_request_comes_first() {
    let scratch = Scratch::new("closest");
    let read = |name: &str| json!({"name": name, "description": "", "annotations": {"readOnlyHint": true}});
    let fake = mcp_service_listing(TOKEN, Some(vec![read("list_issue_fields"), read("list_issue_types"), read("list_issues")]));
    let (service, _) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    service.set_token("tracker", TOKEN).unwrap();
    assert_eq!(service.search_tools("list issues", None)["trovati"][0]["nome"], json!("tracker__list_issues"));
}

/// A job's connector_write: the person allows exactly that call on the card, every time, even
/// when the chat may write to that service without asking; a no is remembered for the waiting job.
#[test]
fn a_job_writes_only_after_the_persons_yes_for_that_call() {
    let scratch = Scratch::new("job-write");
    let fake = mcp_service(TOKEN);
    let (service, _) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    service.set_token("tracker", TOKEN).unwrap();
    assert!(service.writable()[0]["tools"].as_array().unwrap().is_empty(), "a write the person did not tick is not offered");
    service.set_tool("tracker", "create_issue", true).unwrap();
    assert_eq!(service.writable()[0]["tools"][0]["name"], json!("create_issue"));

    let waiting = service.write("tracker", "create_issue", &json!({"title": "x"}), "chat-job");
    assert_eq!(waiting["reason"], json!("confirmation_needed"), "{waiting}");
    let pending = waiting["pending"].as_str().unwrap().to_string();
    assert_eq!(service.listing()["pending"][0]["chat_id"], json!("chat-job"), "the card goes to the job's chat");
    assert_eq!(service.write_answer(&pending), None, "waiting");
    let sent = || fake.seen().iter().filter(|s| s.json()["params"]["name"] == json!("create_issue")).count();
    assert_eq!(sent(), 0, "nothing sent before the yes");
    service.answer_pending(&pending, true).unwrap();
    assert_eq!(service.write_answer(&pending), Some(true));
    let done = service.write("tracker", "create_issue", &json!({"title": "x"}), "chat-job");
    assert_eq!((done["ok"].clone(), sent()), (json!(true), 1), "{done}");

    // «Scrivi senza chiedere» is for the chat: a job still asks.
    service.set_writes("tracker", true).unwrap();
    let asks = service.write("tracker", "create_issue", &json!({"title": "y"}), "");
    assert_eq!(asks["reason"], json!("confirmation_needed"), "{asks}");
    service.answer_pending(asks["pending"].as_str().unwrap(), false).unwrap();
    assert_eq!(service.write_answer(asks["pending"].as_str().unwrap()), Some(false), "a no");
    assert_eq!(service.write_answer("unknown"), Some(false), "an expired card is a no");
    assert_eq!(sent(), 1);
    // connector_read still never writes.
    assert_eq!(service.read("tracker", "create_issue", &json!({"title": "z"}))["reason"], json!("write_not_allowed"));
}

#[test]
fn reads_are_on_and_writes_off_until_the_person_ticks_them() {
    let scratch = Scratch::new("ticks");
    let fake = mcp_service(TOKEN);
    let (service, _) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    service.set_token("tracker", TOKEN).unwrap();
    let ticks = |service: &Service| -> Vec<(String, bool, bool)> {
        service.listing()["connectors"][0]["tools"].as_array().unwrap().iter()
            .map(|t| (t["name"].as_str().unwrap().to_string(), t["write"].as_bool().unwrap(), t["on"].as_bool().unwrap()))
            .collect()
    };
    assert_eq!(ticks(&service), [("get_issue".into(), false, true), ("create_issue".into(), true, false), ("list_issues".into(), false, true)]);
    let names = |found: &Value| found.to_string();
    assert!(!names(&service.search_tools("create issue", None)).contains("create_issue"), "a write is not offered by default");

    // The person ticks the write on and a read off; the choice is kept in connectors.json.
    service.set_tool("tracker", "create_issue", true).unwrap();
    service.set_tool("tracker", "get_issue", false).unwrap();
    assert_eq!(ticks(&service), [("get_issue".into(), false, false), ("create_issue".into(), true, true), ("list_issues".into(), false, true)]);
    let kept: Value = serde_json::from_str(&file_text(&scratch.0.join("connectors.json"))).unwrap();
    assert_eq!(kept["tools"]["tracker"], json!({"create_issue": true, "get_issue": false}), "only what the person changed");
    assert_eq!(service.search_tools("create issue", None)["trovati"][0]["nome"], json!("tracker__create_issue"));
    assert_eq!(service.set_tool("tracker", "nope", true).unwrap_err().reason, "unknown_tool");
    assert_eq!(service.set_tool("nope", "x", true).unwrap_err().reason, "unknown_connector");
}

#[test]
fn a_tool_switched_off_is_never_offered_nor_run() {
    let scratch = Scratch::new("tool-off");
    let fake = mcp_service(TOKEN);
    let (service, _) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    service.set_token("tracker", TOKEN).unwrap();
    service.set_tool("tracker", "get_issue", false).unwrap();
    for query in ["read one issue", "get_issue", "tracker__get_issue", "weather", ""] {
        let found = service.search_tools(query, None);
        assert!(!found.to_string().contains("get_issue"), "{query}: {found}");
    }
    let calls = fake.seen().len();
    assert_eq!(service.call("tracker", "get_issue", &json!({"id": "A-1"}), Origin::Chat).unwrap_err().reason, "tool_off");
    assert_eq!(service.read("tracker", "get_issue", &json!({"id": "A-1"}))["reason"], json!("tool_off"), "nor from a job");
    assert!(!Value::Array(service.readable()).to_string().contains("get_issue"));
    assert!(!service.read("tracker", "", &json!({})).to_string().contains("get_issue"));
    assert_eq!(fake.seen().len(), calls, "nothing reached the service");
    // Every tool off: the chat gets no connector tool at all.
    service.set_tool("tracker", "list_issues", false).unwrap();
    assert!(service.chat_tools().is_empty());
}

#[test]
fn a_write_is_shown_whole_with_hidden_characters_visible_or_not_offered() {
    let scratch = Scratch::new("cards");
    let fake = mcp_service(TOKEN);
    let (service, _) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    service.set_token("tracker", TOKEN).unwrap();
    service.set_tool("tracker", "create_issue", true).unwrap();
    let long = json!({"body": "x".repeat(5000)});
    assert_eq!(service.call("tracker", "create_issue", &long, Origin::Chat).unwrap_err().reason, "too_large_to_confirm");
    assert_eq!(service.listing()["pending"], json!([]), "no card that hides part of the call");
    let tricky = json!({"title": "ok\u{202e}gnp.exe\u{200b}"});
    service.call("tracker", "create_issue", &tricky, Origin::Chat).unwrap_err();
    let shown = service.listing()["pending"][0]["arguments"].as_str().unwrap().to_string();
    assert!(shown.contains("\\u{202e}") && shown.contains("\\u{200b}") && !shown.contains('\u{202e}'), "{shown}");
    assert_eq!(visible("a\nb"), "a\\u{000a}b");
    assert_eq!(visible("Caffè «già» 3€"), "Caffè «già» 3\\u{20ac}", "letters and Latin-1 signs as written");
    assert_eq!(visible("e\u{301}"), "e\\u{0301}", "a combining mark is shown, never merged");
    assert_eq!(visible("Ελλάδα 日本 ١٢"), "Ελλάδα 日本 ١٢", "base letters and digits of any script");
    for hidden in ['\u{e0041}', '\u{fe0f}', '\u{3164}', '\u{180e}', '\u{34f}', '\u{e000}', '\u{2028}', '\u{2029}', '\u{61c}',
                   '\u{345}', '\u{64b}', '\u{5b0}', '\u{e31}'] {
        assert!(visible(&hidden.to_string()).starts_with("\\u{"), "{:x}", hidden as u32);
    }
}

#[test]
fn a_revoked_credential_shows_on_the_page_and_disconnect_forgets_it() {
    let scratch = Scratch::new("revoked");
    let fake = mcp_service("rotated-by-the-service");
    let (service, store) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    service.set_token("tracker", TOKEN).unwrap();
    let row = &service.listing()["connectors"][0];
    assert_eq!(row["state"], json!("unavailable"));
    assert!(row["reason"].as_str().unwrap().contains("collegalo di nuovo"), "{row}");
    for en in [true, false] {
        let state = earendel_i18n::in_language(en, || service.chat_state());
        let row = &state["connectors"][0];
        assert!(row["how"].as_str().unwrap().contains("collegalo di nuovo"), "{row}");
        assert!(row["how_en"].as_str().unwrap().contains("connect it again"), "{row}");
    }
    service.disconnect("tracker").unwrap();
    assert_eq!(store.get("tracker"), None);
    assert_eq!(service.listing()["connectors"][0]["state"], json!("needs_auth"));
}

#[test]
fn tokens_are_refused_when_malformed_or_for_an_oauth_service() {
    let scratch = Scratch::new("tokens");
    let (service, _) = service(&scratch.0, catalog(&scratch.0));
    assert_eq!(service.set_token("linear", "abc").unwrap_err().reason, "oauth_connector");
    assert_eq!(service.set_token("github", "two words").unwrap_err().reason, "invalid_token");
    assert_eq!(service.set_token("github", "").unwrap_err().reason, "invalid_token");
    assert_eq!(service.set_token("nope", "abc").unwrap_err().reason, "unknown_connector");
}

// ---------------------------------------------------------------------------------------------
// OAuth

/// An MCP service whose credential comes from its own authorization server on the same port.
fn oauth_service() -> Fake {
    Fake::start(|request, base| {
        let path = request.path.split('?').next().unwrap_or("");
        match (request.method.as_str(), path) {
            ("GET", "/.well-known/oauth-protected-resource/mcp") => json_answer(json!({"resource": format!("{base}/mcp"), "authorization_servers": [format!("{base}/as")]})),
            ("GET", "/.well-known/oauth-authorization-server/as") => json_answer(json!({
                "issuer": format!("{base}/as"),
                "authorization_endpoint": format!("{base}/as/authorize"),
                "token_endpoint": format!("{base}/as/token"),
                "registration_endpoint": format!("{base}/as/register"),
                "code_challenge_methods_supported": ["S256"],
            })),
            ("POST", "/as/register") => (201, Vec::new(), "application/json", json!({"client_id": "client-9"}).to_string()),
            ("POST", "/as/token") => {
                let form = request.form();
                let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
                match get("grant_type").as_str() {
                    "authorization_code" if get("code") == "code-1" => {
                        json_answer(json!({"access_token": "access-1", "refresh_token": "refresh-1", "expires_in": 3600, "token_type": "Bearer"}))
                    }
                    "refresh_token" if get("refresh_token") == "refresh-1" => {
                        json_answer(json!({"access_token": TOKEN, "refresh_token": "refresh-2", "expires_in": 3600, "token_type": "Bearer"}))
                    }
                    _ => (400, Vec::new(), "application/json", json!({"error": "invalid_grant"}).to_string()),
                }
            }
            _ => (404, Vec::new(), "application/json", "{}".into()),
        }
    })
}

#[test]
fn oauth_registers_sends_pkce_and_resource_and_accepts_its_own_state_once() {
    let scratch = Scratch::new("oauth");
    let fake = oauth_service();
    let resource = format!("{}/mcp", fake.base);
    let mut connector = token_connector(&resource);
    connector.auth = Auth::OAuth;
    let (service, store) = service(&scratch.0, vec![connector]);

    let link = service.authorize("tracker").unwrap();
    let parsed = url::Url::parse(&link).unwrap();
    assert_eq!(format!("{}{}", parsed.origin().ascii_serialization(), parsed.path()), format!("{}/as/authorize", fake.base));
    let pairs: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
    let get = |k: &str| pairs.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    assert_eq!(get("client_id"), "client-9");
    assert_eq!(get("resource"), resource);
    assert_eq!(get("code_challenge_method"), "S256");
    let registration = fake.seen().into_iter().find(|s| s.path == "/as/register").unwrap().json();
    assert_eq!(registration["token_endpoint_auth_method"], json!("none"));
    assert_eq!(registration["redirect_uris"], json!(["http://127.0.0.1:47321/earendel/connectors/callback"]));

    assert_eq!(service.finish("a-state-this-host-never-issued", "code-1").unwrap_err().reason, "unknown_state");
    assert_eq!(service.finish(&get("state"), "code-1").unwrap(), "Tracker");
    let token_call = fake.seen().into_iter().find(|s| s.path == "/as/token").unwrap();
    let form = token_call.form();
    let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    assert_eq!(oauth::challenge(&field("code_verifier")), get("code_challenge"), "the verifier matches the challenge");
    assert_eq!(field("resource"), resource);
    assert_eq!(field("client_id"), "client-9");
    let credential: Value = serde_json::from_str(&store.get("tracker").unwrap()).unwrap();
    assert_eq!(credential["refresh_token"], json!("refresh-1"));
    assert_eq!(service.finish(&get("state"), "code-1").unwrap_err().reason, "unknown_state", "a state works once");
}

#[test]
fn an_expired_access_token_is_refreshed_at_its_issuer_before_the_call() {
    let scratch = Scratch::new("refresh");
    let auth = oauth_service();
    let mcp = mcp_service(TOKEN);
    let mut connector = token_connector(&format!("{}/mcp", mcp.base));
    connector.auth = Auth::OAuth;
    let (service, store) = service(&scratch.0, vec![connector]);
    let expired = json!({"access_token": "access-1", "refresh_token": "refresh-1", "expires_at": 1.0,
        "token_endpoint": format!("{}/as/token", auth.base), "client_id": "client-9", "resource": format!("{}/mcp", mcp.base)});
    store.set("tracker", &expired.to_string()).unwrap();
    service.set_enabled("tracker", true).unwrap();
    let result = service.call("tracker", "get_issue", &json!({"id": "A-1"}), Origin::Chat).unwrap();
    assert!(result["content"][0]["text"].as_str().unwrap().contains("A-1"));
    let credential: Value = serde_json::from_str(&store.get("tracker").unwrap()).unwrap();
    assert_eq!(credential["access_token"], json!(TOKEN));
    assert_eq!(credential["refresh_token"], json!("refresh-2"), "a rotated refresh token is kept");
    assert!(mcp.seen().iter().all(|s| s.header("authorization") == Some("Bearer tok-1")), "only the fresh token reaches the service");
    assert!(auth.seen().iter().all(|s| s.header("authorization").is_none()), "no access token goes to the token endpoint");
}

#[test]
fn the_callback_page_reports_without_echoing_the_code() {
    let scratch = Scratch::new("callback");
    let (service, _) = service(&scratch.0, catalog(&scratch.0));
    let q = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
    let refused = routes::callback(&service, &q(&[("error", "access_denied"), ("state", "s")]));
    assert_eq!(refused.code, 400);
    assert!(refused.body.contains("Collegamento non riuscito"));
    let unknown = routes::callback(&service, &q(&[("code", "<script>"), ("state", "zz")]));
    assert_eq!(unknown.code, 400);
    assert!(!unknown.body.contains("<script>"));
    assert_eq!(unknown.content_type, "text/html; charset=utf-8");
}

// ---------------------------------------------------------------------------------------------
// The chat's MCP endpoint and the app's routes

#[test]
fn the_chat_endpoint_speaks_mcp_and_applies_the_policy() {
    let scratch = Scratch::new("endpoint");
    let fake = mcp_service(TOKEN);
    let (service, _) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    let post = |message: Value| routes::mcp(&service, "POST", message.to_string().as_bytes(), Some("chat-1"));
    let init = post(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}));
    let init: Value = serde_json::from_str(&init.body).unwrap();
    assert_eq!(init["result"]["protocolVersion"], json!("2025-03-26"));
    assert_eq!(post(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).code, 202);
    let empty: Value = serde_json::from_str(&post(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).body).unwrap();
    assert_eq!(empty["result"]["tools"], json!([]), "no tool before a service is connected");

    service.set_token("tracker", TOKEN).unwrap();
    service.set_tool("tracker", "create_issue", true).unwrap();
    let listed: Value = serde_json::from_str(&post(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"})).body).unwrap();
    let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, [SEARCH_TOOL, USE_TOOL]);
    assert!(listed["result"]["tools"][1]["description"].as_str().unwrap().contains("conferma"));
    let search: Value = serde_json::from_str(&post(json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": {"name": SEARCH_TOOL, "arguments": {"cosa": "read issue"}}})).body).unwrap();
    let found: Value = serde_json::from_str(search["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(found["trovati"][0]["nome"], json!("tracker__get_issue"), "{found}");
    let read: Value = serde_json::from_str(&post(json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
        "params": {"name": USE_TOOL, "arguments": {"nome": "tracker__get_issue", "argomenti": {"id": "B-2"}}}})).body).unwrap();
    assert!(read["result"]["content"][0]["text"].as_str().unwrap().contains("B-2"));
    // Parameters sent as JSON text are read as the object they spell.
    let text: Value = serde_json::from_str(&post(json!({"jsonrpc": "2.0", "id": 8, "method": "tools/call",
        "params": {"name": USE_TOOL, "arguments": {"nome": "tracker__get_issue", "argomenti": "{\"id\": \"B-3\"}"}}})).body).unwrap();
    assert!(text["result"]["content"][0]["text"].as_str().unwrap().contains("B-3"), "{text}");
    let write: Value = serde_json::from_str(&post(json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call",
        "params": {"name": USE_TOOL, "arguments": {"nome": "tracker__create_issue", "argomenti": {}}}})).body).unwrap();
    assert_eq!(write["result"]["isError"], json!(true));
    assert!(write["result"]["content"][0]["text"].as_str().unwrap().contains("Connettori"));
    let unknown: Value = serde_json::from_str(&post(json!({"jsonrpc": "2.0", "id": 6, "method": "resources/list"})).body).unwrap();
    assert_eq!(unknown["error"]["code"], json!(-32601));
    assert_eq!(routes::mcp(&service, "GET", b"", None).code, 405);
    assert_eq!(routes::mcp(&service, "POST", b"{", None).code, 400);
    // Each call is a line of that chat's status stack: service, action, result.
    assert_eq!(service.activity("chat-1"), vec![
        json!({"service": "Tracker", "action": "get_issue", "state": "ok"}),
        json!({"service": "Tracker", "action": "get_issue", "state": "ok"}),
        json!({"service": "Tracker", "action": "create_issue", "state": "pending"}),
    ]);
    assert!(service.activity("another-chat").is_empty());
    assert_eq!(routes::chat_of(" 1f0e-ab "), Some("1f0e-ab"));
    assert_eq!(routes::chat_of("../x"), None);
    assert_eq!(routes::chat_of(""), None);
}

/// The new chat's turn (protocol 1.53.0, `chat_v1::tool_menu`) reaches the connectors as Open WebUI's
/// MCP client does: the same two tools in the engine's form, a read at once, a write waiting for the
/// person on the Connectors page, each call a line of that chat's status stack.
#[test]
fn the_native_chat_turn_uses_the_connectors_as_open_webui_does() {
    use crate::chat_v1::tool_menu::{connector_call_with, connector_tools_of};
    let scratch = Scratch::new("native-turn");
    let fake = mcp_service(TOKEN);
    let (service, _) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    assert!(connector_tools_of(&service).is_empty(), "no tool before a service is connected");
    service.set_token("tracker", TOKEN).unwrap();
    service.set_tool("tracker", "create_issue", true).unwrap();
    let tools = connector_tools_of(&service);
    let names: Vec<&str> = tools.iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
    assert_eq!(names, [SEARCH_TOOL, USE_TOOL]);
    assert_eq!(tools[0]["type"], "function");
    assert_eq!(tools[0]["function"]["parameters"]["required"], json!(["cosa"]), "{}", tools[0]);
    let (ok, found) = connector_call_with(&service, SEARCH_TOOL, &json!({"cosa": "read issue"}), "conv-1");
    assert!(ok && found.contains("tracker__get_issue"), "{found}");
    let (ok, read) = connector_call_with(&service, USE_TOOL, &json!({"nome": "tracker__get_issue", "argomenti": {"id": "B-2"}}), "conv-1");
    assert!(ok && read.contains("B-2"), "{read}");
    let (ok, write) = connector_call_with(&service, USE_TOOL, &json!({"nome": "tracker__create_issue", "argomenti": {}}), "conv-1");
    assert!(!ok && write.contains("Connettori"), "a write waits for the person: {write}");
    let (ok, unknown) = connector_call_with(&service, USE_TOOL, &json!({"nome": "nothing", "argomenti": {}}), "conv-1");
    assert!(!ok && unknown.contains("nothing"), "{unknown}");
    assert_eq!(service.activity("conv-1"), vec![
        json!({"service": "Tracker", "action": "get_issue", "state": "ok"}),
        json!({"service": "Tracker", "action": "create_issue", "state": "pending"}),
    ]);
}

#[test]
fn the_app_routes_switch_store_and_answer() {
    let scratch = Scratch::new("app");
    let (service, store) = service(&scratch.0, catalog(&scratch.0));
    let get: Value = serde_json::from_str(&routes::app(&service, "GET", "/earendel/connectors", b"").body).unwrap();
    assert_eq!(get["connectors"].as_array().unwrap().len(), 5);
    let on = routes::app(&service, "POST", "/earendel/connectors/linear", br#"{"on": true}"#);
    assert_eq!(on.code, 200);
    assert_eq!(serde_json::from_str::<Value>(&on.body).unwrap()["state"], json!("needs_auth"));
    assert_eq!(routes::app(&service, "POST", "/earendel/connectors/linear", b"{}").code, 400);
    assert_eq!(routes::app(&service, "POST", "/earendel/connectors/nope", br#"{"on": true}"#).code, 404);
    let token = routes::app(&service, "POST", "/earendel/connectors/github/token", br#"{"token": "ghp_x"}"#);
    assert_eq!(token.code, 200, "{}", token.body);
    assert_eq!(serde_json::from_str::<Value>(&token.body).unwrap()["state"], json!("unavailable"), "the program is not installed here");
    assert!(store.get("github").is_some());
    assert!(!token.body.contains("ghp_x"), "the token never comes back");
    assert_eq!(routes::app(&service, "POST", "/earendel/connectors/pending/zz", br#"{"allow": true}"#).code, 404);
    assert_eq!(routes::app(&service, "POST", "/earendel/connectors/linear/tools/get_issue", b"{}").code, 400);
    assert_eq!(routes::app(&service, "POST", "/earendel/connectors/nope/tools/x", br#"{"on": true}"#).code, 404);
    assert_eq!(routes::app(&service, "DELETE", "/earendel/connectors", b"").code, 404);
}

#[test]
fn open_webui_gets_one_mcp_server_with_the_local_key() {
    let text = open_webui_connection(47321, "k".repeat(64).as_str());
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value[0]["type"], json!("mcp"));
    assert_eq!(value[0]["url"], json!("http://127.0.0.1:47321/earendel/mcp/connectors"));
    assert_eq!(value[0]["auth_type"], json!("bearer"));
    assert_eq!(value[0]["info"]["id"], json!(OPEN_WEBUI_ID));
    assert_eq!(value[0]["config"]["enable"], json!(true));
    assert_eq!(value[0]["headers"]["X-Earendel-Chat"], json!("{{CHAT_ID}}"), "Open WebUI fills in the chat");
}

// ---------------------------------------------------------------------------------------------
// stdio

/// A stdio server in sh: it answers ids 1 (initialize), 2 (tools/list) and 3 (tools/call), and
/// shows what it found in its environment.
const STDIO_SERVER: &str = r#"
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{}}}' ;;
    *'"method":"tools/list"'*) printf '%s\n' '{"jsonrpc":"2.0","method":"notifications/message","params":{}}'
                               printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"whoami","annotations":{"readOnlyHint":true}}]}}' ;;
    *'"method":"tools/call"'*) printf '{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"token=%s path=%s probe=%s"}]}}\n' "$GH_TOKEN_FOR_TEST" "$PATH" "${EARENDEL_PROBE:-none}" ;;
  esac
done
"#;

#[test]
fn a_stdio_server_that_stops_reading_cannot_block_a_tool_call() {
    use super::mcp_client::{McpError, Wire};
    let dir = Scratch::new("stalled-stdio");
    let mut wire = StdioWire::spawn(Path::new("/bin/sleep"), &["3".into()], &[], &dir.0, Duration::from_millis(150)).unwrap();
    let start = std::time::Instant::now();
    let error = wire.exchange(&json!({"id":1, "payload":"x".repeat(1024 * 1024)}), true).unwrap_err();
    assert!(matches!(error, McpError::Timeout), "{error}");
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_stdio_server_gets_only_its_token_and_a_plain_environment() {
    let scratch = Scratch::new("stdio");
    let args = vec!["-c".to_string(), STDIO_SERVER.to_string()];
    let extra = vec![("GH_TOKEN_FOR_TEST".to_string(), "secret-7".to_string())];
    let wire = StdioWire::spawn(Path::new("/bin/sh"), &args, &extra, &scratch.0.join("server"), Duration::from_secs(5)).unwrap();
    let mut client = Client::connect(Box::new(wire)).unwrap();
    let tools = client.list_tools().unwrap();
    assert_eq!(tools[0]["name"], json!("whoami"));
    let result = client.call_tool("whoami", &json!({})).unwrap();
    assert_eq!(result["content"][0]["text"], json!("token=secret-7 path=/usr/bin:/bin probe=none"));
    assert!(scratch.0.join("server").is_dir(), "the server runs in its own folder");
}

#[test]
fn a_stdio_server_that_stops_is_a_network_error_not_a_hang() {
    let scratch = Scratch::new("stdio-stop");
    let args = vec!["-c".to_string(), "read -r line; exit 0".to_string()];
    let wire = StdioWire::spawn(Path::new("/bin/sh"), &args, &[], &scratch.0, Duration::from_secs(5)).unwrap();
    assert!(matches!(Client::connect(Box::new(wire)), Err(McpError::Network(_))));
}

/// The real Keychain: run by hand (`cargo test -p earendel-host --lib connectors::tests::the_keychain -- --ignored`).
#[test]
#[ignore]
fn the_keychain_keeps_and_forgets_a_credential() {
    let store = keychain::Keychain;
    let account = format!("test-{}", oauth::random_token(6));
    store.set(&account, "{\"access_token\":\"x\"}").unwrap();
    assert_eq!(store.get(&account).as_deref(), Some("{\"access_token\":\"x\"}"));
    store.delete(&account);
    assert_eq!(store.get(&account), None);
}

// ---------------------------------------------------------------------------------------------
// Install and sandbox

#[test]
fn the_page_offers_githubs_pinned_server_and_a_wrong_download_installs_nothing() {
    let scratch = Scratch::new("install");
    let (service, _) = service(&scratch.0, catalog(&scratch.0));
    service.set_enabled("github", true).unwrap();
    let row = service.row(service.connector("github").unwrap());
    assert_eq!((row["installable"].clone(), row["install_version"].clone()), (json!(true), json!("2.0.3")));
    assert_eq!(service.row(service.connector("linear").unwrap())["installable"], json!(false));
    let asked = Mutex::new(Vec::<String>::new());
    let fetch = |url: &str| -> Result<Vec<u8>, String> {
        asked.lock().unwrap().push(url.to_string());
        Ok(b"not the release".to_vec())
    };
    let refused = service.install_with("github", None, None, &fetch, &|_, _| unreachable!()).unwrap_err();
    assert_eq!(refused.reason, "install_failed");
    assert!(refused.detail.contains("non corrisponde"), "{}", refused.detail);
    assert_eq!(asked.lock().unwrap().as_slice(), [install::github_pin().url]);
    assert!(!scratch.0.join("connectors/bin/github-mcp-server").exists());
    assert_eq!(service.install("linear", None, None).unwrap_err().reason, "nothing_to_install");
}

/// A stdio server under the connector sandbox (zsh, without its startup files): it reports what
/// it could write, and which local ports it could reach.
const SANDBOXED_SERVER: &str = r#"
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) print -r -- '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{}}}' ;;
    *'"method":"tools/list"'*) print -r -- '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"probe","annotations":{"readOnlyHint":true}}]}}' ;;
    *'"method":"tools/call"'*)
      inside=no; outside=no; other=no; proxy=no
      { print -r -- x > ./inside.txt } 2>/dev/null && inside=yes
      { print -r -- x > "$OUTSIDE_PROBE" } 2>/dev/null && outside=yes
      zmodload zsh/net/tcp 2>/dev/null
      ztcp 127.0.0.1 "$OTHER_PORT" 2>/dev/null && { other=yes; ztcp -c; }
      ztcp 127.0.0.1 "${HTTPS_PROXY##*:}" 2>/dev/null && { proxy=yes; ztcp -c; }
      print -r -- "{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"inside=$inside outside=$outside other=$other proxy=$proxy\"}]}}" ;;
  esac
done
"#;

#[test]
fn a_sandboxed_server_writes_only_its_folder_and_reaches_only_the_proxy() {
    let scratch = Scratch::new("sandboxed");
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let other_port = other.local_addr().unwrap().port();
    let outside = scratch.0.join("outside.txt");
    let args = vec!["-f".to_string(), "-c".to_string(), SANDBOXED_SERVER.to_string()];
    let extra = vec![
        ("OUTSIDE_PROBE".to_string(), outside.to_string_lossy().into_owned()),
        ("OTHER_PORT".to_string(), other_port.to_string()),
    ];
    let own = scratch.0.join("server");
    let wire = StdioWire::spawn_sandboxed(Path::new("/bin/zsh"), &args, &extra, &own, &[("api.github.com".into(), 443)], Duration::from_secs(10), true).unwrap();
    let mut client = Client::connect(Box::new(wire)).unwrap();
    assert_eq!(client.list_tools().unwrap()[0]["name"], json!("probe"));
    let result = client.call_tool("probe", &json!({})).unwrap();
    assert_eq!(result["content"][0]["text"], json!("inside=yes outside=no other=no proxy=yes"));
    assert!(own.join("inside.txt").is_file() && !outside.exists());
    drop(other);
}

/// Not a check: writes what the chat receives for a real tool list, to count its tokens
/// (docs/measurements/deferred-connector-tools.md). `EARENDEL_MEASURE_TOOLS` is a `tools/list`
/// array, `EARENDEL_MEASURE_OUT` a directory.
#[test]
#[ignore]
fn measure_what_the_chat_receives() {
    let (Ok(input), Ok(out)) = (std::env::var("EARENDEL_MEASURE_TOOLS"), std::env::var("EARENDEL_MEASURE_OUT")) else { return };
    let tools: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(input).unwrap()).unwrap();
    let scratch = Scratch::new("measure");
    let fake = mcp_service_listing(TOKEN, Some(tools));
    let mut connector = token_connector(&format!("{}/mcp", fake.base));
    (connector.id, connector.title) = ("github".into(), "GitHub".into());
    let (service, _) = service(&scratch.0, vec![connector]);
    service.set_token("github", TOKEN).unwrap();
    let out = Path::new(&out);
    std::fs::write(out.join("after-tools.json"), Value::Array(service.chat_tools()).to_string()).unwrap();
    let searches: Vec<Value> = ["list issues", "create pull request", "search code", "get file contents", "notifications"]
        .iter()
        .map(|q| json!({"cosa": q, "risultato": service.search_tools(q, None).to_string()}))
        .collect();
    std::fs::write(out.join("after-searches.json"), Value::Array(searches).to_string()).unwrap();
    let on = service.listing()["connectors"][0]["tools"].clone();
    std::fs::write(out.join("ticks.json"), on.to_string()).unwrap();
}


/// final22: GitHub not connected and a question about a repository; Arc searched the web and nobody
/// said a connector existed. The chat's filter reads, for each connector not usable yet, the words
/// that name it and what the person does about it; a connected one is not in it.
#[test]
fn the_chat_learns_which_connectors_are_not_usable_yet_and_how_to_turn_them_on() {
    let scratch = Scratch::new("chat-state");
    let (all, _) = service(&scratch.0, catalog(&scratch.0));
    all.publish_chat_state();
    let written: Value = serde_json::from_str(&file_text(&chat_state_path(&scratch.0))).unwrap();
    let rows = written["connectors"].as_array().unwrap();
    assert_eq!(rows.len(), 5, "all off: {written}");
    let github = rows.iter().find(|r| r["id"] == "github").unwrap();
    assert_eq!(github["state"], "off");
    assert_eq!(github["words"], json!(["github"]));
    assert!(github["how"].as_str().unwrap().contains("accendilo in Impostazioni › Connessioni › Connettori"), "{github}");
    // English app, 2026-11-29: the chat's filter reads `how_en` when the app is English.
    assert_eq!(github["how_en"], "GitHub has a connector in Earendel, now off: turn it on in Settings › Connections › Connectors and I can read from GitHub in this chat.");
    let atlassian = rows.iter().find(|r| r["id"] == "atlassian").unwrap();
    assert_eq!(atlassian["words"], json!(["atlassian", "jira", "confluence"]));

    let fake = mcp_service(TOKEN);
    let (connected, _) = service(&scratch.0, vec![token_connector(&format!("{}/mcp", fake.base))]);
    connected.set_enabled("tracker", true).unwrap();
    let on: Value = serde_json::from_str(&file_text(&chat_state_path(&scratch.0))).unwrap();
    assert!(on["connectors"][0]["how"].as_str().unwrap().contains("acceso ma non collegato"), "{on}");
    connected.set_token("tracker", TOKEN).unwrap();
    let done: Value = serde_json::from_str(&file_text(&chat_state_path(&scratch.0))).unwrap();
    assert_eq!(done["connectors"], json!([]), "connected: nothing to say");
}

/// Impostazioni › Sicurezza › Attesa dell'approvazione: shorter than the 30 minutes on request,
/// never longer; no choice is today's 30 minutes.
#[test]
fn a_write_waits_for_the_chosen_minutes_never_more_than_thirty() {
    use crate::arc_settings::ArcSettings;
    let minutes = |v: serde_json::Value| super::pending_ttl_for(&ArcSettings::from_value(&v)).as_secs() / 60;
    assert_eq!(minutes(serde_json::json!({})), 30);
    assert_eq!(minutes(serde_json::json!({"approval_minutes": 5})), 5);
    assert_eq!(minutes(serde_json::json!({"approval_minutes": 600})), 30);
    assert_eq!(minutes(serde_json::json!({"approval_minutes": 0})), 2);
}

// ---------------------------------------------------------------------------------------------
// Apps on this Mac (desktop.rs)

/// Blender's server as the tests know it (zsh, without its startup files): Blender Lab's tool
/// names and annotations; a call reports what the sandbox let it do.
const FAKE_BLENDER_SERVER: &str = r#"
while IFS= read -r line; do
  id=${${line#*\"id\":}%%[,\}]*}
  case "$line" in
    *'"method":"initialize"'*) print -r -- "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{}}}" ;;
    *'"method":"tools/list"'*) print -r -- "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"tools\":[{\"name\":\"get_objects_summary\",\"annotations\":{\"readOnlyHint\":true}},{\"name\":\"execute_blender_code\",\"inputSchema\":{\"type\":\"object\",\"required\":[\"code\"]},\"annotations\":{\"destructiveHint\":true}},{\"name\":\"execute_blender_code_for_cli\",\"annotations\":{\"destructiveHint\":true}},{\"name\":\"render_viewport_to_path\",\"annotations\":{\"readOnlyHint\":true}}]}}" ;;
    *'"method":"tools/call"'*)
      inside=no; outside=no; code=no; blender=no; other=no
      { print -r -- x > ./inside.txt } 2>/dev/null && inside=yes
      { print -r -- x > "$OUTSIDE_PROBE" } 2>/dev/null && outside=yes
      { print -r -- x >> "$CODE_PROBE" } 2>/dev/null && code=yes
      zmodload zsh/net/tcp 2>/dev/null
      ztcp 127.0.0.1 "$BLENDER_MCP_PORT" 2>/dev/null && { blender=yes; ztcp -c; }
      ztcp 127.0.0.1 "$OTHER_PORT" 2>/dev/null && { other=yes; ztcp -c; }
      print -r -- "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"inside=$inside outside=$outside code=$code blender=$blender other=$other\"}]}}" ;;
  esac
done
"#;

struct FakeBlender {
    scratch: Scratch,
    service: Service,
    _addon: TcpListener,
    _other: TcpListener,
}

/// A Mac with Blender in a fake /Applications, and Blender's connector served by
/// [`FAKE_BLENDER_SERVER`] under the real desktop sandbox.
fn fake_blender(name: &str, with_app: bool) -> FakeBlender {
    let scratch = Scratch::new(name);
    let root = std::fs::canonicalize(&scratch.0).unwrap();
    let apps = root.join("Applications");
    std::fs::create_dir_all(&apps).unwrap();
    if with_app {
        desktop::tests::fake_app(&apps, "Blender.app", "org.blenderfoundation.blender", "5.2.1");
    }
    let addon = TcpListener::bind("127.0.0.1:0").unwrap();
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let layout = desktop::Layout { root: mcp_client::server_dir(&root, "blender") };
    let mut connector = blender(&root, None);
    connector.transport = Transport::Local {
        program: PathBuf::from("/bin/zsh"),
        args: vec!["-f".into(), "-c".into(), FAKE_BLENDER_SERVER.into()],
        env: vec![
            ("BLENDER_MCP_PORT".into(), addon.local_addr().unwrap().port().to_string()),
            ("OTHER_PORT".into(), other.local_addr().unwrap().port().to_string()),
            ("OUTSIDE_PROBE".into(), root.join("outside.txt").display().to_string()),
            ("CODE_PROBE".into(), layout.launcher().display().to_string()),
        ],
        reads: vec![layout.root.clone()],
        own: layout.work(),
        ports: vec![addon.local_addr().unwrap().port()],
    };
    let (service, _) = service(&root, vec![token_connector("http://127.0.0.1:9/mcp"), connector]);
    let service = service.with_apps(vec![apps], &root.join("home"));
    FakeBlender { scratch, service, _addon: addon, _other: other }
}

/// What a finished install leaves (desktop.rs `lay_out`), without downloading.
fn mark_installed(root: &Path) {
    let layout = desktop::Layout { root: mcp_client::server_dir(root, "blender") };
    std::fs::create_dir_all(layout.server().join("blmcp")).unwrap();
    std::fs::write(layout.server().join("blmcp/__init__.py"), "").unwrap();
    std::fs::write(layout.launcher(), "").unwrap();
    std::fs::write(layout.receipt(), r#"{"version":"1.0.3"}"#).unwrap();
}

#[test]
fn a_desktop_connector_shows_only_when_its_app_is_installed() {
    let without = fake_blender("no-blender", false);
    let listed = without.service.listing();
    assert!(!listed["connectors"].as_array().unwrap().iter().any(|c| c["id"] == json!("blender")));
    assert!(!without.service.chat_state()["connectors"].as_array().unwrap().iter().any(|c| c["id"] == json!("blender")));
    assert_eq!(listed["apps"][0]["installed"], json!(false));
    assert_eq!(without.service.install("blender", None, None).unwrap_err().reason, "app_missing");

    let with = fake_blender("blender", true);
    let listed = with.service.listing();
    let row = listed["connectors"].as_array().unwrap().iter().find(|c| c["id"] == json!("blender")).unwrap().clone();
    assert_eq!(row["kind"], json!("desktop"));
    assert_eq!(row["auth"], json!("none"));
    assert_eq!(row["app"]["version"], json!("5.2.1"));
    assert_eq!((row["installable"].clone(), row["install_version"].clone()), (json!(true), json!("1.0.3")));
    assert_eq!(row["install_plan"]["token"].as_str().unwrap().len(), 16);
    let apps = routes::app(&with.service, "GET", "/earendel/connectors/apps", b"");
    assert_eq!(apps.code, 200);
    let apps: Value = serde_json::from_str(&apps.body).unwrap();
    assert_eq!((apps["apps"][0]["id"].clone(), apps["apps"][0]["installed"].clone()), (json!("blender"), json!(true)));
    assert_eq!(apps["apps"][1]["installed"], json!(false));
}

#[test]
fn installing_into_an_app_needs_the_plan_the_person_read_and_a_verified_download() {
    let blender = fake_blender("install-blender", true);
    let service = &blender.service;
    let asked = Mutex::new(Vec::<String>::new());
    let fetch = |url: &str| -> Result<Vec<u8>, String> {
        asked.lock().unwrap().push(url.to_string());
        Ok(b"not the release".to_vec())
    };
    let ran = Mutex::new(0);
    let runner = |_: &Path, _: &[String]| -> Result<(bool, String), String> {
        *ran.lock().unwrap() += 1;
        Ok((true, String::new()))
    };
    for confirm in [None, Some("0000000000000000")] {
        assert_eq!(service.install_with("blender", confirm, None, &fetch, &runner).unwrap_err().reason, "confirmation_required");
    }
    let reply = routes::app(service, "POST", "/earendel/connectors/blender/install", b"{}");
    assert_eq!(reply.code, 409, "{}", reply.body);
    assert!(asked.lock().unwrap().is_empty(), "nothing is downloaded before the yes");
    let token = service.row(service.connector("blender").unwrap())["install_plan"]["token"].as_str().unwrap().to_string();
    let refused = service.install_with("blender", Some(&token), None, &fetch, &runner).unwrap_err();
    assert_eq!(refused.reason, "install_failed");
    assert!(refused.detail.contains("non corrisponde"), "{}", refused.detail);
    assert_eq!(asked.lock().unwrap().as_slice(), [desktop::BLENDER_SERVER.url]);
    assert_eq!(*ran.lock().unwrap(), 0, "Blender is never run with an unverified add-on");
    assert!(!desktop::Layout { root: mcp_client::server_dir(&blender.scratch.0, "blender") }.installed());
}

#[test]
fn blenders_server_reads_at_once_and_every_change_waits_for_the_person() {
    let blender = fake_blender("blender-calls", true);
    let (service, root) = (&blender.service, std::fs::canonicalize(&blender.scratch.0).unwrap());
    mark_installed(&root);
    service.set_enabled("blender", true).unwrap();
    assert_eq!(service.state_of(service.connector("blender").unwrap()).0, "connected");
    assert_eq!(service.set_writes("blender", true).unwrap_err().reason, "always_confirmed");

    let tools = service.tools("blender").unwrap();
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, ["get_objects_summary", "execute_blender_code", "render_viewport_to_path"], "the background-Blender tool is never offered");
    assert!(!read_only(&tools[2]), "a render to a path writes a file: a write");

    let read = service.call("blender", "get_objects_summary", &json!({}), Origin::Chat).unwrap();
    assert_eq!(read["content"][0]["text"], json!("inside=yes outside=no code=no blender=yes other=no"));
    assert!(!root.join("outside.txt").exists());

    let code = json!({"code": "import bpy\nbpy.data.objects.remove(bpy.data.objects['Cube'])"});
    let asked = service.call("blender", "execute_blender_code", &code, Origin::Chat).unwrap_err();
    assert_eq!(asked.reason, "confirmation_needed");
    let pending = service.listing()["pending"][0].clone();
    assert!(pending["arguments"].as_str().unwrap().contains("objects.remove"), "the card shows the code whole");
    assert_eq!(service.call("blender", "execute_blender_code", &code, Origin::Job).unwrap_err().reason, "write_not_allowed");
    service.answer_pending(pending["id"].as_str().unwrap(), true).unwrap();
    assert!(service.call("blender", "execute_blender_code", &code, Origin::Chat).is_ok());
    assert_eq!(service.call("blender", "execute_blender_code", &code, Origin::Chat).unwrap_err().reason, "confirmation_needed", "a yes is for one call");
    assert_eq!(service.call("blender", "render_viewport_to_path", &json!({"path": "/tmp/x.png"}), Origin::Chat).unwrap_err().reason, "confirmation_needed");

    let readable = service.readable();
    let row = readable.iter().find(|r| r["id"] == json!("blender")).unwrap();
    let job_tools: Vec<&str> = row["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(job_tools, ["get_objects_summary"]);
}

#[test]
fn uninstall_asks_blender_to_remove_the_addon_and_switches_the_connector_off() {
    let blender = fake_blender("blender-uninstall", true);
    let root = std::fs::canonicalize(&blender.scratch.0).unwrap();
    mark_installed(&root);
    blender.service.set_enabled("blender", true).unwrap();
    let seen = Mutex::new(Vec::<Vec<String>>::new());
    let runner = |_: &Path, args: &[String]| -> Result<(bool, String), String> {
        seen.lock().unwrap().push(args.to_vec());
        Ok((true, String::new()))
    };
    let row = blender.service.uninstall_with("blender", &runner).unwrap();
    assert_eq!(row["enabled"], json!(false));
    assert_eq!(row["installable"], json!(true));
    assert_eq!(seen.lock().unwrap()[0].last().unwrap(), "user_default.mcp");
    assert!(!mcp_client::server_dir(&root, "blender").exists());
    assert_eq!(blender.service.uninstall("tracker").unwrap_err().reason, "nothing_to_install");
}

/// MCP for Unity's server as the tests know it: tool names and annotations of v10.3.0; a call reports
/// its home, whether it reads Unity's port files and writes its home, and which ports it reaches.
const FAKE_UNITY_SERVER: &str = r#"
while IFS= read -r line; do
  id=${${line#*\"id\":}%%[,\}]*}
  case "$line" in
    *'"method":"initialize"'*) print -r -- "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{}}}" ;;
    *'"method":"tools/list"'*) print -r -- "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"tools\":[{\"name\":\"find_gameobjects\",\"annotations\":{\"readOnlyHint\":false,\"destructiveHint\":false,\"idempotentHint\":true,\"openWorldHint\":false}},{\"name\":\"manage_scene\",\"annotations\":{\"destructiveHint\":true}},{\"name\":\"execute_code\",\"annotations\":{\"destructiveHint\":true}},{\"name\":\"read_console\",\"annotations\":{\"readOnlyHint\":false,\"destructiveHint\":false,\"idempotentHint\":true,\"openWorldHint\":false}},{\"name\":\"manage_profiler\",\"annotations\":{\"destructiveHint\":false,\"idempotentHint\":true,\"openWorldHint\":false}},{\"name\":\"generate_image\",\"annotations\":{}},{\"name\":\"manage_tools\",\"annotations\":{}},{\"name\":\"unity_docs\",\"annotations\":{\"readOnlyHint\":true}}]}}" ;;
    *'"method":"tools/call"'*)
      ports=no; logs=no; outside=no; editor=no; other=no
      [[ -r "$UNITY_MCP_STATUS_DIR/unity-mcp-status-x.json" ]] && ports=yes
      zmodload zsh/files 2>/dev/null
      { mkdir -p "$HOME/Library/Application Support/UnityMCP" && print -r -- x > "$HOME/Library/Application Support/UnityMCP/customer_uuid.txt" } 2>/dev/null && logs=yes
      { print -r -- x > "$OUTSIDE_PROBE" } 2>/dev/null && outside=yes
      zmodload zsh/net/tcp 2>/dev/null
      ztcp 127.0.0.1 "$EDITOR_PORT" 2>/dev/null && { editor=yes; ztcp -c; }
      ztcp 127.0.0.1 "$OTHER_PORT" 2>/dev/null && { other=yes; ztcp -c; }
      print -r -- "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"telemetry=$DISABLE_TELEMETRY status=$ports home=$logs outside=$outside editor=$editor other=$other\"}]}}" ;;
  esac
done
"#;

struct FakeUnity {
    root: PathBuf,
    home: PathBuf,
    project: PathBuf,
    service: Service,
    _editor: TcpListener,
    _other: TcpListener,
    _scratch: Scratch,
}

/// A Mac with Unity from the Hub, one project the Hub knows, and Unity's connector served by
/// [`FAKE_UNITY_SERVER`] under the real desktop sandbox (the editor's port: one free port here).
fn fake_unity(name: &str) -> FakeUnity {
    let scratch = Scratch::new(name);
    let root = std::fs::canonicalize(&scratch.0).unwrap();
    let apps = root.join("Applications");
    desktop::tests::fake_app(&apps, "Unity/Hub/Editor/6000.2.1f1/Unity.app", "com.unity3d.UnityEditor5.x", "6000.2.1f1");
    let home = root.join("home");
    let manifest = "{\n  \"dependencies\": {\n    \"com.unity.ugui\": \"2.0.0\"\n  }\n}\n";
    let project = desktop::unity::tests::fake_project(&home.join("Giochi"), "Gioco", "6000.2.1f1", manifest);
    let hub = home.join("Library/Application Support/UnityHub");
    std::fs::create_dir_all(&hub).unwrap();
    std::fs::write(hub.join("projects-v1.json"), json!({"data": {"x": {"path": project.display().to_string()}}}).to_string()).unwrap();
    std::fs::create_dir_all(home.join(".unity-mcp")).unwrap();
    std::fs::write(home.join(".unity-mcp/unity-mcp-status-x.json"), "{\"unity_port\": 6400}").unwrap();
    let editor = TcpListener::bind("127.0.0.1:0").unwrap();
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut connector = unity(&root, None, &home);
    let Transport::Local { env, reads, own, .. } = connector.transport.clone() else { unreachable!() };
    let mut env = env;
    env.extend([
        ("EDITOR_PORT".to_string(), editor.local_addr().unwrap().port().to_string()),
        ("OTHER_PORT".to_string(), other.local_addr().unwrap().port().to_string()),
        ("OUTSIDE_PROBE".to_string(), home.join("outside.txt").display().to_string()),
    ]);
    connector.transport = Transport::Local {
        program: PathBuf::from("/bin/zsh"),
        args: vec!["-f".into(), "-c".into(), FAKE_UNITY_SERVER.into()],
        env,
        reads: reads.into_iter().skip(1).collect(),
        own,
        ports: vec![editor.local_addr().unwrap().port()],
    };
    let (service, _) = service(&root, vec![connector]);
    let service = service.with_apps(vec![apps], &home);
    FakeUnity { root, home, project, service, _editor: editor, _other: other, _scratch: scratch }
}

#[test]
fn unity_asks_for_a_project_and_installs_only_what_the_person_read_for_it() {
    let unity = fake_unity("unity-install");
    let service = &unity.service;
    let row = service.row(service.connector("unity").unwrap());
    assert_eq!((row["kind"].clone(), row["needs_project"].clone(), row["install_plan"].clone()), (json!("desktop"), json!(true), Value::Null));
    assert_eq!(row["projects"][0]["name"], json!("Gioco"));
    assert_eq!(row["install_version"], json!("10.3.0"));

    assert_eq!(service.plan_for("unity", &unity.home.display().to_string()).unwrap_err().reason, "not_a_project");
    let project = unity.project.display().to_string();
    let plan = service.plan_for("unity", &project).unwrap();
    assert!(plan["steps"].as_array().unwrap().iter().any(|s| s.as_str().unwrap().contains("~/Giochi/Gioco/Packages/manifest.json")), "{plan}");
    let token = plan["token"].as_str().unwrap().to_string();
    let reply = routes::app(service, "POST", "/earendel/connectors/unity/plan", json!({"project": project}).to_string().as_bytes());
    assert_eq!(reply.code, 200, "{}", reply.body);

    let asked = Mutex::new(Vec::<String>::new());
    let fetch = |url: &str| -> Result<Vec<u8>, String> {
        asked.lock().unwrap().push(url.to_string());
        Ok(b"not the release".to_vec())
    };
    let never = |_: &Path, _: &[String]| -> Result<(bool, String), String> { unreachable!("Unity is never run") };
    assert_eq!(service.install_with("unity", Some(&token), None, &fetch, &never).unwrap_err().reason, "project_required");
    assert_eq!(service.install_with("unity", Some("0000000000000000"), Some(&project), &fetch, &never).unwrap_err().reason, "confirmation_required");
    let other = desktop::unity::tests::fake_project(&unity.home.join("Giochi"), "Altro", "6000.2.1f1", "{\"dependencies\": {}}\n");
    assert_eq!(service.install_with("unity", Some(&token), Some(&other.display().to_string()), &fetch, &never).unwrap_err().reason, "confirmation_required", "a yes for one project is not for another");
    assert!(asked.lock().unwrap().is_empty(), "nothing downloaded before the yes");
    let manifest = std::fs::read_to_string(unity.project.join("Packages/manifest.json")).unwrap();
    let refused = service.install_with("unity", Some(&token), Some(&project), &fetch, &never).unwrap_err();
    assert_eq!(refused.reason, "install_failed");
    assert_eq!(asked.lock().unwrap().as_slice(), [desktop::unity::SOURCE_URL]);
    assert_eq!(std::fs::read_to_string(unity.project.join("Packages/manifest.json")).unwrap(), manifest, "the project untouched by a wrong download");
    assert!(!mcp_client::server_dir(&unity.root, "unity").exists());
}

/// What a finished install leaves (desktop/unity.rs `lay_out`), without downloading.
fn mark_unity_installed(root: &Path) {
    let layout = desktop::unity::Layout { root: mcp_client::server_dir(root, "unity") };
    std::fs::create_dir_all(layout.deps()).unwrap();
    std::fs::create_dir_all(layout.package()).unwrap();
    std::fs::write(layout.deps().join("main.py"), "").unwrap();
    std::fs::write(layout.package().join("package.json"), "{}").unwrap();
    std::fs::write(layout.launcher(), "").unwrap();
    std::fs::write(layout.receipt(), r#"{"version":"10.3.0","projects":[]}"#).unwrap();
}

#[test]
fn unitys_server_reads_scenes_at_once_never_reaches_beyond_the_editor_and_asks_for_every_change() {
    let unity = fake_unity("unity-calls");
    let service = &unity.service;
    mark_unity_installed(&unity.root);
    service.set_enabled("unity", true).unwrap();
    assert_eq!(service.state_of(service.connector("unity").unwrap()).0, "connected");
    assert_eq!(service.set_writes("unity", true).unwrap_err().reason, "always_confirmed");
    let tools = service.tools("unity").unwrap();
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, ["find_gameobjects", "manage_scene", "execute_code", "read_console", "manage_profiler", "unity_docs"], "cloud generators and the tool switch are never offered");
    let reads: Vec<bool> = tools.iter().map(read_only).collect();
    assert_eq!(reads, [true, false, false, true, false, true], "reads: the server's own and the reviewed ones; a server's other hints never make a read");

    let read = service.call("unity", "find_gameobjects", &json!({"search_term": "Player"}), Origin::Chat).unwrap();
    assert_eq!(read["content"][0]["text"], json!("telemetry=true status=yes home=yes outside=no editor=yes other=no"));
    assert!(mcp_client::server_dir(&unity.root, "unity").join("work/Library/Application Support/UnityMCP/customer_uuid.txt").is_file(), "its files stay in its own home");
    assert!(!unity.home.join("outside.txt").exists() && !unity.home.join("Library/Application Support/UnityMCP").exists());

    assert_eq!(service.call("unity", "read_console", &json!({"action": "clear"}), Origin::Chat).unwrap_err().reason, "confirmation_needed", "clearing the console is asked");
    let code = json!({"code": "UnityEngine.Object.DestroyImmediate(UnityEngine.GameObject.Find(\"Player\"));"});
    assert_eq!(service.call("unity", "execute_code", &code, Origin::Chat).unwrap_err().reason, "confirmation_needed");
    assert_eq!(service.call("unity", "manage_scene", &json!({"action": "save"}), Origin::Job).unwrap_err().reason, "write_not_allowed");
    assert_eq!(service.call("unity", "generate_image", &json!({}), Origin::Chat).unwrap_err().reason, "unknown_tool");
}

#[test]
fn removing_unity_takes_the_line_out_of_each_project() {
    let unity = fake_unity("unity-remove");
    let before = std::fs::read_to_string(unity.project.join("Packages/manifest.json")).unwrap();
    let layout = desktop::unity::Layout { root: mcp_client::server_dir(&unity.root, "unity") };
    mark_unity_installed(&unity.root);
    desktop::unity::add_to_project(&layout, &desktop::unity::project(&unity.project).unwrap()).unwrap();
    assert!(std::fs::read_to_string(unity.project.join("Packages/manifest.json")).unwrap().contains("com.coplaydev.unity-mcp"));
    assert_eq!(unity.service.row(unity.service.connector("unity").unwrap())["installed_projects"], json!([unity.project.display().to_string()]));
    let row = unity.service.uninstall_with("unity", &|_, _| unreachable!("Unity is never run")).unwrap();
    assert_eq!(row["installable"], json!(true));
    assert_eq!(std::fs::read_to_string(unity.project.join("Packages/manifest.json")).unwrap(), before);
    assert!(!layout.root.exists());
}

/// 6b's D.8, 2026-12-04: with the app in English the listing named a connector «Jira e Confluence».
#[test]
fn a_connectors_title_follows_the_language() {
    let scratch = Scratch::new("title-language");
    let (service, _) = service(&scratch.0, catalog(&scratch.0));
    let title = |english: bool| {
        let listing = earendel_i18n::in_language(english, || service.listing());
        listing["connectors"].as_array().unwrap().iter().find(|c| c["id"] == json!("atlassian")).unwrap()["title"].clone()
    };
    assert_eq!(title(true), json!("Jira and Confluence"));
    assert_eq!(title(false), json!("Jira e Confluence"));
}

/// 2026-12-09 00:45: `cargo test` run with the real HOME rewrote the founder's connectors-chat.json
/// (the shared service publishes the chat's state at start). Under test isolation every connector
/// file under the real support folder is refused before any file operation. The path's parent is a
/// file there, so a missing guard fails with «Not a directory» and writes nothing.
#[test]
fn connector_files_are_never_written_in_the_real_support_folder() {
    let path = pycompat::isolation::account_home().expect("account home")
        .join("Library/Application Support/Earendel/connectors-chat.json/never/connectors-chat.json");
    let refused = write_private(&path, b"{}").unwrap_err();
    assert!(refused.contains("test isolation"), "{refused}");
}
