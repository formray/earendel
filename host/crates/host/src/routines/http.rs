//! `/earendel/routines*` on 47321 and the scheduler's tick inside `earendel-host`.
//!
//! Every route needs the person's Open WebUI login (the same check as `/earendel/jobs`); a
//! routine is found only among that account's projects.

use super::schedule::System;
use super::service::{owner_of, root_dir, HostView, Service};
use crate::task_loop::http::reply_json;
use crate::task_loop::state::{lock, turn_busy, Host};
use crate::task_loop::view::{auth_from, Headers};
use crate::task_loop::{Fail, Res};
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};

/// How often the scheduler looks at the clock and the host.
pub const TICK_SECONDS: u64 = 15;
const BODY_LIMIT: usize = 16 * 1024;

pub fn shared() -> &'static Service<System> {
    static SERVICE: OnceLock<Service<System>> = OnceLock::new();
    SERVICE.get_or_init(|| Service::new(root_dir(), System).with_chat_owner(owner_of(&crate::task_loop::identity::local_id())))
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// What the tick needs from the host's state.
pub fn view(host: &Host) -> HostView {
    let active = host.active_values();
    let working: Vec<_> = active.iter().filter(|t| turn_busy(Some(t))).collect();
    let finished = {
        let last = lock(&host.last);
        let mut ends: Vec<(u64, String, String)> = last.jobs.iter().chain(&last.turns).map(|j| (j.seq, j.chat_id.clone(), j.result.to_string())).collect();
        ends.sort_by_key(|(seq, _, _)| *seq);
        ends
    };
    let (python, support) = (host.services_python(), host.scripts.join("developer-support"));
    let probe: super::service::Probe = Arc::new(move |dir: &std::path::Path, command: &str| monitor_probe(dir, command, &python, &support));
    // Earendel's own chat runs its turns outside the host's turn table: they count too.
    let mut working_chats: Vec<String> = working.iter().map(|t| t.str("chat_id")).filter(|c| !c.is_empty()).collect();
    working_chats.extend(crate::chat_v1::working_conversations());
    let ended: super::service::Ended = Arc::new(|chat: &str| crate::chat_v1::conversation_end(chat).map(str::to_string));
    HostView { busy: !working_chats.is_empty() || !working.is_empty(), finished, working_chats, probe: Some(probe), ended: Some(ended) }
}

/// How long a monitor's command may run.
pub const MONITOR_SECONDS: f64 = 60.0;

/// A monitor's command, in the project's sandbox like Arc's own commands (reads the project,
/// writes only in build/, no network): what it printed and its exit code.
fn monitor_probe(dir: &std::path::Path, command: &str, python: &str, support: &std::path::Path) -> Result<String, String> {
    let config = earendel_sandbox::HostConfig { python: python.to_string(), support_dir: Some(support.to_path_buf()) };
    let mut workspace = earendel_sandbox::Workspace::new(dir, &config).map_err(|e| e.to_string())?;
    let report = workspace.run_shell(Some(command), None, MONITOR_SECONDS, &earendel_sandbox::runs::Input::None).map_err(|e| e.to_string())?;
    if report.timed_out {
        return Err("timeout".into());
    }
    let Some(code) = report.exit_code else {
        return Err(report.reason.unwrap_or_else(|| "not_run".into()));
    };
    Ok(format!("{}{}\n[uscita {code}]", report.stdout, report.stderr))
}

/// Who opens a due run: with `EARENDEL_ROUTINES_RUNNER=host` (0.6.0's shell sets it when it starts
/// the host) the host opens it in Earendel's own chat; without it the native app claims it and opens
/// Open WebUI's page, as in 0.5.x. Never both: one run, one opener.
pub fn host_runs() -> bool {
    std::env::var("EARENDEL_ROUTINES_RUNNER").is_ok_and(|v| v.trim() == "host")
}

