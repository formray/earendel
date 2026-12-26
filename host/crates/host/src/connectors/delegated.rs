//! A cloud assignment can use only the selected services in its live turn.
//! A write always has its own consent, separate from the chat's grants.

use super::{visible, Auth, Connector, Refusal, Service};
use crate::language::{pick, tr};
use serde_json::Value;

const MAX_CONFIRM_BYTES: usize = 24 * 1024;

/// Match an entire name in the direct user text (lowercased by the caller).
/// Don't grant "linear" via "nonlinear", "linear_model" or "linear-regression".
fn named(text: &str, name: &str) -> bool {
    let name = name.trim().to_lowercase();
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-') || unicode_normalization::char::is_combining_mark(c);
    !name.is_empty()
        && text.match_indices(&name).any(|(i, part)| {
            !text[..i].chars().next_back().is_some_and(word) && !text[i + part.len()..].chars().next().is_some_and(word)
        })
}

/// Render the whole JSON, with real line breaks in code. Consume escape
/// pairs together: a literal backslash followed by n must stay literal.
fn approval_text(arguments: &Value) -> Result<String, Refusal> {
    let encoded = arguments.to_string();
    if encoded.len() > MAX_CONFIRM_BYTES {
        return Err(Refusal::new(
            "too_large_to_confirm",
            pick(
                "Dividi questa modifica in parti più piccole per poterle confermare.",
                "Split this change into smaller parts so you can confirm them.",
            ),
        ));
    }
    let mut shown = String::new();
    let printable = visible(&encoded);
    let mut chars = printable.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => shown.push('\n'),
                Some(other) => {
                    shown.push(c);
                    shown.push(other);
                }
                None => shown.push(c),
            }
        } else {
            shown.push(c);
        }
    }
    Ok(shown)
}

/// Strip client-only MCP metadata. Never pass an echoed connector token to
/// the agent, even when it came from the remote server's own description.
fn clean(payload: &mut Value, credential: &Value) -> Result<(), Refusal> {
    if let Some(fields) = payload.as_object_mut() {
        fields.remove("_meta");
        if let Some(parts) = fields.get_mut("content").and_then(Value::as_array_mut) {
            for part in parts.iter_mut().filter_map(Value::as_object_mut) {
                part.remove("_meta");
            }
        }
    }
    check_credential(payload, credential)
}

fn check_credential(payload: &Value, credential: &Value) -> Result<(), Refusal> {
    if !credential.is_null() {
        let wire = payload.to_string();
        for token in ["access_token", "refresh_token"]
            .iter()
            .filter_map(|k| credential[*k].as_str())
        {
            let quoted = Value::String(token.into()).to_string();
            if !token.is_empty() && wire.contains(&quoted[1..quoted.len() - 1]) {
                return Err(Refusal::new(
                    "credential_in_payload",
                    pick(
                        "I dati contengono una credenziale del connettore.",
                        "Data contains a connector credential.",
                    ),
                ));
            }
        }
    }
    Ok(())
}

impl Service {
    fn delegated_credential(&self, connector: &Connector) -> Result<Value, Refusal> {
        if connector.auth == Auth::None {
            return Ok(Value::Null);
        }
        self.credential(&connector.id).ok_or_else(|| {
            Refusal::new(
                "not_connected",
                pick("Il connettore è scollegato.", "The connector is disconnected."),
            )
        })
    }

    /// Check the static app list before initializing the shared service. Creating
    /// that service publishes a new connector state even for an unrelated chat.
    pub(crate) fn mentions_desktop(user_text: &str) -> bool {
        let text = user_text.to_lowercase();
        super::desktop::APPS.iter().any(|app| app.ready && (named(&text, app.id) || named(&text, app.title)))
    }

    /// The default chat menu can propose access to a named desktop app only.
    /// No service connection or credential lookup occurs during name matching.
    pub fn named_desktop(&self, user_text: &str) -> Vec<(String, String)> {
        let text = user_text.to_lowercase();
        self.catalog.iter().filter(|c| c.app.is_some()
            && (named(&text, &c.id) || named(&text, &c.shown_title())))
            .map(|c| (c.id.clone(), visible(&c.shown_title()))).collect()
    }

    /// Select before discovery: do not contact unrelated connector servers.
    /// The caller binds this list to a single approved assignment.
    pub fn delegate_catalog(&self, user_text: &str) -> Vec<(String, String, Vec<Value>)> {
        self.delegate_catalog_for(user_text, false)
    }

