//! A cloud model's turn in the new chat, with the rules the Open WebUI path keeps today
//! (docs/design/cloud-models.md §5, cloud-tools.md):
//!
//! - **Listed or not at all.** A `cloud/` id answers only while the engine lists it in `/api/tags`
//!   (`details.format` «cloud»: cloud on, provider keyed and priced, or the ChatGPT plan signed in).
//!   Any other id answers with the default local model, as an unknown name does; no request leaves
//!   with a name the engine does not list.
//! - **Only through the app's engine.** The cloud pass goes only to the engine the app recorded
//!   (`earendel_address::port()`) and only when that pass exists, as `chat_agent/http.rs` requires;
//!   otherwise the turn fails before anything is sent.
//! - **The same tools.** [`keeps`] maps each tool the new chat offers to the Open WebUI rule it
//!   stands for (`cloud_gate::cloud_tool_ids`, `cloud_gate::CLOUD_BUILTINS`); a tool with no rule is
//!   not offered. The conversation's own attachments travel as their text, as Open WebUI puts them in
//!   the messages (cloud-tools.md §2), so the tools that read only them stay.
//! - **What the engine does.** The notice that the conversation left the Mac, secret redaction, the
//!   budget, the egress record and the local fallback are the engine's gate; the answer shows the
//!   notice once however many model calls the turn takes ([`Notice`]).
//! - **A true first sentence.** The system head names the model and its provider ([`system`]), as
//!   `context_budget.py identity()` does.
//! - **A job goes to the cloud only with consent.** [`job_place`]: lasting consent for the project
//!   (Projects), or a `cloud_consent` card for this job only; otherwise the job runs on the local job
//!   model and the answer says so ([`job_note`]). The chat's model reads only that a job ran.
//!
//! The new chat has no personal memory, session search or `@` reference text in a turn yet: those
//! Open WebUI rules have nothing to apply to here.

use crate::cloud_gate;
use std::path::{Path, PathBuf};
use serde_json::{json, Value};

/// Whether `model` names a cloud model.
pub fn is_cloud(model: &str) -> bool {
    model.starts_with("cloud/")
}

/// One cloud model the engine lists now: its id, its label and its provider family.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub name: String,
    pub label: String,
    pub family: String,
}

/// The cloud models in the engine's `/api/tags` body.
pub fn listed(tags: &Value) -> Vec<Listed> {
    tags["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["details"]["format"] == "cloud")
        .filter_map(|m| {
            let name = m["name"].as_str().filter(|n| is_cloud(n))?;
            let family = m["details"]["family"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| crate::provider_icons::family_of(name).to_string());
            let label = m["details"]["label"]
                .as_str()
                .filter(|l| !l.trim().is_empty())
                .unwrap_or(name.rsplit('/').next().unwrap_or(name));
            Some(Listed {
                name: name.to_string(),
                label: label.to_string(),
                family,
            })
        })
        .collect()
}

/// The cloud model `model` when the engine on `port` lists it now (`GET /api/tags`); None when it
/// does not, or does not answer within a second.
pub fn engine_lists(port: u16, model: &str) -> Option<Listed> {
    use crate::resident_model::io::{urlopen, HttpRequest, Overrides};
    let request = HttpRequest {
        url: format!("http://127.0.0.1:{port}/api/tags"),
        method: Some("GET".into()),
        data: None,
        headers: vec![],
        timeout: Some(1.0),
        as_request: false,
        read_limit: None,
    };
    let tags: Value = serde_json::from_slice(&urlopen(&Overrides::none(), &request).ok()?).ok()?;
    listed(&tags).into_iter().find(|m| m.name == model)
}

/// Whether a file of the conversation may reach a cloud model: the person's own (uploads, pages they
/// named, imports) and what Arc wrote in this chat, as Open WebUI sends a chat's attachments; never a
/// project job's delivered files, which need the project's cloud consent (§5 rule 3).
pub fn shareable(source: earendel_chat::model::AttachmentSource) -> bool {
    use earendel_chat::model::AttachmentSource as S;
    match source {
        S::Upload | S::Url | S::Import | S::Arc => true,
        S::Job => false,
    }
}

/// What a cloud model reads back of a project job it started: never the job's own text (its notes,
/// commands and output are the project's), only that it ran and the person sees its delivery.
pub fn job_output() -> &'static str {
    "The project job ran on this Mac; its delivery is shown to the person."
}

