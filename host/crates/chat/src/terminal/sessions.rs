//! The person controls a persistent project session through an ordinary
//! terminal client. No command, launch directory or environment comes from
//! the network. A lost client never implies permission to recreate a session.
use super::{managed, Launch, MAX_TERMINALS};
use crate::{api::Reply, model::TerminalLevel, service::ChatService};
use earendel_sandbox::terminal::Terminal;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

pub(crate) enum Action {
    List { conversation: String },
    Open(Open),
    Stop(Stop),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stop {
    conversation_id: String,
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Open {
    conversation_id: String,
    cols: Option<i64>,
    rows: Option<i64>,
    id: Option<String>,
    kind: Option<String>,
    name: Option<String>,
    host: Option<String>,
    folder: Option<String>,
}

fn invalid(message: &str) -> Reply {
    Reply::error(400, "invalid", message)
}

fn client_env() -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    for key in ["HOME", "USER", "LOGNAME", "TMPDIR"] {
        if let Ok(value) = std::env::var(key) {
            env.insert(key.into(), value);
        }
    }
    for (key, value) in [
        ("TERM", "xterm-256color"),
        ("LANG", "en_US.UTF-8"),
        ("LC_CTYPE", "UTF-8"),
        ("TMUX_TMPDIR", "/private/tmp"),
        ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin"),
    ] {
        env.insert(key.into(), value.into());
    }
    env
}

impl ChatService {
    pub(crate) async fn terminal_session(&self, action: Action) -> Reply {
        let service = self.clone();
        let reply = tokio::task::spawn_blocking(move || service.session_request(action)).await;
        match reply {
            Ok(Ok(response)) | Ok(Err(response)) => response,
            Err(_) => Reply::error(503, "unavailable", "Session manager unavailable."),
        }
    }

    fn session_request(&self, action: Action) -> Result<Reply, Reply> {
        let conversation = match &action {
            Action::List { conversation } => conversation,
            Action::Open(open) => &open.conversation_id,
            Action::Stop(stop) => &stop.conversation_id,
        };
        if conversation.trim().is_empty() {
            return Err(invalid("A conversation is required."));
        }
        let setting = self
            .0
            .config
            .terminal_level
            .as_ref()
            .map(|read| read())
            .unwrap_or_default();
        if Terminal::of_setting(&setting) != Terminal::Open {
            return Err(Reply::error(
                409,
                "level",
                "Persistent sessions require the Open terminal.",
            ));
        }
        let folder = self
            .project_dir(conversation)?
            .filter(|dir| dir.is_absolute() && !dir.is_symlink())
            .ok_or_else(|| Reply::error(409, "no_project", "Select an existing project first."))?;
        let cwd = folder
            .canonicalize()
            .map_err(|_| Reply::error(409, "no_project", "The project folder is unavailable."))?;

        let missing = |_: String| {
            Reply::error(
                404,
                "not_found",
                "Session no longer available for this project.",
            )
        };
        let unavailable = |reason: String| Reply::error(503, "unavailable", &reason);
        let cmd = match action {
            Action::List { .. } => return Ok(Reply::json(200, &managed::list(&cwd))),
            Action::Stop(stop) => {
                if stop.id.is_empty() {
                    return Err(invalid("A session id is required."));
                }
                managed::stop(&cwd, &stop.id).map_err(missing)?;
                return Ok(Reply::json(200, &json!({"ok":true})));
            }
            Action::Open(cmd) => cmd,
        };
        let (cols, rows) = (cmd.cols.unwrap_or(100), cmd.rows.unwrap_or(28));
        if !(1..=1000).contains(&cols) || !(1..=1000).contains(&rows) {
            return Err(invalid("cols and rows are 1 to 1000"));
        }
        if self.0.terminals.list(None).len() >= MAX_TERMINALS {
            return Err(Reply::error(
                409,
                "too_many",
                "Close a terminal tab before connecting.",
            ));
        }
        let id = match (cmd.id, cmd.kind, cmd.name, cmd.host, cmd.folder) {
            (Some(id), None, None, None, None) if !id.is_empty() => id,
            (None, Some(kind), Some(name), host, remote) => {
                let name = name.trim();
                if name.is_empty()
                    || name.chars().count() > 64
                    || name.chars().any(char::is_control)
                {
                    return Err(invalid("Use a session name of 1 to 64 characters."));
                }
                let host = host.as_deref().unwrap_or("");
                let remote = remote.as_deref().unwrap_or("");
                match kind.as_str() {
                    "shell" | "codex" | "claude" | "grok" | "hermes"
                        if host.is_empty() && remote.is_empty() =>
                    {
                        ()
                    }
                    "ssh" => {
                        super::remote::argv(host, remote).map_err(|why| invalid(&why))?;
                    }
                    _ => return Err(invalid("Choose an available session type.")),
                }
                managed::create(&cwd, name, &kind, host, remote).map_err(unavailable)?
            }
            _ => {
                return Err(invalid(
                    "Specify an existing session id or a new session name and type.",
                ))
            }
        };
        let argv = managed::attach(&cwd, &id).map_err(missing)?;
        let shell = argv
            .first()
            .filter(|s| std::path::Path::new(s).is_absolute())
            .ok_or_else(|| unavailable("Missing terminal client.".into()))?
            .clone();
        let launch = Launch {
            shell,
            cwd: folder,
            conversation_id: Some(cmd.conversation_id),
            env: client_env(),
            typed: None,
            level: TerminalLevel::Open,
            fence: None,
        };
        let info = self
            .0
            .terminals
            .open_pty(launch, cols, rows, Some(argv))
            .map_err(|(status, code, message)| Reply::error(status, code, &message))?;
        let mut receipt = json!(info);
        receipt["session_id"] = json!(id);
        Ok(Reply::json(201, &receipt))
    }
}
