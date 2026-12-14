//! Once per Mac, when the chat first opens: the Swift app's onboarding answers go to the host (core
//! `migrate`, agreed with S2). Done when `<support>/shell/defaults-migrated` exists; it is written only
//! after the host took the answers, so a failure is tried again at the next launch.

use crate::platform::Platform;
use crate::shell::Shared;
use earendel_shell_core::http::{self, Request};
use earendel_shell_core::migrate;
use std::sync::atomic::{AtomicBool, Ordering};
use serde_json::Value;
use std::time::Duration;

const SETTINGS: &str = "/earendel/chat/v1/settings";
static STARTED: AtomicBool = AtomicBool::new(false);
/// `<support>/language` existed before this run started anything: the Swift app wrote it (the host, a
/// page or setup may write it later in the run, so it is looked at first).
static LANGUAGE_FILE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Called before the first start of setup and the host.
pub fn note_start(support: &std::path::Path) {
    LANGUAGE_FILE.get_or_init(|| support.join("language").is_file());
}

/// How long the chat page waits for the carry-over before it loads anyway.
const PAGE_WAIT: Duration = Duration::from_secs(5);

/// Runs the carry-over once per process, then `load` (the chat page's) when it has ended or after
/// [`PAGE_WAIT`], whichever comes first: the page then reads what was carried over instead of writing
/// over it first (a choice it writes marks a key as already chosen). A later call loads at once.
pub fn once_then(shell: Shared, load: impl FnOnce() + Send + 'static) {
    if STARTED.swap(true, Ordering::SeqCst) {
        load();
        return;
    }
    type Load = std::sync::Arc<std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>>;
    let load: Load = std::sync::Arc::new(std::sync::Mutex::new(Some(Box::new(load))));
    let started = std::time::Instant::now();
    let fire = move |load: &Load, why: &str| {
        let taken = load.lock().unwrap().take();
        if let Some(load) = taken {
            eprintln!("[earendel-shell] chat page loaded after {} ms ({why})", started.elapsed().as_millis());
            load();
        }
    };
    let (timer, fire_late) = (load.clone(), fire);
    std::thread::spawn(move || {
        std::thread::sleep(PAGE_WAIT);
        fire_late(&timer, "the carry-over still runs");
    });
    std::thread::spawn(move || {
        match run(&shell) {
            Ok(what) => eprintln!("[earendel-shell] onboarding answers: {what}"),
            Err(why) => eprintln!("[earendel-shell] onboarding answers not carried over ({why}); again at the next launch"),
        }
        match preferences(&shell) {
            Ok(what) => eprintln!("[earendel-shell] preferences: {what}"),
            Err(why) => eprintln!("[earendel-shell] preferences not carried over ({why}); again at the next launch"),
        }
        match settings(&shell) {
            Ok(what) => eprintln!("[earendel-shell] settings: {what}"),
            Err(why) => eprintln!("[earendel-shell] settings not carried over ({why}); again at the next launch"),
        }
        match more_preferences(&shell) {
            Ok(what) => eprintln!("[earendel-shell] preferences, second batch: {what}"),
            Err(why) => eprintln!("[earendel-shell] preferences, second batch not carried over ({why}); again at the next launch"),
        }
        fire(&load, "the carry-over ended");
    });
}

fn swift_domain() -> String {
    std::env::var("EARENDEL_SHELL_SWIFT_DOMAIN").unwrap_or_else(|_| migrate::SWIFT_DOMAIN.to_string())
}

fn session_token(shell: &Shared) -> Result<String, String> {
    (0..30)
        .find_map(|_| {
            earendel_shell_core::token::read(&shell.support).or_else(|| {
                std::thread::sleep(Duration::from_secs(1));
                None
            })
        })
        .ok_or_else(|| "no session token".into())
}

