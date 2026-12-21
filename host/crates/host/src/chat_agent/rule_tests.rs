//! The rules that settle a clear chat question without the classifier, the classifier's cost, and the
//! chat's adaptive thinking level (live final26, 2026-11-01: a three-line question waited 11.6 s for
//! the router and 20 s of «Profondo» reasoning on warm Heavy before its first word).

use super::*;

struct Recorder {
    sent: Vec<Value>,
}

impl ModelStream for Recorder {
    fn start(&mut self, payload: &Value, _timeout: f64) -> Result<(), StreamError> {
        self.sent.push(payload.clone());
        Ok(())
    }
    fn next_chunk(&mut self) -> Result<Option<Value>, StreamError> {
        Ok(Some(json!({"message": {"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "reply", "arguments": {"kind": "answer"}}}]}, "done": true})))
    }
}

fn user(text: &str) -> Value {
    json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": text}]})
}

fn routed(body: &mut Value, project_mode: bool, routes: &mut Routes) -> (Option<Value>, usize) {
    routed_action(body, project_mode, routes, Value::Object(empty_action("develop")))
}

fn routed_action(body: &mut Value, project_mode: bool, routes: &mut Routes, action: Value) -> (Option<Value>, usize) {
    let mut asked = 0;
    let mut decide = |_: Value, _: bool| {
        asked += 1;
        Ok(action.clone())
    };
    let mut idle = Recorder { sent: Vec::new() };
    let route = route_request(body, project_mode, None, Some(&mut decide), routes, None, &mut idle).unwrap();
    (route, asked)
}

/// final26: «In tre righe: …mutex e un semaforo?» waited 11.6 s for the classifier although the
/// keyword route already said chat. A clear question in a plain chat is settled by the rules.
#[test]
fn a_chat_decision_on_clear_questions_is_recorded_once() {
    for text in [
        "In tre righe: che differenza pratica c'è tra un mutex e un semaforo?",
        "Che differenza c'è tra un mutex e un semaforo?",
        "Perché il cielo è blu?",
        "How does a hash map work?",
        "What's the difference between TCP and UDP?",
        "e quale conviene adesso?",
        "Ciao",
        "Grazie mille!",
        "thanks",
    ] {
        let mut routes = Routes::new();
        let mut body = user(text);
        let (route, asked) = routed_action(&mut body, false, &mut routes, Value::Object(empty_action("chat")));
        let route = route.unwrap_or_else(|| panic!("{text}: no route"));
        assert_eq!(asked, 1, "{text}: the classifier was asked");
        assert_eq!((route["route"].as_str(), route["source"].as_str(), route["keyword"].as_str()), (Some("chat"), Some("model"), Some("chat")), "{text}");
        assert_eq!(body[ROUTE_KEY], route, "{text}: the route travels in the body");
        assert_eq!(di::route_of(&body, None, &routes).unwrap().value["source"], json!("model"), "{text}");
    }
}

#[test]
fn work_requests_files_and_questions_reach_the_selected_classifier() {
    // A request to make a program is settled by rule now, and always as a project (2026-11-25).
    for text in [
        "costruiscimi un gioco snake in rust",
        "Puoi scrivermi uno script che rinomina le foto?",
        "Mi fai un'app per le bollette?",
        "Can you write a program that counts words?",
        "Scrivi un programma in Rust. Come lo chiamiamo?",
    ] {
        let mut routes = Routes::new();
        let (route, asked) = routed(&mut user(text), false, &mut routes);
        assert_eq!((asked, route.unwrap()["route"].clone()), (1, json!("develop")), "{text}");
    }
    // A document in a named format is the file path by rule (2026-11-29, document_formats_survive_the_model_file_decision).
    let (route, asked) = routed_action(&mut user("Fammi un PDF con il menù della cena"), false, &mut Routes::new(), json!({"route":"file","file_format":"pdf"}));
    assert_eq!((asked, route.unwrap()["route"].clone()), (1, json!("file")));
    for text in [
        "Come converto video.mov in mp4?",
        "Cosa c'è in ~/Desktop/note.txt?",
        "Converti",
        "Spiegami il codice del progetto ricette",
    ] {
        let mut routes = Routes::new();
        let (_, asked) = routed(&mut user(text), false, &mut routes);
        assert_eq!(asked, 1, "{text}: settled by the rules");
    }
    let mut attached = user("Quanto dura questo video?");
    attached["files"] = json!([{"type": "file", "id": "f1", "name": "gita.mov"}]);
    assert_eq!(routed(&mut attached, false, &mut Routes::new()).1, 1, "a question about an attachment");
    let mut image = json!({"messages": [{"role": "user", "content": [{"type": "text", "text": "Cosa vedi?"}, {"type": "image_url", "image_url": {"url": "data:image/png;base64,AA"}}]}]});
    assert_eq!(routed(&mut image, false, &mut Routes::new()).1, 1, "a question about an image");
    let mut delivered = user("come faccio a lanciarlo su un'altra cartella?");
    delivered[DELIVERED_KEY] = json!({"root": "/x", "files": ["conta.py"]});
    assert_eq!(routed(&mut delivered, false, &mut Routes::new()).1, 1, "a question in a chat with a delivered project");
    let mut remembered = Routes::new();
    remembered.remember("mi scrivi un programma python che conta le parole?", json!({"route": "develop", "runtime": "python"}));
    let mut project = json!({"messages": [{"role": "user", "content": "mi scrivi un programma python che conta le parole?"},
                                          {"role": "assistant", "content": "Fatto."},
                                          {"role": "user", "content": "perché non conta le righe vuote?"}]});
    assert_eq!(routed(&mut project, false, &mut remembered).1, 1, "a question in a chat whose project this host started");
    assert_eq!(routed(&mut user("Perché il cielo è blu?"), true, &mut Routes::new()).1, 1, "the Progetto switch");
}

#[test]
fn tool_routing_has_no_length_cap_and_uses_the_selected_model() {
    for model in CHAT_MODELS {
        let mut body = json!({"model": model, "messages": [{"role": "user", "content": "un gioco snake in rust, ci pensi tu?"}]});
        let mut stream = Recorder { sent: Vec::new() };
        let route = route_selected(&mut body, false, None, None, &mut Routes::new(), None, &mut stream);
        let route = route.unwrap().unwrap();
        assert_eq!(route["model"], json!(model), "{model}");
        assert_eq!(stream.sent.len(), 1, "{model}: one call, no retry");
        let sent = &stream.sent[0];
        assert_eq!(sent["model"], json!(model), "{model}");
        assert_eq!(sent["think"], json!(false), "{model}");
        assert!(sent["options"].get("num_predict").is_none(), "{model}: no output cap that cuts a long call");
        assert!(sent["options"].get("thinking_budget_tokens").is_none());
    }
    assert_eq!(agent_model(&json!({"model": "qwen3.8:27b"})), "qwen3.8:27b");
    assert_eq!(ROUTER_MODEL, "qwen3.5:9b");
}

/// One bench/routing case as the router sees it: the earlier turns, attachments as files, and a
/// delivered project when the case carries the project note.
fn bench_cases() -> Vec<(String, String, String, Vec<String>, Value)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../bench/routing");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let rows = value.as_array().cloned().or_else(|| value["requests"].as_array().cloned()).unwrap_or_default();
        let set = path.file_stem().unwrap().to_string_lossy().to_string();
        for row in rows {
            let mut messages: Vec<Value> = row["history"].as_array().cloned().unwrap_or_default();
            messages.push(json!({"role": "user", "content": row["text"].as_str().unwrap_or("")}));
            let mut body = json!({"model": "qwen3.6:35b-coding", "messages": messages});
            if let Some(names) = row["attachments"].as_array().filter(|a| !a.is_empty()) {
                body["files"] = Value::Array(names.iter().enumerate().map(|(i, n)| json!({"type": "file", "id": format!("eval-{i}"), "name": n})).collect());
            }
            if row["note"].as_str().is_some_and(|n| !n.is_empty()) {
                body[DELIVERED_KEY] = json!({"root": "/progetto", "files": ["main.py"]});
            }
            let expected = &row["expected"];
            let route = expected["route"].as_str().unwrap_or("").to_string();
            let accept = expected["accept"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            out.push((set.clone(), row["id"].as_str().unwrap_or("").to_string(), route, accept, body));
        }
    }
    out
}

/// bench/routing, all 376 cases: the rules settle only cases whose expected path is the chat, and
/// every other case reaches the classifier as before. `cargo test … -- --nocapture` prints the
/// counts per expected path.
#[test]
fn the_rules_settle_no_bench_routing_case_on_a_wrong_path() {
    let cases = bench_cases();
    assert_eq!(cases.len(), 376);
    let mut by: std::collections::BTreeMap<String, [usize; 3]> = Default::default();
    let mut wrong = Vec::new();
    for (set, id, expected, accept, body) in &cases {
        let decided = rule_route(body, None, &Routes::new()).unwrap();
        let counts = by.entry(expected.clone()).or_default();
        counts[0] += 1;
        match decided {
            None => counts[2] += 1,
            Some(route) if route == expected || accept.iter().any(|a| a == route) => counts[1] += 1,
            Some(route) => wrong.push(format!("{set}/{id}: {expected} -> {route}")),
        }
    }
    for (path, [n, rule, classifier]) in &by {
        println!("ROUTING {path}: {n} cases, rules {rule}, classifier {classifier}");
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    assert_eq!(by["develop"][0], 127);
    assert!(by["chat"][1] >= 40, "{by:?}");
    assert_eq!(by["develop"][1] + by["file"][1], 0, "{by:?}");
    // A count or a sum over an attached CSV (r11, k06, k12) is answered exactly in the chat since the
    // chat filter computes table figures (2026-11-02); those cases accept the chat. No other command.
    assert!(by["command"][1] <= 3, "{by:?}");
}

/// The chat's thinking when the person has not chosen a level: none for a greeting or a short plain
/// or brief question, more for code, maths or several steps, the deepest when asked for. Until
/// 2026-11-25 a plain question got «minimo» (128 tokens): 3.0 s before every first word on Light.
#[test]
fn the_adaptive_thinking_level_follows_the_question() {
    let cases: &[(&str, &str)] = &[
        ("Ciao", "spento"),
        ("Grazie mille!", "spento"),
        ("thanks!", "spento"),
        ("In tre righe: che differenza pratica c'è tra un mutex e un semaforo?", "spento"),
        ("Qual è la capitale del Canada?", "spento"),
        ("What is a hash map?", "spento"),
        ("In breve: cos'è Kubernetes?", "spento"),
        ("Briefly, what's the difference between TCP and UDP?", "spento"),
        ("Rispondi in una parola: Roma è in Italia?", "spento"),
        ("Perché questo codice va in panic? ```let v = vec![1]; v[3];```", "medio"),
        ("Why does my Rust code say \"borrowed value does not live long enough\"?", "medio"),
        ("Calcola la derivata di x^2 * sin(x)", "medio"),
        ("Solve 3x + 5 = 20 for x", "medio"),
        ("Confronta Rust, Go e Zig per un server web: pro e contro di ciascuno", "medio"),
        ("Compare PostgreSQL and SQLite for a small app, pros and cons", "medio"),
        ("Fammi un piano di allenamento di 8 settimane per la maratona", "medio"),
        ("Pensaci bene: conviene il mutuo fisso o variabile?", "alto"),
        ("Think carefully: is it better to rent or buy a flat?", "alto"),
        ("Spiegami passo passo come funziona l'handshake TCP", "alto"),
        ("Analizza questo algoritmo e calcola la sua complessità", "alto"),
        ("Pensaci bene, ma rispondi in breve: quale linguaggio per un'app desktop?", "alto"),
        // Brief, but on code or on what a program prints: a short reasoning still.
        ("In una riga: cosa stampa print(3 // 2)?", "minimo"),
        ("Briefly, why does this SQL query return duplicates?", "minimo"),
        // A web search never drops to «minimo»: 128 tokens then «Ora rispondo.» end the turn before
        // a tool round (131-280 tokens each on final26) and Heavy answers from memory (final27).
        ("Controlla online l'orario del prossimo treno per Bologna, in una riga.", "basso"),
        ("Cerca su internet chi ha scritto Il Gattopardo", "basso"),
        ("Search the web for the latest stable Rust release, briefly.", "basso"),
        ("Cerca in rete e confronta i pro e contro di due editor di testo", "medio"),
    ];
    for (text, level) in cases {
        assert_eq!(adaptive_thinking_level(text), *level, "{text}");
    }
    let letter = "Ho ricevuto questa lettera dal condominio e vorrei capire cosa mi chiedono. ".repeat(6);
    assert_eq!(adaptive_thinking_level(&letter), "basso", "a longer plain message");
    assert_eq!(adaptive_thinking_level(&"parola ".repeat(300)), "medio", "a very long message");
}

fn live_router(url: &str) -> OllamaHttp {
    // Match NativeRouteModel, including compact routing and the engine memory mode.
    OllamaHttp::new(url).probing_router()
}

#[test]
fn live_probes_use_the_engine_routing_protocol() {
    for (mode, compact) in [("one", true), ("two", false)] {
        let mut router = live_router(&super::tests::fake_engine_protocol(mode, 1, compact));
        assert_eq!(router.compact_router(), compact);
        assert_eq!(router.one_model(), mode == "one");
    }
}

/// The live measure of the routing sets through this host's router, using the same engine
/// capabilities as chat: `EARENDEL_LIVE_ROUTING=<out.jsonl> cargo test -p earendel-host --lib live_routing_sets
/// -- --ignored`, with the engine on 127.0.0.1:11434 and no other model job. One JSON line per case:
/// set, id, expected route and runtime, the route chosen, who chose it and the time.
#[test]
#[ignore]
fn live_routing_sets() {
    let Ok(out) = std::env::var("EARENDEL_LIVE_ROUTING") else { return };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../bench/routing");
    let only: Vec<String> = std::env::var("EARENDEL_LIVE_ROUTING_SETS").unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(str::to_string).collect();
    let mut lines = Vec::new();
    for set in ["requests", "heldout-h1", "heldout-h1-en", "attachments-a1", "attachments-r1", "commands-c1", "followups-f1"] {
        if !only.is_empty() && !only.iter().any(|s| s == set) {
            continue;
        }
        let value: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("{set}.json"))).unwrap()).unwrap();
        let rows = value.as_array().cloned().or_else(|| value["cases"].as_array().cloned()).or_else(|| value["requests"].as_array().cloned()).unwrap_or_default();
        let ids: Vec<String> = std::env::var("EARENDEL_LIVE_ROUTING_IDS").unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(str::to_string).collect();
        for row in rows {
            if !ids.is_empty() && !ids.iter().any(|i| row["id"].as_str() == Some(i.as_str())) {
                continue;
            }
            let text = row["text"].as_str().unwrap_or("");
            let files: Vec<Value> = row["attachments"].as_array().cloned().unwrap_or_default().iter().enumerate()
                .map(|(i, name)| json!({"type": "file", "id": format!("eval-{i}"), "name": name})).collect();
            let mut messages: Vec<Value> = row["history"].as_array().cloned().unwrap_or_default();
            messages.push(json!({"role": "user", "content": text}));
            let chat = std::env::var("EARENDEL_LIVE_ROUTING_CHAT").unwrap_or_else(|_| "qwen3.6:35b-coding".into());
            let mut body = json!({"model": chat, "messages": messages, "files": files});
            let mut routes = Routes::new();
            let mut stream = live_router(&std::env::var("EARENDEL_LIVE_ROUTING_URL").unwrap_or_else(|_| earendel_address::url()));
            let started = monotonic();
            let route = route_request(&mut body, false, None, None, &mut routes, None, &mut stream);
            let seconds = monotonic() - started;
            let (chosen, runtime, source) = match &route {
                Ok(Some(r)) => (r["route"].clone(), r["runtime"].clone(), r["source"].clone()),
                Ok(None) => (json!("none"), Value::Null, Value::Null),
                Err(e) => (json!(format!("error: {e:?}")), Value::Null, Value::Null),
            };
            let expected = if row["expected"].is_string() { json!({"route": row["expected"]}) } else { row["expected"].clone() };
            let line = json!({"set": set, "id": row["id"], "expected": expected, "route": chosen, "runtime": runtime, "source": source, "router": agent_model(&body), "seconds": (seconds * 100.0).round() / 100.0});
            println!("{line}");
            lines.push(line.to_string());
        }
    }
    std::fs::write(&out, lines.join("\n") + "\n").unwrap();
}

/// One scripted answer per classifier call, recording whether each call thought. Its model is one
/// measured to route better when it reasons first (`router_thinks`), so the thinking confirmation
/// these tests pin can run.
struct Answers {
    replies: Vec<Value>,
    thinks: Vec<bool>,
}

impl ModelStream for Answers {
    fn router_thinks(&mut self) -> bool {
        true
    }
    fn start(&mut self, payload: &Value, _timeout: f64) -> Result<(), StreamError> {
        self.thinks.push(payload["think"] == json!(true));
        Ok(())
    }
    fn next_chunk(&mut self) -> Result<Option<Value>, StreamError> {
        let call = self.replies.get(self.thinks.len() - 1).cloned().unwrap_or(json!({"name": "reply", "arguments": {"kind": "answer"}}));
        Ok(Some(json!({"message": {"role": "assistant", "content": "", "tool_calls": [{"function": call}]}, "done": true})))
    }
}

#[test]
fn one_structured_choice_stands_with_or_without_attachments() {
    // check.sh turns the classifier off (EARENDEL_AGENT_OFF=1): there is no quick choice to test.
    let develop = json!({"name": "start_project", "arguments": {"runtime": "python", "graphical": false, "desktop": false}});
    let answer = json!({"name": "reply", "arguments": {"kind": "answer"}});
    let run = |body: &mut Value, replies: Vec<Value>| {
        let mut stream = Answers { replies, thinks: Vec::new() };
        let route = route_selected(body, false, None, None, &mut Routes::new(), None, &mut stream).unwrap().unwrap();
        (route["route"].as_str().unwrap_or("").to_string(), stream.thinks)
    };
    // A quick «chat»: one call, no thinking.
    let mut chat = user("Vorrei imparare a programmare, da dove comincio secondo te e perché proprio da lì");
    assert_eq!(run(&mut chat, vec![answer.clone()]), ("chat".to_string(), vec![false]));
    // A quick «project» is checked with thinking, which decides.
    let mut maybe = user("Vorrei imparare a programmare, da dove comincio secondo te e perché proprio da lì");
    assert_eq!(run(&mut maybe, vec![develop.clone(), answer.clone()]), ("develop".to_string(), vec![false]));
    let mut build = user("Un programma che rinomina le foto per data, si può?");
    assert_eq!(run(&mut build, vec![develop.clone(), develop.clone()]).1, vec![false]);
    // With an attachment other than a text document even a quick «chat» is decided with thinking;
    // on a text document it stands when the message asks for no work.
    let mut attached = user("che cosa c'è qui dentro, a grandi linee, secondo te");
    attached["files"] = json!([{"type": "file", "id": "f1", "name": "note.zip"}]);
    assert_eq!(run(&mut attached, vec![answer.clone(), answer.clone()]).1, vec![false]);
    let mut document = user("che cosa c'è qui dentro, a grandi linee, secondo te");
    document["files"] = json!([{"type": "file", "id": "f1", "name": "note.pdf"}]);
    assert_eq!(run(&mut document, vec![answer.clone(), answer]).1, vec![false]);
}

/// Live final28c (2026-11-03): a question on a long attached text routed in 12,966 and 15,112 ms,
/// because every turn with an attachment had a thinking call after the quick «chat». A question that
/// asks for no work (no work word, no other sign of work) keeps the quick «chat»; the three commands
/// on attachments the quick call kept in the chat on 2026-11-02 (bench/routing commands-c1) keep both
/// calls, as does any turn with a work word.
#[test]
fn an_attachment_question_without_work_routes_in_one_quick_call() {
    let answer = json!({"name": "reply", "arguments": {"kind": "answer"}});
    let calls = |text: &str, name: &str| {
        let mut body = user(text);
        body["files"] = json!([{"type": "file", "id": "eval-0", "name": name}]);
        let mut stream = Answers { replies: vec![answer.clone(), answer.clone()], thinks: Vec::new() };
        let route = route_selected(&mut body, false, None, None, &mut Routes::new(), None, &mut stream).unwrap().unwrap();
        (route["route"].as_str().unwrap_or("").to_string(), stream.thinks)
    };
    // The first is settled by the rules (one question on a document); the second asks the classifier.
    for (text, name) in [("Chi diresse il restauro della torre?", "relazione.pdf"),
                         ("Chi racconta la storia? In quale città vive la famiglia? Rispondi in tre righe.", "cronaca.txt")] {
        let (route, thinks) = calls(text, name);
        assert_eq!(route, "chat", "{text}");
        assert!(!thinks.contains(&true), "{text}: no thinking call ({thinks:?})");
    }
    for (text, name) in [("Converti questa immagine in JPG", "schema.png"),
                         ("Quanti utenti unici ci sono nel log?", "accessi.log"),
                         ("Scrivimi un programma che riassume questo documento", "relazione.pdf")] {
        assert_eq!(calls(text, name).1, vec![false], "{text}: still decided with thinking");
    }
    // A count on an attached table is settled by the rules (the chat computes the figures, accepted
    // for this case since 2026-10-19), never by the quick call alone.
    assert_eq!(calls("Quante righe ci sono in questo CSV?", "ordini.csv"), ("chat".to_string(), vec![false]));
}

#[test]
fn compound_questions_with_attachments_go_through_one_model_decision() {
    let routed_on = |text: &str, name: &str, history: bool| {
        let mut body = user(text);
        let file = json!([{"type": "file", "id": "doc-0", "name": name}]);
        if history {
            body["messages"] = json!([{"role": "user", "content": "Ecco il diario.", "files": file},
                                      {"role": "assistant", "content": "Letto."},
                                      {"role": "user", "content": text}]);
        } else {
            body["files"] = file;
        }
        let (route, asked) = routed_action(&mut body, false, &mut Routes::new(), Value::Object(empty_action("chat")));
        (route.and_then(|r| r["route"].as_str().map(str::to_string)), asked)
    };
    for (text, name, history) in [
        ("Nel file allegato diario-k7f2.txt: Dove nacque l'autrice? Quanti figli ebbe? Chi pubblicò il libro? Rispondi in tre righe.", "diario-k7f2.txt", false),
        ("In quale anno partì la spedizione? E chi la guidava? Rispondi in due righe.", "diario.md", true),
        ("Chi firmò il contratto? Quando scade? Spiega in breve le penali.", "contratto.pdf", false),
        ("Who wrote the report? Which city is it about? Answer in two lines.", "report.docx", false),
    ] {
        assert_eq!(routed_on(text, name, history), (Some("chat".to_string()), 1), "{text}");
    }
    for (text, name) in [
        ("Chi firmò il contratto? Poi salvalo in PDF.", "contratto.txt"),
        ("Quante righe ha il file? Scrivi uno script che le conti.", "note.txt"),
        ("Dove nacque l'autrice? Rispondi in tre righe.", "foto.png"),
        ("Chi lo ha scritto? Correggi gli errori di battitura.", "lettera.docx"),
    ] {
        assert_eq!(routed_on(text, name, false).1, 1, "{text}: still asks the classifier");
    }
}

fn file_choice(format: &str) -> impl FnMut(Value, bool) -> Result<Value, AgentError> + '_ {
    move |_: Value, _: bool| {
        let mut action = empty_action("file");
        action.insert("file_format".into(), json!(format));
        Ok(Value::Object(action))
    }
}

fn routed_as_file(text: &str) -> Value {
    let mut routes = Routes::new();
    let mut body = user(text);
    let mut decide = file_choice("json");
    let mut idle = Recorder { sent: Vec::new() };
    route_request(&mut body, false, None, Some(&mut decide), &mut routes, None, &mut idle).unwrap().unwrap_or_else(|| panic!("{text}: no route"))
}

#[test]
fn answer_format_advice_and_a_chat_decision_are_preserved() {
    for text in [
        "Documento sintetico: Ada ha 7 bulloni, Ivo ha 4 rondelle. Restituisci soltanto un oggetto JSON con chiavi bulloni e rondelle e i rispettivi numeri interi.",
        "Rispondi solo con un JSON con nome e età: Marco, 40 anni.",
        "Dammi in formato CSV queste righe: pane 2, latte 1.",
        "Rispondimi in YAML con la configurazione: porta 80, debug spento.",
        "Return only a JSON object with keys city and country for Paris.",
        "Answer in JSON: what are the three primary colours?",
    ] {
        assert!(asks_answer_in_format(text), "{text}");
        let (route, calls) = routed_action(&mut user(text), false, &mut Routes::new(), Value::Object(empty_action("chat")));
        assert_eq!(route.unwrap()["route"], "chat");
        assert_eq!(calls, 1);
    }
}

/// The other way: a file asked for in words (file, save, export, download, attachment) or a document
/// format stays a file.
#[test]
fn a_file_asked_for_stays_a_file() {
    for text in [
        "Create a JSON file with three sample users (name, email)",
        "Salvami in un file json la configurazione: porta 8080, debug attivo, lingua italiano",
        "Restituiscimi un file JSON con i dati: Ada 7, Ivo 4.",
        "Dammi un PDF con il programma della gita.",
        "Rispondi con un allegato CSV scaricabile con le spese.",
        "Esporta in JSON i contatti: Ada, Ivo.",
        "Return the data as a downloadable CSV.",
        "Dammi un foglio Excel con il budget in formato CSV.",
    ] {
        let route = routed_as_file(text);
        assert_eq!((route["route"].as_str(), route.get("rescued")), (Some("file"), None), "{text}");
    }
}

/// bench/routing: no case expected as a file is moved to the chat by the rule.
#[test]
fn no_bench_routing_file_case_is_moved_to_the_chat() {
    let mut files = 0;
    for (set, id, expected, _, body) in bench_cases() {
        if expected != "file" {
            continue;
        }
        files += 1;
        let mut action = empty_action("file");
        rescue_answer_format(&mut action, &di::current(&body));
        assert_eq!(action["route"], json!("file"), "{set}/{id}");
    }
    assert!(files >= 17, "{files}");
}

fn cloud(text: &str) -> Value {
    json!({crate::cloud_projects::JOB_KEY:"cloud/anthropic/claude-haiku-5-5","model": "cloud/anthropic/claude-haiku-5-5", "messages": [{"role": "user", "content": text}]})
}

#[test]
fn approved_cloud_chat_uses_the_cloud_classifier_and_clears_the_flag() {
    for mut body in [cloud("Continua pure con la spiegazione di prima"), cloud("Ok, e per lo streaming video quale conviene?"), {
        let mut flagged = user("Riassumimi in due righe quello che hai detto");
        flagged[crate::cloud_projects::JOB_KEY] = json!("cloud/anthropic/claude-haiku-5-5");
        flagged[CLOUD_KEY] = json!(true);
        flagged
    }] {
        let (route, asked) = routed_action(&mut body, false, &mut Routes::new(), Value::Object(empty_action("chat")));
        let route = route.unwrap();
        assert_eq!((route["route"].clone(), route["source"].clone(), asked), (json!("chat"), json!("model"), 1), "{body}");
        assert!(body.get(CLOUD_KEY).is_none(), "the flag never reaches the chat");
    }
    // The free rules still settle a clear question first.
    let mut clear = cloud("Che differenza c'è tra TCP e UDP?");
    assert_eq!(routed(&mut clear, false, &mut Routes::new()).0.unwrap()["source"], json!("model"));
    // Project mode is the person's own choice: it is still a project.
    let mut project = cloud("Continua pure con la spiegazione di prima");
    let (route, asked) = routed(&mut project, true, &mut Routes::new());
    assert_eq!((route.unwrap()["route"].clone(), asked), (json!("develop"), 1));
}

#[test]
fn explicit_cloud_project_does_not_wait_for_local_routing() {
    for (text, runtime) in [("Build a Rust CLI to compare sample logs", "rust"), ("Organize the monthly reports", "generic")] {
        let mut body = cloud(text);
        body[CLOUD_KEY] = json!("approved_project");
        let (route, calls) = routed(&mut body, true, &mut Routes::new());
        assert_eq!(calls, 0, "project and cloud actor have already been selected");
        let route = route.unwrap();
        assert_eq!(route["route"], "develop");
        assert_eq!(route["model"], "");
        assert_eq!(di::routed_contract(&di::current(&body), &route)["runtime"], runtime);
        assert!(body.get(CLOUD_KEY).is_none());
    }
    let mut download = after_delivery("Give me only the existing demo.html as a downloadable file.", &["demo.html"], true);
    download[DELIVERED_KEY]["unfinished"] = json!(true);
    download[DELIVERED_KEY]["unfinished_state"] = json!("cancelled");
    download[CLOUD_KEY] = json!("approved_project");
    let (route, calls) = routed(&mut download, true, &mut Routes::new());
    let route = route.unwrap();
    assert_eq!(calls, 0);
    assert_eq!(route["rescued"], "hand_over");
    assert_eq!(route["hand_over"]["file"], "demo.html");
    assert_eq!(route["hand_over"]["as_saved"], true);

}

/// A cloud turn with a sign of other work (a request to build, an attachment) still asks the
/// classifier, once and quickly: never the thinking confirmation (10-14 s on Light).
#[test]
fn a_cloud_turn_with_signs_of_work_asks_the_classifier_once_without_thinking() {
    let develop = json!({"name": "start_project", "arguments": {"runtime": "python", "graphical": false, "desktop": false}});
    let answer = json!({"name": "reply", "arguments": {"kind": "answer"}});
    let run = |body: &mut Value, replies: Vec<Value>| {
        let mut stream = Answers { replies, thinks: Vec::new() };
        let route = route_selected(body, false, None, None, &mut Routes::new(), None, &mut stream).unwrap().unwrap();
        (route["route"].as_str().unwrap_or("").to_string(), stream.thinks)
    };
    // A request to make a program is a project by rule, in the cloud too (2026-11-25).
    let mut build = cloud("Costruiscimi un programma che rinomina le foto per data");
    assert_eq!(run(&mut build, vec![develop.clone(), answer.clone()]), ("develop".to_string(), vec![false]));
    let _ = develop;
    let mut attached = cloud("che cosa c'è qui dentro, a grandi linee, secondo te");
    attached["files"] = json!([{"type": "file", "id": "f1", "name": "note.pdf"}]);
    assert_eq!(run(&mut attached, vec![answer.clone(), answer]).1, vec![false]);
}

fn with_files(text: &str, names: &[&str]) -> Value {
    let mut body = user(text);
    body["files"] = json!(names.iter().enumerate().map(|(i, n)| json!({"type": "file", "id": format!("f{i}"), "name": n})).collect::<Vec<_>>());
    body
}

/// Live final27j (2026-11-02): «Quanto ho speso in totale per ogni anno?» with a CSV attached waited
/// 10.5 s for the classifier (an attachment always gets the thinking confirmation), although the
/// chat filter computes such a table's totals itself. A total, sum, count or average over attached
/// tables (CSV, TSV) and nothing else is the chat, settled by the rules.
#[test]
fn aggregate_questions_on_attached_tables_accept_the_model_chat_decision() {
    for (text, names) in [
        ("Quanto ho speso in totale per ogni anno?", vec!["utenze-2023-2025.csv"]),
        ("Somma gli importi per voce", vec!["spese.csv"]),
        ("What is the average amount per month?", vec!["a.tsv", "b.csv"]),
        ("Quante righe ci sono per ogni categoria?", vec!["dati.CSV"]),
        // A workbook too since query_table (docs/design/big-tables.md).
        ("Quanto ho speso in totale per ogni anno?", vec!["spese.xlsx"]),
    ] {
        let (route, asked) = routed_action(&mut with_files(text, &names), false, &mut Routes::new(), Value::Object(empty_action("chat")));
        assert_eq!((route.unwrap()["source"].clone(), asked), (json!("model"), 1), "{text}");
    }
    for (text, names) in [
        ("Calcola il totale per anno e salvalo in un file Excel", vec!["spese.csv"]),
        ("Esporta il totale per cliente in un foglio", vec!["registro.xlsx"]),
        ("Converti il totale per anno in un grafico", vec!["spese.csv"]),
    ] {
        assert_eq!(routed(&mut with_files(text, &names), false, &mut Routes::new()).1, 1, "{text}: still the classifier");
    }
}

/// Live final27k, 19:12: the same question still waited 10.2 s for the classifier. The request names
/// the file in `files`, in `user_message.files` and in the message's own `files`, and the task loop
/// adds the table's preview and text before routing: a message carrying files counted as one
/// carrying images. This is that request's shape.
#[test]
fn the_model_chat_route_keeps_exact_figures_on_a_live_csv_request() {
    let text = "Quanto ho speso in totale per ogni anno?";
    let item = json!({"type": "file", "file": {"id": "39bce0bf", "filename": "utenze-2023-2025.csv",
                      "meta": {"name": "utenze-2023-2025.csv", "content_type": "text/csv", "size": 1761}},
                      "id": "39bce0bf", "url": "39bce0bf", "name": "utenze-2023-2025.csv", "status": "uploaded",
                      "size": 1761, "error": "", "itemId": "d1e84f84", "context": "full", "content_type": "text/csv"});
    let csv = "data;voce;importo\n2023-01-15;acqua;35,38\n2024-01-15;acqua;128,92\n";
    let mut body = json!({"model": "qwen3.6:35b-coding", "chat_id": "c119fd56", "id": "m1", "files": [item.clone()],
                          "user_message": {"id": "u1", "parentId": null, "role": "user", "content": text, "files": [item.clone()]},
                          "messages": [{"role": "user", "content": text, "files": [item.clone()]}]});
    body[PREVIEW_KEY] = json!({"39bce0bf": ["data;voce;importo", "2023-01-15;acqua;35,38"]});
    body[TEXT_KEY] = json!({"39bce0bf": {"name": "utenze-2023-2025.csv", "text": csv}});
    let (route, asked) = routed_action(&mut body, false, &mut Routes::new(), Value::Object(empty_action("chat")));
    let route = route.unwrap();
    assert_eq!((route["source"].clone(), asked), (json!("model"), 1));
    assert_eq!(route["figures"], json!(true), "the answer comes from the filter's figures");
    let (plain, _) = routed_action(&mut user("Che differenza c'è tra TCP e UDP?"), false, &mut Routes::new(), Value::Object(empty_action("chat")));
    assert!(plain.unwrap().get("figures").is_none());
    // An image still goes to the classifier, however the question is worded.
    let mut image = body.clone();
    image["messages"][0]["content"] = json!([{"type": "text", "text": text}, {"type": "image_url", "image_url": {"url": "data:image/png;base64,AA"}}]);
    assert_eq!(routed(&mut image, false, &mut Routes::new()).1, 1);
}

/// Live final27w (2026-11-03 03:39): «Dal file allegato utenze-r093e.csv: quanto ho speso in totale per
/// ogni anno? Dammi i tre totali.» with that CSV (120 rows, four bills) waited 15.88 s for the
/// classifier: naming the attached file («file», «allegato», «utenze-r093e.csv») counted as asking for
/// a file. The item may also carry its name only under `file` (attached by a pasted file URL).
#[test]
fn naming_the_input_csv_keeps_figures_for_a_model_chat_route() {
    let name = "utenze-r093e.csv";
    let text = "[prova] Dal file allegato utenze-r093e.csv: quanto ho speso in totale per ogni anno? Dammi i tre totali.";
    let csv = include_str!("../../../../../tests/fixtures/documents/utenze-r093e.csv");
    let full = json!({"type": "file", "file": {"id": "6052a2c5", "filename": name, "meta": {"name": name, "content_type": "text/csv", "size": csv.len()}},
                      "id": "6052a2c5", "url": "6052a2c5", "name": name, "status": "uploaded", "size": csv.len(), "error": "",
                      "itemId": "i1", "context": "full", "content_type": "text/csv"});
    let bare = json!({"type": "file", "id": "6052a2c5", "url": "6052a2c5", "status": "uploaded",
                      "file": {"id": "6052a2c5", "filename": name, "meta": {"name": name, "content_type": "text/csv"}}});
    for item in [full, bare] {
        let mut body = json!({"model": "qwen3.6:35b-coding", "chat_id": "5ce3ada8", "id": "m1", "files": [item.clone()],
                              "user_message": {"id": "u1", "parentId": null, "role": "user", "content": text, "files": [item.clone()]},
                              "messages": [{"role": "user", "content": text, "files": [item.clone()]}]});
        body[PREVIEW_KEY] = json!({"6052a2c5": csv.lines().take(3).collect::<Vec<_>>()});
        body[TEXT_KEY] = json!({"6052a2c5": {"name": name, "text": csv}});
        let (route, asked) = routed_action(&mut body, false, &mut Routes::new(), Value::Object(empty_action("chat")));
        let route = route.unwrap();
        assert_eq!((route["source"].clone(), route["route"].clone(), asked), (json!("model"), json!("chat"), 1), "{item}");
        assert_eq!(route["figures"], json!(true), "the answer comes from the filter's figures");
    }
    // Naming the attached file is not asking for one: a file to keep still goes to the classifier.
    for text in ["Dal file allegato utenze-r093e.csv: calcola il totale per anno e salvalo in un file Excel",
                 "Dal file allegato: quanto ho speso per anno? Esportalo in un file scaricabile"] {
        assert_eq!(routed(&mut with_files(text, &[name]), false, &mut Routes::new()).1, 1, "{text}: still the classifier");
    }
}

/// One attached file in the shape the app sends it: in `files`, in `user_message.files` and in the
/// message's own `files`, with the preview and text the task loop adds before routing.
fn live_attached(text: &str, name: &str) -> Value {
    let item = json!({"type": "file", "file": {"id": "a1b2", "filename": name, "meta": {"name": name, "size": 121_000}},
                      "id": "a1b2", "url": "a1b2", "name": name, "status": "uploaded", "size": 121_000, "error": "",
                      "itemId": "i1", "context": "full"});
    let mut body = json!({"model": "qwen3.6:35b-coding", "chat_id": "c1", "id": "m1", "files": [item.clone()],
                          "user_message": {"id": "u1", "parentId": null, "role": "user", "content": text, "files": [item.clone()]},
                          "messages": [{"role": "user", "content": text, "files": [item.clone()]}]});
    body[PREVIEW_KEY] = json!({"a1b2": ["Capitolo primo.", "Il faro sorgeva sullo scoglio."]});
    body[TEXT_KEY] = json!({"a1b2": {"name": name, "text": "Capitolo primo.\nIl faro sorgeva sullo scoglio.\n"}});
    body
}

/// Live final27o (2026-11-02 21:52): a question on an attached 118 KB text waited 12.58 s for the
/// classifier's thinking confirmation, its follow-up 11.28 s. A question about attached documents
/// that asks for nothing to be made, run or saved is the chat, settled by the rules; the follow-up
/// too, with the file only in the history.
#[test]
fn questions_about_an_attached_document_honor_the_model_reply() {
    for (text, name) in [
        ("Nel documento allegato: come si chiamava la guardiana del faro, in che anno fu acceso il faro e ogni quanti secondi suonava la campana di nebbia?", "cronaca-faro.txt"),
        // Live final27y (04:27): opening with a preposition, it waited 18.49 s for the classifier.
        ("Nel documento allegato: in che anno fu automatizzato il faro e chi era il medico dell'isola?", "cronaca-faro.txt"),
        ("Da quale città veniva il dottore?", "cronaca-faro.txt"),
        ("In which year was the lighthouse automated?", "history.txt"),
        ("Dal file: chi firma la relazione?", "relazione.pdf"),
        ("Cosa dice il contratto sul recesso?", "contratto.docx"),
        ("Riassumi il documento in cinque punti", "verbale.md"),
        ("Chi ha pagato la bolletta di marzo?", "spese.csv"),
        ("What does the report say about the budget?", "report.pdf"),
    ] {
        let (route, asked) = routed_action(&mut live_attached(text, name), false, &mut Routes::new(), Value::Object(empty_action("chat")));
        let route = route.unwrap();
        assert_eq!((route["source"].clone(), route["route"].clone(), asked), (json!("model"), json!("chat"), 1), "{text}");
        assert!(route.get("figures").is_none(), "{text}: no table figures");
    }
    // The follow-up: the file is in the first message only; Open WebUI may or may not repeat it in `files`.
    for repeat in [true, false] {
        let first = live_attached("Nel documento: come si chiamava la guardiana?", "cronaca-faro.txt");
        let item = first["files"][0].clone();
        let follow = "E come si chiamava il gatto del faro, e da quale città veniva il dottor Fumagalli?";
        let mut body = json!({"model": "qwen3.6:35b-coding", "chat_id": "c1", "id": "m3",
                              "user_message": {"id": "u3", "role": "user", "content": follow, "files": []},
                              "messages": [{"role": "user", "content": "Nel documento: come si chiamava la guardiana?", "files": [item.clone()]},
                                           {"role": "assistant", "content": "Ottavia."},
                                           {"role": "user", "content": follow}]});
        if repeat {
            body["files"] = json!([item]);
        }
        let (route, asked) = routed_action(&mut body, false, &mut Routes::new(), Value::Object(empty_action("chat")));
        assert_eq!((route.unwrap()["source"].clone(), asked), (json!("model"), 1), "follow-up, files repeated: {repeat}");
    }
}

/// The same attachments with a request to build, run, change or save something still reach the
/// classifier (and so the developer path), and so do code files and images.
#[test]
fn work_on_an_attached_file_still_goes_to_the_classifier() {
    for (text, name) in [
        ("Crea un programma che legge questo file e conta le parole", "cronaca-faro.txt"),
        ("Scrivi uno script Python che estrae i nomi dal documento", "cronaca-faro.txt"),
        ("Correggi questo codice", "main.py"),
        ("Cosa fa questa funzione?", "main.rs"),
        ("Correggi gli errori di battitura nel documento", "lettera.docx"),
        ("Salva il riassunto del documento in un file", "verbale.md"),
        ("Puoi tradurre il documento in inglese?", "verbale.md"),
        ("Esegui il notebook allegato", "analisi.ipynb"),
        ("Cosa c'è in questa foto?", "foto.png"),
        ("Nel documento allegato: chi firma?\nPoi preparami una lettera di risposta.", "relazione.pdf"),
    ] {
        assert_eq!(routed(&mut live_attached(text, name), false, &mut Routes::new()).1, 1, "{text}: still the classifier");
    }
}

/// A chat whose project (a Python script) was built in its first turn, then `text`.
fn project_chat(text: &str) -> (Value, Routes) {
    let first = "Crea uno script Python che legge un file CSV di voti e stampa la media e il voto più alto";
    let mut routes = Routes::new();
    routes.remember(first, json!({"route": "develop", "runtime": "python", "graphical": false, "desktop": false, "source": "model"}));
    let body = json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": first},
                                                                   {"role": "assistant", "content": "Fatto: voti.py legge voti.csv."},
                                                                   {"role": "user", "content": text}]});
    (body, routes)
}

