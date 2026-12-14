//! The presentation's memory lines in the person's profile (`POST /onboarding`, contract 1.12.0): the
//! 0.5 app's `OnboardingMemory` (Onboarding.swift), host-side. One confirmed entry per subject, its id
//! kept in `<support>/chat/onboarding-memory.json` so a redo edits the entry instead of adding one; an
//! entry the person deleted meanwhile is written again; a subject now empty loses its entry. The
//! presentation's language line follows Settings › Language while its text is still one of
//! [`LANGUAGE_LINES`].

use crate::personal_memory::{self, Memory};
use earendel_chat::model::LANGUAGE_LINES;
use earendel_chat::{MemoryLine, PersonMemory};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The local person's profile and the ids file.
pub struct HostMemory;

impl HostMemory {
    fn paths() -> (PathBuf, PathBuf) {
        let person = crate::task_loop::identity::local_id();
        (personal_memory::path_for_user(&person), super::data_dir().join("onboarding-memory.json"))
    }
}

impl PersonMemory for HostMemory {
    fn write(&self, lines: &[MemoryLine]) -> Vec<String> {
        let (profile, ids) = Self::paths();
        write(&profile, &ids, lines, now())
    }

    fn follow_language(&self, english: bool) {
        let (profile, ids) = Self::paths();
        if let Err(e) = follow_language(&profile, &ids, english) {
            eprintln!("[earendel-host] chat: the presentation's language line: {e}");
        }
    }

    /// The Open WebUI chat's per-chat marker (`personal_memory::chat_enabled`). The person is asked
    /// only when a profile folder exists: without one no chat was ever turned off.
    fn chat_off(&self, chats: &[&str]) -> bool {
        let any = std::fs::read_dir(personal_memory::dir())
            .map(|mut d| d.any(|e| e.is_ok_and(|e| e.path().extension().is_some_and(|x| x == "json"))))
            .unwrap_or(false);
        if !any {
            return false;
        }
        let (profile, _) = Self::paths();
        chats.iter().any(|c| !personal_memory::chat_enabled(&profile, c))
    }

    fn set_chat(&self, chats: &[&str], on: bool) -> Result<(), String> {
        let (profile, _) = Self::paths();
        chats.iter().try_for_each(|c| personal_memory::set_chat_enabled(&profile, c, on)).map_err(|e| e.to_string())
    }

    /// Allow confirms the proposal the card names (rewritten first when the person changed it);
    /// deny removes it. A proposal the person already confirmed or deleted on the Memoria page is
    /// left as it is.
    fn proposal_answered(&self, card: &earendel_chat::model::Approval, allow: bool, text: Option<&str>) -> Result<(), String> {
        let (profile, _) = Self::paths();
        let mut memory = personal_memory::load(&profile)?;
        let named = lock(&CARDS).remove(&card.id);
        let shown = card.text.as_deref().unwrap_or("").to_lowercase();
        let Some(id) = named
            .filter(|id| memory.entries.iter().any(|e| &e.id == id))
            .or_else(|| memory.pending().find(|e| e.text.to_lowercase() == shown).map(|e| e.id.clone()))
        else {
            return Ok(());
        };
        if !memory.entries.iter().any(|e| e.id == id && !e.confirmed) {
            return Ok(());
        }
        if allow {
            if let Some(text) = text {
                memory.edit(&id, text).map_err(str::to_string)?;
            }
            memory.confirm(&id).map_err(str::to_string)?;
        } else {
            memory.remove(&id).map_err(str::to_string)?;
        }
        personal_memory::save(&profile, &memory).map_err(|e| e.to_string())
    }
}

