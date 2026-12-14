//! The presentation's answers in the host (contract 1.12.0, 6d's G7): who the person is in the
//! settings, «seen» kept in the same marker the 0.5 app writes (`<support>/onboarding-seen`), and
//! the personal memory written host-side, one line per subject, through the host's hook.

mod common;

use common::*;
use earendel_chat::service::{Config, MemoryLine, PersonMemory};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct FakeMemory {
    written: Mutex<Vec<Vec<(String, Option<String>)>>>,
    languages: Mutex<Vec<bool>>,
}

impl PersonMemory for FakeMemory {
    fn write(&self, lines: &[MemoryLine]) -> Vec<String> {
        self.written.lock().unwrap().push(lines.iter().map(|l| (l.key.clone(), l.text.clone())).collect());
        lines.iter().filter(|l| l.key == "about" && l.text.is_some()).map(|_| "about: full".to_string()).collect()
    }
    fn follow_language(&self, english: bool) {
        self.languages.lock().unwrap().push(english);
    }
}

fn with(marker: &std::path::Path, memory: Arc<FakeMemory>) -> Config {
    Config { onboarding_marker: Some(marker.to_path_buf()), person_memory: Some(memory), ..Config::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_saved_before_the_person_existed_still_read() {
    let (svc, _) = service("old-settings");
    let old = json!({"language": "it", "appearance": "dark", "tool_calls": "simple", "voice": {"enabled": true, "interruption": true}, "web_search_default": false});
    svc.store()
        .write(|tx| {
            tx.tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('settings', ?1)", [old.to_string()]).unwrap();
            Ok(())
        })
        .unwrap();
    let (status, settings) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(status, 200, "{settings}");
    assert_eq!((settings["language"].as_str(), settings["onboarding_seen"].as_bool()), (Some("it"), Some(false)));
    assert_eq!(settings["person"], json!({"name": "", "call_name": "", "about": ""}));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn seen_is_the_marker_the_app_already_keeps() {
    let dir = temp_dir("onboarding-marker");
    let marker = dir.join("onboarding-seen");
    let (svc, _) = service_with("onboarding-marker-chat", with(&marker, Arc::default()));
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["onboarding_seen"], false);
    // A 0.5 Mac that finished the presentation: not shown again.
    std::fs::write(&marker, "1\n").unwrap();
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["onboarding_seen"], true);
    // Skip: seen, nothing else saved; the marker is written for the app too.
    std::fs::remove_file(&marker).unwrap();
    let (status, s) = call(&svc, "PATCH", "/settings", json!({"onboarding_seen": true})).await;
    assert_eq!((status, s["onboarding_seen"].as_bool()), (200, Some(true)), "{s}");
    assert!(marker.is_file(), "the marker is written");
    let (_, s) = call(&svc, "PATCH", "/settings", json!({"onboarding_seen": false})).await;
    assert_eq!(s["onboarding_seen"], false);
    assert!(!marker.exists(), "shown again at the next start");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn finishing_the_presentation_saves_the_person_and_their_memory() {
    let dir = temp_dir("onboarding-finish");
    let marker = dir.join("onboarding-seen");
    let memory = Arc::new(FakeMemory::default());
    let (svc, _) = service_with("onboarding-finish-chat", with(&marker, memory.clone()));
    let mut app = Stream::open(&svc, "/stream").await;
    app.next().await.unwrap();

    let answers = json!({
        "name": "  Ada   Lovelace ", "call_name": "Ada", "about": "I build\nengines", "projects_folder": "/Volumes/Work/Code", "language": "en"
    });
    let (status, done) = call(&svc, "POST", "/onboarding", answers).await;
    assert_eq!(status, 200, "{done}");
    let s = &done["settings"];
    assert_eq!(s["person"], json!({"name": "Ada Lovelace", "call_name": "Ada", "about": "I build engines", "projects_folder": "/Volumes/Work/Code"}));
    assert_eq!((s["language"].as_str(), s["onboarding_seen"].as_bool()), (Some("en"), Some(true)));
    assert!(marker.is_file());
    assert_eq!(done["memory_failures"], json!(["about: full"]), "a memory refusal is said, the rest is saved");
    let written = memory.written.lock().unwrap().clone();
    let line = |key: &str, text: Option<&str>| (key.to_string(), text.map(str::to_string));
    assert_eq!(
        written,
        [vec![
            line("name", Some("My name is Ada Lovelace. Call me Ada.")),
            line("language", Some("Answer me in English.")),
            line("about", Some("About me and Earendel: I build engines")),
            line("folder", Some("My projects are in /Volumes/Work/Code.")),
        ]]
    );
    let event = app.until(|f| f.1 == "settings.updated").await;
    assert_eq!(event.last().unwrap().2["data"]["person"]["name"], "Ada Lovelace");

    // Redo in Italian with less said: the lines follow, an empty answer removes its line.
    let (status, done) = call(&svc, "POST", "/onboarding", json!({"name": "Ada", "call_name": "Ada", "language": "it"})).await;
    assert_eq!(status, 200, "{done}");
    assert_eq!(done["settings"]["person"], json!({"name": "Ada", "call_name": "Ada", "about": ""}));
    assert_eq!(done["memory_failures"], json!([]));
    assert_eq!(
        memory.written.lock().unwrap()[1],
        [line("name", Some("Mi chiamo Ada.")), line("language", Some("Rispondimi in italiano.")), line("about", None), line("folder", None)]
    );
    assert!(memory.languages.lock().unwrap().is_empty(), "the presentation writes its own language line");

    // Settings › Language: the presentation's language line follows.
    call(&svc, "PATCH", "/settings", json!({"language": "en"})).await;
    call(&svc, "PATCH", "/settings", json!({"language": "en"})).await;
    assert_eq!(*memory.languages.lock().unwrap(), [true], "once, when it changes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn answers_out_of_bounds_are_refused_and_long_ones_cut() {
    let dir = temp_dir("onboarding-bounds");
    let (svc, _) = service_with("onboarding-bounds-chat", with(&dir.join("onboarding-seen"), Arc::default()));
    for bad in [
        json!({"name": "  ", "language": "en"}),
        json!({"name": "Ada", "language": "fr"}),
        json!({"name": "Ada", "language": "en", "projects_folder": "Code"}),
        json!({"name": "Ada", "language": "en", "projects_folder": "/a\u{0}b"}),
    ] {
        let (status, why) = call(&svc, "POST", "/onboarding", bad.clone()).await;
        assert_eq!(status, 400, "{bad} → {why}");
    }
    let (status, _) = call(&svc, "PATCH", "/settings", json!({"person": {"name": "Ada", "projects_folder": "relative"}})).await;
    assert_eq!(status, 400);
    let (_, done) = call(&svc, "POST", "/onboarding", json!({"name": "n".repeat(100), "call_name": "c".repeat(70), "about": "a".repeat(250), "language": "en"})).await;
    let person = &done["settings"]["person"];
    assert_eq!(person["name"].as_str().unwrap().chars().count(), 81, "80 and the ellipsis");
    assert_eq!(person["call_name"].as_str().unwrap().chars().count(), 61);
    assert_eq!(person["about"].as_str().unwrap().chars().count(), 201);
    let (status, s) = call(&svc, "PATCH", "/settings", json!({"person": {"name": "Grace", "call_name": "", "about": ""}})).await;
    assert_eq!((status, s["person"]["name"].as_str()), (200, Some("Grace")), "Settings › General edits the name");
}

struct Greeter(Option<&'static str>, Mutex<Vec<String>>);

impl earendel_chat::service::Greeter for Greeter {
    fn greet(&self, prompt: &str) -> Option<String> {
        self.1.lock().unwrap().push(prompt.to_string());
        self.0.map(str::to_string)
    }
}

/// Onboarding.swift `OnboardingGreeting`: the model greets in one short line only when it is already
/// loaded and answers in time (the host's hook decides); otherwise, or when its reply is not one
/// usable line, the fixed line. Never waits on a model being loaded.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_greeting_is_the_models_line_when_it_can_and_the_fixed_one_otherwise() {
    let (svc, _) = service("greeting-none");
    let (status, g) = call(&svc, "POST", "/onboarding/greeting", json!({"name": "Ada", "language": "en"})).await;
    assert_eq!((status, g), (200, json!({"greeting": "Nice to meet you, Ada. I'm ready when you are.", "from": "fixed"})));
    let (_, g) = call(&svc, "POST", "/onboarding/greeting", json!({"name": "Ada", "call_name": "Adina", "language": "it"})).await;
    assert_eq!(g["greeting"], "Piacere, Adina. Quando vuoi, sono qui.");
    let (_, g) = call(&svc, "POST", "/onboarding/greeting", json!({"language": "en"})).await;
    assert_eq!(g["greeting"], "Nice to meet you. I'm ready when you are.", "no name saved yet");
    let (status, _) = call(&svc, "POST", "/onboarding/greeting", json!({"language": "fr"})).await;
    assert_eq!(status, 400);

    let greeter = Arc::new(Greeter(Some("<think>a warm one</think>\n\n  \"Welcome aboard, Ada!\"  \nMore text."), Mutex::default()));
    let (svc, _) = service_with("greeting-model", Config { greeter: Some(greeter.clone()), ..Config::default() });
    // The saved person and language when the body names none (after POST /onboarding).
    call(&svc, "PATCH", "/settings", json!({"language": "en", "person": {"name": "Ada Lovelace", "call_name": "Ada"}})).await;
    let (_, g) = call(&svc, "POST", "/onboarding/greeting", json!({})).await;
    assert_eq!(g, json!({"greeting": "Welcome aboard, Ada!", "from": "model"}));
    assert_eq!(
        greeter.1.lock().unwrap().clone(),
        ["You are Arc, Earendel's assistant. Greet Ada in English, in a single short and warm sentence, with no questions and no emoji."],
        "only the name and the language reach the model"
    );

    for unusable in ["<b>Hi</b>", "Hi", ""] {
        let greeter = Arc::new(Greeter(Some(unusable), Mutex::default()));
        let (svc, _) = service_with("greeting-unusable", Config { greeter: Some(greeter), ..Config::default() });
        let (_, g) = call(&svc, "POST", "/onboarding/greeting", json!({"name": "Ada", "language": "it"})).await;
        assert_eq!(g, json!({"greeting": "Piacere, Ada. Quando vuoi, sono qui.", "from": "fixed"}), "{unusable:?}");
    }
    let (svc, _) = service_with("greeting-unloaded", Config { greeter: Some(Arc::new(Greeter(None, Mutex::default()))), ..Config::default() });
    let (_, g) = call(&svc, "POST", "/onboarding/greeting", json!({"name": "Ada", "language": "en"})).await;
    assert_eq!(g["from"], "fixed", "no model loaded: the fixed line");
}

#[derive(Default)]
struct HostLanguage(Mutex<Option<bool>>, Mutex<Vec<bool>>);

impl earendel_chat::service::AppLanguage for HostLanguage {
    fn english(&self) -> Option<bool> {
        *self.0.lock().unwrap()
    }
    fn set(&self, english: bool) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(english);
        self.1.lock().unwrap().push(english);
        Ok(())
    }
}

/// The chat's language is the language the host speaks (its job phases, cards and notes): 6a saw
/// an English chat over a host that wrote Italian, because the page's choice never reached it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_chats_language_is_the_hosts_own() {
    let host = Arc::new(HostLanguage(Mutex::new(Some(false)), Mutex::default()));
    let memory = Arc::new(FakeMemory::default());
    let config = Config { app_language: Some(host.clone()), person_memory: Some(memory.clone()), ..Config::default() };
    let (svc, _) = service_with("host-language", config);
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["language"], "it", "the host speaks Italian: the chat says so, whatever its store holds");

    let (status, s) = call(&svc, "PATCH", "/settings", json!({"language": "en"})).await;
    assert_eq!((status, s["language"].as_str()), (200, Some("en")));
    assert_eq!(*host.1.lock().unwrap(), [true], "the person's choice reaches the host");
    assert_eq!(*memory.languages.lock().unwrap(), [true], "a change from what the host spoke");
    let (_, s) = call(&svc, "PATCH", "/settings", json!({"appearance": "dark"})).await;
    assert_eq!((s["language"].as_str(), host.1.lock().unwrap().len()), (Some("en"), 1), "another field leaves it");

    // The app changed it (the 0.5 app's Settings write the host's file): the chat follows.
    *host.0.lock().unwrap() = Some(false);
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["language"], "it");
    let (_, done) = call(&svc, "POST", "/onboarding", json!({"name": "Ada", "language": "en"})).await;
    assert_eq!(done["settings"]["language"], "en");
    assert_eq!(*host.1.lock().unwrap(), [true, true], "the presentation's language too");
}

