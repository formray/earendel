//! Rust tests for chat_agent: the prompt, tools and request bytes pinned to the Python module's
//! (hashes taken from CPython 3.12.14 `json.dumps`), and the behaviour of test_chat_agent with a
//! scripted [`ModelStream`] and a local fake Ollama.

use super::*;
use std::io::{Read, Write};

fn sha(text: &str) -> String {
    text::sha256_hex(text.as_bytes())
}

struct Script {
    replies: Vec<Vec<Value>>,
    sent: Vec<Value>,
    chunks: std::vec::IntoIter<Value>,
    read: usize,
    /// The engine's model routes better when it reasons first (`router_thinks`).
    thinks: bool,
    compact: bool,
    one: bool,
}

/// The engine's progress frames of a tool call being written (`earendel_call`, for the classifier's
/// internal calls), one piece each, then the call itself once whole.
fn call_written(pieces: &[String], name: &str, arguments: Value) -> Vec<Value> {
    let mut out: Vec<Value> = pieces.iter().map(|p| json!({"message": {"role": "assistant", "content": ""}, "done": false, "earendel_call": p})).collect();
    out.extend(call(name, arguments));
    out
}

/// Review of 273b4b57: with no output cap, a degenerate tool call (Ollama shows nothing until a call is
/// whole) ran until the 300 s wall clock before the turn fell back to the chat; the 320-token cap of
/// before stopped it in seconds but also cut real commands. The engine now shows the classifier the
/// call while it is written, and a call that turns into one short piece repeated over and over stops at
/// once; a long call that does not repeat is written whole.
#[test]
fn a_tool_call_that_repeats_itself_stops_the_route_and_a_long_one_does_not() {
    let looping: Vec<String> = std::iter::once("{\"command\": \"python3 in/a.py ".to_string())
        .chain(std::iter::repeat_n("1, 2, 1, 2, ".to_string(), 5_000))
        .collect();
    let mut stream = Script::new(vec![call_written(&looping, "run_command", json!({"command": "never"}))]);
    let started = monotonic();
    let result = first_action(&json!([]), &json!("qwen3.5:9b"), false, 90.0, &mut stream);
    assert_eq!(result, Err(AgentError::Unavailable("repetition".into())));
    assert!(stream.read < 400, "stopped after {} pieces of {}", stream.read, looping.len() + 2);
    assert!(monotonic() - started < 2.0);
    // A long call whose data do not repeat (numbers 1..3000) is read to its end and runs whole.
    let data: Vec<String> = (1..3000).map(|n| format!("{n}\\n")).collect();
    let text: String = (1..3000).map(|n| format!("{n}\n")).collect();
    let mut stream = Script::new(vec![call_written(&data, "run_command", json!({"command": "python3 in/s.py", "inputs": [{"name": "n.txt", "text": text}]}))]);
    let action = first_action(&json!([]), &json!("qwen3.5:9b"), false, 90.0, &mut stream).unwrap();
    assert_eq!(action["route"], json!("command"));
    assert_eq!(action["inputs"][0]["text"].as_str().unwrap().lines().count(), 2999);
    // Data that repeat inside a typed input (a column of zeros) are a file, not a loop: the call is read
    // whole, up to the largest input a command takes; past it the repetition is a loop.
    let zeros: Vec<String> = std::iter::once("{\"command\": \"python3 in/s.py\", \"inputs\": [{\"name\": \"z.txt\", \"text\": \"".to_string())
        .chain(std::iter::repeat_n("0\\n".to_string(), 3_000))
        .chain(std::iter::once("\"}]}".to_string()))
        .collect();
    let mut stream = Script::new(vec![call_written(&zeros, "run_command", json!({"command": "python3 in/s.py", "inputs": [{"name": "z.txt", "text": "0\n".repeat(3_000)}]}))]);
    let action = first_action(&json!([]), &json!("qwen3.5:9b"), false, 90.0, &mut stream).unwrap();
    assert_eq!(action["route"], json!("command"), "{action}");
    assert!(!loops("{\"inputs\": [{\"name\": \"z.txt\", \"text\": \"".to_string() + &"0\\n".repeat(30_000)), "60,000 characters of data");
    assert!(loops("{\"inputs\": [{\"name\": \"z.txt\", \"text\": \"".to_string() + &"0\\n".repeat(33_000)), "66,000: longer than any input a command takes");
    assert!(loops(format!("{{\"command\": \"x{}", "ab".repeat(2_000))), "outside an input's text, at once");
    assert!(!repeats(&"ab".repeat(500)), "too short to tell");
    assert!(repeats(&format!("{{\"command\": \"x{}", "ab".repeat(2_000))));
}

/// A model that keeps sending is never cut by the route's limit: it counts silence between pieces, not
/// the call's whole time (founder, 2026-11-29). A stream whose pieces come every 40 ms for 0.6 s passes
/// a limit of 0.2 s.
#[test]
fn the_route_counts_silence_not_the_whole_call() {
    struct Slow(std::vec::IntoIter<Value>);
    impl ModelStream for Slow {
        fn start(&mut self, _payload: &Value, _timeout: f64) -> Result<(), StreamError> {
            Ok(())
        }
        fn next_chunk(&mut self) -> Result<Option<Value>, StreamError> {
            std::thread::sleep(std::time::Duration::from_millis(40));
            Ok(self.0.next())
        }
    }
    let pieces: Vec<String> = (0..15).map(|n| format!("{n} ")).collect();
    let mut stream = Slow(call_written(&pieces, "reply", json!({"kind": "answer"})).into_iter());
    let action = first_action_with(&json!([]), &json!("qwen3.5:9b"), false, 0.2, &mut stream, false).unwrap();
    assert_eq!(action["route"], json!("chat"));
    assert_eq!(action["reply"], json!("answer"));
}

/// Founder, 2026-11-29: a request to make a PDF went down the chat path, «the model did not choose in
/// time», while a job held the model. A route call that waited and got no answer is asked again while
/// the engine answers; an engine that is gone, or a refusal that comes at once, still falls back.
#[test]
fn a_busy_engine_does_not_turn_into_a_wrong_route() {
    struct Busy { failures: Vec<StreamError>, then: std::vec::IntoIter<Value>, alive: bool, asked: usize, wait: f64 }
    impl ModelStream for Busy {
        fn start(&mut self, _payload: &Value, _timeout: f64) -> Result<(), StreamError> {
            self.asked += 1;
            if self.failures.is_empty() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
            Err(self.failures.remove(0))
        }
        fn next_chunk(&mut self) -> Result<Option<Value>, StreamError> {
            Ok(self.then.next())
        }
        fn engine_alive(&mut self) -> bool {
            self.alive
        }
        fn busy_wait_s(&mut self) -> f64 {
            self.wait
        }
    }
    let busy = |alive: bool, wait: f64| Busy {
        failures: vec![StreamError::Os("timed out".into()), StreamError::Os("HTTP Error 503: Service Unavailable".into())],
        then: call("start_project", json!({"request": "make a PDF"})).into_iter(),
        alive,
        asked: 0,
        wait,
    };
    let mut stream = busy(true, 0.01);
    let action = first_action_with(&json!([]), &json!("qwen3.5:9b"), false, 0.2, &mut stream, false).unwrap();
    assert_eq!((action["route"].clone(), stream.asked), (json!("develop"), 3), "{action}");
    let mut gone = busy(false, 0.01);
    assert!(matches!(first_action_with(&json!([]), &json!("qwen3.5:9b"), false, 0.2, &mut gone, false), Err(AgentError::Unavailable(r)) if r == "timeout"));
    let mut endless = busy(true, 0.01);
    endless.failures = (0..BUSY_RETRIES + 3).map(|_| StreamError::Os("timed out".into())).collect();
    assert!(first_action_with(&json!([]), &json!("qwen3.5:9b"), false, 0.2, &mut endless, false).is_err());
    assert_eq!(endless.asked, BUSY_RETRIES + 1, "an engine that fails slowly every time is asked a bounded number of times");
    let mut refused = busy(true, 10.0);
    assert!(matches!(first_action_with(&json!([]), &json!("qwen3.5:9b"), false, 0.2, &mut refused, false), Err(AgentError::Unavailable(r)) if r == "timeout"), "an answer that comes at once is not a wait");
}

impl Script {
    fn new(replies: Vec<Vec<Value>>) -> Script {
        Script { replies, sent: Vec::new(), chunks: Vec::new().into_iter(), read: 0, thinks: false, compact: false, one: false }
    }
    fn thinking(replies: Vec<Vec<Value>>) -> Script {
        Script { thinks: true, ..Script::new(replies) }
    }
}

impl ModelStream for Script {
    fn one_model(&mut self) -> bool { self.one }
    fn compact_router(&mut self) -> bool { self.compact }
    fn router_thinks(&mut self) -> bool {
        self.thinks
    }
    fn start(&mut self, payload: &Value, _timeout: f64) -> Result<(), StreamError> {
        self.sent.push(payload.clone());
        let reply = if self.replies.is_empty() { Vec::new() } else { self.replies.remove(0) };
        self.chunks = reply.into_iter();
        Ok(())
    }
    fn next_chunk(&mut self) -> Result<Option<Value>, StreamError> {
        let next = self.chunks.next();
        self.read += next.is_some() as usize;
        Ok(next)
    }
}

fn call(name: &str, arguments: Value) -> Vec<Value> {
    vec![
        json!({"message": {"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": arguments}}]}}),
        json!({"message": {"content": ""}, "done": true}),
    ]
}

fn text_reply(reply: &str) -> Vec<Value> {
    let chars: Vec<char> = reply.chars().collect();
    let mut out: Vec<Value> = chars.chunks(8).map(|c| json!({"message": {"content": c.iter().collect::<String>()}})).collect();
    out.push(json!({"message": {"content": ""}, "done": true}));
    out
}

#[test]
/// Reading an attachment is a reply, not run_command (S4 rows 12-13; bench/routing/attachments-r1
/// 7/14 -> 14/14, a1 8/8 and c1 30/30 unchanged, Light, 2026-10-29).
fn chat_agent_prompt_and_tools_are_pinned() {
    assert_eq!(sha(SYSTEM), "a0029298fa83aa70514f26d1ddbc97494567c4501e44c44dd6f63af342a9513d");
    assert_eq!(text::len(SYSTEM), 1383);
    assert_eq!(sha(PROJECT_SYSTEM), "98849d9fb872129ccee38570611af9f0f0cf65264f9a07045e48af844a5a8c54");
    let dumps = |v: &Value| sha(&pycompat::json::dumps(v));
    // Runtime schema includes shell and generic terminal projects.
    assert_eq!(dumps(&start_project_tool()), "4405417bb00fcf54d3ef3b5c7361c4adfaea71f4b9350871d2b838809ec6c3d8");
    assert_eq!(dumps(&create_file_tool()), "3d2c681337dc7399e8e8a4b6af300f4ad5f986f10ac17dccd4d136a14b541dc8");
    assert_eq!(dumps(&run_command_tool()), "d049136faa43868211f23d69bfd930fa9691bd9eccf7886ce4970475746d51af");
    assert_eq!(dumps(&reply_tool()), "960e92a247784c01f104a3b3c4aa1e812d2591be0de36fd730d15d271ade1574");
    let body = payload(&json!([{"role": "user", "content": "ciao è"}]), &json!("qwen3.5:9b"), false, &json!(true)).unwrap();
    // With ROUTER_THINKING = 384, ROUTER_CLOSE and `earendel_internal` (2026-11-25: the engine never
    // takes the classifier's call for the person's choice of a level in «one»).
    // Audit 2026-11-29: without the 600-token output cap, which was the defect.
    assert_eq!(dumps(&body), "bfc5d4056f559930f0248cd8ca613be0ffc3da5f72b0c1fd711afc32fa133243");
    assert!(body["options"].get("num_predict").is_none(), "no output cap (audit 2026-11-29)");
    assert_eq!(body["options"]["earendel_internal"], json!(true));
}