/// Which proposal each `memory` card names (card id → entry id). In memory only: a restart withdraws
/// every pending card, and the proposals stay on the Memoria page.
static CARDS: std::sync::Mutex<BTreeMap<String, String>> = std::sync::Mutex::new(BTreeMap::new());

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A `memory` card for the proposal `entry` in this answer, unless one is already waiting for it in
/// this conversation (a regenerate or a continue says the same again).
pub fn propose(sink: &earendel_chat::TurnSink, entry: &personal_memory::Entry) {
    let waiting = sink.pending_memory_cards().unwrap_or_default();
    if waiting.iter().any(|c| c.text.as_deref().is_some_and(|t| t.to_lowercase() == entry.text.to_lowercase())) {
        return;
    }
    match sink.propose_memory(&entry.text) {
        Ok(card) => {
            lock(&CARDS).insert(card.id, entry.id.clone());
        }
        Err(e) => eprintln!("[earendel-host] chat: the memory card: {}", e.message),
    }
}

/// The greeting from a chat model already loaded in the engine (the Light one first): never one that
/// would have to load (on a 64 GB Mac the working model often serves every slot, so Light alone is
/// rarely the one loaded).
pub struct LoadedGreeter;

impl earendel_chat::Greeter for LoadedGreeter {
    fn greet(&self, prompt: &str) -> Option<String> {
        greet_at(&crate::chat_agent::ollama_url(), prompt)
    }
}

fn http(url: String, body: Option<serde_json::Value>, timeout: f64) -> Option<serde_json::Value> {
    use crate::resident_model::io::{urlopen, HttpRequest, Overrides};
    let request = HttpRequest {
        method: Some(if body.is_some() { "POST" } else { "GET" }.into()),
        data: body.map(|b| b.to_string().into_bytes()),
        headers: vec![("Content-Type".into(), "application/json".into())],
        url,
        timeout: Some(timeout),
        as_request: false,
        read_limit: None,
    };
    serde_json::from_slice(&urlopen(&Overrides::none(), &request).ok()?).ok()
}