/// The host's own claim: a ready run of the local person becomes a conversation of Earendel's own
/// chat, on the routine's project, with the run's text sent as the person's message; the run is
/// then started in that conversation. A refusal is recorded as the app's would be (not started).
pub async fn open_in_chat(svc: &Service<System>, seq_floor: u64) -> Option<String> {
    let chat = crate::chat_v1::service()?;
    let owner = owner_of(&crate::task_loop::identity::local_id());
    let run = svc.claim(&owner, now(), seq_floor).ok()?["run"].clone();
    let token = run["token"].as_str()?.to_string();
    match open_conversation(chat, &owner, &run).await {
        Ok(id) => match svc.started(&owner, &json!({"token": token, "chat_id": id}), now()) {
            Ok(_) => Some(id),
            Err((_, reason)) => {
                eprintln!("[earendel-host] routines: run {token} opened in {id} but not started: {reason}");
                None
            }
        },
        Err(why) => {
            eprintln!("[earendel-host] routines: run {token} not opened in the chat: {why}");
            let _ = svc.failed(&owner, &json!({"token": token}), now());
            None
        }
    }
}

async fn open_conversation(chat: &earendel_chat::ChatService, owner: &str, run: &Value) -> Result<String, String> {
    let call = |method: &str, path: String, body: Value| earendel_chat::Request {
        method: method.into(),
        target: format!("{}{path}", earendel_chat::BASE),
        headers: vec![("Authorization".into(), format!("Bearer {}", chat.token())), ("Content-Type".into(), "application/json".into())],
        body: serde_json::to_vec(&body).unwrap_or_default(),
    };
    let answer = |reply: earendel_chat::Reply| -> (u16, Value) {
        let body = match reply.body {
            earendel_chat::api::Body::Bytes(b) => serde_json::from_slice(&b).unwrap_or(Value::Null),
            earendel_chat::api::Body::Stream(_) => Value::Null,
        };
        (reply.status, body)
    };
    let project = conversation_project(owner, run["project_id"].as_str().unwrap_or(""));
    let (status, made) = answer(chat.handle(call("POST", "/conversations".into(), json!({"title": run["name"], "project": project}))).await);
    let id = made["id"].as_str().filter(|_| status == 201).ok_or_else(|| format!("conversation: {status} {made}"))?.to_string();
    let message = json!({"client_message_id": run["token"], "text": run["text"]});
    let (status, sent) = answer(chat.handle(call("POST", format!("/conversations/{id}/messages"), message)).await);
    if status != 202 {
        return Err(format!("message: {status} {sent}"));
    }
    Ok(id)
}

/// What a run's conversation names as its project (`runner::named_folder`): a chat project by its
/// own id (`chat/<name>`, under the projects folder), an account's by `<owner>/<id>`.
fn conversation_project(owner: &str, project: &str) -> String {
    if crate::developer_sessions::chat_projects::is_chat_id(project) { project.to_string() } else { format!("{owner}/{project}") }
}

/// The scheduler loop: started next to the host's other maintenance loops.
pub fn spawn(host: Arc<Host>) -> tokio::task::JoinHandle<()> {
    tokio::task::spawn_local(async move {
        loop {
            let view = view(&host);
            let _ = tokio::task::spawn_blocking(move || shared().tick(&view, now())).await;
            if host_runs() {
                let floor = lock(&host.last).job_seq;
                open_in_chat(shared(), floor).await;
            }
            tokio::time::sleep(std::time::Duration::from_secs(TICK_SECONDS)).await;
        }
    })
}

/// Only the native app: a Bearer login, never a cookie, and no browser context (a page in any
/// browser, the chat page included, sends Origin or Sec-Fetch-Site on these requests).
fn from_the_app(headers: &Headers) -> bool {
    let get = |name: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).and_then(|(_, v)| v.as_str());
    get("authorization").is_some_and(|v| v.starts_with("Bearer ") && v.len() > 7)
        && get("origin").is_none()
        && get("sec-fetch-site").is_none_or(|v| v.is_empty() || v == "none")
}

/// The local person with the chat's session (chat protocol §2.2), else the native app's Open WebUI
/// login.
async fn user_of(host: &Host, headers: &Headers) -> Res<Option<String>> {
    if crate::task_loop::identity::chat_session(headers) {
        return Ok(Some(crate::task_loop::identity::local_id()));
    }
    if !from_the_app(headers) {
        return Ok(None);
    }
    let login: Headers = auth_from(headers).into_iter().filter(|(k, _)| k == "authorization").collect();
    Ok(crate::task_loop::identity::open_webui_login(host, &login).await?.map(|p| p.id))
}