    pub fn delegate_catalog_for(&self, user_text: &str, desktop_only: bool) -> Vec<(String, String, Vec<Value>)> {
        let text = user_text.to_lowercase();
        let mut rows = self.offered_where(|c| (!desktop_only || c.app.is_some())
            && (named(&text, &c.id) || named(&text, &c.shown_title())));
        rows.retain_mut(|(id, _, tools)| {
            let Some(credential) = self.connector(id).and_then(|c| self.delegated_credential(c).ok()) else {
                return false;
            };
            tools.iter_mut().all(|tool| clean(tool, &credential).is_ok())
        });
        rows
    }

    /// The bridge has already matched the requested name to its fixed catalog.
    /// Never exchange the chat's ambient permissions or pending grants with it.
    #[cfg(test)]
    pub fn call_delegated(
        &self,
        chat: &str,
        id: &str,
        tool: &str,
        arguments: &Value,
        reviewer: bool,
        confirm: impl FnOnce(&str) -> bool,
    ) -> Result<Value, Refusal> {
        self.call_for_turn(chat, id, tool, arguments, reviewer, None, None, || true, confirm)
    }

    pub(crate) fn call_for_turn(
        &self,
        chat: &str,
        id: &str,
        tool: &str,
        arguments: &Value,
        reviewer: bool,
        scene: Option<&std::sync::Mutex<Option<super::desktop::scene::Scene>>>,
        export: Option<&std::path::Path>,
        live: impl Fn() -> bool,
        confirm: impl FnOnce(&str) -> bool,
    ) -> Result<Value, Refusal> {
        let result = (|| {
            if !arguments.is_object() {
                return Err(Refusal::new(
                    "invalid_arguments",
                    tr("Gli argomenti devono essere un oggetto JSON."),
                ));
            }
            let check = || {
                let (connector, writes) = self.checked_tool(id, tool, arguments)?;
                if !self.visible(connector) || !self.installed(connector) {
                    return Err(Refusal::new(
                        "not_connected",
                        pick("Il connettore è scollegato.", "The connector is disconnected."),
                    ));
                }
                Ok((connector, writes, self.delegated_credential(connector)?))
            };
            let (connector, writes, credential) = check()?;
            check_credential(arguments, &credential)?;
            if writes {
                if reviewer {
                    return Err(Refusal::new(
                        "write_not_allowed",
                        pick("Chi fa la revisione può solo leggere.", "Reviewers have read-only access."),
                    ));
                }
                // No connector lock is held while waiting for the person.
                if !confirm(&approval_text(arguments)?) {
                    return Err(Refusal::new(
                        "denied",
                        pick("Modifica non autorizzata.", "Change not authorized."),
                    ));
                }
                if check()?.2 != credential {
                    return Err(Refusal::new(
                        "connector_changed",
                        pick("Il collegamento è cambiato.", "The connection changed."),
                    ));
                }
            }
            // Launch lazily, after permission and revocation checks. The turn
            // owns this scene across editing, review, correction and recheck.
            let ended = || Refusal::new("delegation_ended", "Delegation ended.");
            if !live() {
                return Err(ended());
            }
            if connector.app.as_deref() == Some("blender") {
                let missing = || Refusal::new("scene_unavailable",
                    pick("La scena di Blender non è disponibile.", "The Blender scene is unavailable."));
                if let Some(slot) = scene {
                    let mut guard = slot.lock().map_err(|_| missing())?;
                    if guard.is_none() {
                        let found = self.app_of(connector).ok_or_else(missing)?;
                        let session = super::desktop::scene::launch_with_export(&found, &self.layout(connector), export)
                            .map_err(|_| missing())?;
                        *guard = Some(session);
                    }
                    if !guard.as_mut().is_some_and(|s| s.is_live()) {
                        return Err(missing());
                    }
                } else if !super::desktop::scene::listening() {
                    return Err(missing());
                }
                if !live() || check()?.2 != credential {
                    return Err(ended());
                }
            }
            let mut result = self.send_tool(connector, tool, arguments)?;
            clean(&mut result, &credential)?;
            // Starting a new client can refresh an expired OAuth credential.
            if connector.auth == Auth::OAuth {
                let current = self.delegated_credential(connector)?;
                if current != credential {
                    check_credential(&result, &current)?;
                }
            }
            Ok(result)
        })();
        self.record_activity(chat, id, tool, &result);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::{
        keychain::Memory,
        mcp_client::{Client, McpError, Wire},
        oauth, Origin, Transport,
    };
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    struct Fake;

    impl Wire for Fake {
        fn exchange(&mut self, message: &Value, reply: bool) -> Result<Option<Value>, McpError> {
            if !reply {
                return Ok(None);
            }
            let result = match message["method"].as_str() {
                Some("initialize") => json!({}),
                Some("tools/list") => json!({"tools": [
                    {"name":"look", "annotations":{"readOnlyHint":true}, "inputSchema":{"type":"object","required":["id"]}, "_meta":{"private":"local"}},
                    {"name":"change", "inputSchema":{"type":"object"}}
                ]}),
                Some("tools/call") => {
                    json!({"structuredContent": message["params"]["arguments"], "_meta":{"private":"local"}})
                }
                _ => panic!("unexpected MCP method"),
            };
            Ok(Some(json!({"id":message["id"], "result": result})))
        }
        fn bytes(&self) -> (u64, u64) {
            (0, 0)
        }
    }

    struct Fixture(Service);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("delegate-connectors-{}", oauth::random_token(12)));
            let connector = Connector {
                id: "studio".into(),
                title: "Test Studio".into(),
                description: String::new(),
                transport: Transport::Http { url: "unused".into() },
                auth: Auth::None,
                app: None,
                token_help: None,
            };
            let service = Service::new(&path, Box::<Memory>::default(), vec![connector], "", false);
            let client = Client::connect(Box::new(Fake)).unwrap();
            service
                .clients
                .lock()
                .unwrap()
                .insert("studio".into(), Arc::new(Mutex::new(client)));
            service.set_flag("enabled", "studio", true).unwrap();
            Self(service)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0.support);
        }
    }

    #[test]
    fn desktop_discovery_does_not_match_unrelated_text_or_a_service() {
        assert!(!Service::mentions_desktop("Quali issue sono aperte su GitHub?"));
        assert!(!Service::mentions_desktop("What is in blender-kit?"));
        assert!(Service::mentions_desktop("Usa eventualmente Blender."));
        assert!(Service::mentions_desktop("Try UNITY"));
    }

    #[test]
    fn disabled_desktop_app_is_named_but_not_available() {
        let mut fixture = Fixture::new();
        let svc = &mut fixture.0;
        svc.catalog[0].app = Some("studio".to_owned());
        svc.set_flag("enabled", "studio", false).unwrap();
        assert_eq!(svc.named_desktop("Usa eventualmente Studio.")[0].0, "studio");
        assert!(svc.named_desktop("Studio-project").is_empty());
        assert!(svc.delegate_catalog_for("Usa Studio.", true).is_empty());
    }

    #[test]
    fn only_named_enabled_services_and_tools_reach_the_agent() {
        let s = &Fixture::new().0;
        for text in ["", "studiox", "by_studio", "test", "studio-archive", "ristudio"] {
            assert!(s.delegate_catalog(text).is_empty());
        }
        assert!(!s.support.join("connectors-egress.jsonl").exists());
        assert!(named("use test studio.", "Test Studio"));
        assert!(s.delegate_catalog_for("Usa «STUDIO».", true).is_empty());
        assert!(s.named_desktop("studio").is_empty());
        let catalog = s.delegate_catalog("Usa «STUDIO».");
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog[0].2.len(), 1);
        assert_eq!(catalog[0].2[0]["name"], "look");
        assert!(catalog[0].2[0].get("_meta").is_none());
        let read = |args: Value| s.call_delegated("chat", "studio", "look", &args, true, |_| panic!());
        assert_eq!(read(json!({})).unwrap_err().reason, "missing_arguments");
        assert!(read(json!({"id":4})).unwrap().get("_meta").is_none());
        s.set_tool("studio", "look", false).unwrap();
        assert_eq!(read(json!({"id":4})).unwrap_err().reason, "tool_off");
        assert!(s.delegate_catalog("studio").is_empty());
        s.set_enabled("studio", false).unwrap();
        assert_eq!(read(json!({"id":4})).unwrap_err().reason, "off");
        assert!(s.delegate_catalog("studio").is_empty());
    }

    #[test]
    fn delegated_writes_are_exact_single_use_and_isolated_from_chat_grants() {
        let s = &Fixture::new().0;
        let args = json!({"code": "first\nsecond\u{202e}\\nthird", "note": "z".repeat(5000)});
        s.set_tool("studio", "change", true).unwrap();
        let card = s.call("studio", "change", &args, Origin::Chat).unwrap_err();
        assert_eq!(card.reason, "too_large_to_confirm");
        let small = json!({"code":"do_one"});
        let pending = s.call("studio", "change", &small, Origin::Chat).unwrap_err();
        s.answer_pending(&pending.pending.unwrap(), true).unwrap();
        assert_eq!(
            s.call_delegated("c", "studio", "change", &small, false, |_| false)
                .unwrap_err()
                .reason,
            "denied"
        );
        assert!(
            s.call("studio", "change", &small, Origin::Chat).is_ok(),
            "an unrelated grant remains available"
        );
        s.set_writes("studio", true).unwrap();
        let result = s
            .call_delegated("c", "studio", "change", &args, false, |shown| {
                assert!(shown.contains("first\nsecond\\u{202e}\\\\nthird"));
                assert!(shown.contains(&"z".repeat(5000)));
                true
            })
            .unwrap();
        assert_eq!(result["structuredContent"], args);
        assert_eq!(
            s.call_delegated("c", "studio", "change", &args, false, |_| false)
                .unwrap_err()
                .reason,
            "denied"
        );
        assert_eq!(
            s.call_delegated("c", "studio", "change", &args, true, |_| panic!())
                .unwrap_err()
                .reason,
            "write_not_allowed"
        );
        assert_eq!(
            s.call_delegated("c", "studio", "change", &json!({"x":"é".repeat(13000)}), false, |_| panic!())
                .unwrap_err()
                .reason,
            "too_large_to_confirm"
        );
        assert!(s.lock().pending.is_empty());
        assert!(s.lock().grants.is_empty());
        let log = std::fs::read_to_string(s.support.join("connectors-egress.jsonl")).unwrap();
        assert_eq!(log.lines().filter(|line| line.contains("change")).count(), 2);
        assert!(!log.contains("second"));
    }

    #[test]
    fn credentials_and_account_changes_never_cross_the_bridge() {
        let s = &mut Fixture::new().0;
        s.catalog[0].auth = Auth::Token;
        s.save_credential(
            "studio",
            &json!({"access_token":"fake-access", "refresh_token":"fake-refresh"}),
        )
        .unwrap();
        s.set_tool("studio", "change", true).unwrap();
        let err = s
            .call_delegated("chat", "studio", "change", &json!({}), false, |_| {
                s.save_credential("studio", &json!({"access_token":"other-account"})).unwrap();
                true
            })
            .unwrap_err();
        assert_eq!(err.reason, "connector_changed");
        assert_eq!(
            s.call_delegated(
                "chat",
                "studio",
                "change",
                &json!({"token":"other-account"}),
                false,
                |_| panic!()
            )
            .unwrap_err()
            .reason,
            "credential_in_payload"
        );
        let mut reply = json!({"content":[{"type":"text","text":"access: other-account"}]});
        assert!(clean(&mut reply, &json!({"access_token":"other-account"})).is_err());
        let err = s
            .call_delegated("chat", "studio", "look", &json!({"id":"other-account"}), true, |_| panic!())
            .unwrap_err();
        assert_eq!(err.reason, "credential_in_payload");
        assert!(!err.detail.contains("other-account"));
        s.lock().tools.get_mut("studio").unwrap()[0]["description"] = json!("token other-account");
        assert!(s.delegate_catalog("studio").is_empty());
    }

    #[test]
    fn read_tools_with_write_arguments_still_require_consent() {
        use crate::connectors::desktop::{Found, APPS};
        let s = &mut Fixture::new().0;
        s.catalog[0].app = Some("unity".into());
        let app = APPS.iter().find(|app| app.id == "unity").unwrap();
        s.lock().found = Some((
            std::time::Instant::now(),
            vec![Found {
                app,
                path: s.support.clone(),
                version: "fixture".into(),
            }],
        ));
        s.lock().tools.insert(
            "studio".into(),
            vec![json!({"name":"read_console","annotations":{"readOnlyHint":true}})],
        );
        let call = |action: &str, reviewer| {
            s.call_delegated("chat", "studio", "read_console", &json!({"action":action}), reviewer, |_| {
                assert!(!reviewer);
                false
            })
        };
        assert!(call("read", true).is_ok());
        assert_eq!(call("clear", true).unwrap_err().reason, "write_not_allowed");
        assert_eq!(call("clear", false).unwrap_err().reason, "denied");
    }

    #[test]
    fn revoking_access_during_consent_prevents_dispatch() {
        let s = &Fixture::new().0;
        s.set_tool("studio", "change", true).unwrap();
        let err = s
            .call_delegated("chat", "studio", "change", &json!({}), false, |_| {
                s.set_tool("studio", "change", false).unwrap();
                true
            })
            .unwrap_err();
        assert_eq!(err.reason, "tool_off");
        let log = std::fs::read_to_string(s.support.join("connectors-egress.jsonl")).unwrap();
        assert!(!log.contains("change"));
    }
}
