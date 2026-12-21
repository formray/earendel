//! Start with an empty Node workspace, then write a page. Tool availability must follow
//! the requested interface from the first prompt, never change because the file appeared.
use earendel_core::developer_intent::routed_contract;
use earendel_job::developer_job::{ClassAttrs, Host, Job, Kind};
use earendel_job::developer_jobs::JobsConfig;
use earendel_job::job_runner::{PortTransport, RunnerCancel, RustWs};
use earendel_sandbox::exec::{uuid4_hex, Event};
use earendel_sandbox::HostConfig;
use serde_json::{json, Value};

fn offered(request: &str) -> bool {
    let contract = routed_contract(request, &json!({"source":"model","runtime":"node"}));
    assert_ne!(contract["static_format"], "html", "fixture already selects a single page: {contract}");
    let root = std::env::temp_dir().join(format!("web-discovery-{}", uuid4_hex()));
    std::fs::create_dir(&root).unwrap();
    let config = HostConfig {
        python: "/usr/bin/python3".into(),
        support_dir: None,
    };
    let cancel = RunnerCancel(Event::new());
    let ws = RustWs::open(&root, &config, None, cancel.0.clone()).unwrap();
    let h = Host {
        workspace: &ws,
        cancel: &cancel,
        transport: &PortTransport::new(0),
        generator: None,
        reviewer: None,
        chat: None,
        notify: None,
        briefer: None,
        progress_observer: None,
        live_sink: None,
        vision: None,
        review_v2_generate: None,
        overrides: Default::default(),
        connectors: None,
        engine_probe: None,
        thinking_supported: None,
        chat_turn_module: None,
        chat_turn_default: None,
        web: None,
        today: None,
    };
    let job = Job::new(
        Kind {
            tool_loop: true,
            review_v2: false,
        },
        ClassAttrs::default(),
        JobsConfig::default(),
        contract,
        json!("fixture"),
        Value::Null,
    );
    let initial = job.offered_tool_names(&h);
    let opening = job.opening(&h).unwrap();
    let instructions = opening[1]["content"].as_str().unwrap();
    let browser = initial.as_array().unwrap().iter().any(|name| name == "check_web");
    // On a fresh checkout the bundled scripts do not exist on disk yet.
    // The first request must tell the actor how to reference them without searching the Mac.
    for note in [earendel_sandbox::offline_html::AUTHOR_NOTE, earendel_sandbox::offline_html::DELIVERY_NOTE] {
        assert_eq!(instructions.contains(note), browser, "{request}");
    }
    std::fs::write(root.join("index.html"), "<main>test</main>").unwrap();
    let later = job.offered_tool_names(&h);
    drop(ws);
    std::fs::remove_dir_all(root).unwrap();
    assert_eq!(initial, later, "{request}");
    let names = initial.as_array().unwrap();
    assert!(names.iter().any(|name| name == "find_tools"), "{initial}");
    browser
}

#[test]
fn new_web_projects_offer_the_browser_before_any_file_exists() {
    for request in [
        "Build Tide Clock as a new JavaScript web app. Use separate files for rendering and data.",
        "Build a new JavaScript web app called Solstice. Render a sundial with Three.js.",
        "Crea una nuova app web in JavaScript per organizzare le ricette. Dividi il progetto in moduli.",
        "Create a browser game in JavaScript with a separate test module.",
        "Sviluppa un'applicazione web con Node.js per le prenotazioni.",
    ] {
        assert!(offered(request), "{request}");
    }
}

#[test]
fn a_named_experience_can_target_the_browser_without_a_web_app_label() {
    for request in [
        "Build Marble, a 3D interactive puzzle for the browser. Use separate JavaScript modules.",
        "Crea una simulazione per il browser in JavaScript e verifica i controlli.",
        "Create a self-contained browser project from scratch with JavaScript and tests.",
        "Make a clock that runs in my browser. Use a JavaScript project.",
    ] {
        assert!(offered(request), "{request}");
    }
}

#[test]
fn browser_data_and_web_clients_of_a_service_do_not_request_a_page() {
    for request in [
        "Build a JavaScript CLI to export browser history.",
        "Crea una CLI in JavaScript per leggere la cronologia del browser.",
        "Build a Node.js API for a new JavaScript web app.",
        "Build a JavaScript CLI to test a web app offline in the browser.",
        "Crea un backend in JavaScript per una nuova app web.",
        "Crea una API REST in Node.js per un'applicazione web.",
        "Create a Node.js tool to search for browser history entries.",
        "Crea uno script per cercare nella cronologia del browser in JavaScript.",
        "Create a JavaScript utility for the browser cache.",
        "Create an API for the browser in Node.js.",
        "Crea un servizio per il browser in JavaScript.",
        "Write a JavaScript CLI to sort bookmarks in my browser.",
        "Build a Node.js script to export data. View the CSV in the browser.",
    ] {
        assert!(!offered(request), "{request}");
    }
}