fn reply(code: u16, value: &Value) -> Vec<u8> {
    reply_json(i64::from(code), &serde_json::to_string(value).unwrap_or_else(|_| "{}".into()))
}

/// `/earendel/cloud/projects` (cloud_projects.rs): the same caller rule as the routines (the app's
/// Bearer login, no browser context), the owner's own projects only.
pub async fn project_cloud(host: &Arc<Host>, method: &str, headers: &Headers, body: &[u8]) -> Res<Vec<u8>> {
    project_cloud_in(root_dir(), host, method, headers, body).await
}

async fn project_cloud_in(root: std::path::PathBuf, host: &Arc<Host>, method: &str, headers: &Headers, body: &[u8]) -> Res<Vec<u8>> {
    let Some(user) = user_of(host, headers).await? else { return Ok(reply(403, &json!({}))) };
    let body: Value = if method == "POST" {
        match serde_json::from_slice::<Value>(if body.is_empty() || body.len() > BODY_LIMIT { b"null" } else { body }) {
            Ok(v) if v.is_object() => v,
            _ => return Ok(reply(400, &json!({"reason": "invalid_request"}))),
        }
    } else {
        json!({})
    };
    let (method, owner) = (method.to_string(), owner_of(&user));
    let (code, value) = tokio::task::spawn_blocking(move || crate::cloud_projects::answer(&root, &owner, &method, &body, now() as u64))
        .await
        .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
    Ok(reply(code, &value))
}

/// One request on `/earendel/routines*`: the whole reply, status line included.
pub async fn answer(host: &Arc<Host>, method: &str, route: &str, headers: &Headers, body: &[u8]) -> Res<Vec<u8>> {
    answer_with(shared(), host, method, route, headers, body).await
}