/// What the Open WebUI path calls each tool the new chat offers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Rule {
    /// One of Arc's tool ids (`cloud_gate::arc_tools`), kept by `cloud_tool_ids`.
    ToolId(&'static str),
    /// One of Open WebUI's built-in categories, kept when it is in `CLOUD_BUILTINS`.
    Builtin(&'static str),
    /// Reads only this conversation's own attachments, whose text Open WebUI sends as messages.
    Attachments,
    /// Starts a project job, which runs on this Mac ([`job_note`]).
    LocalJob,
    /// Reads the person's skills: not a built-in category, so Open WebUI offers `view_skill` to a
    /// cloud model as to a local one.
    Skills,
}

fn rule(tool: &str) -> Option<Rule> {
    Some(match tool {
        "write_file" => Rule::ToolId(cloud_gate::FILE_TOOL_ID),
        // The host's two tool servers, as Open WebUI's path decides on their ids: Connectors kept,
        // Past sessions dropped (coordinator, 2026-12-06, 0.5 parity).
        n if super::tool_menu::is_connector_tool(n) => Rule::ToolId(crate::connectors::OPEN_WEBUI_TOOL_ID),
        crate::session_search::TOOL | crate::session_search::MEMORY_TOOL => Rule::ToolId(cloud_gate::SESSIONS_TOOL_ID),
        "search_web" | "fetch_url" => Rule::Builtin("web_search"),
        n if n == super::person::NAME || n == super::builtins::ASK_USER => Rule::Builtin("user_input"),
        "search_document" | "query_table" => Rule::Attachments,
        "start_project" => Rule::LocalJob,
        "view_skill" => Rule::Skills,
        super::time::NOW | super::time::CALCULATE => Rule::Builtin("time"),
        _ => return None,
    })
}

/// Whether a cloud model's turn may be offered `tool`.
pub fn keeps(tool: &str) -> bool {
    match rule(tool) {
        Some(Rule::ToolId(id)) => cloud_gate::cloud_tool_ids(&json!([id]))
            .as_array()
            .is_some_and(|kept| kept.iter().any(|k| k == id)),
        Some(Rule::Builtin(category)) => cloud_gate::CLOUD_BUILTINS.contains(&category),
        Some(Rule::Attachments | Rule::LocalJob | Rule::Skills) => true,
        None => false,
    }
}

/// The tools of `offered` a cloud model's turn keeps.
pub fn tools(offered: Vec<Value>) -> Vec<Value> {
    offered
        .into_iter()
        .filter(|t| t["function"]["name"].as_str().is_some_and(keeps))
        .collect()
}

/// The provider's name in the system sentence (`context_budget.py CLOUD_PROVIDERS_EN`).
fn provider(family: &str) -> &str {
    match family {
        "anthropic" => "Anthropic",
        "openai" => "OpenAI",
        "xai" => "xAI",
        "chatgpt" => "OpenAI (ChatGPT plan)",
        other => other,
    }
}

/// The local system head's first sentence, replaced for a cloud model.
pub const LOCAL_OPENING: &str =
    "You are Arc, the assistant of Earendel, running offline on this Mac.";

/// `system` with a first sentence that names the cloud model and its provider.
pub fn system(system: &str, model: &Listed) -> String {
    let rest = system.strip_prefix(LOCAL_OPENING).unwrap_or(system);
    let said = match provider(&model.family) {
        "" => format!("You are Arc, using {} in this chat.", model.label),
        p => format!("You are Arc, using {} by {p} in this chat.", model.label),
    };
    format!("{said} Your messages leave this Mac for the provider.{rest}")
}

/// Whether the cloud pass may go to the engine on `port`: only the app's own engine, and only with
/// its pass.
pub fn transport_ok(port: u16) -> bool {
    port == earendel_address::port() && earendel_address::cloud_pass().is_some()
}

/// The reason a cloud turn is refused when [`transport_ok`] is false.
pub fn transport_refused(model: &str) -> String {
    format!(
        "{} ({model})",
        earendel_i18n::pick(
            "Un modello cloud risponde solo attraverso il motore di Earendel",
            "A cloud model answers only through Earendel's engine"
        )
    )
}

/// Where a cloud turn's project job runs (cloud-models.md §5 rule 3, `cloud_projects`).
pub enum JobPlace {
    /// On this Mac with the local job model; `note` (may be empty) says why in the answer.
    Mac { note: String },
    /// On the cloud model, with the engine's hold for the job's whole life (released on drop).
    Cloud { model: String, note: String, hold: Option<crate::cloud_projects::CloudHold> },
    /// The person sent the job to the cloud and the cloud cannot take it now: no job at all, as the
    /// Open WebUI chat's admission refuses (no local stand-in for it).
    Refused { reason: String },
}

/// A new cloud project's folder, as the Open WebUI chat names it: `<owner>/progetto-<12 hex of the
/// answer's id>`, so the one-job permission's owner check holds and the Projects window lists it.
pub fn new_project_folder(projects: &Path, message_id: &str) -> (String, PathBuf) {
    let owner = crate::routines::service::owner_of(&crate::task_loop::identity::local_id());
    let name = format!("progetto-{}", &pycompat::text::sha256_hex(message_id.as_bytes())[..12]);
    (name.clone(), projects.join(owner).join(name))
}

/// Decides where the project job in `dir` runs when the chat's model is `model`, as the Open WebUI
/// chat does: a project the person already lets the cloud read (`.earendel/cloud.json`) goes to the
/// cloud with the engine's hold, no card (`cloud_projects::decide`); any other one asks a
/// `cloud_consent` card naming the model, its provider and the folder. Allowed: the one-job
/// permission is issued and consumed at once (`turn::issue`, `turn::admit`, every recheck kept).
/// Refused, expired or withdrawn: the job stays on this Mac and the answer says so. A folder the
/// permission cannot name (not in the person's Projects folder) stays on this Mac without a card.
/// `«always»` in the answer gives nothing more: lasting consent is given only in Projects.
pub fn job_place(sink: &earendel_chat::TurnSink, model: &Listed, dir: &Path, request: &str, has_inputs: bool, english: bool) -> JobPlace {
    use crate::cloud_projects::turn::{self, Scope};
    let turns = crate::arc_settings::ArcSettings::current().max_turns.max(1) as u64;
    if crate::cloud_projects::consent(dir).is_some() {
        let d = crate::cloud_projects::decide(dir, Some(&model.name), crate::heavy_model::MODEL, turns, &crate::cloud_projects::engine_hold);
        return if d.model == model.name {
            JobPlace::Cloud { model: d.model, note: d.note, hold: crate::cloud_projects::CloudHold::new(d.hold) }
        } else {
            JobPlace::Mac { note: d.note }
        };
    }
    let account = crate::routines::service::owner_of(&crate::task_loop::identity::local_id());
    let owned = dir.parent().and_then(Path::file_name).and_then(|n| n.to_str()) == Some(account.as_str());
    let scope = match turn::scope(dir) {
        Ok(_) if has_inputs => Scope::Existing,
        Ok(scope) => scope,
        Err(_) => return JobPlace::Mac { note: format!("\n\n_{}_", job_note(english)) },
    };
    if !owned {
        return JobPlace::Mac { note: format!("\n\n_{}_", job_note(english)) };
    }
    let short = model.name.strip_prefix("cloud/").and_then(|r| r.split_once('/')).map(|(_, m)| m).unwrap_or(&model.name);
    let shown = dir.to_string_lossy();
    let text = earendel_i18n::in_language(english, || match scope {
        Scope::New => earendel_i18n::trf!(
            "{} ({}) riceverà la richiesta e i file che produrrà per questo lavoro, nella cartella {}. Lo autorizzi, solo per questo lavoro? Se rispondi No, il lavoro gira su questo Mac e i suoi file non escono dal Mac.",
            short,
            provider(&model.family),
            shown
        ),
        _ => earendel_i18n::trf!(
            "Per questo lavoro, {} ({}) potrà ricevere la richiesta e i file del progetto {}. Lo autorizzi, solo per questo lavoro? Se rispondi No, il lavoro gira su questo Mac e i suoi file non escono dal Mac.",
            short,
            provider(&model.family),
            shown
        ),
    });
    let ask = earendel_chat::service::Ask { kind: Some(earendel_chat::model::ApprovalKind::CloudConsent), text: Some(text), ..Default::default() };
    let answer = earendel_job::bridge::block_on(sink.ask(ask)).ok().flatten();
    if answer.and_then(|a| a.allow) != Some(true) {
        return JobPlace::Mac { note: format!("\n\n_{}_", earendel_i18n::in_language(english, || earendel_i18n::tr("Senza la tua conferma questo lavoro gira sul Mac: i suoi file non escono dal Mac."))) };
    }
    let message = &sink.message_id;
    let decided = turn::issue(&account, message, dir, &model.name, scope, has_inputs, request)
        .and_then(|token| turn::admit(&account, message, dir, &model.name, Some(&token), has_inputs, request, turns, &crate::cloud_projects::engine_hold));
    match decided {
        Ok(d) => JobPlace::Cloud { model: d.model, note: d.note, hold: crate::cloud_projects::CloudHold::new(d.hold) },
        Err(reason) => JobPlace::Refused { reason },
    }
}

/// Whether a cloud project job carries inputs (the card's "existing project or attachments" wording),
/// as the Open WebUI chat's composer decides it (`loader.js` `current_inputs`, `turn::has_inputs` on the
/// body): the send's references, then every message of the branch as that body carries it, with its
/// `files` (the chats and files a question named, its attachments, an answer's files) and its text
/// (an `@path` a question wrote), and the request itself.
pub fn job_inputs(history: &[earendel_chat::model::Message], references: &[earendel_chat::model::Reference], request: &str) -> bool {
    use earendel_chat::model::{Part, Role};
    let messages: Vec<Value> = history
        .iter()
        .map(|m| {
            let files = m.attachments.len() + m.references.len() + m.parts.iter().filter(|p| matches!(p, Part::File { .. })).count();
            json!({
                "role": if m.role == Role::User { "user" } else { "assistant" },
                "content": super::context::words_of(m),
                "files": if files > 0 { json!(files) } else { Value::Null },
            })
        })
        .collect();
    !references.is_empty() || crate::cloud_projects::turn::has_inputs(&json!({"messages": messages, "user_message": {"content": request}}))
}

/// The line a cloud turn's answer gets when it starts a project job: the job runs on this Mac.
pub fn job_note(english: bool) -> String {
    earendel_i18n::in_language(english, || {
        earendel_i18n::tr(
            "Questo lavoro sul progetto gira sul Mac: i suoi file non escono dal Mac.",
        )
        .to_string()
    })
}

/// The engine opens every cloud call's stream with its notice: the answer keeps the first one and
/// drops the same notice at the start of the turn's later calls.
#[derive(Default)]
pub struct Notice {
    shown: Option<String>,
    /// The answer so far, when the turn continues one.
    prior: String,
}

impl Notice {
    /// For a turn that continues `answer_so_far`: a notice it already starts with is not shown again.
    pub fn continuing(answer_so_far: &str) -> Notice {
        Notice {
            shown: None,
            prior: answer_so_far.to_string(),
        }
    }

    /// Whether a call's whole text was only the notice already shown (the model said nothing).
    pub fn only_notice(&self, content: &str) -> bool {
        self.shown
            .as_deref()
            .is_some_and(|s| content.trim() == s.trim())
    }

    /// The first text of a cloud call: what of it the answer shows.
    pub fn opening<'a>(&mut self, text: &'a str) -> &'a str {
        match &self.shown {
            Some(shown) if shown == text => "",
            Some(_) => text,
            None => {
                self.shown = Some(text.to_string());
                if self.prior.starts_with(text) {
                    ""
                } else {
                    text
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.5's Open WebUI path (`cloud_gate::cloud_tool_ids`) kept every tool server from a cloud model
    /// but the sessions one: a cloud turn with Connectors chosen uses them (coordinator, 2026-12-06),
    /// with the same wait for the person on a write; the sessions search and `ricorda` stay on the Mac.
    #[test]
    fn a_cloud_model_has_the_connectors_and_never_the_past_sessions() {
        for name in [crate::connectors::SEARCH_TOOL, crate::connectors::USE_TOOL] {
            assert!(keeps(name), "{name} kept from a cloud model");
        }
        for name in [crate::session_search::TOOL, crate::session_search::MEMORY_TOOL] {
            assert!(!keeps(name), "{name} offered to a cloud model");
        }
    }

    /// Every tool the new chat can offer has a rule, and the rule is the Open WebUI path's: a tool
    /// added without one, or a change of `cloud_gate`'s lists, turns this red.
    #[test]
    fn each_tool_follows_the_open_webui_rule_it_stands_for() {
        use super::super::{person, tools, web};
        let mut all: Vec<Value> = vec![
            crate::chat_agent::start_project_tool(),
            tools::write_file_tool(),
            person::tool(),
        ];
        all.extend([tools::search_document_tool(), tools::query_table_tool()]);
        all.extend(web::tools(3));
        let names: Vec<&str> = all
            .iter()
            .filter_map(|t| t["function"]["name"].as_str())
            .collect();
        assert!(names.len() >= 7, "{names:?}");
        for name in &names {
            assert!(rule(name).is_some(), "{name}: no cloud rule");
        }
        // The rules, read from the Open WebUI path's own functions.
        let arc_ids = json!([cloud_gate::FILE_TOOL_ID, cloud_gate::SESSIONS_TOOL_ID]);
        assert_eq!(
            cloud_gate::cloud_tool_ids(&arc_ids),
            json!([cloud_gate::FILE_TOOL_ID]),
            "the sessions search never goes to the cloud"
        );
        assert!(keeps("write_file"));
        for (tool, category) in [
            ("search_web", "web_search"),
            ("fetch_url", "web_search"),
            (super::super::person::NAME, "user_input"),
            (super::super::time::NOW, "time"),
            (super::super::time::CALCULATE, "time"),
        ] {
            assert_eq!(
                keeps(tool),
                cloud_gate::CLOUD_BUILTINS.contains(&category),
                "{tool}"
            );
            assert!(keeps(tool));
        }
        // Today's cloud record keeps native function calling and builtin_tools (pin_chat_models
        // `model_body`), and Open WebUI offers view_skill whenever skills are listed (tools.py 734).
        assert!(keeps("view_skill"), "the person's skills reach a cloud model as today");
        assert!(
            !keeps("search_sessions") && !keeps("memory") && !keeps(""),
            "no rule, not offered"
        );
    }

    /// As the Open WebUI chat sends a job's body, every message of the branch and their `files` (the
    /// chats and files named before, the attachments) count, not only the last question's.
    #[test]
    fn a_jobs_inputs_are_the_whole_branchs_as_today() {
        use earendel_chat::model::{AttachmentRef, Message, MessageStatus, Part, Reference, Role};
        let m = |role: Role, text: &str| Message {
            id: "m".into(),
            conversation_id: "c".into(),
            parent_id: None,
            role,
            status: MessageStatus::Complete,
            created_at: 0,
            updated_at: 0,
            model: None,
            parts: vec![Part::Text { text: text.into() }],
            attachments: vec![],
            references: vec![],
            usage: None,
            error: None,
            client_message_id: None,
            feedback: None,
            reasoning: None,
            skills: vec![],
        };
        let plain = vec![m(Role::User, "Hi."), m(Role::Assistant, "Hello."), m(Role::User, "Build it.")];
        assert!(!job_inputs(&plain, &[], "Build it."), "nothing named, nothing attached");
        assert!(job_inputs(&plain, &[Reference::Conversation { conversation_id: "x".into() }], "Build it."), "this send's");
        let mut chat = plain.clone();
        chat[0].references = vec![Reference::Conversation { conversation_id: "x".into() }];
        assert!(job_inputs(&chat, &[], "Build it."), "a chat named by an earlier question");
        let mut file = plain.clone();
        file[0].attachments = vec![AttachmentRef { attachment_id: "a".into(), name: "a.txt".into(), media_type: "text/plain".into(), size: 1 }];
        assert!(job_inputs(&file, &[], "Build it."), "a file attached to an earlier question");
        let mut at = plain.clone();
        at[0].parts = vec![Part::Text { text: "Look at @src/main.rs".into() }];
        assert!(job_inputs(&at, &[], "Build it."), "a project file named with @ earlier");
        let mut made = plain.clone();
        made[1].parts.push(Part::File { attachment_id: "f".into() });
        assert!(job_inputs(&made, &[], "Build it."), "a file in an earlier answer");
    }

    #[test]
    fn only_the_engines_cloud_entries_are_listed() {
        let tags = json!({"models": [
            {"name": "qwen3.5:9b", "details": {"format": "gguf"}},
            {"name": "cloud/anthropic/claude-sonnet-5-5", "details": {"format": "cloud", "family": "anthropic", "label": "Claude Sonnet 5.5"}},
            {"name": "cloud/chatgpt/gpt-6", "details": {"format": "cloud", "family": "chatgpt"}},
            {"name": "local-but-says-cloud", "details": {"format": "cloud"}},
        ]});
        let got = listed(&tags);
        assert_eq!(
            got.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
            ["cloud/anthropic/claude-sonnet-5-5", "cloud/chatgpt/gpt-6"]
        );
        assert_eq!(
            (
                got[0].label.as_str(),
                got[1].label.as_str(),
                got[1].family.as_str()
            ),
            ("Claude Sonnet 5.5", "gpt-6", "chatgpt")
        );
        assert!(listed(&json!({})).is_empty());
    }

    #[test]
    fn the_first_sentence_names_the_model_and_its_provider() {
        let base = format!("{LOCAL_OPENING} Answer briefly.");
        let m = |family: &str| Listed {
            name: "cloud/x/y".into(),
            label: "Model Y".into(),
            family: family.into(),
        };
        assert_eq!(system(&base, &m("anthropic")), "You are Arc, using Model Y by Anthropic in this chat. Your messages leave this Mac for the provider. Answer briefly.");
        assert!(system(&base, &m("chatgpt"))
            .starts_with("You are Arc, using Model Y by OpenAI (ChatGPT plan) in this chat."));
        assert!(!system(&base, &m("custom")).contains("offline"));
    }

    #[test]
    fn the_notice_shows_once_and_other_openings_stay() {
        let mut n = Notice::default();
        assert_eq!(n.opening("_From the cloud._\n\n"), "_From the cloud._\n\n");
        assert_eq!(n.opening("_From the cloud._\n\n"), "");
        assert_eq!(
            n.opening("_Answered on the Mac._\n\n"),
            "_Answered on the Mac._\n\n"
        );
        assert!(
            n.only_notice("_From the cloud._\n\n") && !n.only_notice("_From the cloud._\n\nYes.")
        );
        let mut c = Notice::continuing("_From the cloud._\n\nIt is");
        assert_eq!(
            c.opening("_From the cloud._\n\n"),
            "",
            "a continued answer keeps its one notice"
        );
    }

    /// A project job's files need the project's consent; the person's own files and Arc's do not.
    #[test]
    fn only_a_jobs_files_stay_on_the_mac() {
        use earendel_chat::model::AttachmentSource as S;
        for (source, shared) in [
            (S::Upload, true),
            (S::Url, true),
            (S::Import, true),
            (S::Arc, true),
            (S::Job, false),
        ] {
            assert_eq!(shareable(source), shared, "{source:?}");
        }
    }
}
