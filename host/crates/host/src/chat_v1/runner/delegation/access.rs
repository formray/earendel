//! Scope comes from the current user's message and selected tools only.
//! The model can propose a brief, never grant itself a service or credential.
use super::{json, pick, ApprovalKind, Ask, TurnInput, TurnSink, Value};
use crate::{chat_v1::tool_menu, connectors};
use earendel_chat::{DelegateScope, DelegateTools, ASTRA};
use std::sync::Arc;

struct Entry {
    connector: String,
    title: String,
    tool: String,
    spec: Value,
}

#[derive(Default)]
pub(in super::super) struct Access {
    pub astra: bool,
    pub titles: Vec<String>,
    pub unavailable: Vec<String>,
    temporary_blender: bool,
    entries: Vec<Entry>,
}

fn requested_astra(text: &str) -> bool {
    text.to_lowercase()
        .replace(ASTRA, "astra")
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_'))
        .any(|part| part == "astra")
}

impl Access {
    pub fn desktop_excluded(ids: Option<&[String]>, text: &str) -> bool {
        ids.is_some() && !tool_menu::chosen(ids, tool_menu::CONNECTORS)
            && connectors::Service::mentions_desktop(text)
    }

    pub fn from_turn(input: &TurnInput) -> Self {
        let text = input
            .history
            .last()
            .filter(|m| m.role == earendel_chat::model::Role::User)
            .map(crate::chat_v1::context::words_of)
            .unwrap_or_default();
        let ids = input.options.tool_ids.as_deref();
        let desktop = if connectors::Service::mentions_desktop(&text) {
            connectors::shared().named_desktop(&text)
        } else {
            Vec::new()
        };
        let allowed = ids.is_none() || tool_menu::chosen(ids, tool_menu::CONNECTORS);
        let rows = if allowed
            && (ids.is_some() || !desktop.is_empty())
            && connectors::for_jobs().is_some()
        {
            connectors::shared().delegate_catalog_for(&text, ids.is_none())
        } else {
            Vec::new()
        };
        let mut access = Self::from_catalog(&text, rows);
        access.temporary_blender = access.entries.iter().any(|e| e.connector == "blender")
            && !connectors::desktop::scene::listening();
        access.unavailable = desktop
            .into_iter()
            .filter(|(id, _)| !access.entries.iter().any(|e| e.connector == *id))
            .map(|(_, title)| title)
            .collect();
        access
    }

    /// Reuse the compact discovery menu for local requests. Its catalog and
    /// dispatch are both restricted to this turn, even if a model guesses a name.
    pub fn local_menu(&self) -> Vec<Value> {
        connectors::Service::chat_tools_for(&self.titles)
            .iter()
            .map(tool_menu::function)
            .collect()
    }

    pub fn local_call(&self, name: &str, args: &Value, chat: &str) -> (bool, String) {
        if name == connectors::SEARCH_TOOL {
            let mut rows = Vec::new();
            for entry in &self.entries {
                let mut spec = entry.spec.clone();
                spec["name"] = json!(entry.tool);
                if rows
                    .last()
                    .is_none_or(|(id, _, _): &(String, String, Vec<Value>)| id != &entry.connector)
                {
                    rows.push((entry.connector.clone(), entry.title.clone(), vec![]));
                }
                if let Some((_, _, tools)) = rows.last_mut() {
                    tools.push(spec);
                }
            }
            let found = connectors::Service::search_offered(
                rows,
                args["cosa"].as_str().unwrap_or_default(),
                args["servizio"].as_str(),
            );
            return (true, found.to_string());
        }
        let requested = args["nome"].as_str().unwrap_or_default();
        if name != connectors::USE_TOOL
            || requested.is_empty()
            || !self.entries.iter().any(|e| e.spec["name"] == requested)
        {
            return (false, "Tool not available for this request.".to_string());
        }
        tool_menu::connector_call(name, args, chat)
    }

    pub fn describe(&self, tool: &mut Value) {
        let desc = &mut tool["function"]["description"];
        let mut text = desc.as_str().unwrap_or_default().to_owned();
        if !self.titles.is_empty() {
            text.push_str(&format!(" Available via Arc for this turn after consent: {}. Preserve the user's request to use these tools in the brief, including whether use is optional. Writes need individual approval. Only actual tool results prove use.", self.titles.join(", ")));
        }
        if self.temporary_blender {
            text.push_str(" A fresh temporary Blender scene can start with this delegation. It does not contain any existing artwork. If the user needs a specific open scene, ask them to connect it first.");
        }
        if !self.unavailable.is_empty() {
            text.push_str(&format!(" Not connected for this turn: {}. Explain what needs enabling if required. Do not silently substitute another tool.", self.unavailable.join(", ")));
        }
        *desc = json!(text);
    }