/// [`LoadedGreeter`] against the engine at `base`: `/api/ps`, then one short `/api/chat` without
/// thinking (Onboarding.swift: 60 tokens, 12 s).
pub fn greet_at(base: &str, prompt: &str) -> Option<String> {
    let ps = http(format!("{base}/api/ps"), None, 2.0)?;
    let loaded: Vec<&str> = ps["models"].as_array()?.iter().filter_map(|m| m["name"].as_str().or_else(|| m["model"].as_str())).collect();
    let model = crate::chat_agent::CHAT_MODELS.iter().find(|m| loaded.contains(m))?;
    let body = serde_json::json!({
        "model": model, "stream": false, "think": false, "keep_alive": earendel_job::ollama::KEEP_ALIVE,
        "messages": [{"role": "user", "content": prompt}],
        "options": {"num_predict": 60, "temperature": 0.7},
    });
    let reply = http(format!("{base}/api/chat"), Some(body), 12.0)?;
    reply["message"]["content"].as_str().map(str::to_string)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn load_ids(path: &Path) -> BTreeMap<String, String> {
    std::fs::read(path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
}

fn save_ids(path: &Path, ids: &BTreeMap<String, String>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_vec(ids)?)
}

/// The language line to adopt when no id is kept (a Mac whose ids stayed in the 0.5 app's defaults).
fn own_language_line(memory: &Memory, ids: &BTreeMap<String, String>) -> Option<String> {
    match ids.get("language").and_then(|id| memory.entries.iter().find(|e| &e.id == id)) {
        Some(kept) => LANGUAGE_LINES.contains(&kept.text.as_str()).then(|| kept.id.clone()),
        None => memory.entries.iter().find(|e| e.confirmed && LANGUAGE_LINES.contains(&e.text.as_str())).map(|e| e.id.clone()),
    }
}

/// Writes `lines` into the profile at `profile`; the failures as `<key>: <reason>`.
pub fn write(profile: &Path, ids_path: &Path, lines: &[MemoryLine], now: i64) -> Vec<String> {
    let mut memory = match personal_memory::load(profile) {
        Ok(m) => m,
        Err(_) => return lines.iter().filter(|l| l.text.is_some()).map(|l| format!("{}: unreadable", l.key)).collect(),
    };
    let mut ids = load_ids(ids_path);
    let mut failures = Vec::new();
    for line in lines {
        let kept = ids.get(&line.key).cloned();
        match (&line.text, kept) {
            (None, Some(id)) => match memory.remove(&id) {
                Ok(()) | Err("not_found") => {
                    ids.remove(&line.key);
                }
                Err(why) => failures.push(format!("{}: {why}", line.key)),
            },
            (None, None) => {}
            (Some(text), kept) => {
                let kept = kept.filter(|id| memory.entries.iter().any(|e| &e.id == id));
                let kept = kept.or_else(|| (line.key == "language").then(|| own_language_line(&memory, &ids)).flatten());
                let done = match kept {
                    Some(id) => memory.edit(&id, text),
                    None => memory.add(text, "page", true, now),
                };
                match done {
                    Ok(entry) => {
                        ids.insert(line.key.clone(), entry.id);
                    }
                    Err(why) => failures.push(format!("{}: {why}", line.key)),
                }
            }
        }
    }
    if personal_memory::save(profile, &memory).is_err() {
        return lines.iter().filter(|l| l.text.is_some()).map(|l| format!("{}: write_failed", l.key)).collect();
    }
    if let Err(e) = save_ids(ids_path, &ids) {
        eprintln!("[earendel-host] chat: the presentation's memory ids: {e}");
    }
    failures
}

/// Settings › Language changed: the presentation's language line says the new language, only while
/// its text is still one of [`LANGUAGE_LINES`] (a line the person edited is theirs); no line is added.
pub fn follow_language(profile: &Path, ids_path: &Path, english: bool) -> Result<bool, String> {
    let wanted = if english { LANGUAGE_LINES[2] } else { LANGUAGE_LINES[1] };
    let mut memory = personal_memory::load(profile)?;
    let mut ids = load_ids(ids_path);
    let Some(id) = own_language_line(&memory, &ids) else { return Ok(false) };
    if memory.entries.iter().any(|e| e.id == id && e.text == wanted) {
        return Ok(false);
    }
    memory.edit(&id, wanted).map_err(str::to_string)?;
    personal_memory::save(profile, &memory).map_err(|e| e.to_string())?;
    ids.insert("language".into(), id);
    save_ids(ids_path, &ids).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(key: &str, text: Option<&str>) -> MemoryLine {
        MemoryLine { key: key.into(), text: text.map(str::to_string) }
    }

    fn texts(profile: &Path) -> Vec<String> {
        personal_memory::load(profile).unwrap().entries.iter().filter(|e| e.confirmed).map(|e| e.text.clone()).collect()
    }

    fn scratch(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("earendel-onboarding-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (dir.join("profile.json"), dir.join("ids.json"), dir)
    }

    /// Onboarding.swift `OnboardingMemory.write`: a redo edits the presentation's own entries, an
    /// entry the person deleted is written again, an empty answer removes its entry, and the
    /// person's own entries are never touched.
    #[test]
    fn a_redo_edits_its_own_entries_and_leaves_the_persons() {
        let (profile, ids, dir) = scratch("redo");
        let mut mine = Memory::default();
        mine.add("I like bar charts.", "chat", true, 1).unwrap();
        personal_memory::save(&profile, &mine).unwrap();

        let first = [line("name", Some("My name is Ada.")), line("language", Some("Answer me in English.")), line("about", Some("About me and Earendel: engines")), line("folder", None)];
        assert!(write(&profile, &ids, &first, 2).is_empty());
        assert_eq!(texts(&profile), ["I like bar charts.", "My name is Ada.", "Answer me in English.", "About me and Earendel: engines"]);

        // The person deleted the name meanwhile; the redo says less about them and speaks Italian.
        let mut m = personal_memory::load(&profile).unwrap();
        let name = m.entries.iter().find(|e| e.text == "My name is Ada.").unwrap().id.clone();
        m.remove(&name).unwrap();
        personal_memory::save(&profile, &m).unwrap();
        let redo = [line("name", Some("Mi chiamo Ada.")), line("language", Some("Rispondimi in italiano.")), line("about", None), line("folder", Some("I miei progetti sono in ~/Code."))];
        assert!(write(&profile, &ids, &redo, 3).is_empty());
        assert_eq!(texts(&profile), ["I like bar charts.", "Rispondimi in italiano.", "Mi chiamo Ada.", "I miei progetti sono in ~/Code."]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Mac from 0.5: the ids stayed in the app's defaults. The presentation's language line is
    /// adopted, not added twice; Settings › Language moves it, and a line the person edited stays.
    #[test]
    fn the_language_line_is_adopted_and_follows_the_language_until_the_person_edits_it() {
        let (profile, ids, dir) = scratch("language");
        let mut old = Memory::default();
        old.add("Rispondimi in italiano.", "page", true, 1).unwrap();
        personal_memory::save(&profile, &old).unwrap();
        assert!(write(&profile, &ids, &[line("language", Some("Answer me in English."))], 2).is_empty());
        assert_eq!(texts(&profile), ["Answer me in English."], "adopted, not added beside it");

        assert_eq!(follow_language(&profile, &ids, false), Ok(true));
        assert_eq!(texts(&profile), ["Rispondimi in italiano."]);
        assert_eq!(follow_language(&profile, &ids, false), Ok(false), "already that language");

        let mut m = personal_memory::load(&profile).unwrap();
        let id = m.entries[0].id.clone();
        m.edit(&id, "Rispondimi in italiano, per favore, e in breve.").unwrap();
        personal_memory::save(&profile, &m).unwrap();
        assert_eq!(follow_language(&profile, &ids, true), Ok(false));
        assert_eq!(texts(&profile), ["Rispondimi in italiano, per favore, e in breve."], "the person's own words stay");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A loopback engine: `/api/ps` lists `loaded`, `/api/chat` answers «Welcome, Ada!»; the
    /// requests it got.
    fn engine(loaded: &'static [&'static str]) -> (String, std::sync::Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut len) = (String::new(), 0usize);
                let _ = reader.read_line(&mut first);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; len];
                let _ = reader.read_exact(&mut body);
                let path = first.split(' ').nth(1).unwrap_or("").to_string();
                kept.lock().unwrap().push((path.clone(), serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null)));
                let answer = if path == "/api/ps" {
                    serde_json::json!({"models": loaded.iter().map(|n| serde_json::json!({"name": n})).collect::<Vec<_>>()})
                } else {
                    serde_json::json!({"message": {"role": "assistant", "content": "Welcome, Ada!"}, "done": true})
                };
                let text = answer.to_string();
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).as_bytes());
            }
        });
        (base, seen)
    }

    #[test]
    fn the_greeting_asks_only_a_chat_model_already_loaded() {
        let (base, seen) = engine(&[]);
        assert_eq!(greet_at(&base, "Greet Ada."), None);
        assert_eq!(seen.lock().unwrap().iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), ["/api/ps"], "no model is loaded for a greeting");

        let (base, seen) = engine(&["qwen3-embedding:4b", "qwen3.6:35b-coding"]);
        assert_eq!(greet_at(&base, "Greet Ada.").as_deref(), Some("Welcome, Ada!"));
        let chat = seen.lock().unwrap().iter().find(|(p, _)| p == "/api/chat").cloned().unwrap().1;
        assert_eq!((chat["model"].as_str(), chat["think"].as_bool()), (Some("qwen3.6:35b-coding"), Some(false)), "{chat}");
        assert_eq!(chat["messages"][0]["content"], "Greet Ada.");
    }

    #[test]
    fn a_line_the_memory_refuses_is_reported_and_the_rest_written() {
        let (profile, ids, dir) = scratch("refused");
        let long = "x".repeat(5000);
        let failures = write(&profile, &ids, &[line("name", Some("My name is Ada.")), line("about", Some(&long))], 1);
        assert_eq!(failures, ["about: too_long"]);
        assert_eq!(texts(&profile), ["My name is Ada."]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
