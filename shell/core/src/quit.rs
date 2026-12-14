//! Quit through the contract (window-logic.md, last rows): list what runs
//! (`GET /jobs?running=true`), stop each of their conversations (`POST /conversations/{id}/stop`),
//! then stop the host. The host would end the turns anyway (the next start marks them
//! `RESTARTED`); stopping first lets each turn end as `stopped`, with its record written.

use crate::http::{self, Endpoint, HttpError, Request};
use serde::Serialize;
use std::time::{Duration, Instant};

pub const JOBS_RUNNING: &str = "/earendel/chat/v1/jobs?running=true";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RunningJob {
    pub id: String,
    pub conversation_id: String,
    pub project: String,
}

/// The running jobs; an empty list when the host is down (nothing of it runs).
pub fn running_jobs(endpoint: Endpoint, token: &str) -> Result<Vec<RunningJob>, String> {
    let reply = match http::send(endpoint, &Request::get(JOBS_RUNNING, Some(token))) {
        Err(HttpError::Refused) => return Ok(vec![]),
        Err(e) => return Err(format!("{e:?}")),
        Ok(r) => r,
    };
    if reply.status != 200 {
        return Err(format!("GET /jobs answered {}", reply.status));
    }
    let body = reply.json().ok_or("GET /jobs: not JSON")?;
    Ok(body["jobs"]
        .as_array()
        .map(|jobs| {
            jobs.iter()
                // The query asks for running ones; a job already stopping is still work in progress.
                .filter(|j| matches!(j["status"].as_str(), Some("running") | Some("stopping") | None))
                .filter_map(|j| {
                    Some(RunningJob {
                        id: j["id"].as_str()?.to_string(),
                        conversation_id: j["conversation_id"].as_str()?.to_string(),
                        project: j["project"].as_str().unwrap_or_default().to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default())
}

/// Every answer under way, chat answers included (`GET /turns`, chat contract 1.10.0): their conversations,
/// each once; empty when the host is down. 0.5 asked before quitting for any running turn, not only jobs.
pub const TURNS_RUNNING: &str = "/earendel/chat/v1/turns";

pub fn running_answers(endpoint: Endpoint, token: &str) -> Result<Vec<String>, String> {
    let reply = match http::send(endpoint, &Request::get(TURNS_RUNNING, Some(token))) {
        Err(HttpError::Refused) => return Ok(vec![]),
        Err(e) => return Err(format!("{e:?}")),
        Ok(r) => r,
    };
    if reply.status != 200 {
        return Err(format!("GET /turns answered {}", reply.status));
    }
    let body = reply.json().ok_or("GET /turns: not JSON")?;
    let mut out: Vec<String> = Vec::new();
    for turn in body["turns"].as_array().into_iter().flatten() {
        if let Some(id) = turn["conversation_id"].as_str().filter(|id| !out.iter().any(|o| o == id)) {
            out.push(id.to_string());
        }
    }
    Ok(out)
}

/// What the quit stops: the jobs' conversations, then the answers' ones not among them.
pub fn to_stop(jobs: &[RunningJob], answers: &[String]) -> Vec<String> {
    let mut out = conversations(jobs);
    for a in answers {
        if !out.contains(a) {
            out.push(a.clone());
        }
    }
    out
}

/// The conversations to stop, each once, in the jobs' order.
pub fn conversations(jobs: &[RunningJob]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for j in jobs {
        if !out.contains(&j.conversation_id) {
            out.push(j.conversation_id.clone());
        }
    }
    out
}

/// `POST /conversations/{id}/stop` for each; the status each answered (0: no answer).
pub fn stop_conversations(endpoint: Endpoint, token: &str, ids: &[String]) -> Vec<(String, u16)> {
    let body = br#"{"client_id":"earendel-shell"}"#;
    ids.iter()
        .map(|id| {
            let path = format!("/earendel/chat/v1/conversations/{id}/stop");
            let status = http::send(endpoint, &Request::post(&path, Some(token), body)).map(|r| r.status).unwrap_or(0);
            (id.clone(), status)
        })
        .collect()
}

/// Waits until `running` says the jobs are gone or `limit` passes; true when none runs.
pub fn wait_stopped(limit: Duration, mut running: impl FnMut() -> usize) -> bool {
    let start = Instant::now();
    loop {
        if running() == 0 {
            return true;
        }
        if start.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Whether quitting asks first. The host and the engine stop with the app, so every running turn ends
/// with it; a relaunch (Settings › Restart now) does not ask: its new copy already waits for this one.
pub fn needs_question(running_turns: usize, relaunching: bool) -> bool {
    running_turns > 0 && !relaunching
}

/// The question's title, text and buttons (go, cancel), the Swift app's words.
pub fn question(english: bool) -> (&'static str, &'static str, &'static str, &'static str) {
    if english {
        ("Arc is still working.", "If you quit Earendel, the running job stops.", "Quit and stop the job", "Cancel")
    } else {
        ("Arc sta ancora lavorando.", "Se esci da Earendel, il lavoro in corso si ferma.", "Esci e ferma il lavoro", "Annulla")
    }
}

/// The page's answer to `earendel.beforeQuit({ running })` (shell/bridge.d.ts, N6.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageAnswer {
    /// The page asked its own question (unsaved files, saying that the work stops) and the person went on.
    Quit,
    /// The person stays.
    Cancel,
    /// Nothing of the page's own to ask: the shell asks about running work itself.
    Ask,
}

pub fn page_answer(text: &str) -> PageAnswer {
    match text {
        "quit" => PageAnswer::Quit,
        "cancel" | "false" => PageAnswer::Cancel,
        _ => PageAnswer::Ask,
    }
}

/// Whether the page is asked before quitting: not on a relaunch (the Swift app's `!Relaunch.underway`).
pub fn page_asked(relaunching: bool) -> bool {
    !relaunching
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuitStep {
    Go,
    Stay,
    /// The shell's own «Arc is still working» question.
    AskRunning,
}

/// What follows the page's answer (None: no page, no `beforeQuit`, or it did not answer).
pub fn quit_step(running_turns: usize, relaunching: bool, page: Option<PageAnswer>) -> QuitStep {
    match page {
        Some(PageAnswer::Cancel) if !relaunching => QuitStep::Stay,
        Some(PageAnswer::Quit) => QuitStep::Go,
        _ if needs_question(running_turns, relaunching) => QuitStep::AskRunning,
        _ => QuitStep::Go,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_conversation_once() {
        let j = |id: &str, c: &str| RunningJob { id: id.into(), conversation_id: c.into(), project: String::new() };
        assert_eq!(conversations(&[j("1", "a"), j("2", "b"), j("3", "a")]), vec!["a".to_string(), "b".to_string()]);
    }

    /// rc.12: a chat answer was running and Quit closed at once («Earendel restarted while this answer was being
    /// written»): only `GET /jobs` was asked. 0.5 asked for any running turn; the chat's `GET /turns` lists them all.
    #[test]
    fn a_running_chat_answer_counts_as_work() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let host = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            while !String::from_utf8_lossy(&seen).contains("\r\n\r\n") {
                let n = s.read(&mut buf).unwrap();
                assert!(n > 0, "the request ended early");
                seen.extend_from_slice(&buf[..n]);
            }
            let body = br#"{"turns":[{"conversation_id":"a","message_id":"m1","status":"running","created_at":1},{"conversation_id":"b","message_id":"m2","status":"queued","created_at":2},{"conversation_id":"a","message_id":"m3","status":"running","created_at":3}],"seq":9}"#;
            s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes()).unwrap();
            s.write_all(body).unwrap();
            String::from_utf8_lossy(&seen).to_string()
        });
        let answers = running_answers(Endpoint { port }, "tok");
        let request = host.join().unwrap();
        assert!(request.starts_with("GET /earendel/chat/v1/turns HTTP/1.1\r\n"), "{request}");
        assert!(request.contains("Authorization: Bearer tok\r\n"));
        assert_eq!(answers, Ok(vec!["a".to_string(), "b".to_string()]));
        // Nothing listening: nothing of the host runs.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(running_answers(Endpoint { port: free }, "tok"), Ok(vec![]));
        // What the quit stops: the jobs' conversations and the answers', each once; a chat answer alone asks.
        let job = RunningJob { id: "j".into(), conversation_id: "c".into(), project: String::new() };
        assert_eq!(to_stop(&[job], &["a".into(), "c".into()]), vec!["c".to_string(), "a".to_string()]);
        assert_eq!(quit_step(to_stop(&[], &["a".into()]).len(), false, None), QuitStep::AskRunning);
        assert_eq!(quit_step(to_stop(&[], &["a".into()]).len(), true, None), QuitStep::Go, "a relaunch still does not ask");
    }

    #[test]
    fn wait_stopped_ends_when_none_runs_or_at_the_limit() {
        let mut n = 3;
        assert!(wait_stopped(Duration::from_secs(5), || {
            n -= 1;
            n
        }));
        assert!(!wait_stopped(Duration::from_millis(300), || 1));
    }

    #[test]
    fn the_quit_asks_only_while_work_runs_and_not_on_relaunch() {
        assert!(needs_question(1, false), "work running: the quit asks");
        assert!(needs_question(3, false), "several turns: the quit asks");
        assert!(!needs_question(0, false), "nothing running: no question");
        assert!(!needs_question(2, true), "a relaunch does not ask (Settings › Restart now)");
        assert_eq!(question(false), ("Arc sta ancora lavorando.", "Se esci da Earendel, il lavoro in corso si ferma.", "Esci e ferma il lavoro", "Annulla"));
        assert_eq!(question(true), ("Arc is still working.", "If you quit Earendel, the running job stops.", "Quit and stop the job", "Cancel"));
    }

    #[test]
    fn the_page_asks_first_and_its_answer_decides() {
        use PageAnswer::*;
        assert_eq!(page_answer("quit"), Quit);
        assert_eq!(page_answer("cancel"), Cancel);
        assert_eq!(page_answer("false"), Cancel, "the older boolean shape: false cancels");
        assert_eq!(page_answer("ask"), Ask);
        assert_eq!(page_answer("true"), Ask, "true: the page has nothing against, the shell still asks about work");
        assert_eq!(page_answer("whatever"), Ask);
        // The page's own question (unsaved files) already says that the work stops: no second question.
        assert_eq!(quit_step(1, false, Some(Quit)), QuitStep::Go);
        assert_eq!(quit_step(1, false, Some(Cancel)), QuitStep::Stay);
        assert_eq!(quit_step(1, false, Some(Ask)), QuitStep::AskRunning);
        assert_eq!(quit_step(1, false, None), QuitStep::AskRunning, "no page or no answer");
        assert_eq!(quit_step(0, false, Some(Ask)), QuitStep::Go);
        assert_eq!(quit_step(0, false, Some(Cancel)), QuitStep::Stay);
        // Restart now: neither the page nor the shell asks (Swift: `!Relaunch.underway`).
        assert_eq!(quit_step(2, true, None), QuitStep::Go);
        assert!(!page_asked(true) && page_asked(false));
    }
}