/// Web search is on by default, as in 0.5 (Open WebUI gave Arc's model `defaultFeatureIds: ["web_search"]`): a new
/// store, and one saved before this default with the old `false` the person never chose, both start with it on. Once
/// the person turns it off it stays off, whatever else they save later (coordinator, 2026-12-11).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn web_search_is_on_unless_the_person_turned_it_off() {
    let (svc, _) = service("web-default-new");
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["web_search_default"], true, "a new store: {s}");

    let (svc, _) = service("web-default-old");
    let old = json!({"language": "it", "appearance": "dark", "tool_calls": "simple", "voice": {"enabled": true, "interruption": true}, "web_search_default": false});
    svc.store()
        .write(|tx| {
            tx.tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('settings', ?1)", [old.to_string()]).unwrap();
            Ok(())
        })
        .unwrap();
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["web_search_default"], true, "an old `false` nobody chose: {s}");
    // Saving another setting does not turn it into a choice.
    let (status, s) = call(&svc, "PATCH", "/settings", json!({"appearance": "light"})).await;
    assert_eq!((status, &s["web_search_default"]), (200, &json!(true)), "{s}");

    let (status, s) = call(&svc, "PATCH", "/settings", json!({"web_search_default": false})).await;
    assert_eq!((status, &s["web_search_default"]), (200, &json!(false)), "{s}");
    let (_, s) = call(&svc, "PATCH", "/settings", json!({"appearance": "dark"})).await;
    assert_eq!(s["web_search_default"], false, "the person's «off» stays: {s}");
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["web_search_default"], false, "{s}");
    let (_, s) = call(&svc, "PATCH", "/settings", json!({"web_search_default": true})).await;
    assert_eq!(s["web_search_default"], true, "{s}");
}