    fn from_catalog(text: &str, rows: Vec<(String, String, Vec<Value>)>) -> Self {
        let mut access = Self {
            astra: requested_astra(text),
            ..Self::default()
        };
        for (connector, title, tools) in rows {
            let start = access.entries.len();
            let title = connectors::visible(&title);
            for mut spec in tools {
                let Some(tool) = spec["name"].as_str().map(str::to_owned) else {
                    continue;
                };
                let name = format!("{connector}__{tool}");
                if name.len() > 96
                    || !name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
                    || !spec["inputSchema"].is_object()
                {
                    continue;
                }
                spec["name"] = json!(name);
                access.entries.push(Entry {
                    connector: connector.clone(),
                    title: title.clone(),
                    tool,
                    spec,
                });
            }
            if access.entries.len() > start {
                access.titles.push(title);
            }
        }
        access
    }

    pub fn card(&self, mut card: Ask, reviewer: Option<&str>) -> Ask {
        if let Some(scope) = &mut card.delegation {
            scope.astra = self.astra;
            scope.temporary_blender = self.temporary_blender.then_some(true);
            scope.unavailable.clone_from(&self.unavailable);
            scope.connectors.clone_from(&self.titles);
            scope.review_reads = reviewer == Some("claude")
                && self.entries.iter().any(|e| connectors::read_only(&e.spec));
            scope.can_write = self.entries.iter().any(|e| {
                !connectors::read_only(&e.spec)
                    // Some Unity reads become writes for specific arguments.
                    || (e.connector == "unity"
                        && connectors::desktop::unity::REVIEWED_READS
                            .iter()
                            .any(|(name, condition)| *name == e.tool && condition.is_some()))
            });
        }
        let Some(text) = card.text.as_mut() else {
            return card;
        };
        if self.temporary_blender {
            let note = pick("Se usato, Blender apre una scena temporanea. Altre app del Mac possono accedervi sulla porta 9876 fino al termine dell’incarico.", "Blender will open a temporary scene if used. Other Mac apps can reach it on port 9876 until this task ends.");
            *text = text.replacen("\n\n", &format!("\n\n{note}\n"), 1);
        }
        if self.astra {
            *text = text.replacen("Codex", "Codex (GPT-6.3 Astra)", 1);
        }
        if !self.unavailable.is_empty() {
            let titles = self.unavailable.join(", ");
            let note = pick(
                "Accesso escluso per questa richiesta",
                "No access for this request",
            );
            *text = text.replacen("\n\n", &format!("\n\n{note} · {titles}\n"), 1);
        }
        if !self.entries.is_empty() {
            let titles = self.titles.join(", ");
            let who = if reviewer == Some("claude") {
                "Codex + Claude Code"
            } else {
                "Codex"
            };
            let note=pick("possono leggere dati tramite i connettori indicati. I risultati arrivano ai rispettivi servizi cloud. Solo Codex può chiedere modifiche, da autorizzare una alla volta in chat. Queste modifiche possono agire subito nell’app collegata. L’accesso termina con questo turno.",
            "can read data through the listed connectors. Results go to their cloud services. Only Codex can request changes, which you approve one at a time in chat. These can immediately affect the connected app. Access ends with this turn.");
            *text = text.replacen("\n\n", &format!("\n\n{titles} · {who} {note}\n"), 1);
        }
        card
    }

    pub fn lend(self, sink: &TurnSink) -> Option<Arc<DelegateScope>> {
        if !self.astra && self.entries.is_empty() {
            return None;
        }
        let editor = self.entries.iter().map(|t| t.spec.clone()).collect();
        let review = self
            .entries
            .iter()
            .filter(|t| connectors::read_only(&t.spec))
            .map(|t| t.spec.clone())
            .collect();
        let astra = self.astra;
        let turn = sink.clone();
        let scene = self.temporary_blender.then(|| std::sync::Mutex::new(None));
        let tools = DelegateTools {
            editor,
            review,
            call: Arc::new(move |id, agent, name, arguments, export| {
                let entry = self
                    .entries
                    .iter()
                    .find(|t| t.spec["name"] == name)
                    .ok_or("unknown_tool")?;
                entry.invoke(&turn, id, agent, astra, arguments, scene.as_ref(), export)
            }),
        };
        Some(sink.service().lend_to_turn(sink, astra, tools))
    }
}