/// The Swift app's 16 preferences into `/preferences` (chat protocol 1.21.0, core `preferences`): once,
/// marked by `<support>/shell/preferences-migrated`; a host without the route is tried at the next launch.
/// The Swift app's language, look, tool calls, reading aloud, introduction and picture into v1
/// `/settings`, once (marker `<support>/shell/settings-migrated`), each only where the host still has
/// its default (core `settings_plan`, `avatar_plan`). The picture goes in a PATCH of its own, as it is.
fn settings(shell: &Shared) -> Result<String, String> {
    use earendel_shell_core::preferences as prefs;
    let marker = shell.support.join("shell/settings-migrated");
    if marker.exists() {
        return Ok("already carried over".into());
    }
    // Any key of the Swift app tells that it ran here (its defaults are then what the person saw).
    let keys: Vec<&str> = prefs::SETTINGS_KEYS.iter().chain(prefs::KEYS.iter()).chain(prefs::MORE_KEYS.iter()).copied().collect();
    let swift = shell.platform.app_defaults(&swift_domain(), &keys);
    let token = session_token(shell)?;
    let reply = http::send(shell.endpoint, &Request::get(SETTINGS, Some(&token))).map_err(|e| format!("{e:?}"))?;
    if reply.status != 200 {
        return Err(format!("/settings answered HTTP {}", reply.status));
    }
    let host = reply.json().unwrap_or_default();
    let mut done = Vec::new();
    let language_file = *LANGUAGE_FILE.get_or_init(|| shell.support.join("language").is_file());
    match prefs::settings_plan(&swift, &host, language_file) {
        Some(patch) => {
            let reply = http::send(shell.endpoint, &Request::patch(SETTINGS, Some(&token), patch.to_string().as_bytes())).map_err(|e| format!("{e:?}"))?;
            if reply.status != 200 {
                return Err(format!("PATCH /settings answered HTTP {}: {}", reply.status, String::from_utf8_lossy(&reply.body).chars().take(200).collect::<String>()));
            }
            done.push(format!("sent {}", patch.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default()));
        }
        None if swift.is_empty() => done.push("the Swift app left none".into()),
        None => done.push("nothing differs from what the host has".into()),
    }
    // The picture only on a Mac where the Swift app ran; unreadable or of another kind: nothing.
    let picture = shell.support.join("avatar-person.png");
    if !swift.is_empty() && picture.is_file() {
        match std::fs::read(&picture).ok().and_then(|bytes| prefs::avatar_plan(&bytes, &host)) {
            Some(patch) => match http::send(shell.endpoint, &Request::patch(SETTINGS, Some(&token), patch.to_string().as_bytes())) {
                Ok(r) if r.status == 200 => done.push("picture sent".into()),
                Ok(r) => done.push(format!("picture refused (HTTP {})", r.status)),
                Err(e) => return Err(format!("picture not sent ({e:?})")),
            },
            None => done.push("picture kept out (unreadable, not a PNG, JPEG, GIF or WebP up to 2 MB, or one already chosen)".into()),
        }
    }
    let what = done.join("; ");
    std::fs::create_dir_all(marker.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&marker, format!("{what}\n")).map_err(|e| e.to_string())?;
    Ok(what)
}