#[test]
fn read_only_project_work_retains_runtime_and_inspection_scope() {
    for text in [
        "Nel progetto trova in quali file e in quali righe si calcola la media dei voti, e mostrami quelle righe senza cambiare nulla.",
        "dove viene letto il file CSV nel progetto?",
        "mostrami la funzione che stampa il voto più alto",
    ] {
        let (mut body, mut routes) = project_chat(text);
        let (route, asked) = routed(&mut body, false, &mut routes);
        let route = route.unwrap();
        assert_eq!((route["route"].clone(), route["source"].clone(), asked), (json!("develop"), json!("model"), 1), "{text}");
        let contract = crate::developer_runtime::project_request(&body, &routes);
        assert_eq!(contract["runtime"], "python", "{text}: {contract}");
        assert_eq!(contract["run_only"], true, "{text}: {contract}");
    }
    let (mut body, mut routes) = project_chat("Che differenza c'è tra una lista e una tupla?");
    let (route, asked) = routed(&mut body, false, &mut routes);
    assert_eq!((route.unwrap().get("rescued").cloned(), asked), (None, 1), "a general question is not the project's: the classifier decides");
    // Without a project in the chat the same words reach the classifier.
    assert_eq!(routed(&mut user("mostrami la funzione che stampa il voto più alto"), false, &mut Routes::new()).1, 1);
}

