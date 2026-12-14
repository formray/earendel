//! `GET /earendel/chat/v1/system` (chat-protocol.md §4.2, window-logic.md): what the start-up
//! screen shows, one state per reason, and when the shell stops waiting.

use crate::http::{self, Endpoint, HttpError, Reply, Request};
use serde::Serialize;
use std::path::Path;
use std::time::Duration;

pub const SYSTEM_PATH: &str = "/earendel/chat/v1/system";

/// Why the chat is not ready yet, as the host names it (`reasons[]`). Unknown names are kept, not
/// refused (contract §0: clients treat unknown values as "other").
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum Reason {
    EngineUnreachable,
    NoChatModel,
    SetupRunning,
    Other(String),
}

impl Reason {
    pub fn from_name(name: &str) -> Reason {
        match name {
            "engine_unreachable" => Reason::EngineUnreachable,
            "no_chat_model" => Reason::NoChatModel,
            "setup_running" => Reason::SetupRunning,
            other => Reason::Other(other.to_string()),
        }
    }
}

/// One look at the host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Readiness {
    /// Nothing listens on the port.
    HostDown,
    /// It listens but the exchange failed (still starting, or stuck).
    HostNotAnswering { detail: String },
    /// It listens and the token file is not there yet.
    NoToken,
    /// The token was refused: the file changed (rotated) since it was read.
    Unauthorized,
    /// The host does not serve the chat protocol (an older host, or its chat did not open).
    ChatUnavailable { status: u16 },
    /// The host answers, something is missing.
    Waiting { reasons: Vec<Reason>, engine: bool, models: bool },
    Ready { protocol: String, host_version: String },
}

/// The state for one answer of `GET /system`.
pub fn classify(result: Result<Reply, HttpError>) -> Readiness {
    let reply = match result {
        Err(HttpError::Refused) => return Readiness::HostDown,
        Err(HttpError::Io(detail)) => return Readiness::HostNotAnswering { detail },
        Err(HttpError::Malformed) => return Readiness::HostNotAnswering { detail: "not an HTTP answer".into() },
        Ok(reply) => reply,
    };
    match reply.status {
        200 => {}
        401 => return Readiness::Unauthorized,
        status => return Readiness::ChatUnavailable { status },
    }
    let Some(body) = reply.json() else {
        return Readiness::ChatUnavailable { status: 200 };
    };
    let flag = |k: &str| body["ready"][k].as_bool().unwrap_or(false);
    let mut reasons: Vec<Reason> = body["reasons"].as_array().map(|a| a.iter().filter_map(|r| r.as_str()).map(Reason::from_name).collect()).unwrap_or_default();
    let (engine, models) = (flag("engine"), flag("models"));
    // A host that says "not ready" without a reason still gets one on the screen.
    if reasons.is_empty() && !engine {
        reasons.push(Reason::EngineUnreachable);
    }
    if reasons.is_empty() && !models {
        reasons.push(Reason::NoChatModel);
    }
    if flag("host") && reasons.is_empty() {
        return Readiness::Ready {
            protocol: body["protocol"].as_str().unwrap_or_default().to_string(),
            host_version: body["host_version"].as_str().unwrap_or_default().to_string(),
        };
    }
    Readiness::Waiting { reasons, engine, models }
}

/// Reads the token (each time: it may have been made or rotated) and asks `/system` once.
pub fn probe(endpoint: Endpoint, support: &Path) -> Readiness {
    let Some(token) = crate::token::read(support) else {
        return match http::send(endpoint, &Request::get(SYSTEM_PATH, None)) {
            Err(HttpError::Refused) => Readiness::HostDown,
            Err(HttpError::Io(detail)) => Readiness::HostNotAnswering { detail },
            _ => Readiness::NoToken,
        };
    };
    classify(http::send(endpoint, &Request::get(SYSTEM_PATH, Some(&token))))
}

/// What the shell does after a look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Load the chat.
    Open,
    /// Show this state and look again in a second.
    Wait,
    /// Stop waiting: show this state with Retry.
    GiveUp,
}

/// After setup ended: how long a host that is down, mute or without token is waited for. The
/// reasons the host names (engine, model) are waited for without limit: the person sees which one
/// and may retry setup or open the chat anyway.
#[derive(Clone, Debug)]
pub struct Waiter {
    pub grace: Duration,
    /// Open the chat as soon as the host answers, even with reasons (engine, model): what the Swift
    /// app does after setup (`chatIsUp`: the chat answers), and what the setup page needs, since it has
    /// no Open anyway. The chat then shows what is missing. False: the shell's own start-up screen
    /// waits on the reasons and offers Open anyway.
    pub open_when_answering: bool,
}