#[test]
fn chat_agent_project_mode_offers_only_start_project() {
    let body = payload(&json!([]), &json!("qwen3.8:27b"), true, &json!(false)).unwrap();
    assert_eq!(body["tools"].as_array().unwrap().len(), 1);
    assert!(body["messages"][0]["content"].as_str().unwrap().ends_with(&format!("\n{PROJECT_SYSTEM}")));
}

#[test]
fn unstructured_text_cannot_authorize_work_and_reading_stops_early() {
    let reply = "È una buona idea. ".repeat(40);
    let mut stream = Script::new(vec![text_reply(&reply)]);
    let action = first_action(&json!([]), &json!("qwen3.8:27b"), false, 90.0, &mut stream);
    assert_eq!(action, Err(AgentError::Unavailable("invalid_response".into())));
    assert!(stream.read < text::len(&reply) / 8);
}

#[test]
fn chat_agent_reasoning_that_fills_the_cap_is_retried_once_without_it() {
    let cut = vec![json!({"message": {"thinking": "x"}}), json!({"message": {"content": ""}, "done": true, "done_reason": "length"})];
    let mut stream = Script::thinking(vec![cut.clone(), call("start_project", json!({"task": "t", "runtime": "node"}))]);
    let action = first_action(&json!([]), &json!("qwen3.5:9b"), false, 90.0, &mut stream).unwrap();
    assert_eq!((action["route"].clone(), action["runtime"].clone()), (json!("develop"), json!("node")));
    assert_eq!(stream.sent.iter().map(|p| p["think"].clone()).collect::<Vec<_>>(), vec![json!(true), json!(false)]);
    let mut stream = Script::new(vec![cut]);
    let error = first_action(&json!([]), &json!("qwen3.8:27b"), false, 90.0, &mut stream).unwrap_err();
    assert_eq!(error, AgentError::Unavailable("truncated".into()));
    assert_eq!(stream.sent.len(), 1);
}

#[test]
fn chat_agent_tool_arguments_become_actions() {
    let action = |name: &str, args: Value| action_from_call(&call(name, args)[0]["message"]["tool_calls"][0]).unwrap();
    assert_eq!(action("create_file", json!({"format": ".PDF"})).unwrap()["file_format"], "pdf");
    assert_eq!(action("create_file", json!({"format": "exe"})).unwrap()["file_format"], "");
    assert_eq!(action("run_command", json!({"command": "  "})), None);
    assert_eq!(action("reply", json!({"kind": "question"})).unwrap()["reply"], "question");
    assert_eq!(action("unknown_tool", json!({})), None);
    let string_args = json!({"function": {"name": "start_project", "arguments": "{\"runtime\": \"rust\", \"graphical\": 1}"}});
    let started = action_from_call(&string_args).unwrap().unwrap();
    assert_eq!((started["runtime"].clone(), started["graphical"].clone()), (json!("rust"), json!(false)));
    assert_eq!(action_from_call(&json!("x")).unwrap_err().kind, "AttributeError");
}

/// collaudo-unica, 2026-11-25: the router could not say «shell», so a bash script became Python.
#[test]
fn the_router_offers_and_keeps_the_shell_runtime() {
    let tool = start_project_tool();
    let runtime = &tool["function"]["parameters"]["properties"]["runtime"];
    assert!(runtime["enum"].as_array().unwrap().contains(&json!("shell")), "{runtime}");
    assert!(runtime["description"].as_str().unwrap().contains("bash"), "{runtime}");
    let shell = json!({"function": {"name": "start_project", "arguments": {"task": "t", "runtime": "shell", "graphical": false}}});
    assert_eq!(action_from_call(&shell).unwrap().unwrap()["runtime"], "shell");
}

#[test]
fn the_router_accepts_a_project_without_a_builtin_toolchain() {
    let action = action_from_call(&json!({"function":{"name":"start_project","arguments":{"runtime":"generic","task":"Write a Raku program"}}})).unwrap().unwrap();
    assert_eq!(action["runtime"], "generic");
    let request = "Write a Raku command-line program to count rows.";
    let contract = earendel_core::developer_intent::routed_contract(request, &action);
    assert_eq!(contract["runtime"], "generic");
    assert_eq!(contract["prerequisites"], json!([]));
}