impl Entry {
    fn invoke(
        &self,
        sink: &TurnSink,
        id: &str,
        agent: &str,
        astra: bool,
        args: Value,
        scene: Option<&std::sync::Mutex<Option<connectors::desktop::scene::Scene>>>,
        export: Option<&std::path::Path>,
    ) -> Result<Value, String> {
        let live = || sink.service().delegate_call_live(sink, id);
        if !live() || !matches!(agent, "codex" | "claude") {
            return Err("delegation_ended".into());
        }
        let model = (agent == "codex" && astra).then_some(ASTRA);
        let who = if agent == "claude" {
            "Claude Code"
        } else if astra {
            "Codex (GPT-6.3 Astra)"
        } else {
            "Codex"
        };
        let receipt=sink.tool_start(&earendel_chat::store::new_id(),"delegate_connector",
            json!({"agent":agent,"model":model,"title":self.title,"connector":self.connector,"tool":self.tool,"assignment_id":id}))
            .map_err(|_|"delegation_ended")?;
        let result=connectors::shared().call_for_turn(&sink.conversation_id,&self.connector,&self.tool,&args,agent=="claude",scene,export,&live,|shown|{
            if !live(){return false;}
            let note=pick("Autorizzi questa singola operazione? Può eseguire codice o modificare dati subito, anche fuori dalla copia. Il risultato sarà condiviso con l’agente.",
                "Allow this one operation? It may run code or change data immediately, even outside the copy. The result will be shared with the agent.");
            let ok=earendel_job::bridge::block_on(sink.ask(Ask{
                kind:Some(ApprovalKind::CloudConsent),reason:Some("delegate_connector".into()),
                text:Some(format!("{who} → {} · {}\n{note}\n\n{shown}",self.title,self.tool)),..Default::default()
            }));
            matches!(ok,Ok(Some(answer)) if answer.allow==Some(true)) && live()
        });
        let success = matches!(&result, Ok(v) if v["isError"]!=true);
        let status = result
            .as_ref()
            .map(|_| if success { "ok" } else { "tool_error" })
            .unwrap_or_else(|e| e.reason);
        let _ = sink.tool_finish(receipt, success, Some(status.into()));
        if !live() {
            return Err("delegation_ended".into());
        }
        result.map_err(|e| e.reason.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chat_menu_off_is_distinct_from_a_missing_app() {
        let none = vec![];
        let enabled = vec![tool_menu::CONNECTORS.to_string()];
        assert!(Access::desktop_excluded(Some(&none), "Use Blender"));
        assert!(!Access::desktop_excluded(None, "Use Blender"));
        assert!(!Access::desktop_excluded(Some(&none), "Write a report"));
        assert!(!Access::desktop_excluded(Some(&enabled), "Use Blender"));
    }

    #[test]
    fn only_a_named_model_is_pinned_and_permissions_precede_the_brief() {
        assert!(!requested_astra("astrazione, AstraZeneca, raster"));
        let specs = vec![
            json!({"name":"get","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}}),
            json!({"name":"edit","inputSchema":{"type":"object"}}),
        ];
        let access = Access::from_catalog(
            "Astra, Claude",
            vec![("studio".into(), "Studio".into(), specs)],
        );
        assert_eq!(access.local_menu().len(), 2);
        let found = access.local_call(connectors::SEARCH_TOOL, &json!({"cosa":"get"}), "chat");
        assert!(found.0 && found.1.contains("studio__get"));
        assert!(
            !access
                .local_call(connectors::USE_TOOL, &json!({"nome":"other__get"}), "chat")
                .0
        );
        let mut tool = json!({"function":{"description":"Edit."}});
        access.describe(&mut tool);
        assert!(tool["function"]["description"]
            .as_str()
            .unwrap()
            .contains("after consent: Studio"));
        assert!(access.astra);
        let mut scene = Access::from_catalog("Studio", Vec::new());
        scene.temporary_blender = true;
        let temp = scene.card(super::super::consent("Brief", "demo", None), None);
        assert!(temp.text.unwrap().contains("9876"));
        assert_eq!(temp.delegation.unwrap().temporary_blender, Some(true));
        assert!(requested_astra("GPT-6.3-Astra"));
        assert_eq!(access.entries.len(), 2);
        assert_eq!(access.entries[0].spec["name"], "studio__get");
        assert_eq!(
            access
                .entries
                .iter()
                .filter(|e| connectors::read_only(&e.spec))
                .count(),
            1
        );
        let card = access
            .card(
                super::super::consent("Brief", "demo", Some("claude")),
                Some("claude"),
            )
            .text
            .unwrap();
        assert!(card.starts_with("Codex (GPT-6.3 Astra) → Claude Code"));
        assert!(card.contains("Studio") && card.ends_with("Brief"));
    }
}
