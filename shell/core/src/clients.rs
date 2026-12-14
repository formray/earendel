//! Connected apps (N12.25, ConnectedApps.swift): MCP apps and ACP editors that ask to use Arc. The
//! shell asks the person in a native sheet, with what the host lists (`GET /earendel/clients` with the
//! shell's key), never with what a page says, and approves or revokes with the key (chat protocol
//! 1.15, S2's 901e0a199). Two ways in: the shell's own poll asks for each new request (the Swift
//! app's `ClientApprovals`), and Settings' buttons call bridge `manageClient`.

use serde_json::Value;
use std::collections::HashSet;

pub const LIST: &str = "/earendel/clients";

/// One row of `GET /earendel/clients`.
#[derive(Clone, Debug, PartialEq)]
pub struct Client {
    pub id: String,
    pub name: String,
    /// "mcp" (an app) or "acp" (an editor).
    pub kind: String,
    /// The pairing code the client printed, to compare.
    pub code: String,
    pub same_name_approved: bool,
    pub approved: bool,
    pub created: f64,
}

/// The rows of the host's answer; `None` when it is not a list of clients.
pub fn parse(body: Option<&Value>) -> Option<Vec<Client>> {
    let rows = body?.get("clients")?.as_array()?;
    Some(
        rows.iter()
            .filter_map(|row| {
                let id = row["id"].as_str()?.to_string();
                let name = row["name"].as_str()?.to_string();
                Some(Client {
                    id,
                    name,
                    kind: row["kind"].as_str().unwrap_or("mcp").to_string(),
                    code: row["code"].as_str().unwrap_or("").to_string(),
                    same_name_approved: row["same_name_approved"].as_bool().unwrap_or(false),
                    approved: !(row["approved"].is_null()),
                    created: row["created"].as_f64().unwrap_or(0.0),
                })
            })
            .collect(),
    )
}

/// The oldest request not approved and not answered in this run (`pendingClients`).
pub fn next_pending<'a>(clients: &'a [Client], answered: &HashSet<String>) -> Option<&'a Client> {
    clients.iter().filter(|c| !c.approved && !answered.contains(&c.id)).min_by(|a, b| a.created.total_cmp(&b.created))
}

/// What the page asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Approve,
    Revoke,
}

impl Action {
    pub fn parse(s: &str) -> Option<Action> {
        match s {
            "approve" => Some(Action::Approve),
            "revoke" => Some(Action::Revoke),
            _ => None,
        }
    }

    pub fn route(self) -> &'static str {
        match self {
            Action::Approve => "/earendel/clients/approve",
            Action::Revoke => "/earendel/clients/revoke",
        }
    }
}

/// A client id the shell sends on: what the host makes (letters, digits, `-`, `_`).
pub fn valid_client_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The question before approving (`clientPrompt`): title, text.
pub fn approve_prompt(client: &Client, english: bool) -> (String, String) {
    let name = &client.name;
    let (title, detail) = if english {
        (
            format!("“{name}” wants to use Arc"),
            if client.kind == "acp" {
                "An editor is asking to use Arc as a coding agent on this Mac. Every change to files reaches the editor only after you allow it."
            } else {
                "An app on this Mac is asking to talk to Arc, read your artifacts and start projects on your behalf. Everything stays on this Mac; you can revoke it at any time."
            },
        )
    } else {
        (
            format!("«{name}» vuole usare Arc"),
            if client.kind == "acp" {
                "Un editor chiede di usare Arc come agente di programmazione su questo Mac. Ogni modifica ai file arriva all'editor solo dopo il tuo permesso."
            } else {
                "Un'app su questo Mac chiede di parlare con Arc, leggere i tuoi artefatti e avviare progetti a tuo nome. Tutto resta su questo Mac; puoi revocarla quando vuoi."
            },
        )
    };
    let mut lines = vec![detail.to_string()];
    if !client.code.is_empty() {
        lines.push(if english { format!("Connection code: {}.", client.code) } else { format!("Codice del collegamento: {}.", client.code) });
    }
    if client.same_name_approved {
        lines.push(if english {
            format!("Careful: an app with this name is already connected. If you did not just add “{name}”, do not allow it.")
        } else {
            format!("Attenzione: un'app con questo nome è già collegata. Se non hai appena aggiunto «{name}», non consentire.")
        });
    }
    (title, lines.join("\n\n"))
}