pub async fn answer_with(svc: &'static Service<System>, host: &Arc<Host>, method: &str, route: &str, headers: &Headers, body: &[u8]) -> Res<Vec<u8>> {
    let Some(user) = user_of(host, headers).await? else { return Ok(reply(403, &json!({}))) };
    let owner = owner_of(&user);
    let body: Value = if method == "POST" {
        if body.len() > BODY_LIMIT {
            return Ok(reply(400, &json!({"reason": "invalid_routine_request"})));
        }
        match serde_json::from_slice::<Value>(if body.is_empty() { b"{}" } else { body }) {
            Ok(v) if v.is_object() => v,
            _ => return Ok(reply(400, &json!({"reason": "invalid_routine_request"}))),
        }
    } else {
        json!({})
    };
    let (method, route) = (method.to_string(), route.to_string());
    let seq_floor = lock(&host.last).job_seq;
    let outcome = tokio::task::spawn_blocking(move || {
        let t = now();
        match (method.as_str(), route.as_str()) {
            ("GET", "/earendel/routines") => Some(svc.list(&owner)),
            ("POST", "/earendel/routines/parse") => Some(svc.parse(&body, t)),
            ("POST", "/earendel/routines/create") => Some(svc.create(&owner, &body, t)),
            ("POST", "/earendel/routines/edit") => Some(svc.edit(&owner, &body, t)),
            ("POST", "/earendel/routines/pause") => Some(svc.pause(&owner, &body, t)),
            ("POST", "/earendel/routines/delete") => Some(svc.delete(&owner, &body)),
            ("POST", "/earendel/routines/run") => Some(svc.run_now(&owner, &body, t)),
            ("POST", "/earendel/routines/claim") => Some(svc.claim(&owner, t, seq_floor)),
            ("POST", "/earendel/routines/started") => Some(svc.started(&owner, &body, t)),
            ("POST", "/earendel/routines/failed") => Some(svc.failed(&owner, &body, t)),
            _ => None,
        }
    })
    .await
    .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
    Ok(match outcome {
        None => reply(404, &json!({})),
        Some(Ok(value)) => reply(200, &value),
        Some(Err((code, reason))) => reply(code, &json!({"reason": reason})),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task_loop::testing::{host_with, ok, quiet_services, run, scratch};

    fn status(reply: &[u8]) -> (u16, Value) {
        let text = String::from_utf8_lossy(reply);
        let code = text.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("{}");
        (code, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    /// Progetti › «Consenti il cloud…»: only the app's own login, never a browser page.
    #[test]
    fn a_runs_conversation_names_a_chat_project_by_its_own_id() {
        assert_eq!(super::conversation_project("abc", "chat/make-a-page-15eed1"), "chat/make-a-page-15eed1");
        assert_eq!(super::conversation_project("abc", "progetto-aaaaaaaaaaaa"), "abc/progetto-aaaaaaaaaaaa");
    }

    #[test]
    fn cloud_consent_needs_the_apps_login_and_reaches_only_that_accounts_projects() {
        let dir = scratch("cloud-consent-http");
        let root = dir.join("Projects");
        std::fs::create_dir_all(root.join(owner_of("user-1")).join("progetto-aaaaaaaaaaaa")).unwrap();
        std::fs::create_dir_all(root.join(owner_of("user-2")).join("progetto-bbbbbbbbbbbb")).unwrap();
        let (host, _calls) = host_with(&dir, quiet_services(), Box::new(|call| {
            let signed = call.headers.get("authorization").is_some_and(|v| v == "Bearer good");
            if signed { ok(200, br#"{"id":"user-1"}"#) } else { ok(401, b"{}") }
        }));
        let mut good = Headers::new();
        good.insert("authorization".into(), "Bearer good".into());
        let mut page = good.clone();
        page.insert("origin".into(), "http://127.0.0.1:47321".into());
        let allow = br#"{"project":"progetto-aaaaaaaaaaaa","allow":true}"#;
        run(&host, async {
            assert_eq!(status(&project_cloud_in(root.clone(), &host, "POST", &Headers::new(), allow).await.unwrap()).0, 403);
            assert_eq!(status(&project_cloud_in(root.clone(), &host, "POST", &page, allow).await.unwrap()).0, 403, "not from a page");
            let (code, set) = status(&project_cloud_in(root.clone(), &host, "POST", &good, allow).await.unwrap());
            assert_eq!((code, set["cloud_consent"].clone()), (200, json!(true)));
            let (_, listed) = status(&project_cloud_in(root.clone(), &host, "GET", &good, b"").await.unwrap());
            assert_eq!(listed["projects"].as_array().map(Vec::len), Some(1), "only user-1's projects: {listed}");
            let other = br#"{"project":"progetto-bbbbbbbbbbbb","allow":true}"#;
            assert_eq!(status(&project_cloud_in(root.clone(), &host, "POST", &good, other).await.unwrap()).0, 404, "another account's project");
            assert_eq!(status(&project_cloud_in(root.clone(), &host, "POST", &good, b"[1]").await.unwrap()).0, 400);
        });
        assert!(crate::cloud_projects::consent(&root.join(owner_of("user-1")).join("progetto-aaaaaaaaaaaa")).is_some());
        assert!(crate::cloud_projects::consent(&root.join(owner_of("user-2")).join("progetto-bbbbbbbbbbbb")).is_none());
    }

    #[test]
    fn routes_need_the_login_and_reach_only_that_accounts_projects() {
        let dir = scratch("routines-http");
        let root = dir.join("Projects");
        let owner = owner_of("user-1");
        std::fs::create_dir_all(root.join(&owner).join("progetto-aaaaaaaaaaaa")).unwrap();
        let svc: &'static Service<System> = Box::leak(Box::new(Service::new(root, System)));
        let (host, _calls) = host_with(&dir, quiet_services(), Box::new(|call| {
            let signed = call.headers.get("authorization").is_some_and(|v| v == "Bearer good");
            if signed { ok(200, br#"{"id":"user-1"}"#) } else { ok(401, b"{}") }
        }));
        let mut good = Headers::new();
        good.insert("authorization".into(), "Bearer good".into());
        let bad = Headers::new();
        let create = br#"{"name":"Notte","request":"esegui i test","project_id":"progetto-aaaaaaaaaaaa","schedule_text":"ogni giorno alle 3"}"#;
        run(&host, async {
            let (code, _) = status(&answer_with(svc, &host, "GET", "/earendel/routines", &bad, b"").await.unwrap());
            assert_eq!(code, 403);
            let (code, made) = status(&answer_with(svc, &host, "POST", "/earendel/routines/create", &good, create).await.unwrap());
            assert_eq!(code, 200, "{made}");
            assert_eq!(made["routine"]["schedule_text"], "Ogni giorno alle 03:00");
            let (_, listed) = status(&answer_with(svc, &host, "GET", "/earendel/routines", &good, b"").await.unwrap());
            assert_eq!(listed["routines"].as_array().map(Vec::len), Some(1));
            let (code, refused) = status(&answer_with(svc, &host, "POST", "/earendel/routines/create", &good, b"[1]").await.unwrap());
            assert_eq!((code, refused["reason"].as_str()), (400, Some("invalid_routine_request")));
            let (code, _) = status(&answer_with(svc, &host, "POST", "/earendel/routines/nothing", &good, b"{}").await.unwrap());
            assert_eq!(code, 404);
            let (code, claim) = status(&answer_with(svc, &host, "POST", "/earendel/routines/claim", &good, b"").await.unwrap());
            assert_eq!((code, claim["run"].clone()), (200, Value::Null));
            // A web page cannot drive routines with the person's cookie or from a browser context.
            let mut cookie = Headers::new();
            cookie.insert("cookie".into(), "token=good".into());
            let (code, _) = status(&answer_with(svc, &host, "POST", "/earendel/routines/create", &cookie, create).await.unwrap());
            assert_eq!(code, 403);
            for (name, value) in [("origin", "https://example.com"), ("sec-fetch-site", "cross-site"), ("sec-fetch-site", "same-origin")] {
                let mut browser = good.clone();
                browser.insert(name.into(), value.into());
                let (code, _) = status(&answer_with(svc, &host, "POST", "/earendel/routines/create", &browser, create).await.unwrap());
                assert_eq!(code, 403, "{name}: {value}");
            }
            let (_, listed) = status(&answer_with(svc, &host, "GET", "/earendel/routines", &good, b"").await.unwrap());
            assert_eq!(listed["routines"].as_array().map(Vec::len), Some(1), "nothing was created by the refused calls");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_chat_turn_that_ends_before_the_app_reports_its_chat_still_ends_the_run() {
        // Live final27: the page's address became /c/<id> only after the answer, so `started` came
        // after the turn's end and the run waited for the 90 s quiet rule (11:28:27 → 11:30:09).
        let dir = scratch("routines-late-start");
        let root = dir.join("Projects");
        std::fs::create_dir_all(root.join(owner_of("user-1")).join("progetto-aaaaaaaaaaaa")).unwrap();
        let svc: &'static Service<System> = Box::leak(Box::new(Service::new(root, System)));
        let (host, _calls) = host_with(&dir, quiet_services(), Box::new(|_| ok(200, br#"{"id":"user-1"}"#)));
        let mut good = Headers::new();
        good.insert("authorization".into(), "Bearer good".into());
        let create = br#"{"name":"Notte","request":"esegui i test","project_id":"progetto-aaaaaaaaaaaa","schedule_text":"ogni giorno alle 3"}"#;
        run(&host, async {
            let (_, made) = status(&answer_with(svc, &host, "POST", "/earendel/routines/create", &good, create).await.unwrap());
            let id = json!({"id": made["routine"]["id"]}).to_string();
            answer_with(svc, &host, "POST", "/earendel/routines/run", &good, id.as_bytes()).await.unwrap();
            svc.tick(&view(&host), now());
            let (_, claim) = status(&answer_with(svc, &host, "POST", "/earendel/routines/claim", &good, b"").await.unwrap());
            let token = claim["run"]["token"].as_str().expect("a run to start").to_string();
            let turn = json!({"message_id": "m-1", "chat_id": "chat-late", "outcome": "risposta"});
            host.remember(&crate::task_loop::state::Turn::new(turn, true));
            let started = json!({"token": token, "chat_id": "chat-late"}).to_string();
            let (code, _) = status(&answer_with(svc, &host, "POST", "/earendel/routines/started", &good, started.as_bytes()).await.unwrap());
            assert_eq!(code, 200);
            svc.tick(&view(&host), now());
            let (_, listed) = status(&answer_with(svc, &host, "GET", "/earendel/routines", &good, b"").await.unwrap());
            assert_eq!(listed["routines"][0]["last_run"]["outcome"], "answered", "{listed}");
            assert_eq!(listed["running"], Value::Null, "the turn's end ends the run at once");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