#[test]
fn chat_agent_route_memo_and_routes_file() {
    let folder = std::env::temp_dir().join(format!("chat-agent-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("routes.json");
    let mut routes = Routes::new();
    let original = "Un programma in Node che conti i confermati per tavolo, si può?";
    let mut body = json!({"user_message": original, "model": "qwen3.8:27b", ROUTE_KEY: {"route": "develop"}});
    let started = action_from_call(&call("start_project", json!({"task": "x", "runtime": "node"}))[0]["message"]["tool_calls"][0]).unwrap().unwrap();
    let mut decide = |_: Value, _: bool| Ok(started.clone());
    let mut idle = Script::new(vec![]);
    let route = route_request(&mut body, false, None, Some(&mut decide), &mut routes, Some(&file), &mut idle).unwrap().unwrap();
    assert_eq!((route["route"].clone(), route["source"].clone(), route["model"].clone()), (json!("develop"), json!("model"), json!("qwen3.8:27b")));
    assert_eq!(body[ROUTE_KEY], route);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(!std::fs::read_to_string(&file).unwrap().contains("confermati"));
    let mut restored = Routes::new();
    load_routes(file.to_str().unwrap(), &mut restored);
    assert_eq!(di::route_of(&json!({}), Some(original), &restored).unwrap().value["runtime"], "node");
    // The follow-up is told that the chat already has a delivered project.
    let follow = json!({"messages": [{"role": "user", "content": original}, {"role": "assistant", "content": "Fatto."},
                                     {"role": "user", "content": "I conti tornano, ma voglio i numeri."}]});
    let messages = conversation(&follow, None, &restored).unwrap();
    assert!(messages.as_array().unwrap().last().unwrap()["content"].as_str().unwrap().contains("ha avviato un progetto node"));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn chat_agent_history_is_bounded() {
    let history: Vec<Value> = (0..10)
        .map(|i| json!({"role": if i % 2 == 0 { "user" } else { "assistant" }, "content": format!("m{i} {}", "x".repeat(3000))}))
        .chain(std::iter::once(json!({"role": "system", "content": "ignored"})))
        .collect();
    let messages = conversation(&json!({"user_message": "procedi"}), Some(&Value::Array(history)), &Routes::new()).unwrap();
    let messages = messages.as_array().unwrap();
    assert_eq!(messages.len(), HISTORY_MESSAGES + 1);
    assert_eq!(messages.last().unwrap(), &json!({"role": "user", "content": "procedi"}));
    assert!(messages[..HISTORY_MESSAGES].iter().all(|m| text::len(m["content"].as_str().unwrap()) <= HISTORY_CHARS));
}

#[test]
fn chat_agent_models_and_project_header() {
    assert_eq!(chat_model(&json!({"model": "unknown"})), DEFAULT_MODEL);
    assert_eq!(agent_model(&json!({"model": "qwen3.6:35b-coding"})), "qwen3.6:35b-coding");
    assert_eq!(agent_model(&json!({"model": "qwen3.8:27b"})), "qwen3.8:27b");
    assert!(project_mode_requested(&json!({"x-earendel-project": " 1 "})).unwrap());
    assert!(!project_mode_requested(&json!({"x-earendel-project": "yes"})).unwrap());
    assert!(!project_mode_requested(&Value::Null).unwrap());
    assert_eq!(thinking_level(&json!({"x-earendel-thinking": " Basso "})).as_deref(), Some("basso"));
    for bad in [json!({"x-earendel-thinking": "4096"}), json!({"x-earendel-thinking": "à"}), json!({"x-earendel-thinking": 1}), Value::Null] {
        assert_eq!(thinking_level(&bad), None, "{bad}");
    }
    // A model's named effort (earendel_core::thinking), and the level above the old ceiling.
    assert_eq!(thinking_level(&json!({"x-earendel-thinking": "effort:high"})).as_deref(), Some("effort:high"));
    assert_eq!(thinking_level(&json!({"x-earendel-thinking": "massimo"})).as_deref(), Some("massimo"));
    for bad in ["effort:", "effort:a b", "effort:../x", "effort:abcdefghijklmnopq", "x:high"] {
        assert_eq!(thinking_level(&json!({"x-earendel-thinking": bad})), None, "{bad}");
    }
}

/// The HTTP transport against a local fake: urllib's request bytes, a chunked reply, and the
/// failure codes of refused connections, HTTP errors and invalid lines.
#[test]
fn chat_agent_http_transport_against_a_fake_ollama() {
    let serve = |reply: &'static [u8]| {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 65536];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = client.read(&mut buf).unwrap();
                request.extend_from_slice(&buf[..n]);
            }
            let head_end = request.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            let head = String::from_utf8_lossy(&request[..head_end]).to_string();
            let length: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).unwrap().trim().parse().unwrap();
            while request.len() < head_end + length {
                let n = client.read(&mut buf).unwrap();
                request.extend_from_slice(&buf[..n]);
            }
            client.write_all(reply).unwrap();
            request
        });
        (port, handle)
    };
    let line = "{\"message\": {\"tool_calls\": [{\"function\": {\"name\": \"reply\", \"arguments\": {\"kind\": \"question\"}}}]}, \"done\": false}\n";
    let chunk: &'static [u8] =
        Box::leak(format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{line}\r\n0\r\n\r\n", line.len()).into_bytes().into_boxed_slice());
    let (port, server) = serve(chunk);
    let mut http = OllamaHttp::new(&format!("http://127.0.0.1:{port}/"));
    let messages = json!([{"role": "user", "content": "Come stai?"}]);
    let action = first_action(&messages, &json!("qwen3.8:27b"), false, 10.0, &mut http).unwrap();
    assert_eq!(action["reply"], "question");
    let request = server.join().unwrap();
    let mut selected = payload(&messages, &json!("qwen3.8:27b"), false, &json!(false)).unwrap();
    selected["options"]["earendel_selected_router"] = json!(true);
    let body = pycompat::json::dumps(&selected);
    let expected = http::request_bytes(&format!("127.0.0.1:{port}"), "/api/chat", body.as_bytes());
    assert_eq!(request, expected);

    let (port, server) = serve(chunk);
    let mut http = OllamaHttp::new(&format!("http://127.0.0.1:{port}")).probing_router().for_turn(Some("person-turn"));
    first_action_with(&messages, &json!("x"), false, 10.0, &mut http, false).unwrap();
    let request = server.join().unwrap();
    let start = request.windows(4).position(|s| s == b"\r\n\r\n").unwrap() + 4;
    let classifier: Value = serde_json::from_slice(&request[start..]).unwrap();
    assert_eq!(classifier["options"]["earendel_wait_turn"], "person-turn");

    let (port, server) = serve(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n");
    let mut http = OllamaHttp::new(&format!("http://127.0.0.1:{port}"));
    assert_eq!(first_action(&messages, &json!("x"), false, 10.0, &mut http), Err(AgentError::Unavailable("unreachable".into())));
    server.join().unwrap();
    let (port, server) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nnot json\n");
    let mut http = OllamaHttp::new(&format!("http://127.0.0.1:{port}"));
    assert_eq!(first_action(&messages, &json!("x"), false, 10.0, &mut http), Err(AgentError::Unavailable("invalid_response".into())));
    server.join().unwrap();
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let mut http = OllamaHttp::new(&format!("http://127.0.0.1:{port}"));
    assert_eq!(first_action(&messages, &json!("x"), false, 10.0, &mut http), Err(AgentError::Unavailable("unreachable".into())));
}

/// rc1 trial 2026-10-29 (row 38): a new chat opening with the id "Copia nome per la chat" gives was
/// answered in the chat 12 times out of 12, whatever note the router got. Naming one existing Arc
/// project selects it like the Progetto switch.
#[test]
fn chat_agent_naming_an_existing_project_selects_it() {
    let exists = |id: &str| id == "progetto-f6d9b68301d9";
    assert!(names_existing_project("progetto-f6d9b68301d9: prima di rinominare chiedimi conferma", &exists));
    assert!(names_existing_project("nel progetto-f6d9b68301d9 e nel progetto-f6d9b68301d9 aggiungi un log", &exists));
    assert!(!names_existing_project("progetto-aaaaaaaaaaaa: aggiungi un log", &exists), "unknown id");
    assert!(!names_existing_project("progetto-f6d9b68301d9 e progetto-aaaaaaaaaaaa: uniscili", &exists), "two projects");
    assert!(!names_existing_project("fammi un progetto nuovo", &exists));
}

/// rc1 trial 2026-10-29 rows 39 and 43: refused commands in a project chat.
#[test]
fn chat_agent_a_refused_command_continues_the_project_or_answers() {
    let first = "Fammi un programma che legge un file di voti e stampa la media.";
    let mut routes = Routes::new();
    routes.remember(first, json!({"route": "develop", "runtime": "python", "graphical": false, "desktop": false, "source": "model"}));
    let body_for = |current: &str| json!({"messages": [{"role": "user", "content": first}, {"role": "assistant", "content": "Progetto verificato."},
                                                       {"role": "user", "content": current}],
                                          DELIVERED_KEY: {"root": "/x/progetto-a", "files": ["main.py"]}});
    let command = |c: &str| -> Map<String, Value> { json!({"route": "command", "command": c}).as_object().unwrap().clone() };
    let change = "Se il file è vuoto non deve dare errore, deve scrivere che non ci sono voti.";
    let mut action = command("cat progetto/main.py");
    rescue_refused_command(&mut action, &body_for(change), change, &routes);
    assert_eq!((action["route"].clone(), action["runtime"].clone()), (json!("develop"), json!("python")), "{action:?}");
    assert!(!action.contains_key("command"));
    let question = "Se lo lancio su un file con 4, 7, 8 e 9, cosa mi stampa?";
    let mut action = command("cd /tmp && python3 -c 'print(7)'");
    rescue_refused_command(&mut action, &body_for(question), question, &routes);
    assert_eq!(action["route"], json!("chat"), "{action:?}");
    let mut fine = command("python3 progetto/main.py in/voti.txt");
    rescue_refused_command(&mut fine, &body_for(question), question, &routes);
    assert_eq!(fine["route"], json!("command"), "allowed commands stay");
    let mut plain = command("ls in/");
    rescue_refused_command(&mut plain, &json!({"messages": [{"role": "user", "content": "che file ho?"}]}), "che file ho?", &Routes::new());
    assert_eq!(plain["route"], json!("chat"), "no project: answered in the chat");
}

/// owui-native live test 2026-10-30, row 43: data the person wrote, as files for the command. A long
/// input is written whole (audit 2026-11-29: past 65,536 characters it was dropped and the command failed).
#[test]
fn chat_agent_command_inputs_are_plain_files() {
    let call = json!({"function": {"name": "run_command", "arguments": {"command": "python3 progetto/main.py in/voti.txt",
        "inputs": [{"name": "voti.txt", "text": "5\n6\n10\n7\n"}, {"name": "../x", "text": "no"}, {"name": "big.txt", "text": "x".repeat(70000)}, "no"]}}});
    let action = action_from_call(&call).unwrap().unwrap();
    assert_eq!(action["inputs"], json!([{"name": "voti.txt", "text": "5\n6\n10\n7\n"}, {"name": "big.txt", "text": "x".repeat(70000)}]));
    let plain = action_from_call(&json!({"function": {"name": "run_command", "arguments": {"command": "ls"}}})).unwrap().unwrap();
    assert!(plain.get("inputs").is_none());
    assert!(plain.get("inputs_dropped").is_none(), "nothing dropped, nothing to say");
}

/// Audit 2026-11-29: inputs past the fourth or longer than 65,536 characters were dropped and the command
/// ran without them and failed. Every input with a plain name reaches the command, however many and however
/// long; one that cannot be written (its name, its shape, a name given twice) is kept in the action with why,
/// and the line says the command did not run, which data and why, and what to do.
#[test]
fn every_input_reaches_the_command_or_is_named_with_why() {
    let ten: Vec<Value> = (0..10).map(|n| json!({"name": format!("f{n}.txt"), "text": "x".repeat(70_000 + n)})).collect();
    let call = json!({"function": {"name": "run_command", "arguments": {"command": "python3 main.py", "inputs": ten.clone()}}});
    let action = action_from_call(&call).unwrap().unwrap();
    assert_eq!(action["inputs"], Value::Array(ten), "ten inputs past 65,536 characters each, all of them whole");
    assert!(action.get("inputs_dropped").is_none());

    let items = vec![json!({"name": "a.txt", "text": "1"}), json!({"name": "../x", "text": "no"}), json!("no"), json!({"name": "a.txt", "text": "2"})];
    let call = json!({"function": {"name": "run_command", "arguments": {"command": "python3 main.py", "inputs": items}}});
    let action = action_from_call(&call).unwrap().unwrap();
    assert_eq!(action["inputs"], json!([{"name": "a.txt", "text": "1"}]));
    assert_eq!(action["inputs_dropped"], json!([
        {"name": "../x", "why": "name"},
        {"name": "3", "why": "shape"},
        {"name": "a.txt", "why": "twice"},
    ]));
    let line = dropped_inputs_line(&action["inputs_dropped"], &[]).unwrap();
    for part in ["Non ho eseguito il comando", "../x", "nome non semplice", "senza un nome e un testo", "a.txt", "nome già dato", "invia di nuovo", "allega"] {
        assert!(line.contains(part), "{part} in {line}");
    }
    // An input named like an attachment: the attachment is used, and the reply says so; the command runs.
    let attached = dropped_inputs_line(&json!([]), &["dati.csv".to_string()]).unwrap();
    assert!(attached.contains("dati.csv") && attached.contains("allegato") && !attached.contains("Non ho eseguito"), "{attached}");
    assert_eq!(dropped_inputs_line(&json!([]), &[]), None);
    assert_eq!(dropped_inputs_line(&Value::Null, &[]), None);
}

/// Rows 33 and 42 (rc1, and live on 2026-10-30): a ';' CSV with decimal commas.
#[test]
fn chat_agent_a_small_text_file_is_read_in_the_chat_whole() {
    let csv = "data;km;minuti\n03/11/2026;4,2;52\n05/11/2026;6,8;81\n";
    let mut body = json!({"files": [{"type": "file", "id": "f1", "name": "passeggiate.csv"}],
                          "messages": [{"role": "user", "content": "quanti km in tutto?"}],
                          TEXT_KEY: {"f1": {"name": "passeggiate.csv", "text": csv}}});
    let mut action: Map<String, Value> = json!({"route": "command", "command": "python3 -c \"import csv; print(1)\""}).as_object().unwrap().clone();
    read_small_text_in_chat(&mut action, &body);
    assert_eq!((action["route"].clone(), action["rescued"].clone()), (json!("chat"), json!("small_text")));
    let mut writes: Map<String, Value> = json!({"route": "command", "command": "python3 x.py in/passeggiate.csv out/a.csv"}).as_object().unwrap().clone();
    read_small_text_in_chat(&mut writes, &body);
    assert_eq!(writes["route"], json!("command"), "a command that makes a file stays");
    body[ROUTE_KEY] = json!({"route": "chat"});
    with_exact_texts(&mut body);
    let content = body["messages"][0]["content"].as_str().unwrap();
    assert!(content.contains("03/11/2026;4,2;52") && content.contains("Testo esatto di passeggiate.csv"), "{content}");
    let mut big = body.clone();
    big[TEXT_KEY]["f1"]["text"] = json!("1;2\n".repeat(2000));
    let mut action: Map<String, Value> = json!({"route": "command", "command": "python3 -c 1"}).as_object().unwrap().clone();
    read_small_text_in_chat(&mut action, &big);
    assert_eq!(action["route"], json!("command"), "larger files keep the exact command");
}

/// The classifier's quick «chat» (Light, no thinking; founder decision 2026-11-02: under about 2 s)
/// is one call for every chat without attachments; an attachment is decided again with thinking
/// (measured live 2026-11-02: 3 commands on attachments stayed in the chat without it). A plain question
/// about an attached document is settled by the rules instead (rule_tests).
#[test]
fn a_chat_without_attachments_routes_in_one_quick_call() {
    let first = json!({"messages": [{"role": "user", "content": "fammi un confronto tra mutuo fisso e variabile"}]});
    let follow = json!({"messages": [{"role": "user", "content": "che differenza c'è tra mutuo fisso e variabile?"},
                                     {"role": "assistant", "content": "Il fisso resta uguale."},
                                     {"role": "user", "content": "fammi un esempio con 150.000 euro"}]});
    let mut delivered = follow.clone();
    delivered[DELIVERED_KEY] = json!({"files": ["scadenza.py"]});
    let mut remembered = Routes::new();
    remembered.remember("mi scrivi un programma python che conta le parole?", json!({"route": "develop", "runtime": "python"}));
    let project = json!({"messages": [{"role": "user", "content": "mi scrivi un programma python che conta le parole?"},
                                      {"role": "assistant", "content": "Fatto."},
                                      {"role": "user", "content": "non funziona con i file in latin-1, sistemalo"}]});
    let pdf = json!({"files": [{"type": "file", "id": "p1", "name": "contratto.pdf"}],
                     "messages": [{"role": "user", "content": "riscrivi questo contratto in parole semplici"}]});
    for (body, routes) in [(first, Routes::new()), (follow, Routes::new()), (delivered, Routes::new()), (project, remembered), (pdf, Routes::new())] {
        for model in CHAT_MODELS {
            let mut body = body.clone();
            body["model"] = json!(model);
            let mut routes = routes.clone();
            // A classifier measured to gain from reasoning (router_thinks): only then is there a confirmation.
            let mut stream = Script::thinking(vec![call("reply", json!({"kind": "answer"}))]);
            route_selected(&mut body, false, None, None, &mut routes, None, &mut stream).unwrap().unwrap();
            assert_eq!(stream.sent.len(), 1, "{body}");
            assert_eq!(stream.sent[0]["model"], model);
            assert_eq!(stream.sent[0]["think"], false);
        }
    }
}

/// Live final7 (2026-10-30, router capture): for scontrini-ottobre.csv (241 bytes, note "la risposta
/// in chat legge il testo completo" present) Light chose run_command with a blind
/// csv.DictReader + float() and `inputs` re-creating in/scontrini-ottobre.csv from the three preview
/// lines. Inputs named after an attachment are never written (run_turn keeps the person's file), but
/// they turned the rescue off: the command ran and failed with exit 1.
#[test]
fn inputs_that_copy_an_attachment_do_not_keep_a_reading_command() {
    let csv = "data;negozio;categoria;importo\n03/10/2026;Esselunga;spesa;87,45\n07/10/2026;Farmacia Centrale;salute;23,90\n";
    let body = json!({"files": [{"type": "file", "id": "f1", "name": "scontrini-ottobre.csv"}],
                      "messages": [{"role": "user", "content": "fammi i conti di questi scontrini"}],
                      TEXT_KEY: {"f1": {"name": "scontrini-ottobre.csv", "text": csv}}});
    let captured = json!({"route": "command", "command": "python3 -c \"\nimport csv\n\ntotal = 0\nwith open('in/scontrini-ottobre.csv', 'r') as f:\n    reader = csv.DictReader(f)\n    for row in reader:\n        total += float(row['importo'])\nprint(total)\n\"",
                          "inputs": [{"name": "scontrini-ottobre.csv", "text": "data;negozio;categoria;importo\n03/10/2026;Esselunga;spesa;87,45\n07/10/2026;Farmacia Centrale;salute;23,90"}]});
    let mut action = captured.as_object().unwrap().clone();
    read_small_text_in_chat(&mut action, &body);
    assert_eq!((action["route"].clone(), action["rescued"].clone()), (json!("chat"), json!("small_text")), "{action:?}");
    // Data the person typed, written as a new file, still keeps the command.
    let mut typed = captured.as_object().unwrap().clone();
    typed.insert("inputs".into(), json!([{"name": "numeri.txt", "text": "1\n2"}]));
    read_small_text_in_chat(&mut typed, &body);
    assert_eq!(typed["route"], json!("command"));
}

/// Reasoning cut at the output cap and retried without it cost the whole cap first; the action says
/// so, and the route keeps it, so a slow routing can be read from the route instead of guessed.
#[test]
fn a_retry_without_thinking_is_marked_on_the_action() {
    let cut = vec![json!({"message": {"thinking": "x"}}), json!({"message": {"content": ""}, "done": true, "done_reason": "length"})];
    let mut stream = Script::thinking(vec![cut, call("reply", json!({"kind": "answer"}))]);
    let action = first_action(&json!([]), &json!("qwen3.5:9b"), false, 90.0, &mut stream).unwrap();
    assert_eq!(action["think_retried"], json!(true));
    let mut stream = Script::new(vec![call("reply", json!({"kind": "answer"}))]);
    let action = first_action(&json!([]), &json!("qwen3.5:9b"), false, 90.0, &mut stream).unwrap();
    assert!(action.get("think_retried").is_none());
}

/// Light's reasoning ran to the 600-token output cap before a first action and was then retried
/// without it (12-15 s to route a CSV, live final7). Thinking gets its own smaller budget, which
/// leaves room for the tool call's arguments (200 tokens cut long calls off, 2026-10-18).
#[test]
fn router_thinking_has_a_budget_that_leaves_room_for_the_call() {
    let thinking = payload(&json!([]), &json!("qwen3.5:9b"), false, &json!(true)).unwrap();
    assert_eq!(thinking["options"]["thinking_budget_tokens"], json!(ROUTER_THINKING));
    assert_eq!(thinking["options"]["reasoning_budget_message"], json!(ROUTER_CLOSE));
    assert!(ROUTER_THINKING > 0, "{ROUTER_THINKING}");
    let plain = payload(&json!([]), &json!("qwen3.5:9b"), false, &json!(false)).unwrap();
    assert!(plain["options"].get("thinking_budget_tokens").is_none());
    assert!(plain["options"].get("reasoning_budget_message").is_none());
}

/// Live tests final15: "senza scrivere programmi" went to run_command, and "l'ultima versione di …"
/// was answered by the Mac's installed program. A ban on code leaves only the chat; a question about
/// the latest release leaves the chat (which searches the web), never run_command.
#[test]
fn a_ban_on_code_and_a_latest_release_question_never_reach_run_command() {
    let names = |text: &str| -> Vec<String> {
        let body = payload(&json!([{"role": "user", "content": text}]), &json!("qwen3.5:9b"), false, &json!(false)).unwrap();
        body["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(names("Calcola la media di questi numeri senza scrivere programmi: 3, 5, 8"), vec!["create_file", "reply"]);
    assert_eq!(names("Explain it without writing code"), vec!["create_file", "reply"]);
    assert_eq!(names("Qual è l'ultima versione stabile di un linguaggio?"), vec!["start_project", "create_file", "reply"]);
    assert_eq!(names("What is the latest release of a tool?"), vec!["start_project", "create_file", "reply"]);
    assert_eq!(names("converti questo video in mp3"), vec!["start_project", "create_file", "run_command", "reply"]);
    // The text in parts (an attachment beside it) counts the same.
    let body = payload(&json!([{"role": "user", "content": [{"type": "text", "text": "Niente codice, rispondi a parole"}]}]), &json!("qwen3.5:9b"), false, &json!(false)).unwrap();
    assert_eq!(body["tools"].as_array().unwrap().len(), 2);
}

/// Live test final17: a routine's question ("quanti giorni mancano a Natale?") on a project went to
/// the developer job and rewrote the project's main.py, because naming the project forced project
/// mode. A routine's text names its project as context only.
#[test]
fn a_routine_naming_its_project_does_not_force_project_mode() {
    use crate::routines::service::is_routine_text;
    let routine = "In una riga: quanti giorni mancano a Natale? (Routine «Natale» sul progetto progetto-10387a89a3cc)";
    assert!(is_routine_text(routine));
    assert!(!names_existing_project(routine, &|_| true));
    // A person naming the project in a message still asks for that project.
    assert!(names_existing_project("Aggiungi i test a progetto-10387a89a3cc", &|_| true));
    assert!(!is_routine_text("Leggi (Routine «x» sul progetto progetto-10387a89a3cc) e poi altro"));
}

/// Live final26 and final27: a routine asking to run its project's tests went to the chat, which
/// asked which test framework to use; nothing ran. A routine's request to run something goes to its
/// own project; a question, or a request that runs nothing, stays in the chat.
#[test]
fn a_routine_asking_to_run_something_goes_to_its_project() {
    let mark = " (Routine «Sera» sul progetto progetto-10387a89a3cc)";
    let exists = |id: &str| id == "progetto-10387a89a3cc";
    for request in ["Lancia la build e scrivimi gli errori.", "Run the test suite and report failures", "Esegui main.py e dimmi cosa stampa",
                    "Compila il progetto"] {
        assert!(names_existing_project(&format!("{request}{mark}"), &exists), "{request}");
    }
    let noted = format!("Note della routine, da tenere presenti: nessuna\n\nEsegui gli script di controllo{mark}");
    assert!(names_existing_project(&noted, &exists), "{noted}");
    for request in ["In una riga: quanti giorni mancano a Natale?", "Come si eseguono i test?", "Esegui un riassunto delle novità",
                    "Riassumi cosa è cambiato", "Lancia un dado e dimmi il numero"] {
        assert!(!names_existing_project(&format!("{request}{mark}"), &exists), "{request}");
    }
    assert!(!names_existing_project(&format!("Lancia la build{}", mark.replace("10387a89a3cc", "aaaaaaaaaaaa")), &exists), "a project that is gone");
    // Notes are context: a note that says to run something does not make a question run it.
    let question = format!("Note della routine, da tenere presenti: esegui sempre i test\n\nQuanti file ha il progetto?{mark}");
    assert!(!names_existing_project(&question, &exists), "{question}");
}

/// Live final27 (2026-11-02): the first question after startup waited 3.3 s for Light to read the
/// classifier's prompt (1,171 tokens) from nothing. The host's start sends that prompt once, to
/// Light only, generating one token, so the first classifier call finds it in Light's slot.
#[test]
fn the_router_primer_sends_the_classifier_prompt_to_light_and_generates_one_token() {
    let mut script = Script::new(vec![text_reply(".")]);
    prime_router(&mut script).unwrap();
    assert_eq!(script.sent.len(), 1);
    assert_eq!(script.read, 2, "the reply is read to its end");
    let primer = &script.sent[0];
    let question = payload(&json!([{"role": "user", "content": "Che differenza c'è tra un treno regionale e uno veloce?"}]), &json!(ROUTER_MODEL), false, &json!(false)).unwrap();
    assert_eq!(primer["model"], json!(ROUTER_MODEL), "Light, never Heavy");
    assert_eq!(primer["messages"][0], question["messages"][0], "the same system message");
    assert_eq!(primer["tools"], question["tools"], "the same tools, rendered before the message");
    assert_eq!(primer["think"], json!(false));
    assert_eq!(primer["options"]["num_predict"], json!(1));
    assert_eq!(primer["options"]["temperature"], question["options"]["temperature"]);
    assert_eq!(primer["messages"].as_array().unwrap().len(), 2);
}

/// A primer that fails (engine not up yet) is only reported: it never stops the host.
#[test]
fn a_failed_router_primer_is_an_error_not_a_panic() {
    let mut http = OllamaHttp::new("http://127.0.0.1:9");
    assert!(prime_router(&mut http).is_err());
}

/// After the last job closes, the classifier's prompt goes back into Light's slot as soon as priming
/// unloads nothing the chat needs ([`router_may_prime`]).
#[test]
fn after_a_job_light_is_primed_once_it_is_back_in_memory() {
    let mut asked = 0;
    let mut light_back = || {
        asked += 1;
        asked == 3
    };
    let (mut primed, mut slept) = (0, 0);
    let done = reprime_after_job(&|| 0, &mut light_back, &mut || {
        primed += 1;
        Ok(())
    }, &mut |_| slept += 1, 60.0, 5.0);
    assert!(done);
    assert_eq!((primed, slept), (1, 2), "primed once, as soon as Light was loaded");
}

/// A job open again means Light is kept out for it: nothing is primed.
#[test]
fn after_a_job_nothing_is_primed_while_another_job_runs() {
    let mut primed = 0;
    let done = reprime_after_job(&|| 1, &mut || true, &mut || {
        primed += 1;
        Ok(())
    }, &mut |_| {}, 60.0, 5.0);
    assert!(!done);
    assert_eq!(primed, 0);
}

/// Light that does not come back within the wait (a loaded Heavy kept only for a while) is left alone.
#[test]
fn after_a_job_light_not_back_in_time_is_left_alone() {
    let (mut primed, mut slept) = (0, 0);
    let done = reprime_after_job(&|| 0, &mut || false, &mut || {
        primed += 1;
        Ok(())
    }, &mut |_| slept += 1, 60.0, 5.0);
    assert!(!done);
    assert_eq!((primed, slept), (0, 12), "it stopped asking after the wait");
}

/// The engine's `/api/ps` reply lists Light by its name.
#[test]
fn light_is_found_in_the_loaded_models() {
    assert!(router_in_ps(br#"{"models":[{"name":"qwen3.6:35b-coding"},{"name":"qwen3.5:9b","model":"qwen3.5:9b"}]}"#));
    assert!(!router_in_ps(br#"{"models":[{"name":"qwen3.6:35b-coding"}]}"#));
    assert!(!router_in_ps(b"not json"));
}

/// A fake engine answering `/api/tags` and `/api/ps` with the shapes of crates/engine/src/facade.rs
/// (`tags()` carries `memory_mode`, `ps()` never does), for `connections` requests; the base URL.
fn fake_engine(mode: &str, connections: usize) -> String {
    fake_engine_protocol(mode, connections, false)
}

pub(super) fn fake_engine_protocol(mode: &str, connections: usize, compact: bool) -> String {
    let tags = format!(r#"{{"models":[{{"name":"qwen3.6:35b-coding","model":"qwen3.6:35b-coding","size":1}}],"memory_mode":"{mode}","compact_router":{compact}}}"#);
    let ps = r#"{"models":[{"name":"qwen3.6:35b-coding","model":"qwen3.6:35b-coding","expires_at":"2318-01-01T00:00:00.000000000Z"}]}"#.to_string();
    fake_model_listing(tags, ps, connections)
}

#[test]
fn an_unavailable_model_listing_is_not_permission_to_load_a_classifier() {
    let empty = r#"{"models":[]}"#.to_string();
    for tags in ["not JSON", "null", r#"{"error":"unavailable"}"#] {
        assert!(!router_may_prime_at(&fake_model_listing(tags.to_owned(), empty.clone(), 2)), "{tags}");
    }
    // A real legacy listing is still valid even without a memory_mode field.
    assert!(router_may_prime_at(&fake_model_listing(r#"{"models":[]}"#.into(), empty, 2)));
}

fn fake_model_listing(tags: String, ps: String, connections: usize) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for _ in 0..connections {
            let Ok((mut client, _)) = listener.accept() else { return };
            let mut request = Vec::new();
            let mut buf = [0u8; 4096];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match client.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buf[..n]),
                }
            }
            let head = String::from_utf8_lossy(&request).to_string();
            let body = if head.starts_with("GET /api/tags ") { &tags } else if head.starts_with("GET /api/ps ") { &ps } else { "{}" };
            let _ = client.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// Live test 2026-11-30 (job-speed TIMELINES, row 5): the engine says it keeps one model in memory in
/// `/api/tags`, and the router read `/api/ps`, which never carries it; so with one model the classifier's
/// quick choice was confirmed by a thinking call, and Light was primed (and waited for after a job) though
/// it never loads beside the working model. The router reads the listing that carries it.
#[test]
fn the_router_reads_the_memory_mode_from_the_engine_listing() {
    assert!(OllamaHttp::new(&fake_engine("one", 1)).one_model(), "one model in memory, said in /api/tags");
    assert!(!OllamaHttp::new(&fake_engine("two", 1)).one_model());
    // The working model kept forever would let Light be primed beside it; with one model in memory Light
    // never loads beside it, so nothing is primed and nothing waits for it.
    assert!(!router_may_prime_at(&fake_engine("one", 2)), "one model: no priming, no wait");
    assert!(router_may_prime_at(&fake_engine("two", 2)), "two models: Light loads beside the kept model");
    assert!(one_model_in_tags(br#"{"models": [], "memory_mode": "one"}"#));
    assert!(!one_model_in_tags(br#"{"models": []}"#), "Ollama or an older engine: two");
}

/// Live final27d: after the job Light was out (11.5 GB available beside Heavy) and the engine loaded
/// it back only three minutes later; the first chat loaded it and took 14.1 s. Light out and Heavy
/// kept forever: priming loads Light now, beside Heavy, which the engine never unloads for it.
/// Heavy kept only for a while could be unloaded for Light: wait for the engine to bring Light back.
#[test]
fn light_is_primed_at_once_when_loading_it_unloads_no_chat_model() {
    let forever = "2318-01-01T00:00:00.000000000Z";
    let ps = |models: &str| format!(r#"{{"models":[{models}]}}"#);
    assert!(router_may_prime(ps(r#"{"name":"qwen3.5:9b","expires_at":"2026-11-02T16:05:00Z"}"#).as_bytes()), "Light loaded");
    assert!(router_may_prime(ps("").as_bytes()), "nothing loaded");
    assert!(router_may_prime(ps(&format!(r#"{{"name":"qwen3.6:35b-coding","expires_at":"{forever}"}}"#)).as_bytes()), "Heavy kept");
    let heavy_timed = ps(r#"{"name":"qwen3.6:35b-coding","expires_at":"2026-11-02T16:29:38Z"}"#);
    assert!(!router_may_prime(heavy_timed.as_bytes()), "Heavy kept for 30 minutes only");
    let documents_timed = ps(&format!(r#"{{"name":"qwen3.6:35b-coding","expires_at":"{forever}"}},{{"name":"qwen3-embedding:4b","expires_at":"2026-11-02T16:01:00Z"}}"#));
    assert!(router_may_prime(documents_timed.as_bytes()), "the documents model is no chat model");
    assert!(!router_may_prime(b"not json"));
}

/// lavori-veloci, 2026-11-24: an interactive page asked for as «one self-contained HTML file» went
/// to create_file (a chat attachment, no browser check) and ended «no_receipt» after 97 s. An HTML
/// page is delivered by the project job, which writes it and uses it in the browser.
#[test]
fn an_html_page_chosen_as_a_file_goes_to_the_project_job() {
    for (request, format) in [
        ("Crea un file HTML con una calcolatrice delle mance da usare sul telefono.", "html"),
        ("Make me a single web page where I can play a memory card game.", ""),
        ("Preparami una pagina web singola con un quiz a scelta multipla.", "htm"),
    ] {
        let mut action = empty_action("file");
        action.insert("file_format".into(), json!(format));
        rescue_page_to_project(&mut action, request);
        assert_eq!(action["route"], json!("develop"), "{request}");
        assert_eq!(action["graphical"], json!(true), "{request}");
        assert_eq!(action["rescued"], json!("html_page"), "{request}");
    }
    for (request, format) in [("Fammi un file CSV con le spese del mese.", "csv"), ("Write a PDF report of these notes.", "pdf")] {
        let mut action = empty_action("file");
        action.insert("file_format".into(), json!(format));
        rescue_page_to_project(&mut action, request);
        assert_eq!(action["route"], json!("file"), "{request}");
    }
    let mut chat = empty_action("chat");
    rescue_page_to_project(&mut chat, "Cos'è un file HTML?");
    assert_eq!(chat["route"], json!("chat"));
}

/// Review 2026-11-29: a command that the classifier saw being written in a loop was not run and the turn
/// fell back to the chat without a word. The person is now told in one sentence: the command did not
/// run, why, and what to do. The host writes that sentence itself, in the app's language
/// ([`LEAD_KEY`]: the chat filter puts it ahead of the model's answer), so its wording is the host's,
/// not whatever the model makes of an instruction to say it; the model is only told it was said.
#[test]
fn a_command_written_in_a_loop_is_not_run_and_the_host_tells_the_person() {
    let text = "Esegui il mio script sui numeri";
    let mut routes = Routes::new();
    let mut body = json!({"user_message": text, "model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": text}]});
    let mut decide = |_: Value, _: bool| Err(AgentError::Unavailable("repetition".into()));
    let mut idle = Script::new(vec![]);
    let error = route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap_err();
    assert_eq!(error.kind, "RoutingUnavailable");
    assert_eq!(error.message, crate::language::tr(REPETITION_NOTE));
    assert!(body.get(ROUTE_KEY).is_none());
    body[LEAD_KEY] = json!("forged");
    let mut timeout = |_: Value, _: bool| Err(AgentError::Unavailable("timeout".into()));
    assert!(route_request(&mut body, false, None, Some(&mut timeout), &mut routes, None, &mut idle).is_err());
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    assert!(body.get(LEAD_KEY).is_none());
}

#[test]
fn keyword_project_advice_never_overrides_the_model_choice() {
    let chat_only = json!({"route": "chat", "reply": "answer", "runtime": null, "graphical": false, "desktop": false, "file_format": "", "task": ""});
    let route_of = |text: &str| {
        let mut routes = Routes::new();
        let mut body = json!({"user_message": text, "model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": text}]});
        let mut decide = |_: Value, _: bool| Ok(chat_only.clone());
        let mut idle = Script::new(vec![]);
        route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap().unwrap()
    };
    for text in [
        "Fammi un'app per tenere traccia delle spese di casa",
        "Mi serve un timer da cucina con allarme sonoro",
        "Costruiscimi un piccolo gioco di carte per due giocatori",
        "Voglio una pagina con un orologio analogico che ticchetta",
        "Build me a tool that renames photos by the date they were taken",
        "Scrivi uno script che conta le parole di un file di testo",
        "Scrivimi uno script per unire due CSV sulla colonna id",
        "Write a single Python file that validates my photo archive.",
        "Scrivi un unico file Rust che legga un CSV e ne mostri le intestazioni.",
    ] {
        let route = route_of(text);
        assert!(asks_to_make(text), "{text}");
        assert_eq!((route["route"].as_str(), route["source"].as_str()), (Some("chat"), Some("model")), "{text}: {route}");
    }
    for text in [
        "Come si scrive un ciclo for in Python?",
        "Spiegami cosa fa un garbage collector",
        "Qual è la differenza tra un'app nativa e una web app?",
        "Dammi uno snippet per leggere un JSON in Rust",
        "Che tempo fa domani a Milano?",
        // From motore-difetti's set (coordinator, 2026-11-25).
        "prepara un programma di allenamento",
        "come si scrive uno script?",
        "scrivi una pagina di diario",
        "Write a single text file to summarize this meeting.",
        "Write a single CSV file with the totals.",
    ] {
        let route = route_of(text);
        assert_ne!(route["route"], json!("develop"), "{text}: {route}");
    }
}

/// Audit 2026-11-29: a make verb and a made thing anywhere in the first words was a project, so a
/// text, a summary or advice that mentions an app, a game or a site started a developer job with no
/// classifier. The thing must be what the verb makes. Phrasings written for this test, with the
/// audit's six traced ones.
#[test]
fn a_text_or_advice_that_mentions_an_app_is_not_a_request_to_make_one() {
    for text in [
        "Scrivi una recensione del gioco Zelda",
        "Voglio sapere quale app usare per prendere appunti",
        "Write a short bio for my website",
        "I need a good website to learn Spanish",
        "Scrivimi un post per il lancio della mia app",
        "Fai un riassunto del sito repubblica.it",
        "Scrivi due righe di presentazione per la pagina del mio negozio",
        "Mi serve un consiglio su quale editor usare per scrivere un romanzo",
        "Fammi vedere com'è fatto il sito del comune",
        "Vorrei provare un gioco da tavolo nuovo, hai idee?",
        "Write a description of the app for the store listing",
        "I want to know which game engine is easier to learn",
        "I need help with the wording on my page",
        "Is it hard to build a game on your own?",
        "Mi serve una buona app per le note, quale mi consigli",
    ] {
        assert!(!asks_to_make(text), "{text}");
    }
    // The thing is what the verb makes, with its article, adjectives or «mi/me» in between.
    for text in [
        "Mi fai un gioco di carte?",
        "Can you build me a timer app?",
        "Vorrei creare un piccolo sito per il mio negozio di fiori",
        "I want to build a small command-line to-do app",
        "Create a clean, minimal landing page for a bakery",
        "Ho bisogno di un convertitore di valute",
        "I need a website for my bakery",
        "Scrivi in Python uno script che rinomina le foto",
        "Preparami una semplice calcolatrice per le percentuali",
        "Make me a little pomodoro timer",
        // English puts the modifier first: «list», «text», «help» name the thing here, not a text.
        "Build me a to-do list app",
        "Write a text editor in Rust",
        "Create a help page for my app",
    ] {
        assert!(asks_to_make(text), "{text}");
    }
}

/// Review 2026-11-29: the narrowed make rule sent common make requests back to the classifier when a
/// text word («text», «list») or «il codice di / per» stood between the verb and the thing, or the
/// verb was followed by whom it is for. A text word stops the match only when a preposition follows
/// it before the thing; «codice/code» before «di/per/for/of» is the thing's code.
#[test]
fn a_text_word_or_the_code_before_the_thing_is_still_a_make_request() {
    for text in [
        "Write a text adventure game in Python",
        "Make a text-based adventure game",
        "Build a to-do list web app",
        "Write the code for a snake game",
        "Scrivi il codice di un gioco",
        "Fammi il codice per un sito",
        "Crea per mio figlio un gioco di memoria",
    ] {
        assert!(asks_to_make(text), "{text}");
    }
    for text in [
        "Write an email to the website owner",
        "Write for my website a short bio",
        "Scrivi un commento sul codice di un gioco",
        "Write the code of conduct for my website",
    ] {
        assert!(!asks_to_make(text), "{text}");
    }
}

/// Review 2026-11-29: in English the thing can be the modifier of a text («a game review», «an app
/// description»): then the text is what is asked, not the thing. Italian names the thing first and
/// its modifier after («un'app lista della spesa»), so only English text words count here.
#[test]
fn an_english_text_named_after_the_thing_is_not_a_make_request() {
    for text in ["Write a game review", "Write an app description for the store", "Write a website summary"] {
        assert!(!asks_to_make(text), "{text}");
    }
    for text in ["Make a quiz app", "Crea un'app lista della spesa", "Build a game for my kids"] {
        assert!(asks_to_make(text), "{text}");
    }
}

/// Build 22, m1: «non funziona bene: …fai che dica solo…» in a chat that had a project went to chat,
/// and the chat changed a copy the person never saw. A correction reopens the chat's project.
#[test]
fn a_correction_in_a_chat_with_a_project_reopens_that_project() {
    let chat_only = json!({"route": "chat", "reply": "answer", "runtime": null, "graphical": false, "desktop": false, "file_format": "", "task": ""});
    let mut routes = Routes::new();
    let first = "Scrivimi uno script Python che riassume un file di log per livello";
    let mut body = json!({"user_message": first, "model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": first}]});
    let mut decide = |_: Value, _: bool| Ok(Value::Object(empty_action("develop")));
    let mut idle = Script::new(vec![]);
    assert_eq!(route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap().unwrap()["route"], "develop");
    let next = "non funziona: con un file vuoto si blocca, fai che dica che il file è vuoto";
    let mut body = json!({"user_message": next, "model": "qwen3.6:35b-coding", "messages": [
        {"role": "user", "content": first}, {"role": "assistant", "content": "Fatto."}, {"role": "user", "content": next}]});
    let route = route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap().unwrap();
    assert_eq!((route["route"].clone(), crate::developer_runtime::project_request(&body, &routes)["continues"].clone()), (json!("develop"), json!(true)), "{route}");
    // A plain question about it stays the classifier's.
    let ask = "che cosa stampa se il file non esiste?";
    let mut body = json!({"user_message": ask, "model": "qwen3.6:35b-coding", "messages": [
        {"role": "user", "content": first}, {"role": "assistant", "content": "Fatto."}, {"role": "user", "content": ask}]});
    let mut decide = |_: Value, _: bool| Ok(chat_only.clone());
    assert_ne!(route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap().unwrap()["rescued"], json!("project_followup"));
}

#[test]
fn an_unavailable_classifier_never_reopens_a_project() {
    let first = "Write a Python script that renames every .jpg in a folder to its date taken, and save it as a file.";
    let routed = |next: &str, with_project: bool| {
        let mut routes = Routes::new();
        let mut idle = Script::new(vec![]);
        if with_project {
            let mut made = |_: Value, _: bool| Ok(Value::Object(empty_action("develop")));
            let mut body = json!({"user_message": first, "model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": first}]});
            assert_eq!(route_request(&mut body, false, None, Some(&mut made), &mut routes, None, &mut idle).unwrap().unwrap()["route"], "develop");
        }
        let mut gone = |_: Value, _: bool| Err(AgentError::Unavailable("empty".into()));
        let messages = if with_project {
            json!([{"role": "user", "content": first}, {"role": "assistant", "content": "Done."}, {"role": "user", "content": next}])
        } else {
            json!([{"role": "user", "content": next}])
        };
        let mut body = json!({"user_message": next, "model": "qwen3.6:35b-coding", "messages": messages});
        let error = route_request(&mut body, false, None, Some(&mut gone), &mut routes, None, &mut idle).unwrap_err();
        assert!(body.get(ROUTE_KEY).is_none());
        error.kind
    };
    for text in ["Put the time in the name too, like 2024-07-14_09-30-05.jpg.",
                 "Also skip files that already have a date in the name", "What happens with two photos taken in the same second?",
                 "Thanks, works great!", "ok", "Grazie mille, perfetto"] {
        for with_project in [true, false] { assert_eq!(routed(text, with_project), "RoutingUnavailable"); }
    }
}

/// Audit 2026-11-29: one question in a project chat made the host forget the project: the nearest
/// remembered route was the question's chat route, so the next correction lost the follow-up rule and
/// the project note. The project is the latest project route on the branch, past any chat turn, up to
/// a message that ends it.
#[test]
fn a_question_in_between_does_not_make_the_chat_forget_its_project() {
    let mut routes = Routes::new();
    let mut replies = ["develop", "chat", "develop", "chat"].into_iter();
    let mut decide = |_: Value, _: bool| Ok(Value::Object(empty_action(replies.next().unwrap())));
    let mut idle = Script::new(vec![]);
    let first = "Scrivimi uno script Python che riassume un file di log per livello";
    let ask = "che cosa stampa se il file non esiste?";
    let fix = "non funziona: con un file vuoto si blocca, fai che dica che il file è vuoto";
    let turn = |texts: &[&str]| {
        let mut messages = Vec::new();
        for (i, t) in texts.iter().enumerate() {
            if i > 0 {
                messages.push(json!({"role": "assistant", "content": "Fatto."}));
            }
            messages.push(json!({"role": "user", "content": t}));
        }
        json!({"user_message": texts.last().unwrap(), "model": "qwen3.6:35b-coding", "messages": messages})
    };
    let mut body = turn(&[first]);
    assert_eq!(route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap().unwrap()["route"], "develop");
    let mut body = turn(&[first, ask]);
    assert_eq!(route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap().unwrap()["route"], "chat");
    let mut body = turn(&[first, ask, fix]);
    let route = route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap().unwrap();
    assert_eq!((route["route"].clone(), crate::developer_runtime::project_request(&body, &routes)["continues"].clone()), (json!("develop"), json!(true)), "{route}");
    let note = project_note(&turn(&[first, ask, "e con un file di 2 GB?"]), "e con un file di 2 GB?", None, &routes).unwrap();
    assert!(note.contains("ha avviato un progetto"), "{note}");
    // A message that ends the project closes it: the next correction is not a follow-up.
    let stop = "lascia perdere il programma";
    let mut body = turn(&[first, ask, stop]);
    let _ = route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap();
    let mut body = turn(&[first, ask, stop, fix]);
    let after = route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap().unwrap();
    assert_ne!(after["rescued"], json!("project_followup"), "{after}");
}

/// Audit 2026-11-29: in a chat with a project, thanks («Ho provato, funziona, grazie»), a question
/// («perché non funziona con Python 3.9?») or an unrelated request («traduci questa frase…») reopened
/// the project job by rule. They are the classifier's; a correction or a change still reopens it.
/// Phrasings written for this test, with the audit's traced ones.
#[test]
fn thanks_a_question_or_an_unrelated_request_do_not_reopen_the_project() {
    let first = "Scrivimi uno script Python che riassume un file di log per livello";
    let continued = |next: &str, action: &str| {
        let mut routes = Routes::new();
        let mut decide = |_: Value, _: bool| Ok(Value::Object(empty_action("develop")));
        let mut idle = Script::new(vec![]);
        let mut body = json!({"user_message": first, "model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": first}]});
        assert_eq!(route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap().unwrap()["route"], "develop");
        let mut body = json!({"user_message": next, "model": "qwen3.6:35b-coding", "messages": [
            {"role": "user", "content": first}, {"role": "assistant", "content": "Fatto."}, {"role": "user", "content": next}]});
        let mut decide = |_: Value, _: bool| Ok(Value::Object(empty_action(action)));
        route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap();
        crate::developer_runtime::project_request(&body, &routes)["continues"] == true
    };
    for text in [
        "Ho provato, funziona, grazie",
        "Ho provato, va benissimo, grazie!",
        "perché non funziona con Python 3.9?",
        "traduci questa frase in inglese: il treno parte alle otto",
        "I tried it, works great, thanks",
        "Perfetto, dovrebbe bastare così. Grazie mille",
        "why doesn't it work with an empty file?",
    ] {
        assert!(!continued(text, "chat"), "{text}");
    }
    for text in [
        "non funziona, grazie lo stesso",
        "funziona, ma dovrebbe saltare le righe vuote",
        "grazie, ora aggiungi il conteggio degli errori",
        "traduci i messaggi dello script in inglese",
        "could you make it print the totals per hour?",
        "ho provato ma non parte: sistemalo",
        // A question word without a question mark is a report, not a question.
        "quando premo invio non funziona",
        "when I open a big file it doesn't work",
        // Praise with a change asked is still a change.
        "Great, now make it bigger",
        "ottimo, fai che salvi anche in CSV",
        "works, fallo più veloce",
    ] {
        assert!(continued(text, "develop"), "{text}");
    }
    // Review 2026-11-29: a change verb counts only as an imperative («I'll test it» is not), and a
    // how-to question («How do I update it?») is the classifier's.
    for text in [
        "Thanks, I'll test it tomorrow",
        "How do I make it start at login?",
        "How do I update it?",
        "Why did you make the button blue?",
        "Should I make the button larger?",
        "Come faccio a farlo partire all'avvio?",
    ] {
        assert!(!continued(text, "chat"), "{text}");
    }
    for text in ["Can you update it to read gzip files?", "Thanks, now test it with an empty file", "fix it, I'll test it tomorrow"] {
        assert!(continued(text, "develop"), "{text}");
    }
}

/// Founder, 2026-11-29: no cap cuts a slow model. The route's whole call (a model load included) had 90 s;
/// Inkling 2 Mini as the only model loads 27.8 GB, reads the classifier's 1.2K-token prompt at about 180
/// tokens/s and may write up to 1,088 tokens at 22-24 tokens/s (its reasoning at «none» included).
#[test]
fn the_route_waits_for_a_slow_model() {
    if std::env::var("EARENDEL_AGENT_TIMEOUT_S").is_ok() {
        return;
    }
    // A tool call of 320 tokens (the old cap, twice the longest recorded) plus 768 of reasoning at 8 tok/s.
    assert!(agent_timeout_s() >= (320 + 768) as f64 / 8.0 + 120.0, "{}", agent_timeout_s());
    // Review of 273b4b57: it is the silence between pieces, longer than the engine's own for a stuck
    // server before its first piece (a model load, 900 s, and one reading step, 64 s: engine facade.rs
    // SILENCE_BETWEEN), so the engine's answer saying what happened arrives first.
    assert!(agent_timeout_s() > 900.0 + 64.0, "{}", agent_timeout_s());
}

/// Audit 2026-11-29: a table between 24,000 characters and 64 KB went whole in the person's message
/// (the exact text) while the chat filter sent its card and said its rows were not there. One rule
/// decides: the exact text only up to the filter's own whole-file size (context_budget
/// SMALL_FILE_CHARS); past it the filter's card or sample is all the prompt has.
#[test]
fn the_exact_text_of_an_attachment_stops_where_the_filter_stops_sending_it_whole() {
    let filter = include_str!("../../../../../scripts/context_budget.py");
    assert!(filter.contains("\nSMALL_FILE_CHARS = 24_000\n") && TEXT_MAX_CHARS == 24_000, "the filter's threshold and this one are one rule");
    let row = "2026-03-01;Fornitore Alfa;1.234,50\n";
    let small = row.repeat(TEXT_MAX_CHARS / row.chars().count());
    assert_eq!(exact_text(small.as_bytes()), Some(small.as_str()));
    let table = row.repeat(30_000 / row.len());
    assert!(table.len() < 64 * 1024 && table.chars().count() > TEXT_MAX_CHARS);
    assert_eq!(exact_text(table.as_bytes()), None);
    assert_eq!(exact_text("\u{feff}a;b\n".as_bytes()), Some("a;b\n"));
    assert_eq!(exact_text(&[0xff, 0xfe, 0x00]), None);
}

#[test]
fn the_selected_model_routes_once_even_when_the_legacy_router_requests_confirmation() {
    let quick = || call("start_project", json!({"task": "t", "runtime": "node"}));
    let confirm = || call("reply", json!({"kind": "answer"}));
    let routed = |stream: &mut Script| {
        let ask = "Fammi vedere come si scrive un ciclo for in Rust";
        let mut body = json!({"user_message": ask, "model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": ask}]});
        route_selected(&mut body, false, None, None, &mut Routes::new(), None, stream).unwrap().unwrap()
    };
    let mut plain = Script::new(vec![quick(), confirm()]);
    let route = routed(&mut plain);
    assert_eq!(plain.sent.iter().map(|p| p["think"].clone()).collect::<Vec<_>>(), vec![json!(false)], "{route}");
    let mut measured = Script::thinking(vec![quick(), confirm()]);
    routed(&mut measured);
    assert_eq!(measured.sent.iter().map(|p| p["think"].clone()).collect::<Vec<_>>(), vec![json!(false)]);
    let ps = |thinks: bool| json!({"models": [{"name": "qwen3.5:9b", "router_thinks": thinks}, {"name": "qwen3.6:35b-coding", "router_thinks": true}]}).to_string();
    assert!(router_thinks_in_ps(ps(true).as_bytes()) && !router_thinks_in_ps(ps(false).as_bytes()));
    assert!(!router_thinks_in_ps(br#"{"models": [{"name": "qwen3.6:35b-coding", "router_thinks": true}]}"#), "the classifier is not loaded");
    assert!(!router_thinks_in_ps(br#"{"models": [{"name": "qwen3.5:9b"}]}"#) && !router_thinks_in_ps(b"no"));
}

/// Audit 2026-11-29: the router's output cap (320 tokens, 600 with 384 of thinking) could not hold the
/// run_command call its own schema invites (a command and up to four typed input files): Ollama emits a
/// call only once it is whole, so a long one ended at the cap with no text and the turn fell to the chat
/// as «truncated», silently. Founder rule: no output cap cuts a slow model. The classifier's call has
/// no output cap of Earendel's (the engine bounds it at the model's maximum); prose still stops at
/// ANSWER_CHARS, and the thinking call keeps its thinking budget.
#[test]
fn the_classifier_call_has_no_output_cap_that_cuts_a_long_command() {
    for think in [false, true] {
        let body = payload(&json!([{"role": "user", "content": "converti"}]), &json!("qwen3.5:9b"), false, &json!(think)).unwrap();
        assert!(body["options"].get("num_predict").is_none(), "think {think}: {body}");
        assert_eq!(body["options"]["earendel_internal"], json!(true));
    }
    let long = "x".repeat(6000);
    let mut stream = Script::new(vec![call("run_command", json!({"command": format!("python3 in/run.py {long}"),
        "inputs": [{"name": "run.py", "text": long.clone()}]}))]);
    let action = first_action(&json!([]), &json!("qwen3.5:9b"), false, 90.0, &mut stream).unwrap();
    assert_eq!(action["route"], json!("command"));
    assert!(action["command"].as_str().unwrap().len() > 6000);
}

#[test]
fn media_file_advice_preserves_a_model_command() {
    let route_of = |text: &str| {
        let mut routes = Routes::new();
        let mut body = json!({"user_message": text, "model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": text}]});
        let mut never = |_: Value, _: bool| -> Result<Value, AgentError> { Ok(json!({"route": "command", "command": "python3 -c 'import matplotlib'"})) };
        let mut idle = Script::new(vec![]);
        route_request(&mut body, false, None, Some(&mut never), &mut routes, None, &mut idle).unwrap().unwrap()
    };
    for text in [
        "Make a JPEG chart of these numbers: Jan 12, Feb 18, Mar 9, Apr 22.",
        "Make an animated GIF of a bouncing ball.",
        "Per una presentazione mi servono due allegati da scaricare: un breve video MP4 di due secondi in cui lo sfondo passa dal giallo al viola con un suono, e un file WAV dello stesso suono.",
        "I need two downloadable attachments: a short WAV recording and an MP4 clip.",
        "Vorrei due file, un filmato MOV e una traccia WAV.",
        "Give me two files to download: a blue PNG and a short audio clip.",
        "I need two attachments: a short summary of the talk and a WAV recording of it.",
        "Create a short WAV sound of a doorbell",
        "Generate an MP4 video of a spinning cube",
        "Draw me a PNG image of a red circle on white",
        "Fammi un grafico in PNG delle vendite: gennaio 10, febbraio 14, marzo 9",
        "Crea una GIF animata di una palla che rimbalza",
        "Generami un file audio con un la a 440 Hz",
        "Disegnami un'immagine JPEG di un tramonto stilizzato",
        // Live test 2026-11-30, item 27: «app» named what the icon is for, not what is made.
        "Make a 512 by 512 app icon PNG with a gradient and the letter E.",
    ] {
        assert!(di::asks_for_media_file(text), "{text}");
        let route = route_of(text);
        assert_eq!((route["route"].clone(), route["source"].clone()), (json!("command"), json!("model")), "{text}: {route}");
    }
    for text in [
        "Mi servono due allegati: una guida su MP4 e WAV e un preventivo.",
        "I want two downloadable files: a guide to MP4 and a report about WAV.",
        "I need two attachments: an MP4 viewer app and a WAV conversion script.",
        "Come posso creare due allegati: un video MP4 e un WAV?",
        "How do I make a chart in Excel?",
        "Come si fa un grafico a torta?",
        "Make an interactive chart page for my sales",
    ] {
        assert!(!di::asks_for_media_file(text), "{text}");
    }
}

/// A picture the job made is attached to the answer as `{"type": "image", …}` (live test 2026-11-30,
/// item 8 «redo», so the chat draws it): that is not an image the person attached, and a change asked
/// next in that chat («make it a line chart») is still the project job by rule, not the classifier's.
#[test]
fn a_picture_arc_made_is_not_an_image_the_person_attached() {
    let made = json!([{"role": "user", "content": "Make a JPEG chart of these numbers: Jan 12, Feb 18."},
                      {"role": "assistant", "content": "Done.", "files": [
                          {"type": "image", "id": "f1", "name": "chart.jpg", "content_type": "image/jpeg", "url": "/api/v1/files/f1/content"},
                          {"type": "file", "id": "f1", "name": "chart.jpg"}]}]);
    let body = json!({"messages": [{"role": "user", "content": "Make it a line chart instead."}]});
    assert!(!carries_images(&body, Some(&made)));
    let attached = json!([{"role": "user", "content": "What does this sign say?", "files": [{"type": "image", "url": "data:image/png;base64,AAAA"}]}]);
    assert!(carries_images(&body, Some(&attached)));
}

/// Live test 2026-11-30, item 17: «Make an EPUB…» waited on the classifier; the file tool now writes a real
/// EPUB, so the request is the file path by rule, with its format.
#[test]
fn an_epub_asked_for_is_the_file_path_with_its_format() {
    assert_eq!(asks_for_a_document("Make an EPUB of a three-chapter short story about a lighthouse."), Some("epub"));
    assert_eq!(asks_for_a_document("Crea un ebook in formato EPUB con tre capitoli"), Some("epub"));
    assert_eq!(asks_for_a_document("What is an EPUB file?"), None);
    // f711d93c item 36: a file named by what it is, not by its extension, is still the file path.
    assert_eq!(asks_for_a_document("Make a calendar file I can import with a meeting every Monday at 10 for the next four weeks."), Some("ics"));
}

#[test]
fn document_format_advice_never_overrides_the_model_choice() {
    let route_of = |text: &str| {
        let mut routes = Routes::new();
        let mut body = json!({"user_message": text, "model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": text}]});
        let mut never = |_: Value, _: bool| -> Result<Value, AgentError> { Ok(json!({"route": "develop", "runtime": "python", "graphical": false, "desktop": false})) };
        let mut idle = Script::new(vec![]);
        route_request(&mut body, false, None, Some(&mut never), &mut routes, None, &mut idle).unwrap().unwrap()
    };
    for (text, kind) in [("Make a Jupyter notebook that loads a small table of numbers and plots it.", "ipynb"),
                         ("Write an SRT subtitle file for a 30-second video with five lines.", "srt"),
                         ("Create an .ics calendar file for a board game night every Friday", "ics"),
                         ("Make a GeoJSON file of five parks in Rome", "geojson"),
                         ("Scrivi un file SRT di sottotitoli per un video di 30 secondi", "srt")] {
        assert_eq!(asks_for_a_document(text), Some(kind));
        let route = route_of(text);
        assert_eq!((route["route"].clone(), route["file_format"].clone(), route["source"].clone()), (json!("develop"), Value::Null, json!("model")), "{text}: {route}");
    }
    assert_eq!(asks_for_a_document("Build a GPX viewer app that draws my runs"), None);
    assert_eq!(asks_for_a_document("Make a .sh file that backs up my notes"), None, "code: the project path and the classifier");
    assert_eq!(asks_for_a_document("How do I make a Jupyter notebook?"), None);
    assert_eq!(asks_for_a_document("Make a .py file that plots a sine wave"), None, "code: the project path and the classifier");
    assert_eq!(asks_for_a_document("Write a LaTeX formula for the area of a circle"), None);
    // A picture kind asked for is the picture's job, whatever tool draws it.
    let route = route_of("Make a Graphviz diagram of the login flow as a PNG");
    assert_eq!((route["route"].clone(), route["rescued"].clone()), (json!("develop"), Value::Null), "{route}");
}

#[test]
fn binary_file_advice_preserves_a_model_command() {
    let route_of = |text: &str| {
        let mut routes = Routes::new();
        let mut body = json!({"user_message": text, "model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": text}]});
        let mut never = |_: Value, _: bool| -> Result<Value, AgentError> { Ok(json!({"route": "command", "command": "true"})) };
        let mut idle = Script::new(vec![]);
        route_request(&mut body, false, None, Some(&mut never), &mut routes, None, &mut idle).unwrap().unwrap()
    };
    for text in [
        "Create a SQLite database of a small library: books, members, loans, with some sample rows, and tell me how to open it.",
        "Make a .db file with a table of my plants",
        "Make a zip archive with three text files of haiku",
        "Create a tar.gz of a folder with a README and a LICENSE",
        "Generate a binary file of 1024 random bytes",
        "Crea un database SQLite di una piccola biblioteca con libri, soci e prestiti",
        "Fammi un archivio zip con tre file di testo",
    ] {
        assert!(di::asks_for_program_made_file(text), "{text}");
        let route = route_of(text);
        assert_eq!((route["route"].clone(), route["source"].clone(), route["rescued"].clone()),
                   (json!("command"), json!("model"), Value::Null), "{text}: {route}");
    }
    for text in [
        "Write an SQL file that creates those same tables and inserts the sample rows.",
        "How do I open a SQLite database?",
        "Make a PDF invoice for 3 hours of consulting",
        "Make an EPUB of a three-chapter short story about a lighthouse.",
        "Build a web app with a SQLite database for my recipes",
    ] {
        assert!(!di::asks_for_program_made_file(text), "{text}");
    }
}

#[test]
fn edits_and_unrelated_builds_after_delivery_get_separate_contracts() {
    let mut errors = Vec::new();
    for (first, next, expected_continuation) in [
        ("Create a Python app for inventory", "Make the button blue", true),
        ("Create a Python app for inventory", "Write a test for the script", true),
        ("Create a Python app for inventory", "Write a helper script for this project", true),
        ("Create a Python app for inventory", "It crashes when the file is missing, fix it", true),
        ("Create a Python app for inventory", "Build a Python script to convert miles to kilometers", false),
        ("Create a Python app for inventory", "Make me a countdown timer", false),
        ("Crea una app Python per il magazzino", "Crea una pagina web per il mio negozio", false),
        ("Crea una app Python per il magazzino", "Se manca il file si blocca, correggilo", true),
        ("Crea una app Python per il magazzino", "Scrivi uno script Python per convertire miglia in chilometri", false),
    ] {
        let mut routes = Routes::new();
        let mut decide = |_: Value, _: bool| Ok(Value::Object(empty_action("develop")));
        let mut stream = Script::new(vec![]);
        let mut messages = Vec::new();
        for text in [first, next] {
            messages.push(json!({"role":"user", "content": text}));
            let mut body = json!({"messages": messages, "user_message": text});
            let route = route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut stream).unwrap().unwrap();
            let contract = di::developer_request(&body, true, &routes).unwrap_or_default();
            if route["route"] != "develop" || (contract["continues"] == true) != (text == next && expected_continuation) {
                errors.push(format!("{text}: {} / continues={}", route["route"], contract["continues"]));
            }
            messages.push(json!({"role":"assistant", "content":"Delivered."}));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn classifier_keeps_the_current_turn_when_multibyte_history_would_fill_light() {
    let long = "\u{10ffff}".repeat(HISTORY_CHARS);
    let current = format!("please explain {}", "\u{10ffff}".repeat(CURRENT_HEAD_CHARS + CURRENT_TAIL_CHARS));
    let mut history = vec![json!({"role": "assistant", "content": long}); HISTORY_MESSAGES];
    history.push(json!({"role": "user", "content": current}));
    let body = payload(&json!(history), &json!(ROUTER_MODEL), false, &json!(false)).unwrap();
    assert_eq!(body["messages"].as_array().unwrap().last().unwrap()["content"], current);
    assert!(body.to_string().len() < 32768 - 4096, "serialized classifier request: {} bytes", body.to_string().len());
}

#[test]
fn compact_router_uses_one_stable_prefix_and_constrained_decisions() {
    let make = |q: &str| compact_payload(&json!([{"role":"user","content":q}]), &json!(ROUTER_MODEL), false).unwrap();
    let ordinary = make("How tall is the mountain?");
    let restricted = make("Niente codice, spiegami il teorema.");
    assert_eq!(ordinary["messages"][0], restricted["messages"][0]);
    assert!(ordinary.get("tools").is_none());
    assert_eq!(ordinary["think"], false);
    let allows_command = |r: &Value| r["format"]["oneOf"].as_array().unwrap().iter().any(|b|
        b["properties"]["route"]["enum"].as_array().unwrap().contains(&json!("command")));
    assert!(allows_command(&ordinary));
    assert!(!allows_command(&restricted));
    // Keep the shared classifier prefix compact.
    assert!(ordinary["messages"][0]["content"].as_str().unwrap().len() < 900);
}

/// Quick check «extraction» (rc.12-rc.14): «Restituisci soltanto un oggetto JSON …» routed to file, where the model
/// answers with the JSON and calls no tool, and the person gets «nessun file salvato». With the switch on
/// (`format_answers_in_chat` in arc-settings.json) the router reads that an answer to read in the chat is chat
/// whatever its format; off, the prompt is the one before the switch, byte for byte. On by default since
/// 0.6.0-rc.15 (founder 2026-12-09).
#[test]
fn the_router_keeps_format_answers_in_chat_only_with_the_switch() {
    let today = router_system(false);
    let on = router_system(true);
    assert!(today.contains("file: create or edit a downloadable document; give its format. "));
    assert!(!today.contains("JSON"));
    assert!(on.contains("JSON") && on.contains("YAML") && on.contains("table"), "{on}");
    assert!(on.contains("file: create or edit a downloadable document"), "file stays a route: {on}");
    assert!(on.len() < 900, "the router's prompt stays short: {}", on.len());
    let make = |q: &str| compact_payload(&json!([{"role":"user","content":q}]), &json!(ROUTER_MODEL), false).unwrap();
    assert_eq!(make("How tall is the mountain?")["messages"][0]["content"], json!(on), "no settings file: the switch is on");
}

#[test]
fn project_followups_requesting_new_behavior_stay_with_the_project() {
    for phrase in ["I'd like the names to include elapsed time.", "Vorrei che i nomi includessero il tempo trascorso."] {
        let mut routes = Routes::new();
        let mut stream = Script::new(vec![]);
        let mut body = json!({"messages":[{"role":"user","content":"Build a timer app."}]});
        let mut recorded = |_: Value, _: bool| Ok(Value::Object(empty_action("develop")));
        route_request(&mut body, false, None, Some(&mut recorded), &mut routes, None, &mut stream).unwrap();
        body["messages"].as_array_mut().unwrap().push(json!({"role":"user","content":phrase}));

        let actual = route_request(&mut body, false, None, Some(&mut recorded), &mut routes, None, &mut stream).unwrap().unwrap();
        assert_eq!(actual["source"], "model");
        let contract = crate::developer_runtime::project_request(&body, &routes);
        assert_eq!(contract["continues"], true, "{phrase}: {contract}");
    }
}

#[test]
fn compact_router_reads_fragmented_decisions_and_preserves_command_inputs() {
    let messages = json!([{"role":"user","content":"Check this list"}]);
    let mut stream = Script::new(vec![
        vec![json!({"message":{"content":"{\"route\":"}}), json!({"message":{"content":"\"command\"}"},"done":true})],
        call("run_command", json!({"command":"wc -l in/list.txt","inputs":[{"name":"list.txt","text":"a\nb\n"}]})),
    ]);
    let result = compact_action(&messages, &json!(ROUTER_MODEL), false, 90.0, &mut stream).unwrap();
    assert_eq!(result["command"], "wc -l in/list.txt");
    assert_eq!(result["inputs"][0]["name"], "list.txt");
    assert_eq!(stream.sent[1]["tools"], json!([run_command_tool()]));
    assert!(stream.sent.iter().all(|p| p["think"] == false));
    let mut invalid = Script::new(vec![text_reply("there is no route here")]);
    assert!(compact_action(&messages, &json!(ROUTER_MODEL), false, 90.0, &mut invalid).is_err());
}

#[test]
fn column_edits_continue_a_tabular_file_only() {
    for (prior, phrase, want) in [
        ("Make a CSV file of trees.", "Add a column for height.", Some("csv")),
        ("Crea un foglio Excel di alberi.", "Aggiungi una colonna per l'altezza.", Some("xlsx")),
        ("Write a text file about trees.", "Add a column for height.", None),
        ("Make a CSV file of trees.", "How do I add a column?", None),
        ("Make a CSV file of trees.", "Add a column to my web page.", None),
    ] {
        let mut stream = Script::new(vec![]);
        let mut routes = Routes::new();
        let mut file = |_: Value, _: bool| Ok(json!({"route":"file","file_format":asks_for_a_document(prior).unwrap()}));
        let mut body = json!({"messages":[{"role":"user","content":prior}]});
        route_request(&mut body, false, None, Some(&mut file), &mut routes, None, &mut stream).unwrap();
        body["messages"].as_array_mut().unwrap().push(json!({"role":"user","content":phrase}));
        let mut decide = |messages: Value, _: bool| {
            assert!(messages.to_string().contains(prior), "{messages}");
            Ok(match want { Some(format) => json!({"route":"file","file_format":format}), None => Value::Object(empty_action("chat")) })
        };
        let result = route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut stream).unwrap().unwrap();
        assert_eq!(result["file_format"].as_str().filter(|s| !s.is_empty()), want, "{phrase}: {result}");
    }
}

#[test]
fn compact_primer_and_turn_share_the_prefix_and_request_no_thinking() {
    let mut script = Script { compact: true, thinks: true, ..Script::new(vec![text_reply(""), text_reply(r#"{"route":"chat"}"#)]) };
    prime_router(&mut script).unwrap();
    let messages = json!([{"role":"user","content":"Tell me something about a museum."}]);
    let route = compact_action(&messages, &json!(ROUTER_MODEL), false, 90.0, &mut script).unwrap();
    assert_eq!(route["route"], "chat");
    assert_eq!(script.sent.len(), 2);
    assert_eq!(script.sent[0]["messages"][1]["content"], crate::task_loop::prewarm::MARK);
    assert_eq!(script.sent[0]["messages"][0], script.sent[1]["messages"][0]);
    assert_eq!(script.sent[0]["format"], script.sent[1]["format"]);
    assert!(script.sent.iter().all(|p| p["think"] == false));
}

/// rc.12's quick check (2026-12-08 23:09): on llama.cpp b12977 Gemma 4 E4B reasons under a JSON schema even with
/// `enable_thinking` false, spent the 64 tokens before any JSON and the route failed («could not route this
/// message»). A thinking budget of 0, which the engine forwards, closes it: «Scrivi soltanto PRONTO.» then took 21
/// tokens; Qwen4 35B-A3B answers the same with or without it.
#[test]
fn the_compact_route_and_its_primer_allow_no_thinking_tokens() {
    let mut script = Script { compact: true, ..Script::new(vec![text_reply(""), text_reply(r#"{"route":"chat"}"#)]) };
    prime_router(&mut script).unwrap();
    compact_action(&json!([{"role":"user","content":"Scrivi soltanto PRONTO."}]), &json!(ROUTER_MODEL), false, 90.0, &mut script).unwrap();
    assert_eq!(script.sent.len(), 2);
    assert!(script.sent.iter().all(|p| p["options"]["thinking_budget_tokens"] == 0), "{:?}", script.sent);
}

#[test]
fn a_single_resident_can_read_the_compact_prefix_using_idle_prewarm() {
    assert!(router_may_prime_at(&fake_engine_protocol("one", 2, true)));
}

#[test]
fn compact_classification_bounds_only_the_route_not_command_preparation() {
    let messages = json!([{"role":"user","content":"Inspect this input"}]);
    let mut stream = Script::new(vec![
        text_reply(r#"{"route":"command"}"#),
        call("run_command", json!({"command":"wc -l in/list.txt","inputs":[{"name":"list.txt","text":"line"}]})),
    ]);
    compact_action(&messages, &json!(ROUTER_MODEL), false, 90.0, &mut stream).unwrap();
    assert_eq!(stream.sent[0]["options"]["num_predict"], 64);
    assert!(stream.sent[1]["options"]["num_predict"].is_null());
}

/// rc.12 quick check: Gemma 4 E4B routed «Scrivi soltanto PRONTO.» as command, then wrote no command, and the
/// message failed with invalid_response. A command route that runs no command answers in the chat.
#[test]
fn a_command_route_that_writes_no_command_answers_in_the_chat() {
    let messages = json!([{"role":"user","content":"Scrivi soltanto PRONTO."}]);
    for follow_up in [text_reply("PRONTO"), text_reply("")] {
        let mut stream = Script::new(vec![text_reply(r#"{"route":"command"}"#), follow_up]);
        let result = compact_action(&messages, &json!(ROUTER_MODEL), false, 90.0, &mut stream).unwrap();
        assert_eq!(result["route"], "chat", "{result}");
        assert_eq!(result["reply"], "answer", "{result}");
    }
}

#[test]
fn compact_development_requires_runtime_without_forcing_a_project_or_assuming_an_archive() {
    let schema = |q: &str, project| compact_payload(&json!([{"role":"user","content":q}]), &json!(ROUTER_MODEL), project).unwrap()["format"].clone();
    let ordinary = schema("Can you build a small utility?", false);
    let branches = ordinary["oneOf"].as_array().expect("route-specific constraints");
    let development = branches.iter().find(|b| b["properties"]["route"]["enum"] == json!(["develop"])).unwrap();
    assert_eq!(development["required"], json!(["route","runtime","delivery"]));
    assert_eq!(development["properties"]["delivery"]["enum"], json!(["auto","project_zip"]));
    assert!(development["properties"]["runtime"]["enum"].as_array().unwrap().contains(&json!("unknown")));
    assert_eq!(schema("Add a test",true)["oneOf"],json!([development]));
    for b in branches.iter().filter(|b| *b != development) {
        assert!(b["properties"].get("runtime").is_none());
        assert!(b["properties"].get("delivery").is_none());
        assert_eq!(b["additionalProperties"],false);
    }
    let restricted = schema("Niente codice, spiegami il teorema.", false);
    assert!(!restricted.to_string().contains("\"develop\""));
    assert!(!restricted.to_string().contains("\"command\""));
}

#[test]
fn native_startup_primes_the_default_chat_once_without_a_route_or_a_personal_turn() {
    let mut script = Script { one: true, compact: true, ..Script::new(vec![text_reply("")]) };
    let kind = prime_for_slot(&mut script, true, || {
        Some(crate::chat_v1::runner::primer_body(CHAT_MODELS[0], "high", Some(3), true, "Europe/Rome"))
    }).unwrap();
    assert_eq!(kind, "native chat");
    assert_eq!(script.sent.len(), 1);
    let warm = &script.sent[0];
    assert_eq!(warm["model"], CHAT_MODELS[0]);
    let names = warm["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!(names, ["start_project", "write_file", "ask_person", "get_current_timestamp", "calculate_timestamp",
                       "cerca_sessioni", "ricorda", "search_web", "fetch_url"]);
    assert_eq!(warm["messages"].as_array().map(Vec::len), Some(2));
    assert_eq!(warm["messages"][1]["content"], crate::task_loop::prewarm::MARK);
    assert_eq!(warm["think"], "high");
    assert_eq!(warm["options"]["earendel_internal"], true);
    assert!(warm["format"].is_null());
    assert!(warm["options"][earendel_job::ollama::PERSON_MARK].is_null());
}

#[test]
fn post_job_two_model_and_missing_chat_keep_the_classifier_primer() {
    for (startup, one) in [(false, true), (true, false), (true, true)] {
        let mut script = Script { one, compact: true, ..Script::new(vec![text_reply("")]) };
        let kind = prime_for_slot(&mut script, startup, || {
            assert!(one && startup, "no lookup for another slot or after a job");
            None
        }).unwrap();
        assert_eq!(kind, "classifier");
        assert_eq!(script.sent.len(), 1);
        assert!(script.sent[0]["format"].is_object());
        assert_eq!(script.sent[0]["think"], false);
    }
}

#[test]
fn startup_primer_respects_the_web_default_and_the_selected_reasoning_level() {
    let warm = crate::chat_v1::runner::primer_body(CHAT_MODELS[1], "off", None, false, "UTC");
    assert_eq!(warm["think"], false);
    assert_eq!(warm["model"], CHAT_MODELS[1]);
    let tools = warm["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 7);
    assert!(!tools.iter().any(|t| crate::chat_v1::web::is_tool(t["function"]["name"].as_str().unwrap())));
    assert!(!tools[0]["function"]["description"].as_str().unwrap().contains("use_app"));
}