/// A stand-in engine: Light yielded its room, so every classifier request runs on the chat model loaded
/// in its place.
struct StandIn {
    sent: Vec<Value>,
}

impl ModelStream for StandIn {
    fn start(&mut self, payload: &Value, _timeout: f64) -> Result<(), StreamError> {
        self.sent.push(payload.clone());
        Ok(())
    }
    fn next_chunk(&mut self) -> Result<Option<Value>, StreamError> {
        Ok(Some(json!({"message": {"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "reply", "arguments": {"kind": "answer"}}}]}, "done": true})))
    }
    fn router_away(&mut self) -> bool {
        true
    }
}

#[test]
fn a_different_loaded_router_never_overrides_the_selected_model() {
    // The messages end in a sentence the document rules leave to the classifier («Tre righe al
    // massimo.»): with «Rispondi in tre righe.» they are settled before it (several_questions_on_…).
    let document = "Il racconto comincia in una casa sul fiume. ".repeat(2000);
    let questions = "Nel testo allegato diario.txt: chi racconta la storia? In quale città vive la famiglia? \
                     Quanti anni ha la sorella minore quando parte? Tre righe al massimo.";
    let mut body = json!({"model": "qwen3.6:35b-coding", "files": [{"type": "file", "id": "d1", "name": "diario.txt"}],
                          "messages": [{"role": "system", "content": document}, {"role": "user", "content": questions}]});
    let mut stream = StandIn { sent: Vec::new() };
    let route = route_selected(&mut body, false, None, None, &mut Routes::new(), None, &mut stream).unwrap().unwrap();
    assert_eq!(stream.sent.len(), 1);
    assert_eq!((route["route"].clone(), route["source"].clone()), (json!("chat"), json!("model")));

    let follow = json!({"model": "qwen3.6:35b-coding",
                        "messages": [{"role": "system", "content": document}, {"role": "user", "content": questions, "files": [{"type": "file", "id": "d1", "name": "diario.txt"}]},
                                     {"role": "assistant", "content": "Racconta il fratello maggiore."},
                                     {"role": "user", "content": "E il padre che lavoro fa? Dove va la sorella? Due righe bastano."}]});
    let mut stream = StandIn { sent: Vec::new() };
    let route = route_selected(&mut follow.clone(), false, None, None, &mut Routes::new(), None, &mut stream).unwrap().unwrap();
    assert_eq!(stream.sent.len(), 1);
    assert_eq!(route["source"], json!("model"));

    // A document in a named format is the file path by rule, with no classifier request either.
    let mut excel = json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": "Salva le risposte in un file Excel"}]});
    let mut stream = StandIn { sent: Vec::new() };
    let route = route_selected(&mut excel, false, None, None, &mut Routes::new(), None, &mut stream).unwrap().unwrap();
    assert_eq!(stream.sent.len(), 1);
    assert_eq!((route["route"].clone(), route["source"].clone()), (json!("chat"), json!("model")));
    for work in ["Un programma Python che conta le parole di un file: si può fare?"] {
        let mut build = json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": work}]});
        let mut stream = StandIn { sent: Vec::new() };
        let route = route_selected(&mut build, false, None, None, &mut Routes::new(), None, &mut stream).unwrap().unwrap();
        assert!(!stream.sent.is_empty(), "{work}: still decided by the model: {route}");
        assert_eq!(route["source"], json!("model"));
    }

    let mut loaded = Recorder { sent: Vec::new() };
    let route = route_selected(&mut follow.clone(), false, None, None, &mut Routes::new(), None, &mut loaded).unwrap().unwrap();
    assert!(!loaded.sent.is_empty(), "Light loaded: the classifier decides as before");
    assert_eq!(route["source"], json!("model"));
}

/// `/api/ps` says a chat model stands in for the router: Light is not loaded and Heavy or Medium is.
/// Nothing loaded (Light loads for the request) or no answer is not a stand-in.
#[test]
fn the_engine_reply_tells_when_a_chat_model_stands_in_for_the_router() {
    assert!(router_stands_in(br#"{"models":[{"name":"qwen3.6:35b-coding"}]}"#));
    assert!(router_stands_in(br#"{"models":[{"name":"qwen3.8:27b"},{"name":"qwen3-embedding:4b"}]}"#));
    assert!(!router_stands_in(br#"{"models":[{"name":"qwen3.6:35b-coding"},{"name":"qwen3.5:9b"}]}"#));
    assert!(!router_stands_in(br#"{"models":[]}"#));
    assert!(!router_stands_in(br#"{"models":[{"name":"qwen3-embedding:4b"}]}"#));
    assert!(!router_stands_in(b"not json"));
}


/// Live final28c (2026-11-03), Light loaded: on a 120 KB (~28k-token) attached text, routing took
/// 12,966 ms and 15,112 ms, a short chat 1,822 ms. Each classifier request built for such a turn, in
/// the shape Open WebUI sends it (the extracted text in the file item, the retrieved text in the
/// system message, a long earlier answer), carries the person's words, the earlier turns cut short,
/// the file's name and its first lines only: never the document.
#[test]
fn a_classifier_request_never_carries_the_attached_document() {
    // «Tre righe al massimo.» keeps these turns with the classifier (several_questions_on_…).
    if std::env::var("EARENDEL_AGENT_OFF").as_deref() == Ok("1") {
        return;
    }
    let line = "Il racconto comincia in una casa sul fiume, dove la famiglia vive da tre generazioni.\n";
    let document = format!("{}La sorella minore parte a diciassette anni per Trieste.\n{}", line.repeat(700), line.repeat(700));
    assert!(document.len() > 120_000);
    let file = json!({"type": "file", "id": "d1", "name": "cronaca.txt",
                      "file": {"id": "d1", "filename": "cronaca.txt", "data": {"content": document}, "meta": {"name": "cronaca.txt"}}});
    let preview = crate::chat_commands::attachment_preview("cronaca.txt", document.as_bytes()).unwrap();
    let first = "Nel documento allegato cronaca.txt: chi racconta la storia? In quale città vive la famiglia? \
                 Quanti anni ha la sorella minore quando parte? Tre righe al massimo.";
    let answer = "La storia è raccontata dal fratello maggiore. ".repeat(200);
    let turns = [
        json!({"model": "qwen3.6:35b-coding", "files": [file.clone()], PREVIEW_KEY: {"d1": preview},
               "messages": [{"role": "system", "content": document.clone()}, {"role": "user", "content": first}]}),
        json!({"model": "qwen3.6:35b-coding", "files": [file.clone()], PREVIEW_KEY: {"d1": preview},
               "messages": [{"role": "system", "content": document.clone()},
                            {"role": "user", "content": first, "files": [file.clone()]},
                            {"role": "assistant", "content": answer},
                            {"role": "user", "content": "E il padre che lavoro fa? Dove va la sorella? Due righe bastano."}]}),
        // The same text pasted into the message instead of attached.
        json!({"model": "qwen3.6:35b-coding",
               "messages": [{"role": "user", "content": format!("{first}\n\n{document}")}]}),
    ];
    let mut plain = Recorder { sent: Vec::new() };
    route_request(&mut user(first), false, None, None, &mut Routes::new(), None, &mut plain).unwrap();
    let bare = plain.sent.iter().map(|r| r.to_string().len()).max().unwrap();
    for turn in turns {
        let mut stream = Recorder { sent: Vec::new() };
        route_request(&mut turn.clone(), false, None, None, &mut Routes::new(), None, &mut stream).unwrap().unwrap();
        assert!(!stream.sent.is_empty());
        for request in &stream.sent {
            let size = request.to_string().len();
            eprintln!("classifier request: {size} bytes (without attachments {bare})");
            assert!(size <= bare + 4096, "{size} bytes against {bare} without attachments");
            assert!(!request.to_string().contains("diciassette anni"), "the document reached the classifier");
        }
    }
}

/// Live final28h (2026-11-03 15:31): after a total over an attached ledger, «Quali sono i cinque
/// clienti con più importo da incassare, con le cifre?» went to the classifier, which chose
/// run_command: the answer listed the five largest single invoices as client totals. A question on
/// attached tables, first turn or follow-up, CSV or workbook, is the chat (query_table), by rule.
#[test]
fn ranking_followups_on_attached_tables_accept_the_chat_decision() {
    for name in ["scadenziario.csv", "registro.xlsx", "fatture.xml"] {
        let first = live_attached("Dal file allegato: quanto c'è da incassare in totale?", name);
        let item = first["files"][0].clone();
        // The live run's own words, with the coordinator's «[prova]» mark; words that only name the
        // attachment («file Excel», «foglio», «questo export») ask for nothing.
        for follow in ["Quali sono i cinque clienti con più importo da incassare, con le cifre?",
                       "[prova] Quali sono i cinque clienti con più importo da incassare, con le cifre?",
                       "Nel file Excel allegato, qual è il totale del foglio Fatture?",
                       "Cosa dovrei sapere di questo export prima di mandarlo al commercialista?"] {
            for repeat in [true, false] {
                let mut body = json!({"model": "qwen3.6:35b-coding", "chat_id": "c1", "id": "m3",
                                      "user_message": {"id": "u3", "role": "user", "content": follow, "files": []},
                                      "messages": [{"role": "user", "content": "Dal file allegato: quanto c'è da incassare in totale?", "files": [item.clone()]},
                                                   {"role": "assistant", "content": "In totale 1.234,50 €."},
                                                   {"role": "user", "content": follow}]});
                if repeat {
                    body["files"] = json!([item.clone()]);
                }
                let (route, asked) = routed_action(&mut body, false, &mut Routes::new(), Value::Object(empty_action("chat")));
                let route = route.unwrap();
                assert_eq!((route["source"].clone(), route["route"].clone(), asked), (json!("model"), json!("chat"), 1), "{name}: {follow} (files repeated: {repeat})");
            }
        }
        let (route, asked) = routed_action(&mut live_attached("Dal file allegato: quanto c'è da incassare in totale?", name), false, &mut Routes::new(), Value::Object(empty_action("chat")));
        assert_eq!((route.unwrap()["route"].clone(), asked), (json!("chat"), 1), "{name}: the first question");
    }
}

/// A command that only reads attached tables becomes the chat: its query_table answers over every row
/// (live final28h). Audit 2026-11-29: every command on attached tables was forced to the chat, also
/// one that makes a file (a chart, a converted or filtered copy), which the chat cannot write; the old
/// expectation («Converti il totale per anno in un grafico» → chat) was that defect. A command that
/// writes to out/, or a message that asks for a file or a chart, keeps the command; this turn's
/// attachments decide, and a table attached only earlier (which a command cannot read) is the chat.
#[test]
fn model_commands_keep_their_arguments_on_tables_and_other_attachments() {
    let command = |text: &str, body: &mut Value, run: &str| {
        let run = run.to_string();
        let mut decide = move |_: Value, _: bool| {
            let mut action = empty_action("command");
            action.insert("command".into(), json!(run));
            Ok(Value::Object(action))
        };
        let _ = text;
        let mut idle = Recorder { sent: Vec::new() };
        route_request(body, false, None, Some(&mut decide), &mut Routes::new(), None, &mut idle).unwrap().unwrap()
    };
    let reads = "python3 -c 'import csv; print(sum(1 for _ in open(\"in/x\")))'";
    for name in ["spese.csv", "registro.xlsx"] {
        let text = "Puoi trovare i dieci fornitori con più righe e il loro importo?";
        let route = command(text, &mut live_attached(text, name), reads);
        assert_eq!((route["route"].clone(), route["rescued"].clone()), (json!("command"), Value::Null), "{name}");
        assert_eq!(route["command"], reads);
        for (text, run) in [
            ("Converti il totale per anno in un grafico", "python3 -c 'print(1)'"),
            ("Make a chart of the total per year", "python3 -c 'print(1)'"),
            ("Esporta le righe di marzo in un foglio a parte", "python3 -c 'print(1)'"),
            ("Puoi filtrare le righe di marzo?", "python3 -c 'open(\"out/marzo.csv\", \"w\")'"),
        ] {
            let route = command(text, &mut live_attached(text, name), run);
            assert_eq!(route["route"], json!("command"), "{name}: {text}");
        }
    }
    let text = "Taglia i primi dieci secondi";
    assert_eq!(command(text, &mut with_files(text, &["clip.mp4"]), "ffmpeg -i in/clip.mp4 out/clip.mp4")["route"], json!("command"));
    // A table attached to an earlier message only: a command cannot read it, the chat can.
    let earlier = live_attached("Dal file allegato: quanto c'è da incassare in totale?", "fatture.csv");
    let item = earlier["files"][0].clone();
    let follow = "Puoi trovare i dieci clienti con più righe?";
    let mut body = json!({"model": "qwen3.6:35b-coding", "chat_id": "c1", "id": "m3",
                          "user_message": {"id": "u3", "role": "user", "content": follow, "files": []},
                          "messages": [{"role": "user", "content": "Dal file allegato: quanto c'è da incassare in totale?", "files": [item]},
                                       {"role": "assistant", "content": "In totale 1.234,50 €."},
                                       {"role": "user", "content": follow}]});
    assert_eq!(command(follow, &mut body, reads)["command"], reads);
}

/// The live measure of the first word in a chat (output/memoria-modelli): each turn of one scripted
/// conversation is routed by this host's router, then the chat model answers through the engine
/// without thinking; one JSON line per turn with the route, its time, the first word's time from the
/// start of the turn and the answer's speed. The third turn carries a ~20K-token document, so the
/// fourth and fifth show whether the classifier sent the chat's cached context away (one model in
/// memory routes in the chat's own slot). `EARENDEL_LIVE_TURNS=<out.jsonl>
/// EARENDEL_LIVE_ROUTING_URL=… EARENDEL_LIVE_ROUTING_CHAT=<chat model> cargo test -p earendel-host
/// --lib live_turns -- --ignored`, with no other model job.
#[test]
#[ignore]
fn live_turns() {
    let Ok(out) = std::env::var("EARENDEL_LIVE_TURNS") else { return };
    let url = std::env::var("EARENDEL_LIVE_ROUTING_URL").unwrap_or_else(|_| earendel_address::url());
    let chat = std::env::var("EARENDEL_LIVE_ROUTING_CHAT").unwrap_or_else(|_| "qwen3.6:35b-coding".into());
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let doc: String = ["docs/LEARNINGS.md", "CHANGELOG.md"].iter().map(|f| std::fs::read_to_string(root.join(f)).unwrap_or_default()).collect::<String>().chars().take(70_000).collect();
    let turns = [
        "Ciao! In una frase: che cos'è un file system?".to_string(),
        "Quanto fa 17 per 23?".to_string(),
        format!("Ti incollo degli appunti del mio progetto, leggili.\n\n{doc}\n\nIn tre righe: di che cosa parlano?"),
        "E qual è la lezione più importante, in una riga?".to_string(),
        "Grazie. Un consiglio veloce per concentrarmi meglio quando lavoro?".to_string(),
        "Che differenza c'è tra RAM e disco, in breve?".to_string(),
    ];
    let mut messages: Vec<Value> = Vec::new();
    let mut lines = Vec::new();
    let mut routes = Routes::new();
    for (i, text) in turns.iter().enumerate() {
        messages.push(json!({"role": "user", "content": text}));
        let mut body = json!({"model": chat, "messages": messages, "files": []});
        let mut stream = live_router(&url);
        let started = monotonic();
        let route = route_request(&mut body, false, None, None, &mut routes, None, &mut stream);
        let routed = monotonic() - started;
        let (chosen, source) = match &route {
            Ok(Some(r)) => (r["route"].clone(), r["source"].clone()),
            Ok(None) => (json!("none"), Value::Null),
            Err(e) => (json!(format!("error: {e:?}")), Value::Null),
        };
        let payload = json!({"model": chat, "messages": messages, "stream": true, "think": false, "keep_alive": -1,
                             "options": {"temperature": 0, "num_predict": 200}});
        let mut answer = OllamaHttp::new(&url);
        let mut first = None;
        let mut content = String::new();
        let mut eval = (Value::Null, Value::Null);
        if answer.start(&payload, 600.0).is_ok() {
            while let Ok(Some(chunk)) = answer.next_chunk() {
                if let Some(c) = chunk["message"]["content"].as_str().filter(|c| !c.trim().is_empty()) {
                    first.get_or_insert(monotonic() - started);
                    content.push_str(c);
                }
                if chunk["done"] == json!(true) {
                    eval = (chunk["eval_count"].clone(), chunk["eval_duration"].clone());
                    break;
                }
            }
        }
        let round = |s: f64| (s * 100.0).round() / 100.0;
        let line = json!({"turn": i + 1, "chars": text.chars().count(), "route": chosen, "source": source, "router": agent_model(&body),
                          "route_s": round(routed), "first_word_s": first.map(round), "eval_count": eval.0, "eval_duration_ns": eval.1,
                          "answer": content.chars().take(160).collect::<String>()});
        println!("{line}");
        lines.push(line.to_string());
        messages.push(json!({"role": "assistant", "content": content}));
    }
    std::fs::write(&out, lines.join("\n") + "\n").unwrap();
}

/// One model in memory (`memory_mode` «one», output/memoria-modelli): the engine says so in `/api/tags`
/// and the classifier is the loaded level, so its quick choice stands without a thinking call
/// (Inkling 2 Mini Q8 thinks for minutes; Light's 10-14 s confirmation would become far more).
struct OneModel {
    inner: Answers,
}

impl ModelStream for OneModel {
    fn start(&mut self, payload: &Value, timeout: f64) -> Result<(), StreamError> {
        self.inner.start(payload, timeout)
    }
    fn next_chunk(&mut self) -> Result<Option<Value>, StreamError> {
        self.inner.next_chunk()
    }
    fn one_model(&mut self) -> bool {
        true
    }
    fn router_thinks(&mut self) -> bool {
        true
    }
}

#[test]
fn with_one_model_in_memory_the_quick_choice_stands_without_thinking() {
    let develop = json!({"name": "start_project", "arguments": {"runtime": "python", "graphical": false, "desktop": false}});
    let answer = json!({"name": "reply", "arguments": {"kind": "answer"}});
    // Two models: a quick «project» is checked again with thinking.
    let mut two = Answers { replies: vec![develop.clone(), develop.clone()], thinks: Vec::new() };
    let mut body = user("Un programma che rinomina le foto per data, si può?");
    route_selected(&mut body, false, None, None, &mut Routes::new(), None, &mut two).unwrap();
    assert_eq!(two.thinks, vec![false]);
    // One model: one call, no thinking, the route is the quick one.
    let mut one = OneModel { inner: Answers { replies: vec![develop, answer], thinks: Vec::new() } };
    let mut body = user("Un programma che rinomina le foto per data, si può?");
    let route = route_selected(&mut body, false, None, None, &mut Routes::new(), None, &mut one).unwrap().unwrap();
    assert_eq!(one.inner.thinks, vec![false]);
    assert_eq!(route["route"], json!("develop"));
}

#[test]
fn the_engine_s_tags_reply_says_whether_one_model_is_in_memory() {
    assert!(one_model_in_tags(br#"{"models": [], "memory_mode": "one"}"#));
    assert!(!one_model_in_tags(br#"{"models": [], "memory_mode": "two"}"#));
    assert!(!one_model_in_tags(br#"{"models": []}"#), "Ollama or an older engine: two");
}

/// Live final28r H-070…H-072 (2026-11-05): questions on attached files went to the classifier
/// (14.7-20.1 s) for three generic reasons, checked here on requests never used by the inventory:
/// a short tag in brackets before the question, a question opening with «ogni / every / each»
/// before its question word, and «mi fai vedere / fammi sapere…» on a table, which asks to be shown
/// the figures, not for work. Work keeps going to the classifier.
#[test]
fn tags_and_file_names_do_not_replace_the_model_decision() {
    for (text, name) in [
        ("[urgente] Quando scade il contratto?", "contratto.pdf"),
        ("[nota] Chi ha firmato il verbale?", "verbale.docx"),
        ("Ogni quanti giorni va cambiato il filtro? Chi produce la caldaia? Rispondi in due righe.", "manuale-caldaia.txt"),
        ("Every how many hours should the pump be checked?", "maintenance.md"),
        ("Fammi vedere quanto ho incassato mese per mese", "incassi.xlsx"),
        ("Mi fai sapere qual è stata la spesa più alta?", "spese-auto.csv"),
    ] {
        let (route, asked) = routed_action(&mut live_attached(text, name), false, &mut Routes::new(), Value::Object(empty_action("chat")));
        let route = route.unwrap();
        assert_eq!((route["source"].clone(), route["route"].clone(), asked), (json!("model"), json!("chat"), 1), "{text}");
    }
    for (text, name) in [
        ("[urgente] Scrivi uno script che conta le righe del file", "registro.txt"),
        ("Mi fai un programma che somma gli importi?", "spese-auto.csv"),
        ("Fammi vedere i totali e salvali in un file Excel", "incassi.xlsx"),
        ("[nota] Correggi gli errori nel documento", "lettera.docx"),
    ] {
        assert_eq!(routed(&mut live_attached(text, name), false, &mut Routes::new()).1, 1, "{text}: still the classifier");
    }
}

/// collaudo-app 2026-11-24: a short question with a line of code in it and «what does it print»
/// had no word of the code list, so it got «minimo» (128 tokens of reasoning) and Qwen3.6 35B
/// answered the output wrong, where the same model with its own reasoning (about 1,700 tokens in
/// Ollama) answered right. Code is known by its shape too (a call, a bracket, a language's name),
/// and predicting what a program prints or returns is a task of several steps: code plus that is
/// the deepest level. Generic requests, none of the tester's.
#[test]
fn a_short_question_on_what_a_line_of_code_prints_reasons_fully() {
    for text in [
        "Che cosa stampa questo JavaScript? console.log([1, 2, 3].map(n => n * 2).filter(n => n > 2))",
        "What does this print in Python: print(sorted({'b': 2, 'a': 1}.items()))",
        "Cosa restituisce len(set('banana')) e perché?",
        "What is the output of `for i in range(3): print(i * i)`?",
    ] {
        assert_eq!(adaptive_thinking_level(text), "alto", "{text}");
    }
    // A code line without a question on its result still reasons more than a plain question.
    assert_eq!(adaptive_thinking_level("Spiegami str.join(lista)"), "medio");
    // Prose with a parenthesis is not code.
    assert_eq!(adaptive_thinking_level("Qual è la capitale (amministrativa) del Sudafrica?"), "spento");
}

/// collaudo ce4ad10e, 2026-11-26: with the routing model out of memory (one model on a 64 GB Mac)
/// «I'd like a brick breaker I can play with the keyboard…» was taken for a chat by its words and
/// failed in 11 s. A wish may be a request for work: the classifier decides, never the words alone.
#[test]
fn a_wish_is_never_settled_as_a_chat_by_its_words() {
    for wish in [
        "I'd like a brick breaker I can play with the keyboard: a paddle, a ball, rows of coloured bricks, a score.",
        "I want a little tool that renames my photos by date.",
        "I need a page where I can track my reading.",
        "Vorrei un gioco di carte da fare al computer, con il punteggio.",
        "Mi serve un programma che conta le parole di un testo.",
        "Mi piacerebbe avere una pagina con il meteo della settimana.",
    ] {
        assert!(asks_for_work(wish), "{wish}");
    }
    for question in ["What is the capital of Australia, and roughly how many people live there?", "Quanto dista la Luna dalla Terra?"] {
        assert!(!asks_for_work(question), "{question}");
    }
}

#[test]
fn a_missing_light_router_keeps_work_and_questions_on_the_selected_model() {
    for request in [
        "Set up a tiny Express server for a guestbook kept in memory, with jest tests.",
        "A pomodoro timer for my desk, with a start and a pause button.",
        "Mettimi su un piccolo server per le prenotazioni della palestra.",
        "Un quiz sulle capitali europee, dieci domande a caso.",
    ] {
        let mut body = json!({"model": "qwen3.8:27b", "messages": [{"role": "user", "content": request}]});
        let mut stream = StandIn { sent: Vec::new() };
        let route = route_selected(&mut body, false, None, None, &mut Routes::new(), None, &mut stream).unwrap().unwrap();
        assert_ne!(route["source"], json!("keyword"), "{request}: {route}");
    }
    // A question that the rules do not settle (two sentences) still spares the model standing in.
    let mut body = json!({"model": "qwen3.8:27b", "messages": [{"role": "user", "content": "Che differenza c'è tra un fiordo e una ria? Due righe bastano."}]});
    let mut stream = StandIn { sent: Vec::new() };
    let route = route_selected(&mut body, false, None, None, &mut Routes::new(), None, &mut stream).unwrap().unwrap();
    assert_eq!(stream.sent.len(), 1);
    assert_eq!(route["route"], json!("chat"));
}

#[test]
fn document_formats_survive_the_model_file_decision() {
    for (text, format) in [
        ("Make a PDF of the procedure we discussed", "pdf"),
        ("Export this as a Word document", "docx"),
        ("Crea un foglio Excel con questi dati", "xlsx"),
        ("fammi una presentazione PowerPoint su Earendel", "pptx"),
        ("Create a presentation about our roadmap", "pptx"),
        ("ce la fai o no a farlo un pdf?", "pdf"),
        ("hey puoi scrivermelo tu il pdf?", "pdf"),
        ("Save our conversation to a text file", "txt"),
        ("esportalo in csv", "csv"),
        ("Could you turn the summary into a spreadsheet?", "xlsx"),
        ("me lo dai come documento da scaricare?", ""),
    ] {
        let mut routes = Routes::new();
        let mut body = user(text);
        assert_eq!(asks_for_a_document(text), Some(format));
        let (route, asked) = routed_action(&mut body, false, &mut routes, json!({"route":"file","file_format":format}));
        let route = route.unwrap_or_else(|| panic!("{text}: no route"));
        assert_eq!(asked, 1, "{text}: the classifier was asked");
        assert_eq!((route["route"].as_str(), route["file_format"].as_str(), route["source"].as_str()),
                   (Some("file"), Some(format), Some("model")), "{text}");
    }
}

#[test]
fn files_from_web_sources_keep_the_web_tools() {
    for (text, format) in [
        ("earendel.io dovresti consultare e scrivermi ora il pdf", "pdf"),
        ("mi scrivi un pdf con una presentazione carina di questo progetto earendel? cercalo sul web se non riesci a sapere in che contesto sei", "pdf"),
        ("Make a PDF from https://example.org/guide", "pdf"),
        ("Read the website and turn it into a Word document", "docx"),
    ] {
        let mut routes = Routes::new();
        let mut body = user(text);
        assert_eq!(asks_for_a_document(text), Some(format));
        let (route, asked) = routed_action(&mut body, false, &mut routes, json!({"route":"file","file_format":format}));
        let route = route.unwrap_or_else(|| panic!("{text}: no route"));
        assert_eq!(asked, 1, "{text}: the classifier was asked");
        assert_eq!((route["route"].as_str(), route["file_format"].as_str(), route["source"].as_str(), route["web"].as_bool()),
                   (Some("file"), Some(format), Some("model"), Some(true)), "{text}");
    }
}

/// Questions about files, refusals, documents only read, answers in a text format and HTML pages are not
/// taken by the document rule.
#[test]
fn questions_refusals_and_pages_are_not_taken_by_the_document_rule() {
    for text in [
        "Come creare un PDF?",
        "How do I create a PDF?",
        "Non creare un PDF, descrivilo qui.",
        "Don't make a PDF yet.",
        "Fammi un riassunto del PDF di ieri",
        "Restituisci soltanto un oggetto JSON con nome ed età",
        "Create one self-contained HTML file showing an interactive clock",
        "Dimmi cos'è un file PDF",
        "Make a file with Python code that renames images.",
        "A PDF for my website will not open.",
        "Un PDF per il sito non si apre.",
        "I need a 250-word summary for my website",
        "Leggi il PDF allegato",
        "I need help with a PDF that won't open",
        "Mi serve una mano con un file Excel che non si apre",
        "Voglio capire perché il PDF esce vuoto",
        "Give me your opinion on this spreadsheet layout",
        "Scrivimi due righe per spiegare a mia madre cos'è un PDF",
    ] {
        let mut routes = Routes::new();
        let mut body = user(text);
        let (route, _asked) = routed(&mut body, false, &mut routes);
        if let Some(route) = route {
            let by_document_rule = (route["route"] == json!("file") && route["source"] == json!("rule")) || route["rescued"] == json!("file_from_web");
            assert!(!by_document_rule, "{text}: {route}");
        }
    }
}

/// The file tool writes the requested artifact. The destination, subject and material named
/// later in the request can themselves be a website, a piece of software, a movie or a chart.
#[test]
fn document_requests_route_by_the_artifact_the_person_wants() {
    let artifacts = [
        ("pdf", "a one-page PDF invoice for 3 hours of consulting", "una fattura PDF per 2 giorni di montaggio video"),
        ("docx", "a Word letter for my website", "una lettera in Word per il mio sito web"),
        ("xlsx", "an Excel budget about my app", "un budget Excel sulla mia app"),
        ("pptx", "a PowerPoint presentation with six slides", "sei diapositive PowerPoint per il 12 marzo"),
        ("epub", "an EPUB of the spring menu", "un menu in formato EPUB per il 5 aprile"),
        ("csv", "a CSV file with the schedule for May 6", "un file CSV con il calendario del 6 maggio"),
        ("md", "a Markdown report about my app", "un rapporto Markdown sulla mia app"),
        ("txt", "a text file with the meeting minutes", "un file di testo con il verbale della riunione"),
        ("pdf", "a PDF contract for a video shoot", "un contratto PDF per le riprese video"),
        ("docx", "a Word CV for a video editor", "un CV in Word per il montatore video"),
        ("pdf", "a flyer in PDF for my website", "un volantino PDF per il mio sito"),
        ("md", "a quiz in Markdown for 20 people", "un quiz in Markdown per 20 persone"),
        ("ipynb", "a Jupyter notebook with the budget", "un notebook Jupyter con il budget"),
        ("srt", "a subtitle file for a two-minute video", "un file di sottotitoli per un video di due minuti"),
        ("vtt", "a VTT file for the quiz video", "un file VTT per il video del quiz"),
        ("ics", "a calendar file with the rehearsal schedule", "un file di calendario per le prove"),
        ("vcf", "a contact file for my website", "un file di contatti per il mio sito"),
        ("geojson", "a GeoJSON file with the flyer locations", "un file GeoJSON con i luoghi del volantino"),
        ("gpx", "a GPX file for my website", "un file GPX per il mio sito"),
        ("kml", "a KML file with the tour schedule", "un file KML con le tappe del tour"),
        ("dot", "a Graphviz diagram of the contract workflow", "un diagramma Graphviz per il contratto"),
        ("tex", "a LaTeX document with the CV", "un documento LaTeX con il CV"),
        ("bib", "a BibTeX file for my report", "un file BibTeX per la relazione"),
        ("sql", "an SQL file with the menu entries", "un file SQL con le voci del menu"),
        ("tsv", "a TSV file with the invoice items", "un file TSV con le voci della fattura"),
        ("toml", "a TOML file for my website", "un file TOML per il mio sito"),
        ("ini", "an INI file for my app", "un file INI per la mia app"),
    ];
    let mut cases = Vec::new();
    for (kind, en, it) in artifacts {
        for verb in ["Make", "Write", "Create", "I need", "Can you prepare"] {
            let end = if verb == "Can you prepare" { "?" } else { "." };
            cases.push((format!("{verb} {en}{end}"), "file", kind));
        }
        for verb in ["Mi serve", "Preparami", "Fammi"] {
            cases.push((format!("{verb} {it}."), "file", kind));
        }
    }
    for (format, kind) in [("PDF", "pdf"), ("Word", "docx"), ("Excel", "xlsx"), ("PowerPoint", "pptx"),
                            ("EPUB", "epub"), ("CSV", "csv"), ("Markdown", "md"), ("TXT", "txt")] {
        for (en, it) in [("invoice", "fattura"), ("letter", "lettera"), ("report", "relazione"), ("CV", "CV"),
                         ("menu", "menu"), ("schedule", "calendario"), ("budget", "budget"), ("slides", "diapositive"),
                         ("minutes", "verbale"), ("contract", "contratto"), ("flyer", "volantino"), ("quiz", "quiz")] {
            cases.push((format!("Prepare the {en} as a {format} file for my website."), "file", kind));
            cases.push((format!("Mi serve un file {format} per il sito. Argomento: {it}."), "file", kind));
        }
    }
    for (text, route, kind) in [
        ("Make a PDF invoice from Studio Neve to Rossi Srl for two days of video editing at 350 euros a day.", "file", "pdf"),
        ("A PDF invoice for two days of video editing", "file", "pdf"),
        ("Una fattura PDF per due giorni di montaggio video", "file", "pdf"),
        ("Make an app that generates PDF invoices", "develop", ""),
        ("Build an app that can generate PDF invoices", "develop", ""),
        ("Scrivi uno script per creare un file Excel", "develop", ""),
        ("Make a PDF guide about video editing", "file", "pdf"),
        ("Fammi un contratto PDF sul montaggio video", "file", "pdf"),
        ("Crea una pagina web con il menu in PDF", "develop", ""),
        ("Write a script that converts PDFs to CSV", "develop", ""),
        ("Create a PDF viewer app for my invoices", "develop", ""),
        ("Create a page that shows my CSV budget", "develop", ""),
        ("Write a PDF report on SQLite databases", "file", "pdf"),
        ("Make a PDF guide to PNG compression", "file", "pdf"),
        ("Make a Graphviz diagram of my website as a PNG", "develop", ""),
        ("Build a PDF converter", "develop", ""),
        ("Create a Markdown editor", "develop", ""),
        ("Plot the quarterly totals: 20, 25, 30 and 45", "develop", ""),
        ("Make a .py file that totals invoices", "develop", ""),
        ("Scrivi un file .sh per convertire i PDF", "develop", ""),
        ("Make a one-page PDF about the app", "file", "pdf"),
        ("Create a two-page Word letter about my app", "file", "docx"),
        ("Make a 12-page PDF report for my website", "file", "pdf"),
        ("What is a PDF?", "chat", ""),
        ("Che cos’è un file EPUB?", "chat", ""),
        // Acceptance 2026-11-30 (9e001bfa, item 37): a file named by what it is, in a phrase for the thing
        // itself («a contact card», «una scheda contatto», «a calendar invite») or beside the word for a file
        // with other words between («a contact card file»), is that file; a page, form, design or app is not.
        ("Make a contact card file for Mario Bianchi, phone 02 1234567, email mario@example.org.", "file", "vcf"),
        ("Make a contact card for Mario Bianchi, phone 02 1234567.", "file", "vcf"),
        ("Create a vCard for Laura Verdi with her email laura@example.org.", "file", "vcf"),
        ("I need a business card file for my phone with my name and number.", "file", "vcf"),
        ("Make a business card I can import into Contacts, for Paolo Neri.", "file", "vcf"),
        ("Write a contact card for my dentist, phone 06 7654321.", "file", "vcf"),
        ("Can you make a contact card for Anna Russo?", "file", "vcf"),
        ("Create contact cards for my three colleagues.", "file", "vcf"),
        ("Fammi un biglietto da visita da importare, Mario Bianchi 02 1234567.", "file", "vcf"),
        ("Crea una scheda contatto per Mario Bianchi, telefono 02 1234567.", "file", "vcf"),
        ("Mi serve una scheda contatto per il mio idraulico.", "file", "vcf"),
        ("Preparami un file del biglietto da visita per il telefono.", "file", "vcf"),
        ("Crea un biglietto da visita da importare nella rubrica per Luca Neri.", "file", "vcf"),
        ("Scrivimi una vCard per Sara Verdi con la sua email.", "file", "vcf"),
        ("Fammi una scheda di contatto per Giulia, telefono 333 1234567.", "file", "vcf"),
        ("Make a calendar invite for the team meeting on Friday at 10.", "file", "ics"),
        ("Create a calendar event for my dentist appointment on 4 December at 15:00.", "file", "ics"),
        ("Make a calendar I can import with the four rehearsals in January.", "file", "ics"),
        ("Write a calendar invitation for the launch party.", "file", "ics"),
        ("Fammi un invito del calendario per la riunione di venerdì alle 10.", "file", "ics"),
        ("Crea un evento di calendario per la cena di sabato.", "file", "ics"),
        ("Preparami un calendario da importare con le partite di dicembre.", "file", "ics"),
        ("Make an English subtitles file for my 20-second clip.", "file", "srt"),
        ("Crea i sottotitoli da importare per il mio video.", "file", "srt"),
        ("Make a playlist file with these five songs: Hey Jude, Imagine, Help, Yesterday, Let It Be.", "file", "m3u"),
        ("Create an M3U playlist with my three radio streams.", "file", "m3u"),
        ("Fammi un file di playlist con cinque canzoni dei Beatles.", "file", "m3u"),
        ("Crea una playlist da importare in VLC con tre brani.", "file", "m3u"),
        ("Write a plist file that sets the key Theme to Dark.", "file", "plist"),
        ("Make a contact page for my bakery.", "develop", ""),
        ("Make a contact form for my website.", "develop", ""),
        ("Make a contact form file for my website.", "develop", ""),
        ("Create a business card design for my studio.", "develop", ""),
        ("Make a business card web page for Mario Bianchi.", "develop", ""),
        ("Make a contact card web page for Mario Bianchi.", "develop", ""),
        ("Build an app to manage my contacts.", "develop", ""),
        ("Make a contacts app I can import my vCards into.", "develop", ""),
        ("Build a contacts importer for my CRM.", "develop", ""),
        ("Build a contact manager that imports my vCards.", "develop", ""),
        ("Make a calendar widget I can import into my site.", "develop", ""),
        ("Fammi un calendario con le date importanti.", "develop", ""),
        ("Build a contact card with HTML and CSS.", "develop", ""),
        ("Create a responsive contact card component in React.", "develop", ""),
        ("Create a contact card UI for my app.", "develop", ""),
        ("Make a calendar event component.", "develop", ""),
        ("Crea una pagina contatti per il mio sito.", "develop", ""),
        ("Fammi un modulo di contatto per il sito.", "develop", ""),
        ("Crea un'app per gestire i contatti.", "develop", ""),
        ("Make a calendar app for my team.", "develop", ""),
        ("Make a calendar page for December.", "develop", ""),
        ("Write a Python script that reads my contacts file.", "develop", ""),
        ("Make a subtitle editor.", "develop", ""),
        ("Write a script to import my calendar into a database.", "develop", ""),
        ("What is a vCard?", "chat", ""),
    ] {
        cases.push((text.to_owned(), route, kind));
    }
    let mut errors = Vec::new();
    for (text, expected_route, kind) in cases {
        let suggested_format = asks_for_a_document(&text);
        if expected_route == "file" && suggested_format != Some(kind) { errors.push(format!("{text}: expected file advice {kind}, got {suggested_format:?}")); }
        let (actual, asked) = routed_action(&mut user(&text), false, &mut Routes::new(), json!({"route":expected_route,"file_format":kind}));
        let route = actual.unwrap();
        if route["route"] != expected_route || route["file_format"].as_str().unwrap_or("") != kind ||
            (expected_route == "file" && asked != 1) {
            errors.push(format!("{text}: expected {expected_route}/{kind}, got {}/{} ({}, {})",
                route["route"], route["file_format"], route["source"], route["rescued"]));
        }
    }
    assert!(errors.is_empty(), "{} failures:\n{}", errors.len(), errors.join("\n"));
}

/// A chat whose project delivered `files` (`DELIVERED_KEY`, as the task loop sets it) and whose last
/// turns offered more checks, then `text`; `delivered` false: the same chat without a delivered project.
fn after_delivery(text: &str, files: &[&str], delivered: bool) -> Value {
    let mut body = json!({"model": "qwen3.6:35b-coding", "messages": [
        {"role": "user", "content": "Vorrei un minigioco 3d: una base di lancio da cui lanciare una spaceship nello spazio."},
        {"role": "assistant", "content": "Fatto. Apri il file `index.html` nel browser. Vuoi che faccia altri controlli?"},
        {"role": "user", "content": text}]});
    if delivered {
        body[DELIVERED_KEY] = json!({"root": "/tmp/earendel-hand-over/progetto-c5ff3da406df", "files": files});
    }
    body
}

/// Live 2026-12-01 (SPACE X): «no dammi il file da scaricare soltanto e lo provo grazie» waited 42 s for
/// the classifier, which chose develop, and a job reopened the delivered game for 8 minutes. A request
/// for what the project already delivered is handed over by the host, by rule: a chat route marked
/// `hand_over` (the project's one file, or its ZIP), no classifier, no job. Its neighbours (a file to
/// make, a change, a question, a chat with no delivered project) stay what they were.
#[test]
fn a_request_for_the_delivered_file_is_handed_over_by_rule_and_its_neighbours_stay() {
    const ONE: &[&str] = &["index.html"];
    const SEVERAL: &[&str] = &["index.html", "vendor/three-r128/three.min.js", "vendor/three-r128/OrbitControls.js"];
    // (message, files, delivered, expected): «file:<name>» or «zip» for a hand-over; else
    // «<route> <job|no job>», the route the message takes today (the stand-in classifier answers develop,
    // as the live one did) and whether a job starts.
    let rows: &[(&str, &[&str], bool, &str)] = &[
        ("no dammi il file da scaricare soltanto e lo provo grazie", ONE, true, "file:index.html"),
        ("give me the file", ONE, true, "file:index.html"),
        ("Just give me the file again.", ONE, true, "file:index.html"),
        ("Could you resend the file?", ONE, true, "file:index.html"),
        ("Just send it again, please.", ONE, true, "file:index.html"),
        ("Mandami di nuovo il file, grazie.", ONE, true, "file:index.html"),
        ("Rimandamelo, per favore.", ONE, true, "file:index.html"),
        ("Puoi reinviarmi il file?", ONE, true, "file:index.html"),
        ("Can you test the file again?", ONE, true, "develop job"),
        ("Try it again", ONE, true, "develop job"),
        ("Send the file once more.", ONE, true, "file:index.html"),
        ("dammi un nuovo file", ONE, true, "develop job"),
        ("Send me one more file.", ONE, true, "develop job"),
        ("Try again.", ONE, true, "develop job"),
        ("Fammelo di nuovo.", ONE, true, "develop job"),
        ("Change the color and send me the file again.", ONE, true, "develop job"),
        ("Sistemalo e rimandami il file.", ONE, true, "develop job"),
        ("Give me the file again", ONE, false, "develop job"),
        ("Send me the file to download.", ONE, true, "file:index.html"),
        ("just the file, thanks", ONE, true, "file:index.html"),
        ("the zip please", ONE, true, "zip"),
        ("Where is the file?", ONE, true, "file:index.html"),
        ("dammi il file da scaricare", ONE, true, "file:index.html"),
        ("mandami lo zip", ONE, true, "zip"),
        ("Send me the zip of the project.", ONE, true, "zip"),
        ("mandami lo zip del progetto", ONE, true, "zip"),
        ("fammelo scaricare", ONE, true, "file:index.html"),
        ("solo il file grazie", ONE, true, "file:index.html"),
        ("Can you send me the file please?", ONE, true, "file:index.html"),
        ("dov'è il file?", ONE, true, "file:index.html"),
        ("mi serve il file", ONE, true, "file:index.html"),
        ("no, the file please, I'll try it", ONE, true, "file:index.html"),
        ("passami l'index.html", ONE, true, "file:index.html"),
        ("dammi tutti i file", ONE, true, "zip"),
        ("give me the file", SEVERAL, true, "zip"),
        ("dammi il file da scaricare", SEVERAL, true, "zip"),
        ("Send me the project", SEVERAL, true, "zip"),
        ("dammi solo index.html", SEVERAL, true, "file:index.html"),
        ("send me OrbitControls.js", SEVERAL, true, "file:vendor/three-r128/OrbitControls.js"),
        // Neighbours: a file to make, a change, a question, a refusal, work on the file.
        ("make me a PDF of it", ONE, true, "file no job"),
        ("fammi un pdf del gioco", ONE, true, "file no job"),
        ("make the file smaller", ONE, true, "develop job"),
        ("give me a version with sound", ONE, true, "develop job"),
        ("dammi una versione con il suono", ONE, true, "develop job"),
        ("rendi il file più leggero", ONE, true, "develop job"),
        ("what does the file do?", ONE, true, "develop job"),
        ("che file è?", ONE, true, "develop job"),
        ("test the file", ONE, true, "develop job"),
        ("no file, just tell me how it works", ONE, true, "develop job"),
        ("aggiungi il suono e poi dammi il file", ONE, true, "develop job"),
        ("grazie, funziona!", ONE, true, "develop job"),
        ("ok", ONE, true, "develop job"),
        // No delivered project: the same words stay what they are today.
        ("give me the file", ONE, false, "develop job"),
        ("dammi il file da scaricare", ONE, false, "develop job"),
        ("mandami lo zip", ONE, false, "develop job"),
        ("the zip please", ONE, false, "develop job"),
    ];
    assert!(rows.len() >= 30);
    let mut errors = Vec::new();
    for (text, files, delivered, expected) in rows {
        let mut body = after_delivery(text, files, *delivered);
        let suggested = if *expected == "file no job" { "file" } else { "develop" };
        let (route, asked) = routed_action(&mut body, false, &mut Routes::new(), Value::Object(empty_action(suggested)));
        let route = route.expect("a route");
        let got = if route["rescued"] == "hand_over" {
            assert_eq!((asked, route["route"].as_str(), route["source"].as_str()), (0, Some("chat"), Some("rule")), "{text}: no classifier, no job");
            match route["hand_over"]["file"].as_str() {
                Some(file) => format!("file:{file}"),
                None => "zip".to_string(),
            }
        } else {
            let route = route["route"].as_str().unwrap_or("").to_string();
            let job = if route == "develop" { "job" } else { "no job" };
            format!("{route} {job}")
        };
        if got != *expected {
            errors.push(format!("{text:?} (delivered {delivered}, {} files): expected {expected}, got {got}", files.len()));
        }
    }
    assert!(errors.is_empty(), "{} of {} rows:\n{}", errors.len(), rows.len(), errors.join("\n"));
}

#[test]
fn a_model_project_choice_for_video_and_audio_starts_one_job() {
    for text in ["Mi serve un video MP4 di tre secondi che passi dal blu al verde al rosso, con un tono e il WAV separato.",
                 "Genera finale.mp4 con un tono e crea anche segnale.wav.",
                 "Potresti prepararmi un video MP4 e il suo audio WAV?",
                 "Could you create an MP4 clip and its WAV soundtrack?"] {
        let (route, calls) = routed(&mut user(text), false, &mut Routes::new());
        let route = route.unwrap();
        assert_eq!((calls, route["route"].as_str(), route["source"].as_str()), (1, Some("develop"), Some("model")), "{text}");
    }
}

#[test]
fn named_single_html_deliveries_keep_the_browser_file_contract() {
    for text in [
        "Realizza una guida HTML offline per riconoscere le nuvole, con ricerca e 36 schede su forme, quota, meteo tipico ed esempio di osservazione. Consegnami un unico file nuvole.html di almeno 44 KB, con testi già inclusi nella pagina.",
        "Write an offline visitor guide with a filter for each room. Deliver a single file rooms.htm.",
    ] {
        let (route, asked) = routed(&mut user(text), false, &mut Routes::new());
        assert_eq!(asked, 1, "{text}");
        assert_eq!(route.unwrap()["route"], "develop");
        assert_eq!(di::routed_contract(text, &json!({"runtime":"python"}))["static_format"], "html");
    }
    for text in [
        "Spiegami cosa fa il file colori.html.",
        "Write an article about the file rooms.html.",
        "Give me the original file rooms.html.",
        "Rispondi con uno snippet HTML per il pulsante.",
    ] {
        assert!(!asks_to_make(text), "{text}");
    }
    assert_eq!(di::named_single_html_output("Create a single file styles.html.js"), None);
    let (route, asked) = routed_action(&mut user("Create a PDF report about index.html."), false, &mut Routes::new(), json!({"route":"file","file_format":"pdf"}));
    assert_eq!(asked, 1);
    assert_eq!(route.unwrap()["file_format"], "pdf");
}

#[test]
fn receiving_one_named_file_uses_its_own_chat_delivery_without_requesting_a_new_job() {
    for text in ["Give me a single file named flight.html", "Dammi un unico file chiamato flight.html"] {
        assert!(!asks_to_make(text), "{text} only asks to receive a file");
        for cards in [false, true] {
            let mut body = after_delivery(text, &["flight.html", "notes.txt"], true);
            if cards {
                body[DELIVERED_KEY]["cards"] = json!([{"id":"previous-assistant-upload","name":"flight.html"}]);
            }
            let (route, asked) = routed(&mut body, false, &mut Routes::new());
            let route = route.unwrap();
            assert_eq!(route["rescued"], "hand_over", "{route}");
            assert_eq!(route["route"], "chat");
            assert_eq!(route["hand_over"]["file"], "flight.html");
            assert_eq!(route["hand_over"]["original"], cards);
            assert_eq!(asked, 0);
        }
    }
    for (request, delivered) in [
        ("Give me a single file named different.html", true),
        ("Give me a single file named flight.html and change its score", true),
        ("Give me a single file named flight.html", false),
    ] {
        let mut body = after_delivery(request, &["flight.html"], delivered);
        let (route, _) = routed(&mut body, false, &mut Routes::new());
        assert_ne!(route.unwrap()["rescued"], "hand_over", "{request}");
    }
}

#[test]
fn a_named_download_from_a_stopped_project_never_runs_the_project() {
    for (text, files, requested) in [
        ("Could you put the existing main.py in this chat as a separate download? I just want to open that source file.", vec!["main.py","README"], "main.py"),
        ("Give me only the existing last-light.html as a downloadable file.", vec!["last-light.html","build_check.js"], "last-light.html"),
        ("Dammi solo il file esistente mappa.csv da scaricare.", vec!["dati/mappa.csv"], "mappa.csv"),
        ("Send me only the existing panel.txt.", vec!["a/panel.txt","b/panel.txt"], "panel.txt"),
        ("Send me only the existing a/panel.txt.", vec!["a/panel.txt","b/panel.txt"], "a/panel.txt"),
        ("Send me only the existing panel.txt.", vec!["unrelated.txt"], "panel.txt"),
    ] {
        let mut body = after_delivery(text, &files, true);
        body[DELIVERED_KEY]["unfinished"] = json!(true);
        body[DELIVERED_KEY]["unfinished_state"] = json!("cancelled");
        let (route, asked) = routed(&mut body, true, &mut Routes::new());
        let route = route.unwrap();
        assert_eq!(route["rescued"], "hand_over", "{text}: {route}");
        assert_eq!(asked, 0);
        assert_eq!(route["hand_over"]["file"], requested);
        assert_eq!(route["hand_over"]["as_saved"], true);
    }
    for (text, original) in [
        ("Send the ZIP again.", true),
        ("Send the most recent completed project download again. I stopped the new change.", true),
        ("Ho annullato la modifica. Rimandami l’ultimo allegato.", true),
        ("Please send my previous export. I cancelled the edit.", true),
        ("Download the previous project attachment again.", true),
        ("I stopped that edit. Please put the last completed project back here as a downloadable ZIP.", true),
        ("Ho fermato quella modifica. Metti qui il progetto completato come archivio ZIP scaricabile.", true),
        ("Place the previous project in the chat.", true),
        ("I would like my previous project as a ZIP.", true),
        ("Vorrei il progetto precedente come archivio ZIP.", true),
        ("Please attach the last finished version again so I can download it here.", true),
        ("Rimandami l’ultima versione completata.", true),
        ("Just give me the existing project as a ZIP file.", false),
        ("Mandami il progetto attuale in formato ZIP.", false),
    ] {
        let mut body = after_delivery(text, &["demo.html"], true);
        body[DELIVERED_KEY]["cards"] = json!([{"id":"previous-zip","name":"progetto.zip"}]);
        body[DELIVERED_KEY]["unfinished"] = json!(true);
        body[DELIVERED_KEY]["unfinished_state"] = json!("cancelled");
        let (route, asked) = routed(&mut body, true, &mut Routes::new());
        let route = route.unwrap();
        assert_eq!(route["rescued"], "hand_over", "{text}");
        assert_eq!(asked, 0);
        assert_eq!(route["hand_over"]["original"], original, "{text}");
    }
    for cards in [
        json!([{"id":"report","name":"report.pdf"}]),
        json!([{"id":"a","name":"part-a.zip"},{"id":"b","name":"part-b.zip"}]),
    ] {
        let text = "Place the previous project in the chat as a ZIP.";
        let mut body = after_delivery(text, &["report.pdf"], true);
        body[DELIVERED_KEY]["cards"] = cards;
        let (route, asked) = routed(&mut body, true, &mut Routes::new());
        assert_eq!(route.unwrap()["hand_over"]["issue"], "receipt_or_change");
        assert_eq!(asked, 0);
    }
    for text in ["Could you put the previous project in the chat with the new options?",
        "Surface the last finished project in this chat as a download.", "Metti qui il progetto completato se è pronto.",
        "Send the thing we discussed again, if the demo is ready.", "Rimandami quello di cui parlavamo ieri.",
        "I stopped the edit. Send my previous export if the demo is ready.",
        "I stopped the edit after changing the theme. Send my previous export.",
        "I stopped working on demo.html. Send the latest export again."] {
        let mut body = after_delivery(text, &["demo.html"], true);
        body[DELIVERED_KEY]["cards"] = json!([{"id":"previous-zip","name":"progetto.zip"}]);
        let (route, asked) = routed(&mut body, true, &mut Routes::new());
        assert_eq!(route.unwrap()["hand_over"]["issue"], "receipt_or_change", "{text}");
        assert_eq!(asked, 0);
    }
    for text in [
        "Edit the previous project then put it in this chat as a ZIP.",
        "Modifica il progetto precedente, poi mettilo qui come ZIP.",
        "Move the last finished project into the releases folder.",
        "Could you explain how to put the last project here as a downloadable ZIP?","Fix the existing demo.html and send it.", "Regenerate demo.html, then let me download it.", "Give me only the new demo.html.", "Continue the project.",
        "Add keyboard controls and give me the existing project as a ZIP file.",
        "Resume work on the last finished version and attach it.", "Attach the last version after fixing its controls.",
        "Update the existing project, then send me the ZIP.", "Convert the project to a PDF."] {
        let mut body = after_delivery(text, &["demo.html"], true);
        body[DELIVERED_KEY]["unfinished"] = json!(true);
        body[DELIVERED_KEY]["unfinished_state"] = json!("cancelled");
        let (route, _) = routed(&mut body, true, &mut Routes::new());
        assert_ne!(route.unwrap()["rescued"], "hand_over", "{text}");
    }
}

#[test]
fn a_desired_copy_selects_an_existing_source_independently_of_its_language() {
    use super::{requested_copy, RequestedCopy};
    for (text, path) in [
        ("I would like a downloadable copy of the src/main.rs already on disk in this project, by itself, so I can read it.", "src/main.rs"),
        ("I just need a separate copy of the current notes/design.md to inspect it.", "notes/design.md"),
        ("Vorrei una copia scaricabile di config/tabella.toml già presente sul disco, per leggerla.", "config/tabella.toml"),
        ("I want to receive a copy of the source file alarm.lua.", "alarm.lua"),
        ("Vorrei avere una copia del file turni.csv.", "turni.csv"),
        ("Send me a copy of the current data.parquet.", "data.parquet"),
        ("Allegami una copia di rilievi.gpx da solo.", "rilievi.gpx"),
    ] {
        assert!(matches!(requested_copy(text), Some(RequestedCopy::Source(found)) if found == path), "{text}");
        let mut body = after_delivery(text, &[path, "README.md"], true);
        let (route, calls) = routed(&mut body, true, &mut Routes::new());
        assert_eq!(calls, 0, "{text}");
        let route = route.unwrap();
        assert_eq!(route["hand_over"]["file"], path, "{text}");
        assert_eq!(route["hand_over"]["as_saved"], true, "{text}");
    }
    for text in ["I need a copy of the config.ini if we have the latest settings.",
                 "Vorrei una copia di dati.csv con qualche dettaglio in più."] {
        assert!(matches!(requested_copy(text), Some(RequestedCopy::Clarify(_))), "{text}");
    }
    for text in ["I want to modify flags.lua and then get a copy.",
                 "Create a copy of scene.json in another directory.",
                 "Vorrei prima modificare agenda.md e poi riceverne una copia.",
                 "Vorrei una copia di dati.csv. Modifica i titoli prima."] {
        assert!(requested_copy(text).is_none(), "{text}");
        let mut body = after_delivery(text, &["flags.lua","scene.json","agenda.md","dati.csv"], true);
        let (route, _) = routed(&mut body, true, &mut Routes::new());
        assert_ne!(route.unwrap()["rescued"], "hand_over", "{text}");
    }
}

#[test]
fn existing_file_resolves_within_the_delivery_or_asks_to_disambiguate() {
    for text in ["Just give me the existing file.", "Mandami il file attuale.", "Please send the existing file as a downloadable file."] {
        for cards in [json!([{"id":"one","name":"progetto.zip"}]), json!([{"id":"one","name":"a.pdf"},{"id":"two","name":"b.csv"}]), json!([])] {
            let mut body = after_delivery(text, &["totals.lua","sample.tsv"], true);
            body[DELIVERED_KEY]["cards"] = cards.clone();
            let (route, asked) = routed(&mut body, true, &mut Routes::new());
            let route = route.unwrap();
            assert_eq!(route["rescued"], "hand_over", "{text}: {route}");
            assert_eq!(asked, 0);
            if cards.as_array().unwrap().len() == 1 {
                assert_eq!(route["hand_over"]["file"], "progetto.zip");
                assert_eq!(route["hand_over"]["original"], true);
            } else {
                assert_eq!(route["hand_over"]["issue"], "need_name");
            }
        }
    }
    for (text, same_branch) in [("Fix the existing file and send it.",true),
        ("Replace the current file.",true),("Just give me the existing file.",false)] {
        let mut body = after_delivery(text, &["a.lua"], same_branch);
        let (route, _) = routed(&mut body, true, &mut Routes::new());
        assert_ne!(route.unwrap()["rescued"], "hand_over", "{text}");
    }
}

#[test]
fn a_read_only_explanation_can_request_one_source_from_the_completed_project() {
    for (request, source) in [
        ("I want to read the current main.py on its own. Attach that existing source file exactly as it is.", "main.py"),
        ("I would like to inspect `tools/a.lua`. Please send it unchanged.", "tools/a.lua"),
        ("Voglio leggere `src/lib.rs`. Allegami quel file così com’è.", "src/lib.rs"),
        ("I just need the current src/main.rs from this project, exactly as it stands. Attach that file for me to open.", "src/main.rs"),
        ("I only want `tools/a.lua` from my workspace. Could you send it for me to inspect?", "tools/a.lua"),
    ] {
        let mut body = after_delivery(request, &["main.py","README.md","tools/a.lua","src/lib.rs","src/main.rs"], true);
        body[DELIVERED_KEY]["cards"] = json!([{"id":"archive","name":"progetto.zip"}]);
        body[CLOUD_KEY] = json!(APPROVED_PROJECT);
        let (route, asked) = routed(&mut body, true, &mut Routes::new());
        let route = route.unwrap();
        assert_eq!(route["rescued"], "hand_over", "{request}");
        assert_eq!(route["hand_over"]["file"], source);
        assert_eq!(route["hand_over"]["as_saved"], true);
        assert_eq!(asked, 0);
    }
    let folder = std::env::temp_dir().join(format!("earendel-uncertain-source-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let folder = folder.canonicalize().unwrap();
    std::fs::write(folder.join("main.py"), "# saved").unwrap();
    for request in [
        "I need main.py after the instrumentation pass. Please attach it.",
        "I need main.py. Attach it once the telemetry is smaller.",
    ] {
        let mut body = after_delivery(request, &["main.py","README.md"], true);
        body[DELIVERED_KEY]["root"] = json!(folder);
        let (route, asked) = routed(&mut body,true,&mut Routes::new());
        assert_eq!(route.unwrap()["hand_over"]["issue"], "copy_or_change", "{request}");
        assert_eq!(asked, 0);
    }
    std::fs::remove_file(folder.join("main.py")).unwrap();
    let mut stale = after_delivery("I need main.py after the instrumentation pass. Please attach it.", &["main.py"], true);
    stale[DELIVERED_KEY]["root"] = json!(folder);
    assert_ne!(routed(&mut stale,true,&mut Routes::new()).0.unwrap()["rescued"], "hand_over");
    std::fs::remove_dir(&folder).unwrap();
    for request in [
        "Fix main.py. Attach that existing source file exactly as it is.",
        "I want to read main.py and README.md. Attach those files.",
        "Send main.py and README.md.",
        "I want to inspect ../main.py. Please send it unchanged.",
        "I want to inspect main.py. Do not send it.",
        "Explain main.py. Attach it unchanged.",
        "I want to inspect main.py. Please send it and then update it.",
    ] {
        let mut body = after_delivery(request,&["main.py","README.md"],true);
        let (route, _) = routed(&mut body,true,&mut Routes::new());
        assert_ne!(route.unwrap()["rescued"], "hand_over", "{request}");
    }
}

#[test]
fn multi_file_project_decisions_keep_the_project_contract() {
    for (text, runtime) in [
        ("Crea e consegna lo ZIP di un progetto Python 3 utilizzabile offline chiamato Registro. Implementa un CLI registro.py con SQLite, con parsing CSV e report in moduli separati. Esempio: python3 registro.py --db dati.db importa movimenti.csv. Il CSV UTF-8 ha intestazione id,data,categoria,importo, date ISO e importi con punto e due decimali anche negativi. Importa atomicamente: salta gli ID già presenti, ma su una riga non valida annulla tutto l’import e termina con errore. Il comando report AAAA-MM stampa CSV con intestazione categoria,totale, righe ordinate per categoria e totali esatti a due decimali. Il comando esporta copia.csv riscrive il CSV originale ordinato per id. Includi README con esempi e test unittest eseguibili. Usa solo la libreria standard. Esegui i test e consegna i sorgenti.", "python"),
        ("Build a Cargo workspace with a CLI crate and a library crate. Return the project as a zip.", "rust"),
        ("Prepara un progetto Cargo con libreria e binario in due crate separati. Consegnami i sorgenti.", "rust"),
        ("Create a multi-file project with separate modules and a test suite. You choose the language.", "generic"),
    ] {
        let mut body = user(text);
        let mut routes = Routes::new();
        let (route, calls) = routed(&mut body, false, &mut routes);
        assert_eq!((calls, route.unwrap()["route"].as_str()), (1, Some("develop")), "{text}");
        let contract = crate::developer_runtime::project_request(&body, &routes);
        assert_eq!(contract["runtime"], runtime, "{text}: {contract}");
        assert!(contract["static_format"].is_null() && contract["skill_error"].is_null(), "{text}: {contract}");
    }
}

#[test]
fn only_source_project_zip_requests_carry_the_archive_contract() {
    for text in [
        "Create a zip archive of a Python project with two source modules.",
        "Realizza un progetto Cargo con due crate. Consegna il progetto in formato ZIP.",
        "Build a Cargo workspace with two crates and send it as a zip.",
        "Build a Rust program with separate modules. Deliver the sources as a ZIP.",
    ] {
        assert!(di::project_archive_request(text), "{text}");
        assert!(!di::asks_for_program_made_file(text), "{text}: its ZIP contains sources");
        assert_eq!(di::static_file_format(text), None, "{text}");
    }
    for text in [
        "Build a Cargo workspace that opens an input zip and lists the files.",
        "Make a SQLite database of three books.", "Create a zip archive with three poems.",
        "Give me the existing project ZIP.", "Spiegami come creare un progetto Cargo.",
        "Build a Cargo workspace or use standalone files and deliver a zip?",
        "Write a project proposal about Python tooling.", "Crea un progetto per il mio matrimonio.",
        "Write a single file named report.csv.", "Write a Python script that extracts a ZIP.",
    ] {
        assert!(!di::project_archive_request(text), "{text}");
    }
    let mut body = user("Build a Cargo workspace with two crates. Use the attached CSV to test the parser.");
    body["files"] = json!([{"id":"sample","name":"sample.csv","type":"file"}]);
    let (route, calls) = routed(&mut body, false, &mut Routes::new());
    assert_eq!((calls, route.unwrap()["route"].as_str()), (1, Some("develop")));
    assert!(di::asks_for_data_file("Make a zip archive with three text files of haiku"));
}