/// The second batch (core `MORE_KEYS` and the language choice) into `/preferences` (chat protocol
/// 1.24.0): each key once, only where the host still has its default (core `more_plan`). The keys
/// settled are listed in `<support>/shell/preferences-more-migrated`, so a key a later host keeps goes
/// then, and the first batch's markers stay as they are. The host refuses a whole PATCH for one bad
/// value: then each key goes alone, so one refusal loses only itself.
fn more_preferences(shell: &Shared) -> Result<String, String> {
    use earendel_shell_core::preferences as prefs;
    const ROUTE: &str = "/earendel/chat/v1/preferences";
    let marker = shell.support.join("shell/preferences-more-migrated");
    let done: Vec<String> = std::fs::read(&marker).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let keys: Vec<&str> = prefs::MORE_KEYS.iter().copied().chain(["appLanguage", "chatLocale"]).collect();
    let swift = shell.platform.app_defaults(&swift_domain(), &keys);
    // The app shows the picture when it has one; here, one the host takes (settings() sends it).
    let picture = std::fs::read(shell.support.join("avatar-person.png")).ok().is_some_and(|b| prefs::avatar_plan(&b, &Value::Null).is_some());
    let shown = prefs::shown_more(&swift, picture);
    let token = session_token(shell)?;
    let reply = http::send(shell.endpoint, &Request::get(ROUTE, Some(&token))).map_err(|e| format!("{e:?}"))?;
    if reply.status != 200 {
        return Err(format!("/preferences answered HTTP {}", reply.status));
    }
    let host = reply.json().unwrap_or_default();
    let (patch, settled) = prefs::more_plan(&shown, &host, &done);
    if settled.is_empty() {
        let waiting = prefs::more_defaults().as_object().map_or(0, |m| m.keys().filter(|k| host.get(*k).is_none()).count());
        return Ok(format!("nothing new: {} keys settled before, {waiting} the host does not keep yet", done.len()));
    }
    // The values only in an isolated test run: on a person's Mac the log names the keys.
    let isolated = std::env::var_os("EARENDEL_TEST_ISOLATION").is_some();
    let named = |m: &serde_json::Map<String, Value>| if isolated { Value::Object(m.clone()).to_string() } else { m.keys().cloned().collect::<Vec<_>>().join(", ") };
    let send = |body: &Value| http::send(shell.endpoint, &Request::patch(ROUTE, Some(&token), body.to_string().as_bytes())).map_err(|e| format!("{e:?}"));
    let mut what = format!("{} keys settled", settled.len());
    if !patch.is_empty() {
        let reply = send(&Value::Object(patch.clone()))?;
        match reply.status {
            200 => what.push_str(&format!("; sent {}", named(&patch))),
            400 => {
                let mut refused = Vec::new();
                for (key, value) in &patch {
                    let one: serde_json::Map<String, Value> = [(key.clone(), value.clone())].into_iter().collect();
                    match send(&Value::Object(one))?.status {
                        200 => {}
                        400 => refused.push(key.clone()),
                        status => return Err(format!("PATCH /preferences {key} answered HTTP {status}")),
                    }
                }
                what.push_str(&format!("; sent one by one, {} refused ({})", refused.len(), refused.join(", ")));
            }
            status => return Err(format!("PATCH /preferences answered HTTP {status}: {}", String::from_utf8_lossy(&reply.body).chars().take(200).collect::<String>())),
        }
    } else {
        what.push_str("; nothing differs from what the host has");
    }
    let all: Vec<String> = done.into_iter().chain(settled).collect();
    std::fs::create_dir_all(marker.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&marker, serde_json::to_vec(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(what)
}

fn preferences(shell: &Shared) -> Result<String, String> {
    use earendel_shell_core::preferences as prefs;
    const ROUTE: &str = "/earendel/chat/v1/preferences";
    let marker = shell.support.join("shell/preferences-migrated");
    if marker.exists() {
        return Ok("already carried over".into());
    }
    // Written once the first PATCH went: a later launch tries only the terminal's variables again.
    let main_sent = shell.support.join("shell/preferences-main-sent");
    let swift = shell.platform.app_defaults(&swift_domain(), &prefs::KEYS);
    let token = session_token(shell)?;
    let reply = http::send(shell.endpoint, &Request::get(ROUTE, Some(&token))).map_err(|e| format!("{e:?}"))?;
    if reply.status != 200 {
        return Err(format!("/preferences answered HTTP {} (the host needs chat protocol 1.21)", reply.status));
    }
    let host = reply.json().unwrap_or_default();
    let write = |path: &std::path::Path, what: &str| -> Result<(), String> {
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(path, format!("{what}\n")).map_err(|e| e.to_string())
    };
    let mut done = Vec::new();
    let env = if main_sent.exists() {
        prefs::terminal_env_plan(&swift, &host)
    } else {
        match prefs::plan(&swift, &host) {
            None => {
                let what = match prefs::changed_key(&host) {
                    _ if swift.is_empty() => "the Swift app left none".to_string(),
                    Some(key) => format!("kept: {key} was already chosen in 0.6.0"),
                    None => "nothing the app shows differently from the defaults".to_string(),
                };
                write(&marker, &what)?;
                return Ok(what);
            }
            Some(plan) => {
                if let Some(main) = &plan.main {
                    let reply = http::send(shell.endpoint, &Request::patch(ROUTE, Some(&token), main.to_string().as_bytes())).map_err(|e| format!("{e:?}"))?;
                    if reply.status != 200 {
                        return Err(format!("PATCH /preferences answered HTTP {}: {}", reply.status, String::from_utf8_lossy(&reply.body).chars().take(200).collect::<String>()));
                    }
                    done.push(format!("{} keys sent", main.as_object().map_or(0, |m| m.len())));
                    write(&main_sent, &done.join("; "))?;
                }
                plan.terminal_env
            }
        }
    };
    if let Some(env) = &env {
        let reply = http::send(shell.endpoint, &Request::patch(ROUTE, Some(&token), env.to_string().as_bytes())).map_err(|e| format!("terminal variables not sent ({e:?})"))?;
        // A refusal is the host's last word on that text: logged, not tried again.
        done.push(if reply.status == 200 {
            "terminal variables sent".into()
        } else {
            format!("terminal variables refused (HTTP {}: {})", reply.status, String::from_utf8_lossy(&reply.body).chars().take(200).collect::<String>())
        });
    }
    let what = if done.is_empty() { "nothing left to send".to_string() } else { done.join("; ") };
    write(&marker, &what)?;
    Ok(what)
}

fn run(shell: &Shared) -> Result<String, String> {
    let marker = shell.support.join("shell/defaults-migrated");
    if marker.exists() {
        return Ok("already carried over".into());
    }
    // A test names its own domain; the real one is the Swift app's.
    let swift = shell.platform.app_defaults(&swift_domain(), &migrate::keys());
    let token = session_token(shell)?;
    let reply = http::send(shell.endpoint, &Request::get(SETTINGS, Some(&token))).map_err(|e| format!("{e:?}"))?;
    if reply.status != 200 {
        return Err(format!("settings answered HTTP {}", reply.status));
    }
    let settings = reply.json();
    let what = match migrate::plan(&swift, settings.as_ref().and_then(|s| s.get("person"))) {
        None => "the Swift app left none".to_string(),
        Some(plan) => {
            let mut done = Vec::new();
            if let Some(patch) = &plan.patch {
                let body = patch.to_string();
                let reply = http::send(shell.endpoint, &Request::patch(SETTINGS, Some(&token), body.as_bytes())).map_err(|e| format!("{e:?}"))?;
                if reply.status != 200 {
                    return Err(format!("PATCH settings answered HTTP {}", reply.status));
                }
                let fields: Vec<&String> = patch["person"].as_object().map(|p| p.keys().collect()).unwrap_or_default();
                done.push(format!("person {fields:?} sent"));
            }
            if let Some(memory) = &plan.memory {
                let file = shell.support.join("chat/onboarding-memory.json");
                if file.exists() {
                    done.push("onboarding-memory.json already there, kept".into());
                } else {
                    std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
                    std::fs::write(&file, memory.to_string()).map_err(|e| e.to_string())?;
                    done.push(format!("memory rows {:?} written", memory.as_object().map(|m| m.keys().collect::<Vec<_>>()).unwrap_or_default()));
                }
            }
            if done.is_empty() {
                "the host already had them".into()
            } else {
                done.join("; ")
            }
        }
    };
    std::fs::create_dir_all(marker.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&marker, format!("{what}\n")).map_err(|e| e.to_string())?;
    Ok(what)
}
