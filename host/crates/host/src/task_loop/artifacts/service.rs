//! A button in the current local chat, never a link or an instruction from a model.
use super::{blocking, id_ok, keep_live, live_slot, stop_live, Live, Res};
use serde_json::{json, Value};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_specific_post_can_launch_a_known_entry() {
        let chat = "a".repeat(32);
        for route in [
            "/start",
            "/start/python",
            "/start/../server.py",
            "/start/server.py/extra",
            "/stop?x=1",
        ] {
            assert!(parse("POST", &format!("{chat}{route}")).is_none());
        }
        assert!(parse("GET", &format!("{chat}/start/app.py")).is_none());
        assert!(parse("GET", &format!("{chat}/stop")).is_none());
        assert!(parse("POST", "bad/start/app.py").is_none());
        assert!(matches!(
            parse("POST", &format!("{chat}/start/app.py")),
            Some((_, Action::Start("app.py")))
        ));
        assert!(matches!(
            parse("GET", &format!("{chat}/status")),
            Some((_, Action::Status))
        ));
        assert_eq!(landing("if self.path == '/health':"), "/health");
        assert_eq!(landing("get('/deleteEverything')"), "/");
        assert_eq!(
            landing("export const documentation = 'https://other.invalid/status'"),
            "/"
        );
    }
}
enum Action<'a> {
    Start(&'a str),
    Status,
    Stop,
}
fn parse<'a>(method: &str, rest: &'a str) -> Option<(&'a str, Action<'a>)> {
    let (chat, action) = rest.split_once('/')?;
    if !id_ok(chat) {
        return None;
    }
    let choice = match (method, action) {
        ("GET", "status") => Action::Status,
        ("POST", "stop") => Action::Stop,
        ("POST", a) => match a.strip_prefix("start/")? {
            entry @ ("server.py" | "app.py" | "main.js" | "server.js") => Action::Start(entry),
            _ => return None,
        },
        _ => return None,
    };
    Some((chat, choice))
}

// A JSON service often has no home page. Never request an arbitrary route from project prose.
fn landing(source: &str) -> &'static str {
    ["/health", "/healthz", "/status", "/stats"]
        .into_iter()
        .find(|path| {
            source.contains(&format!("'{path}'")) || source.contains(&format!("\"{path}\""))
        })
        .unwrap_or("/")
}

pub(super) async fn handle(method: &str, id: &str, rest: &str) -> Res<(i64, Value)> {
    let missing = || (404, json!({"reason":"not_found"}));
    let Some((chat, action)) = parse(method, rest).filter(|_| id_ok(id)) else {
        return Ok(missing());
    };
    let key = format!("{chat}/{id}");
    let (chat, id) = (chat.to_owned(), id.to_owned());
    let start = if let Action::Start(entry) = action {
        Some(entry.to_owned())
    } else {
        None
    };
    let stop = matches!(action, Action::Stop);
    blocking(move || {
        stop_live(true);
        if let Some(entry) = start {
            let Some(files) =
                crate::chat_v1::service().and_then(|s| s.delegated_service_files(&chat, &id))
            else {
                return missing();
            };
            let Some(source) = files.get(&entry) else {
                return missing();
            };
            let path = landing(source);
            stop_live(false);
            let Some((server, url)) =
                super::super::project_server::start_delegated(files, &entry, path)
            else {
                return (409, json!({"reason":"server_failed"}));
            };
            keep_live(Live::Delegated {
                key,
                server,
                url: url.clone(),
            });
            return (200, json!({"url":url}));
        }
        let mut slot = live_slot().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((
            Live::Delegated {
                key: active,
                server,
                url,
            },
            _,
        )) = slot.as_mut()
        {
            if *active == key {
                if !stop && server.alive() {
                    return (200, json!({"url":url}));
                }
                let old = slot.take();
                drop(slot);
                if let Some((live, _)) = old {
                    live.stop();
                }
            }
        }
        (200, json!({"url":null}))
    })
    .await
}