impl Default for Waiter {
    fn default() -> Waiter {
        Waiter { grace: Duration::from_secs(20), open_when_answering: false }
    }
}

impl Waiter {
    pub fn step(&self, state: &Readiness, waited: Duration) -> Step {
        match state {
            Readiness::Ready { .. } => Step::Open,
            Readiness::Waiting { .. } if self.open_when_answering => Step::Open,
            Readiness::Waiting { .. } => Step::Wait,
            Readiness::ChatUnavailable { .. } => Step::GiveUp,
            Readiness::HostDown | Readiness::HostNotAnswering { .. } | Readiness::NoToken | Readiness::Unauthorized => {
                if waited >= self.grace {
                    Step::GiveUp
                } else {
                    Step::Wait
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(body: &str) -> Result<Reply, HttpError> {
        Ok(Reply { status: 200, body: body.as_bytes().to_vec() })
    }

    #[test]
    fn ready_when_host_engine_and_models_are() {
        let s = classify(ok(r#"{"protocol":"1.0.2","host_version":"0.4.0","ready":{"host":true,"engine":true,"models":true},"reasons":[]}"#));
        assert_eq!(s, Readiness::Ready { protocol: "1.0.2".into(), host_version: "0.4.0".into() });
    }

    #[test]
    fn each_reason_is_its_own_state() {
        let s = classify(ok(r#"{"ready":{"host":true,"engine":false,"models":false},"reasons":["engine_unreachable"]}"#));
        assert_eq!(s, Readiness::Waiting { reasons: vec![Reason::EngineUnreachable], engine: false, models: false });
        let s = classify(ok(r#"{"ready":{"host":true,"engine":true,"models":false},"reasons":["no_chat_model"]}"#));
        assert_eq!(s, Readiness::Waiting { reasons: vec![Reason::NoChatModel], engine: true, models: false });
    }

    #[test]
    fn an_unknown_reason_is_kept_not_refused() {
        let s = classify(ok(r#"{"ready":{"host":true,"engine":true,"models":true},"reasons":["disk_full"]}"#));
        assert_eq!(s, Readiness::Waiting { reasons: vec![Reason::Other("disk_full".into())], engine: true, models: true });
    }

    #[test]
    fn not_ready_without_reason_still_names_one() {
        let s = classify(ok(r#"{"ready":{"host":true,"engine":false,"models":false},"reasons":[]}"#));
        assert_eq!(s, Readiness::Waiting { reasons: vec![Reason::EngineUnreachable], engine: false, models: false });
    }

    #[test]
    fn transport_and_status_states() {
        assert_eq!(classify(Err(HttpError::Refused)), Readiness::HostDown);
        assert!(matches!(classify(Err(HttpError::Io("reset".into()))), Readiness::HostNotAnswering { .. }));
        assert_eq!(classify(Ok(Reply { status: 401, body: vec![] })), Readiness::Unauthorized);
        assert_eq!(classify(Ok(Reply { status: 404, body: vec![] })), Readiness::ChatUnavailable { status: 404 });
        assert_eq!(classify(ok("not json")), Readiness::ChatUnavailable { status: 200 });
    }

    #[test]
    fn waiter_waits_for_reasons_without_limit_and_for_the_host_within_grace() {
        let w = Waiter { grace: Duration::from_secs(20), ..Waiter::default() };
        let reasons = Readiness::Waiting { reasons: vec![Reason::NoChatModel], engine: true, models: false };
        assert_eq!(w.step(&reasons, Duration::from_secs(3600)), Step::Wait);
        assert_eq!(w.step(&Readiness::HostDown, Duration::from_secs(5)), Step::Wait);
        assert_eq!(w.step(&Readiness::HostDown, Duration::from_secs(21)), Step::GiveUp);
        assert_eq!(w.step(&Readiness::NoToken, Duration::from_secs(21)), Step::GiveUp);
        assert_eq!(w.step(&Readiness::ChatUnavailable { status: 404 }, Duration::ZERO), Step::GiveUp);
        assert_eq!(w.step(&Readiness::Ready { protocol: "1".into(), host_version: "x".into() }, Duration::ZERO), Step::Open);
    }

    #[test]
    fn after_the_setup_page_a_host_that_answers_opens_the_chat_with_its_reasons() {
        let waiting = Readiness::Waiting { reasons: vec![Reason::NoChatModel], engine: true, models: false };
        let page = Waiter { open_when_answering: true, ..Waiter::default() };
        assert_eq!(page.step(&waiting, Duration::ZERO), Step::Open);
        assert_eq!(page.step(&Readiness::HostDown, Duration::from_secs(1)), Step::Wait);
        assert_eq!(Waiter::default().step(&waiting, Duration::from_secs(600)), Step::Wait);
    }
}