/// The confirmation before a revoke (`revokePrompt`).
pub fn revoke_prompt(client: &Client, english: bool) -> (String, String) {
    let name = &client.name;
    if english {
        (format!("Revoke “{name}”?"), format!("“{name}” will no longer be able to use Arc from this Mac. If you use it again, it will ask for a new permission."))
    } else {
        (format!("Revocare «{name}»?"), format!("«{name}» non potrà più usare Arc da questo Mac. Se la usi di nuovo, ti chiederà un nuovo permesso."))
    }
}

/// The sheet's buttons: (the one that acts, the one that does not). The one that does not act goes
/// first in the sheet, so Return and Esc never approve or revoke.
pub fn buttons(action: Action, english: bool) -> (&'static str, &'static str) {
    match (action, english) {
        (Action::Approve, true) => ("Allow", "Don’t Allow"),
        (Action::Approve, false) => ("Consenti", "Non consentire"),
        (Action::Revoke, true) => ("Revoke", "Cancel"),
        (Action::Revoke, false) => ("Revoca", "Annulla"),
    }
}

/// The host's answer to approve or revoke: done, gone (404: unknown or already removed), or refused.
pub fn answered(status: u16) -> Result<bool, String> {
    match status {
        200 => Ok(true),
        404 => Ok(false),
        403 => Err("the host refused the shell's key (403)".into()),
        other => Err(format!("the host answered HTTP {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn list() -> Value {
        json!({"clients": [
            {"id": "a1", "name": "Cursor", "kind": "mcp", "code": "K7P2", "created": 30.0, "approved": null},
            {"id": "b2", "name": "Zed", "kind": "acp", "code": "", "created": 10.0, "approved": null, "same_name_approved": true},
            {"id": "c3", "name": "Claude", "kind": "mcp", "created": 5.0, "approved": 40.0},
            {"name": "no id"}
        ]})
    }

    #[test]
    fn the_oldest_waiting_request_is_asked_first_and_once() {
        // ConnectedAppsCheck: pending only, oldest first, without those already answered.
        let clients = parse(Some(&list())).unwrap();
        assert_eq!(clients.len(), 3, "a row with no id is skipped");
        let mut answered = HashSet::new();
        assert_eq!(next_pending(&clients, &answered).map(|c| c.id.as_str()), Some("b2"));
        answered.insert("b2".to_string());
        assert_eq!(next_pending(&clients, &answered).map(|c| c.id.as_str()), Some("a1"));
        answered.insert("a1".to_string());
        assert_eq!(next_pending(&clients, &answered), None, "an approved client is never asked");
        assert_eq!(parse(Some(&json!({"reason": "origin"}))), None);
        assert_eq!(parse(None), None);
    }

    #[test]
    fn the_question_says_what_the_app_may_do_and_warns_about_a_twin() {
        let clients = parse(Some(&list())).unwrap();
        let (title, text) = approve_prompt(&clients[0], false);
        assert_eq!(title, "«Cursor» vuole usare Arc");
        assert!(text.contains("revocarla") && text.contains("Codice del collegamento: K7P2."), "{text}");
        let (title, text) = approve_prompt(&clients[1], true);
        assert_eq!(title, "“Zed” wants to use Arc");
        assert!(text.contains("coding agent") && !text.contains("Connection code"), "an editor, no code: {text}");
        assert!(text.contains("already connected") && text.contains("“Zed”"), "the twin warning: {text}");
        let (title, text) = revoke_prompt(&clients[2], false);
        assert_eq!(title, "Revocare «Claude»?");
        assert!(text.contains("nuovo permesso"));
    }

    #[test]
    fn only_known_actions_and_plain_ids_reach_the_host() {
        assert_eq!(Action::parse("approve").map(Action::route), Some("/earendel/clients/approve"));
        assert_eq!(Action::parse("revoke").map(Action::route), Some("/earendel/clients/revoke"));
        assert_eq!(Action::parse("bind"), None);
        assert!(valid_client_id("cl_9f-A"));
        for bad in ["", "../x", "a b", "a\"b", &"x".repeat(129)] {
            assert!(!valid_client_id(bad), "{bad:?}");
        }
        assert_eq!(answered(200), Ok(true));
        assert_eq!(answered(404), Ok(false));
        assert!(answered(403).is_err() && answered(503).is_err());
        assert_eq!(buttons(Action::Approve, false), ("Consenti", "Non consentire"));
        assert_eq!(buttons(Action::Revoke, true), ("Revoke", "Cancel"));
    }
}
