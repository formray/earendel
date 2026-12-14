//! Arc's turn in Earendel's own chat: the chosen model answers, and when the person asks for
//! software it calls `start_project`, which runs the app's developer job (`job_runner::run`, the
//! same in-process job the editors' MCP server runs) in a project folder of the conversation. The
//! job's progress, journal notes, changed files and delivery go to the conversation as the chat
//! protocol says (§5); a send while it runs is a correction the job reads at its next step; Stop
//! stops the model and the job. The delivery is facts only: what ran and what it printed, never a
//! verdict (founder decision 2026-11-25).

use earendel_chat::model::{
    AttachmentRef, AttachmentSource, ChangeKind, DeliveredCommand, DeliveredRun, Delivery, DeliveryCheck, FileChange, JobProgress, JobStatus, JobStep, JobStepKind, Message, MessageStatus, Part, Role,
    ToolStatus,
};
use earendel_chat::{JobSink, Runner, TurnEnd, TurnFuture, TurnInput, TurnSink};
use earendel_job::job_runner as jr;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// The model rounds one turn may take (each a model answer, a project job or both).
const ROUNDS: usize = 6;
/// What the chat's model reads first. Short: local models are slow (AGENTS.md §6).
const SYSTEM: &str = "You are Arc, the assistant of Earendel, running offline on this Mac. Answer in the language the user writes in. \
When the user asks for software to be written, changed, fixed, built or tested, call start_project: it runs a project job that \
writes the code and runs it, and the person sees its progress and delivery. Call it without writing anything first: the job decides what it makes. When the user asks for a file (a document, a PDF, a \
spreadsheet, a text file), call write_file with its complete content. Otherwise answer directly and briefly.";
/// Files of a project compared for the live view of changes; past it no change is shown.
const MAX_FILES: usize = 4000;
/// A new text file's content is shown as its diff up to this size.
const ADDED_DIFF_BYTES: u64 = 16 * 1024;

pub struct ArcRunner {
    /// Where the chat's projects live (`<projects>/chat/<slug>-<id>`).
    pub projects: PathBuf,
    /// The engine's port for the chat's turns; `None`: the app's engine (OLLAMA_URL, else the
    /// address it recorded). Tests give a fake engine's.
    pub engine_port: Option<u16>,
    /// The web for `search_web` and `fetch_url` (§7): the host's, None when it is off; tests give
    /// one on loopback.
    pub web: Option<&'static earendel_web::Web>,
}

impl Runner for ArcRunner {
    fn run(&self, input: TurnInput, sink: TurnSink) -> TurnFuture {
        let projects = self.projects.clone();
        let port = self.engine_port.unwrap_or_else(port);
        let web = self.web;
        Box::pin(async move {
            match tokio::task::spawn_blocking(move || turn(&projects, port, web, input, &sink)).await {
                Ok(end) => end,
                Err(e) => TurnEnd::failed(format!("turn: {e}")),
            }
        })
    }
}

/// The text of a message as the model reads it again.
pub(super) fn text_of(m: &Message) -> String {
    text_without(m, &[])
}

/// The text of a message without the lines of the files the turn's template carries (1.42.0): b17's
/// chat names such a file only in its `<source>`.
pub(super) fn text_without(m: &Message, cited: &[&str]) -> String {
    let mut out: Vec<String> = m
        .parts
        .iter()
        .filter_map(|p| match p {
            Part::Text { text } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for a in m.attachments.iter().filter(|a| !cited.contains(&a.attachment_id.as_str())) {
        out.push(format!("[attached file: {} ({}, {} bytes)]", a.name, a.media_type, a.size));
    }
    if out.is_empty() && m.parts.iter().any(|p| matches!(p, Part::Job { .. })) {
        out.push("[ran a project job; its delivery is shown to the person]".into());
    }
    out.join("\n")
}

/// The model's `think` for this turn: the level the person chose for the send, else the
/// conversation's; off for «off»; for Automatico (none chosen, or `auto`) the default the page shows
/// (`default`: the person's own in Settings, else the model's `chat_default` in the engine's table),
/// else the host decides per message as the Open WebUI chat does (`chat_agent::automatic_level`): no
/// reasoning for a greeting or a short plain question, reasoning when the message asks for it. `asked`
/// is the person's message, `reads` whether the chat carries files or a delivered job its answer reads.
/// What the answer records of its reasoning (1.52.0): the level named (none: Automatic) and what
/// [`think_for`] applied.
fn reasoning_used(reasoning: Option<&str>, think: &Value) -> earendel_chat::model::ReasoningUsed {
    let chosen = reasoning.filter(|r| !r.is_empty() && *r != crate::chat_agent::AUTO_THINKING).map(str::to_string);
    let used = match think {
        Value::Bool(false) => "off".to_string(),
        Value::String(level) => level.clone(),
        _ => "on".to_string(),
    };
    earendel_chat::model::ReasoningUsed { chosen, used }
}

/// The chat's level (the send's, else the conversation's) in a job's words (arc_settings `job_level`,
/// developer_tools `chosen_thinking`): off is «spento», on «acceso», a model's effort `effort:…`;
/// Automatico (none, `auto`) is no choice. 0.5's jobs ran at the level the person chose in the chat.
pub fn job_level_of(reasoning: Option<&str>) -> Option<String> {
    use earendel_core::thinking::{OFF, ON};
    match reasoning.map(str::trim).filter(|r| !r.is_empty() && *r != crate::chat_agent::AUTO_THINKING)? {
        "off" | "none" | "false" | OFF => Some(OFF.to_string()),
        "on" | "true" | ON => Some(ON.to_string()),
        effort if effort.starts_with("effort:") => Some(effort.to_string()),
        effort => Some(format!("effort:{effort}")),
    }
}

fn think_for(reasoning: Option<&str>, default: Option<&str>, asked: &str, reads: bool) -> Value {
    fn chosen(r: Option<&str>) -> Option<&str> {
        r.filter(|l| !l.is_empty() && *l != crate::chat_agent::AUTO_THINKING)
    }
    match chosen(reasoning).or(chosen(default)) {
        Some("off" | "none" | "false" | "spento") => json!(false),
        Some(level) => json!(level),
        // Open WebUI's «spento» turns thinking off; any other level leaves the model reasoning.
        None => json!(crate::chat_agent::automatic_level(asked, reads) != "spento"),
    }
}

/// What Automatico holds for `model`, as the composer shows it («Uses your default: Low», «Uses High in
/// chat»): the person's default in Settings, else the model's `chat_default` in the engine's table
/// (`GET /earendel/reasoning`, earendel_core::thinking; Qwen4: «high»), else none (decided per message).
/// 0.5's page sent this level itself (loader.js `fallback`); the new page sends none (6a's live loop,
/// 2026-12-06: Qwen4 answered a sum without thinking under «Auto · High»). A cloud model has no row.
fn automatic_default(settings: &earendel_chat::model::Settings, port: u16, model: &str, cloud: bool) -> Option<String> {
    let own = settings.reasoning_default.as_deref().filter(|l| !l.is_empty() && *l != crate::chat_agent::AUTO_THINKING);
    if let Some(level) = own {
        return Some(level.to_string());
    }
    if cloud {
        return None;
    }
    // The engine this turn talks to (`port`), never the one the environment names: a test must not read
    // the app's engine running on the Mac.
    use crate::resident_model::io::{urlopen, HttpRequest, Overrides};
    let request = HttpRequest {
        url: format!("http://127.0.0.1:{port}/earendel/reasoning"),
        method: Some("GET".into()),
        data: None,
        headers: vec![],
        timeout: Some(3.0),
        as_request: false,
        read_limit: None,
    };
    let table: Value = serde_json::from_slice(&urlopen(&Overrides::none(), &request).ok()?).ok()?;
    table["models"][model]["chat_default"].as_str().filter(|l| !l.is_empty() && *l != crate::chat_agent::AUTO_THINKING).map(str::to_string)
}

/// How long a round thought, on the live line's clock: from the turn's start for the first round (routing,
/// the model's load and its reading of the prompt included), from its send for a later one, so the folded
/// «Thought for…» says the number «Thinking · N s» showed: that line counts from `turn.started` (Giuseppe,
/// rc.4: «Thinking · 5 s» then «Thought for less than a second», timed from the first reasoning token).
struct ThinkClock {
    sent: Instant,
    thought: bool,
    closed: bool,
}

impl ThinkClock {
    fn new(sent: Instant) -> Self {
        Self { sent, thought: false, closed: false }
    }
    fn think(&mut self) {
        self.thought = true;
    }
    /// The round's thinking time, once, when it thought at all.
    fn close(&mut self) -> Option<i64> {
        if !self.thought || self.closed {
            return None;
        }
        self.closed = true;
        Some(self.sent.elapsed().as_millis() as i64)
    }
}

/// The model's live text and thinking into the answer.
struct Live<'a> {
    sink: &'a TurnSink,
    clock: ThinkClock,
    /// A cloud turn's notice (the engine opens each call with it): shown once per answer.
    notice: Option<&'a mut super::cloud::Notice>,
    /// Whether this call's first text came.
    opened: bool,
}

impl earendel_core::ollama_stream::Sink for Live<'_> {
    fn live(&mut self, kind: &'static str, text: &str) {
        if kind == "thinking" {
            self.clock.think();
            let _ = self.sink.thinking(text);
        } else {
            self.close_thinking();
            let text = match self.notice.as_deref_mut() {
                Some(notice) if !self.opened && !text.is_empty() => {
                    self.opened = true;
                    notice.opening(text)
                }
                _ => text,
            };
            if !text.is_empty() {
                let _ = self.sink.text(text);
            }
        }
    }
    fn progress(&mut self, _o: usize, _t: usize) -> Result<(), earendel_core::ollama_stream::Fail> {
        Ok(())
    }
}

impl Live<'_> {
    fn close_thinking(&mut self) {
        if let Some(ms) = self.clock.close() {
            let _ = self.sink.thinking_done(ms);
        }
    }
}

fn port() -> u16 {
    jr::Endpoint::parse(&crate::chat_agent::ollama_url()).map(|e| e.port).unwrap_or_else(|_| earendel_address::port())
}

fn turn(projects: &Path, port: u16, web: Option<&'static earendel_web::Web>, input: TurnInput, sink: &TurnSink) -> TurnEnd {
    // The live line's clock starts with the turn: the first round's thinking counts from here (ThinkClock).
    let mut think_from = Some(Instant::now());
    // The person always comes first: a skill still being drafted yields to this turn (M1.24).
    crate::developer_runtime::learn::native::yield_learning();
    crate::lessons::yield_writer();
    if let Some(said) = input.history.iter().rev().find(|m| m.role == Role::User) {
        person_spoke(&input.conversation.id, &text_of(said));
    }
    // The send's model, else the conversation's chosen one (§3), else Auto's: the engine's working
    // level ([`super::auto_model`]).
    let picked = [input.options.model.as_ref(), input.conversation.model.as_ref()].into_iter().flatten().any(|m| !m.is_empty());
    let model = [input.options.model.as_ref(), input.conversation.model.as_ref()]
        .into_iter()
        .flatten()
        .find(|m| !m.is_empty())
        .cloned()
        .unwrap_or_else(super::auto_model);
    // One of the person's Workspace models (Open WebUI, 1.37.0) runs on its base with its prompt and
    // parameters; one that cannot be read fails the turn, never runs bare as its base.
    let chosen = model.clone();
    let workspace = if crate::chat_agent::CHAT_MODELS.contains(&model.as_str()) || super::cloud::is_cloud(&model) {
        None
    } else {
        let serves = |base: &str| crate::chat_agent::CHAT_MODELS.contains(&base) || (super::cloud::is_cloud(base) && super::cloud::engine_lists(port, base).is_some());
        match super::workspace_model::resolve(sink, &model, &serves) {
            Ok(w) => w,
            Err(why) => return TurnEnd::failed(why),
        }
    };
    let model = workspace.as_ref().map(|w| w.base.clone()).unwrap_or(model);
    // A cloud model keeps the Open WebUI path's rules (`super::cloud`): only through the app's own
    // engine, checked before anything is read or sent, and only while the engine lists it.
    let mut cloud = None;
    if super::cloud::is_cloud(&model) {
        if !super::cloud::transport_ok(port) {
            return TurnEnd::failed(super::cloud::transport_refused(&model));
        }
        cloud = super::cloud::engine_lists(port, &model);
    }
    // A name no chat model has (an Open WebUI import's old model, a cloud model the engine does not
    // list now) answers with the default, and the answer names it, as the app's `chat_model()` does (6a).
    let model = if cloud.is_some() || crate::chat_agent::CHAT_MODELS.contains(&model.as_str()) { model } else { super::auto_model() };
    // A level still downloading answers with its stand-in, by the stand-in's name ([`super::chat_stand_in`]).
    let downloads = if cloud.is_some() { None } else { super::get_json("/earendel/downloads", 1.0) };
    if let Some(text) = super::chat_waiting(&downloads, &model) {
        let _ = sink.set_model(&model);
        let _ = sink.text(&text);
        return TurnEnd::complete();
    }
    // Arc Heavy chosen on a Mac whose memory it does not fit: the engine skipped it, it never arrives,
    // and the answer says so and what to pick, as 0.5's chat did (`skipped_heavy_text`).
    if cloud.is_none() && model == crate::heavy_model::MODEL {
        if let Some(text) = downloads.as_ref().and_then(crate::heavy_model::skipped_heavy_text) {
            let _ = sink.set_model(&model);
            let _ = sink.text(&text);
            return TurnEnd::complete();
        }
    }
    // «Mandami lo zip», «dammi index.html»: the project's file or its sources as a ZIP, read from the
    // folder and never a new job (the Open WebUI chat's `hand_over_payload`, 0.5).
    if cloud.is_none() && hand_over(projects, &input, sink) {
        return TurnEnd::complete();
    }
    let stand_in = super::chat_stand_in(&downloads, &model);
    let (model, stand_in_line) = match stand_in {
        Some((name, line)) => (name, Some(line)),
        None => (model, None),
    };
    let _ = sink.set_model(if workspace.is_some() { &chosen } else { &model });
    if let Some(line) = &stand_in_line {
        let _ = sink.text(line);
    }
    // A project runs on the model the person chose, as the answer does (founder, 2026-12-08: a chat on
    // Gemma 4 E4B ran its project on Qwen4, «che cambiamo a fare allora il modello»); on Auto, on Arc
    // Heavy as before, by its stand-in while Heavy is still downloading.
    let job_model = super::job_model(picked, &model, &downloads, stand_in_line.is_some());
    // The send's level, else the conversation's (§3), as for the model; none is Automatico.
    let reasoning = [input.options.reasoning.as_deref(), input.conversation.reasoning.as_deref()].into_iter().flatten().find(|r| !r.is_empty());
    let reads = input.history.iter().any(|m| !m.attachments.is_empty() || m.parts.iter().any(|p| matches!(p, Part::Job { .. })));
    let asked_text = input.history.iter().rev().find(|m| m.role == Role::User).map(super::context::words_of).unwrap_or_default();
    let default = if reasoning.is_some_and(|r| r != crate::chat_agent::AUTO_THINKING) { None } else { automatic_default(&input.settings, port, &model, cloud.is_some()) };
    let think = think_for(reasoning, default.as_deref(), &asked_text, reads);
    let _ = sink.set_reasoning(reasoning_used(reasoning, &think));
    let mut wrote = false;
    super::tools::wait_for_index(sink, &input.history);
    let mut files = super::tools::files(sink, &input.history);
    if cloud.is_some() {
        files.retain(|f| super::cloud::shareable(f.attachment.source));
    }
    let asked_now = input.history.iter().rev().find(|m| m.role == Role::User).map(super::context::words_of).unwrap_or_default();
    // Only a routine's message asks who the person is (their folder of projects holds the routine).
    let account = || projects.join(crate::routines::service::owner_of(&crate::task_loop::identity::local_id()));
    let (routine_note, offer_project) = routine_context(&asked_now, account, cloud.is_some());
    // The composer's tools menu (`tools.ids`, 1.53.0; None: its defaults, `tool_menu::entries`).
    let chosen = |id: &str| super::tool_menu::chosen(input.options.tool_ids.as_deref(), id);
    let mut offered = vec![super::person::tool()];
    // A routine's run on its project writes there through the job, never as a chat attachment.
    let routine_job = offer_project && crate::routines::service::is_routine_text(asked_now.trim_end());
    if chosen(super::tool_menu::WRITE_FILE) && !routine_job {
        offered.insert(0, super::tools::write_file_tool());
    }
    if offer_project {
        offered.insert(0, crate::chat_agent::start_project_tool());
    }
    let mut asked = 0;
    // Open WebUI's «time» tools, as today's chat offers them on every turn.
    offered.extend(super::time::tools());
    offered.extend(super::tools::offered(&files));
    // Memoria on: the chat's `ricorda` tool, as the Open WebUI chat's session server offers it
    // (a cloud model never has it: `cloud::tools` keeps only its own).
    let memory_on = memory_on(&input.conversation);
    // A temporary chat reads the profile and writes nothing to it, not even a proposal (1.39.0).
    let memory_writes = memory_on && !input.conversation.temporary;
    // «Sessioni passate» holds the search and `ricorda`, as 0.5's server did; Memoria off for the
    // chat makes both unavailable there (session_search::mcp `memory_available`).
    if memory_on && chosen(super::tool_menu::SESSIONS) {
        offered.push(super::tool_menu::sessions_tool());
        if memory_writes {
            offered.push(remember_tool());
        }
    }
    if chosen(super::tool_menu::CONNECTORS) {
        offered.extend(super::tool_menu::connector_tools());
    }
    // Today's search_web gives Open WebUI's result count at most (and by default).
    let web_results = match sink.open_webui() {
        Some(w) => super::web::limit(w.setting(super::web::RESULT_COUNT)),
        None => super::web::RESULTS,
    };
    if super::web::on(&input) {
        offered.extend(super::web::tools(web_results));
    }
    // The person's skills (Open WebUI's Workspace), as today's chat adds them to every turn.
    let skills = match super::skills::read(sink, &input.history) {
        Ok(s) => s,
        Err(why) => return TurnEnd::failed(why),
    };
    if let Some(tool) = skills.as_ref().and_then(|s| s.effect.tool.clone()) {
        offered.push(tool);
    }
    // A Workspace model's built-ins, as Open WebUI offers them for it (`super::builtins`); its
    // `ask_user` is the question card in place of Arc's own. Before the cloud gate, which decides.
    let builtins = match &workspace {
        Some(w) if w.builtins => super::builtins::offer(sink, &w.id, &w.base, &input.conversation.id, &input.message_id),
        _ => super::builtins::Offer::default(),
    };
    if builtins.ask_user {
        offered.retain(|t| t["function"]["name"] != super::person::NAME);
    }
    offered.extend(builtins.tools.iter().cloned());
    if cloud.is_some() {
        offered = super::cloud::tools(offered);
    }
    let offers = |name: &str| offered.iter().any(|t| t["function"]["name"] == name);
    let system = cloud.as_ref().map(|m| super::cloud::system(SYSTEM, m)).unwrap_or_else(|| SYSTEM.to_string());
    let mut notice = cloud.as_ref().map(|_| super::cloud::Notice::continuing(&answer_so_far(&input.answer_so_far).unwrap_or_default()));
    let photos = super::vision::photos(sink, &input, port, &model);
    let photo = match &photos {
        super::vision::Photos::Read(reading) => Some(reading.clone()),
        _ => None,
    };
    if sink.stopped() {
        return TurnEnd { status: MessageStatus::Stopped, error: None, usage: None };
    }
    let references = references_note(projects, &input, cloud.is_some());
    let project_said = project_note(projects, &input, cloud.is_some());
    // Before the head: what this message keeps is in this answer's Memoria.
    let (remembered, proposed) = if memory_writes {
        remember_said(sink, &input.conversation.id, &asked_now)
    } else if memory_on && crate::personal_memory::asks_to_remember(&asked_now) {
        (Some(crate::personal_memory::temporary_note()), false)
    } else {
        (None, false)
    };
    let profile = if memory_on { memoria(cloud.is_some()) } else { String::new() };
    // With the files and the other chats the branch carries, what the answer's `[n]` names (1.38.0, 1.42.0).
    let extra = super::context::Extra {
        photo: photo.as_deref(),
        straight: photos == super::vision::Photos::Straight,
        references: &references,
        profile: &profile,
        skills: skills.as_ref(),
        model_prompt: workspace.as_ref().and_then(|w| w.prompt.as_deref()),
        // «#» knowledge (1.48.0): searched in Open WebUI with this model's route; never for a cloud model.
        knowledge: cloud.is_none().then(|| (model.as_str(), workspace.as_ref().map(|w| w.id.as_str()))),
    };
    let (mut messages, table, sources) = match super::context::prompt(sink, &input, &files, &system, &offered, &model, &extra) {
        Ok(m) => m,
        Err(too_long) => return TurnEnd::failed(too_long),
    };
    // This turn's own photo (the person's last message), not an earlier one sent again with the history: the table
    // note stays on in later turns (founder, 2026-12-11: «in un turno con la foto»).
    let sees_photo = messages.iter().rev().find(|m| m["role"] == "user").is_some_and(|m| m.get("images").is_some());
    // Before any text (after the host's own steps); a continued answer keeps the one it has.
    if !sources.is_empty() && !input.answer_so_far.iter().any(|p| matches!(p, Part::Sources { .. })) {
        let _ = sink.part(Part::Sources { sources });
    }
    // Last, as b17 appends it after the skills: the knowledge attached to a Workspace model, for its
    // knowledge tools, and only when the turn has them (b17 never sends one without the other): not
    // without the bridge, nor to a cloud base, which keeps none of them.
    let attached = workspace.as_ref().and_then(|w| w.knowledge.clone()).filter(|_| super::builtins::ATTACHED_KNOWLEDGE.iter().any(|n| offers(n)));
    for note in [routine_note, project_said, remembered, attached].into_iter().flatten() {
        let mut body = json!({"messages": messages});
        crate::personal_memory::add_system_note(&mut body, &note);
        messages = body["messages"].as_array().cloned().unwrap_or_default();
    }
    // Continue Response: the answer so far is the last message, and the model writes on from it.
    let continued = answer_so_far(&input.answer_so_far);
    if let Some(so_far) = &continued {
        messages.push(json!({"role": "assistant", "content": so_far}));
    }
    // The model parameters (Controls): the chat's own over the person's defaults, name by name.
    let params = earendel_chat::controls::merged_params(&input.settings.params, &input.conversation.params);
    // A Workspace model's own fill only what the chat leaves unset (b17 `apply_model_params_to_body`).
    let params = match &workspace {
        Some(w) => earendel_chat::controls::merged_params(&w.params, &params),
        None => params,
    };
    for _ in 0..ROUNDS {
        // The first round thinks from the turn's start, as «Thinking · N s» counts; a later one from its send.
        let round_from = think_from.take();
        if sink.stopped() {
            break;
        }
        let turn = earendel_job::ollama::ChatTurn {
            model: model.clone(),
            messages: Value::Array(messages.clone()),
            tools: Value::Array(offered.clone()),
            timeout: None,
            port,
            format_schema: None,
            think: think.clone(),
            // The person's «max_tokens» (Settings or the chat's Controls), else none: the engine bounds
            // the answer at the model's maximum (founder, 2026-11-29; bug 060 A5, 2026-12-09).
            num_predict: params.num_predict.map_or(Value::Null, |n| json!(n)),
            num_ctx: Value::Null,
            model_sampling: true,
            think_budget: None,
            actor_num_ctx: json!(earendel_job::developer_tools::actor_num_ctx()),
            keep_alive: json!(earendel_job::ollama::KEEP_ALIVE),
            stream_limit: earendel_job::developer_tools::STREAM_LIMIT_BYTES,
            max_plan_bytes: earendel_job::developer_tools::TURN_STREAM_BYTES,
            silence_s: None,
            // The chat's parameters (Controls) over the model's own, and the mark that this turn is the person's
            // own message: the engine keeps the level it runs on as the one they chose (founder, 2026-12-11). The
            // turn carries the job mark too (`ChatTurn` sends it), as a job's turns do; the engine forwards only the
            // sampling keys of `options` to the model.
            options: {
                let mut o = params.sampling();
                o.insert(earendel_job::ollama::PERSON_MARK.into(), json!(true));
                o
            },
            // The chat's turn speaks Ollama's `/api/chat`, as before the direct wire (0.5.0).
            wire: earendel_job::ollama::Wire::Ollama,
        };
        // The answer's text before this call: a round that starts a job ends with it (see below).
        let said_before = text_parts(sink);
        let mut live = Live { sink, clock: ThinkClock::new(round_from.unwrap_or_else(Instant::now)), notice: notice.as_mut(), opened: false };
        let stop = sink.stop_receiver();
        let reply = earendel_job::bridge::block_on(async {
            let cancel = async {
                let mut stop = stop;
                while !*stop.borrow() {
                    if stop.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                }
            };
            earendel_job::ollama::chat_turn(&turn, &mut live, cancel).await
        });
        live.close_thinking();
        let (reply, metrics) = match reply {
            Ok(r) => r,
            Err(_) if sink.stopped() => break,
            Err(earendel_job::ollama::Raised(e)) => return TurnEnd::failed(failure_text(&e)),
        };
        usage(sink, &metrics);
        let content = reply["content"].as_str().unwrap_or_default().to_string();
        wrote |= !content.trim().is_empty() && !notice.as_ref().is_some_and(|n| n.only_notice(&content));
        let calls = reply["tool_calls"].as_array().cloned().unwrap_or_default();
        if calls.is_empty() {
            break;
        }
        messages.push(json!({"role": "assistant", "content": content, "tool_calls": calls}));
        // A round that starts a job: its text is not the answer, the job decides what it makes and
        // reports it (Giuseppe's rc.1 request: the model, thinking off, promised «Orbital Dash» in
        // mixed languages and the job made another game). The host says what 0.5's chat said before a
        // job, in the app's language, after what earlier rounds said.
        if calls.iter().any(|c| c["function"]["name"] == "start_project") {
            let line = earendel_i18n::tr("Preparo il progetto locale.");
            let text = if said_before.trim().is_empty() { line.to_string() } else { format!("{}\n\n{line}", said_before.trim_end()) };
            let _ = sink.replace_text(&text);
        }
        let mut leftovers = Vec::new();
        for (n, call) in calls.iter().enumerate() {
            let name = call["function"]["name"].as_str().unwrap_or_default();
            let args = match &call["function"]["arguments"] {
                Value::String(s) => serde_json::from_str(s).unwrap_or(Value::Null),
                v => v.clone(),
            };
            let output = if name == "start_project" {
                wrote = true;
                let (output, rest) = project(projects, &input, sink, &args, cloud.as_ref(), &job_model);
                leftovers.extend(rest);
                // The job's own text is the project's: a cloud model reads only that it ran.
                if cloud.is_some() {
                    super::cloud::job_output().to_string()
                } else {
                    output
                }
            } else {
                let call_id = call["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("call-{n}"));
                let part = sink.tool_start(&call_id, name, args.clone()).ok();
                let (ok, output) = match name {
                    "search_document" => {
                        let v = super::tools::search_document(&files, &args);
                        (v.get("error").is_none(), v.to_string())
                    }
                    "write_file" if offers(name) => super::tools::write_file(sink, &input.conversation.id, &input.message_id, &args),
                    "view_skill" if skills.as_ref().is_some_and(|s| s.effect.tool.is_some()) => super::skills::view(sink, &args),
                    n if super::time::is_tool(n) => {
                        let now_us = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() as i64);
                        let (zone, _) = super::context::person_zone(now_us / 1_000_000);
                        let offset_at = |t: i64| earendel_job::developer_tools::zone_offset(&zone, t).unwrap_or(0);
                        super::time::call(n, &args, now_us, Some(&zone), &offset_at)
                    }
                    n if super::web::is_tool(n) && super::web::on(&input) => super::web::call(web, n, &args, web_results),
                    super::person::NAME => super::person::call(sink, &args, &mut asked),
                    super::builtins::ASK_USER if offers(name) => super::builtins::ask_user(sink, &args),
                    super::builtins::SEARCH_CHATS if offers(name) => super::builtins::search_chats(sink, &input.conversation.id, &args),
                    super::builtins::VIEW_CHAT if offers(name) => super::builtins::view_chat(sink, &args),
                    n if builtins.bridged.contains(n) && offers(n) => match &workspace {
                        Some(w) => super::builtins::run_bridged(sink, &w.id, &w.base, &input.conversation.id, &input.message_id, n, &args),
                        None => (false, format!("unknown tool {name}")),
                    },
                    crate::session_search::MEMORY_TOOL if offers(name) => remember_call(sink, &input.conversation.id, &args),
                    crate::session_search::TOOL if offers(name) => super::tool_menu::sessions_call(&args, &input.conversation.id),
                    n if super::tool_menu::is_connector_tool(n) && offers(n) => super::tool_menu::connector_call(n, &args, &input.conversation.id),
                    "query_table" => {
                        let a = super::tools::query_table(sink, &files, &args);
                        (a.json.get("error").is_none(), a.json.to_string())
                    }
                    _ => (false, format!("unknown tool {name}")),
                };
                if let Some(index) = part {
                    let _ = sink.tool_finish(index, ok, Some(output.clone()));
                }
                output
            };
            messages.push(json!({"role": "tool", "content": output}));
        }
        if sink.stopped() {
            break;
        }
        let ran_job = calls.iter().any(|c| c["function"]["name"] == "start_project");
        if ran_job && leftovers.is_empty() {
            // The delivery card is the answer: no second model call to retell it.
            return TurnEnd::complete();
        }
        for words in leftovers {
            messages.push(json!({"role": "user", "content": words}));
        }
    }
    if sink.stopped() {
        return TurnEnd { status: MessageStatus::Stopped, error: None, usage: None };
    }
    // The answer's last step, as the Open WebUI chat's outlet: what it adds is text of the answer.
    wrote |= last_step(sink, &input, &asked_now, &table, proposed, sees_photo);
    // An answer continued keeps its text even when the model had nothing to add.
    if wrote || continued.is_some() {
        TurnEnd::complete()
    } else {
        TurnEnd { status: MessageStatus::Empty, error: None, usage: None }
    }
}

/// What a failed answer stores as its error (`Kind: code`): the engine not answering (no
/// connection, or its 503 while it starts or loads a model) is `local_model_unreachable`, as a
/// developer job reads the same failures (`developer_job`, `developer_runtime::model_not_ready`);
/// every other failure as it was raised.
fn failure_text(e: &Value) -> String {
    let status = e["metrics"]["upstream_status"].as_i64();
    if e["kind"] == "OSError" || (e["args"][0] == "local_model_failed" && status == Some(503)) {
        return "ValueError: local_model_unreachable".into();
    }
    raised_text(e)
}

fn raised_text(e: &Value) -> String {
    let kind = e["kind"].as_str().unwrap_or("error");
    let args: Vec<String> = e["args"].as_array().map(|a| a.iter().map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).collect()).unwrap_or_default();
    format!("{kind}: {}", args.join(" "))
}

fn usage(sink: &TurnSink, metrics: &serde_json::Map<String, Value>) {
    let int = |k: &str| metrics.get(k).and_then(Value::as_f64).map(|v| v as i64);
    let u = earendel_chat::model::Usage {
        prompt_tokens: int("prompt_eval_count"),
        completion_tokens: int("eval_count"),
        duration_ms: int("elapsed_ms"),
        tokens_per_second: None,
    };
    if u.prompt_tokens.is_some() || u.completion_tokens.is_some() || u.duration_ms.is_some() {
        let _ = sink.set_usage(u);
    }
}

/// The text an answer being continued already shows (`POST /messages/{id}/continue`), its pieces in
/// order; None for a new answer or one with no text.
pub(super) fn answer_so_far(parts: &[Part]) -> Option<String> {
    let texts: Vec<&str> = parts.iter().filter_map(|p| match p {
        Part::Text { text } if !text.trim().is_empty() => Some(text.as_str()),
        _ => None,
    }).collect();
    (!texts.is_empty()).then(|| texts.join("\n\n"))
}

/// A routine's message in this chat ([`crate::routines::service::is_routine_text`]), read as the
/// Open WebUI path reads it: the monitor's change as a note for the system message, and whether
/// `start_project` is offered. `account` gives the owner's folder of projects; `cloud`: the turn's model is a
/// cloud one, which reads the check's command and lines only with the project's cloud consent.
pub(super) fn routine_context(text: &str, account: impl FnOnce() -> PathBuf, cloud: bool) -> (Option<String>, bool) {
    use crate::routines::service::{is_routine_text, monitor_note, routine_request};
    let text = text.trim_end();
    if !is_routine_text(text) {
        return (None, true);
    }
    // A question stays in the chat (final17 rewrote main.py); a request to run something may run
    // on the routine's project (final27: the tests never ran). A malformed project offers no job.
    // A request that works on the project runs there as a job (Giuseppe, 2026-12-08: rc.11's routine
    // put date.txt in the chat as an attachment, not in the project).
    let offer = routine_request(text).is_some_and(|(request, _)| crate::chat_agent::routine_works_in_project(request));
    (monitor_note(&account(), text, cloud), offer)
}

/// The folder a conversation names (`Conversation.project`): an id as the composer's project menu
/// sends it (`projects/choices`), a project of the person's own folder (`owner`) by its id
/// (`progetto-<hex>`, imported or made by Arc) or a chat's project (`chat/<name>`), or a routine's
/// `<owner>/<id>`. Only an existing folder inside `projects`, never outside it nor a whole folder of
/// projects.
pub fn named_folder(projects: &Path, owner: &str, named: Option<&str>) -> Option<(String, PathBuf)> {
    let named = named.filter(|n| !n.is_empty() && !n.starts_with('/') && n.split('/').all(|c| !c.is_empty() && c != "." && c != ".."))?;
    let relative = if named.contains('/') { PathBuf::from(named) } else { Path::new(owner).join(named) };
    let root = projects.canonicalize().ok()?;
    let dir = root.join(relative).canonicalize().ok().filter(|d| d.is_dir() && d.starts_with(&root) && *d != root)?;
    let name = dir.file_name()?.to_string_lossy().into_owned();
    Some((name, dir))
}

/// The note on the project files the person picked with `@` for this turn ("" without any), as the
/// Open WebUI chat writes it (`at_references::chat_note`): the send's `references: [{path}]`, then the
/// `@path` tokens of the message's text, each once, read from the conversation's project (the one it
/// names, a stored fact since option A). A cloud model gets a file's text only with the
/// project's cloud consent (`at_references::for_cloud_chat`).
fn references_note(projects: &Path, input: &TurnInput, cloud: bool) -> String {
    let text = input.history.iter().rev().find(|m| m.role == Role::User).map(super::context::words_of).unwrap_or_default();
    let mut paths: Vec<String> = Vec::new();
    let picked = input.options.references.iter().filter_map(|r| match r {
        earendel_chat::model::Reference::Path { path } => Some(path.clone()),
        earendel_chat::model::Reference::Conversation { .. } | earendel_chat::model::Reference::OpenWebUi { .. } => None,
    });
    for path in picked.chain(crate::at_references::tokens(&text)) {
        if !path.is_empty() && !paths.contains(&path) {
            paths.push(path);
        }
    }
    if paths.is_empty() {
        return String::new();
    }
    let root = reference_root(projects, input.conversation.project.as_deref());
    let found = crate::at_references::resolve_paths(root.as_deref(), paths);
    let shown = if cloud { crate::at_references::for_cloud_chat(root.as_deref(), found) } else { found };
    crate::at_references::chat_note(&shown)
}

/// Files of the conversation's project named to the chat's model at most.
const PROJECT_NOTE_FILES: usize = 60;

/// What the chat's model is told about the conversation's project (C6: with a project chosen in the
/// composer, «which files are in this project?» got «I have no access to the files»): its name and
/// its files as the `@` picker lists them, at most [`PROJECT_NOTE_FILES`], as 0.5's chat was told
/// the files of the program it delivered (`chat_commands::delivered_note`). The project is the one
/// the conversation names ([`reference_root`]); None without one. A cloud
/// model gets the name only, without the project's cloud consent, as `@` reads.
fn project_note(projects: &Path, input: &TurnInput, cloud: bool) -> Option<String> {
    let root = reference_root(projects, input.conversation.project.as_deref())?;
    let name = root.file_name()?.to_string_lossy().into_owned();
    if cloud && crate::cloud_projects::consent(&root).is_none() {
        return Some(format!("This conversation works in the project «{name}»."));
    }
    let (files, cut) = crate::at_references::list_files(&root).ok()?;
    let more = files.len().saturating_sub(PROJECT_NOTE_FILES);
    let mut listed = files.iter().take(PROJECT_NOTE_FILES).cloned().collect::<Vec<_>>().join(", ");
    if more > 0 || cut {
        listed.push_str(&format!(", and {} more", if cut { format!("at least {more}") } else { more.to_string() }));
    }
    if files.is_empty() {
        listed = "none yet".into();
    }
    Some(format!(
        "This conversation works in the project «{name}». Its files: {listed}."
    ))
}

/// Whether the profile folder holds a profile: asking who the person is may write `person.json`, and
/// a test must never reach the real support folder, so the reads ask only then.
fn profile_folder() -> bool {
    std::fs::read_dir(crate::personal_memory::dir())
        .map(|mut d| d.any(|e| e.is_ok_and(|e| e.path().extension().is_some_and(|x| x == "json"))))
        .unwrap_or(false)
}

/// Memoria is on for this conversation: its own switch (`personal_memory`), then the Open WebUI chat's
/// marker (`personal_memory::chat_enabled`, on the conversation's id or the imported chat's old one).
fn memory_on(conversation: &earendel_chat::model::Conversation) -> bool {
    if !conversation.personal_memory {
        return false;
    }
    if !profile_folder() {
        return true;
    }
    let path = crate::personal_memory::path_for_user(&crate::task_loop::identity::local_id());
    let old_id = conversation.imported_from.as_ref().map(|i| i.id.as_str());
    [Some(conversation.id.as_str()), old_id].into_iter().flatten().all(|id| crate::personal_memory::chat_enabled(&path, id))
}

/// The local person's Memoria as the Open WebUI chat gives it (`context_budget.py` `person_line`): the
/// confirmed entries, a cloud model only with the person's cloud switch. "" without a profile, and in
/// a conversation with Memoria off ([`memory_on`], checked by the caller).
fn memoria(cloud: bool) -> String {
    // The Open WebUI chat's cap on the profile's text (`context_budget.py` PERSON_MAX_CHARS).
    const PERSON_CHARS: usize = 2000;
    if !profile_folder() {
        return String::new();
    }
    let path = crate::personal_memory::path_for_user(&crate::task_loop::identity::local_id());
    match crate::personal_memory::load(&path) {
        Ok(memory) if crate::personal_memory::for_model(&memory, !cloud) => {
            let text = if earendel_i18n::english() { crate::personal_memory::chat_text_en(&memory) } else { crate::personal_memory::chat_text(&memory) };
            text.chars().take(PERSON_CHARS).collect()
        }
        _ => String::new(),
    }
}

fn now_s() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// What the person's message asks to remember, as `completion.rs` does before the Open WebUI chat
/// answers: «salva in memoria che …» kept as a confirmed entry (this answer reads it), «ricorda che …»
/// only proposed, with a `memory` card. The note for the model when it was only proposed or refused.
/// What the person's message asks to remember: the note for the model, and whether it was only
/// proposed (the answer then ends as a proposal's does, [`last_step`]).
fn remember_said(sink: &TurnSink, conversation: &str, said: &str) -> (Option<String>, bool) {
    use crate::personal_memory as pm;
    if pm::explicit_statement(said).or_else(|| pm::proposed_statement(said)).is_none() {
        return (None, false);
    }
    let path = pm::path_for_user(&crate::task_loop::identity::local_id());
    match pm::keep_explicit(&path, said, now_s(), Some(conversation)) {
        Ok(Some(entry)) if !entry.confirmed => {
            super::onboarding::propose(sink, &entry);
            (Some(pm::proposed_note(&entry.text)), true)
        }
        Ok(_) => (None, false),
        Err(error) => {
            eprintln!("[earendel-host] memoria: {error}");
            (pm::refused_note(&error), false)
        }
    }
}

/// The answer's last step (context_budget.py outlet, 1435-1500), on the answer's whole text: a message
/// that only proposed a memory loses the model's claims that it was kept and ends with the pending
/// line; then `earendel_chat_tools::outlet`: the sentence of each connector the question names that the
/// chat cannot use, the table guard over the conversation's `query_table` calls, the weekday note, and
/// a value the calculator verified. The tool calls stay. Returns whether the answer has text.
/// `sees_photo`: the model got a photo itself (rule b): the figures the answer took from it are not ones the host
/// can tell apart, so the table note names none of the answer's.
fn last_step(sink: &TurnSink, input: &TurnInput, question: &str, table: &earendel_chat_tools::outlet::TableTurn, proposed: bool, sees_photo: bool) -> bool {
    use earendel_chat_tools::outlet::{outlet, Outlet, Query};
    let Ok(parts) = sink.parts() else { return false };
    let text_of = |parts: &[Part]| parts.iter().filter_map(|p| if let Part::Text { text } = p { Some(text.as_str()) } else { None }).collect::<String>();
    let mut answer = text_of(&parts);
    if proposed {
        answer = crate::personal_memory::pending_answer(&answer);
    }
    // The conversation's queries, oldest first, this answer's last: a tool's output is its JSON.
    let calls = |parts: &[Part]| {
        parts
            .iter()
            .filter_map(|p| match p {
                Part::ToolCall { name, arguments, output, .. } if name == "query_table" => {
                    Some((arguments["sql"].as_str().map(str::to_string), output.as_deref().and_then(|o| serde_json::from_str(o).ok()).unwrap_or(Value::Null)))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let before: Vec<_> = input.history.iter().filter(|m| m.role == Role::Assistant).flat_map(|m| calls(&m.parts)).collect();
    let now = calls(&parts);
    let queries: Vec<Query> = before
        .iter()
        .map(|(sql, answer)| Query { sql: sql.as_deref(), answer, this_turn: false })
        .chain(now.iter().map(|(sql, answer)| Query { sql: sql.as_deref(), answer, this_turn: true }))
        .collect();
    // What the host publishes for the chat about the connectors it cannot use (`connectors.rs`).
    let connectors = std::fs::read_to_string(crate::connectors::chat_state_path(&crate::connectors::support_dir()))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    // The filter's `choose(question)`: no files, not routed, its own (empty) route memo.
    let decision = earendel_core::reasoning::choose(question, false, false, &earendel_core::developer_intent::Routes::new());
    let calculated = (decision.kind == "calculation" && !decision.shown.is_empty()).then_some(decision.shown.as_str());
    // A figure the photos' readings gave (this answer's and the conversation's) is not one the table
    // should have given (gate A8, 0.6.0-rc.5: the receipt's order number was flagged).
    let mut table = table.clone();
    let earlier = input.history.iter().filter(|m| m.role == Role::Assistant).flat_map(|m| super::vision::readings(&m.parts));
    table.figures.extend(earlier.chain(super::vision::readings(&parts)).map(str::to_string));
    if sees_photo {
        table.figures.push(answer.clone());
    }
    let text = outlet(&Outlet { answer: &answer, question, table: &table, queries: &queries, today: super::context::today(), connectors: &connectors, calculated });
    if text != text_of(&parts) {
        let _ = sink.replace_text(&text);
    }
    !text.trim().is_empty()
}

/// The chat's `ricorda` tool (`session_search`'s, for the Open WebUI chat) in the engine's form.
fn remember_tool() -> Value {
    let schema = crate::session_search::memory_tool_schema();
    json!({"type": "function", "function": {"name": schema["name"], "description": schema["description"], "parameters": schema["inputSchema"]}})
}

/// `ricorda`: a proposal in the person's profile (`personal_memory::tool_answer`), and its card.
fn remember_call(sink: &TurnSink, conversation: &str, args: &Value) -> (bool, String) {
    use crate::personal_memory as pm;
    let path = pm::path_for_user(&crate::task_loop::identity::local_id());
    let before: Vec<String> = pm::load(&path).map(|m| m.entries.iter().map(|e| e.id.clone()).collect()).unwrap_or_default();
    let (text, error) = pm::tool_answer(&path, args, now_s(), Some(conversation));
    if let Ok(memory) = pm::load(&path) {
        for entry in memory.pending().filter(|e| !before.contains(&e.id)) {
            super::onboarding::propose(sink, entry);
        }
    }
    (!error, text)
}

/// The folder `@` reads: the project the conversation names; None without one. A chat's project is
/// a stored fact (Giuseppe 2026-12-10, option A): a chat the person moved to «Chat» reads no job's.
/// The person's own folder is asked only for a name without `/` (a chat's project needs none).
fn reference_root(projects: &Path, named: Option<&str>) -> Option<PathBuf> {
    let named = named.filter(|n| !n.trim().is_empty())?;
    let owner = if named.contains('/') { String::new() } else { crate::routines::service::owner_of(&crate::task_loop::identity::local_id()) };
    named_folder(projects, &owner, Some(named)).map(|(_, dir)| dir)
}

/// The answer's text parts as they stand (what earlier rounds of the turn said).
fn text_parts(sink: &TurnSink) -> String {
    sink.parts().unwrap_or_default().iter().filter_map(|p| if let Part::Text { text } = p { Some(text.as_str()) } else { None }).collect()
}

/// The folder of this conversation's project: the one the conversation names (the composer's
/// project, 6a, or the one its earlier job made), else a new one (none named, or one that is gone).
fn project_folder(projects: &Path, task: &str, named: Option<&str>) -> (String, PathBuf) {
    let owner = crate::routines::service::owner_of(&crate::task_loop::identity::local_id());
    choose_folder(projects, &owner, task, named)
}

/// The worktree lane this conversation worked in when its folder is gone (removed in the sidebar or
/// by hand): the lane's folder name, from the project the chat names, else its last job's folder.
/// No job starts then: a new project would split the chat's work from its project, and the project's
/// main folder may be the person's own checkout (a repository added in place), where Earendel never
/// works. A project or lane still there, or a chat that never had a lane, names none.
fn gone_lane(projects: &Path, owner: &str, last: Option<&(String, String)>, named: Option<&str>) -> Option<String> {
    let lane = |p: &Path| p.parent().and_then(Path::file_name).is_some_and(|n| n == ".worktrees");
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    if let Some(named) = named.filter(|n| !n.is_empty()) {
        if named_folder(projects, owner, Some(named)).is_some() {
            return None;
        }
        if lane(Path::new(named)) {
            return name(Path::new(named));
        }
    }
    let dir = Path::new(&last?.1);
    if lane(dir) && !dir.is_dir() {
        name(dir)
    } else {
        None
    }
}

/// The project the chat names, else a new folder: never its last job's (a chat's project is a stored
/// fact, Giuseppe 2026-12-10, option A; the folder a job makes is stored on the chat, `project`).
fn choose_folder(projects: &Path, owner: &str, task: &str, named: Option<&str>) -> (String, PathBuf) {
    if let Some(found) = named_folder(projects, owner, named) {
        return found;
    }
    // A new folder is named as the project is (its short name, founder 2026-12-10), with the unique suffix.
    let name = crate::mcp::slug(&crate::developer_sessions::chat_projects::short_name(task).unwrap_or_else(|| task.to_string()));
    let id = &earendel_chat::store::new_id()[..6];
    (name.clone(), projects.join("chat").join(format!("{name}-{id}")))
}

/// Runs the developer job for `args` and reports it; the tool output for the model and the words
/// sent after the job stopped reading them.
fn project(projects: &Path, input: &TurnInput, sink: &TurnSink, args: &Value, cloud: Option<&super::cloud::Listed>, job_model: &(String, Option<String>)) -> (String, Vec<String>) {
    let task = args["task"].as_str().unwrap_or("program").to_string();
    let request = input.history.iter().rev().find(|m| m.role == Role::User).map(text_of).unwrap_or_else(|| task.clone());
    // Earendel's own words about the job's start (where it runs, a refusal) follow the app's language,
    // whatever the request's (founder, 2026-12-05: «se l'interfaccia è inglese tutto in inglese e se in
    // italiano tutto in italiano»); the model still answers in the request's. What is written later
    // (the delivery) reads the language again then.
    let english = earendel_i18n::english();
    // A chat whose worktree lane was removed says so instead of starting in a new project (live, 2026-12-10).
    let owner = crate::routines::service::owner_of(&crate::task_loop::identity::local_id());
    let last = sink.last_job().ok().flatten().map(|j| (j.project, j.project_dir));
    if let Some(lane) = gone_lane(projects, &owner, last.as_ref(), input.conversation.project.as_deref()) {
        let said = earendel_i18n::in_language(english, || {
            earendel_i18n::trf!("Il lavoro non è partito: il worktree «{}» di questa chat è stato rimosso. Apri una nuova chat nel progetto o in un altro worktree.", lane)
        });
        let _ = sink.text(&format!("\n\n_{said}_"));
        return (format!("The job did not start: this chat's worktree «{lane}» was removed. Tell the person to open a new chat in the project or in another worktree."), Vec::new());
    }
    // A new folder is named from the person's request, as the job's brief is made of it (its goal),
    // never from the model's `task`, which may name what the job does not make (rc.1, «Orbital Dash»).
    let (mut name, mut dir) = project_folder(projects, &request, input.conversation.project.as_deref());
    // A cloud model's job: where it runs is decided before the folder is made (a new folder is part
    // of what the permission names), as the Open WebUI chat's admission does.
    let mut cloud_job: Option<(String, Option<crate::cloud_projects::CloudHold>)> = None;
    if let Some(listed) = cloud {
        if !dir.exists() {
            (name, dir) = super::cloud::new_project_folder(projects, &input.message_id);
        }
        let inputs = super::cloud::job_inputs(&input.history, &input.options.references, &request);
        match super::cloud::job_place(sink, listed, &dir, &request, inputs, english) {
            super::cloud::JobPlace::Mac { note } => {
                if !note.is_empty() {
                    let _ = sink.text(&note);
                }
            }
            super::cloud::JobPlace::Cloud { model, note, hold } => {
                let _ = sink.text(&note);
                cloud_job = Some((model, hold));
            }
            super::cloud::JobPlace::Refused { reason } => {
                let said = earendel_i18n::in_language(english, || earendel_i18n::trf!("Il lavoro non è partito: {}", reason));
                let _ = sink.text(&format!("\n\n_{said}_"));
                return (format!("The job did not start: {reason}"), Vec::new());
            }
        }
        if sink.stopped() {
            return ("The person stopped the turn before the job started.".into(), Vec::new());
        }
    }
    let made = !dir.exists();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return (format!("project folder: {e}"), Vec::new());
    }
    // A folder this job made gets a short, defined name from the person's words for the sidebar, told
    // apart from the other projects' (never over a name); the request is kept for the sidebar's tip.
    if made {
        // The project is the chat's from now on: the sidebar files it there and the next job works
        // there, until the person moves the chat (Giuseppe 2026-12-10, option A).
        if let Some(id) = earendel_chat::store::project_id_of_dir(&dir.to_string_lossy()) {
            if let Err(e) = sink.set_project(&id) {
                eprintln!("[earendel-host] chat: the chat's project: {}", e.message);
            }
        }
        let words = input.history.iter().rev().find(|m| m.role == Role::User).map(super::context::words_of).unwrap_or_default();
        let shown = dir.parent().and_then(|parent| crate::developer_sessions::chat_projects::new_name(parent, &words));
        if let Some(shown) = shown {
            crate::developer_sessions::chat_projects::write_name(&dir, &shown, &words);
        }
    }
    // As the Open WebUI chat's jobs: none starts while a restore, a data change or a recipe edit
    // writes a project; once it runs, those answer `project_busy` (`chat_v1::jobs_running`).
    let Some(admitted) = wait_admission(super::admission(), || sink.stopped()) else {
        return ("The person stopped the turn before the job started.".into(), Vec::new());
    };
    let started = sink.start_job(&name, &dir.to_string_lossy());
    drop(admitted);
    let (job, mut rx) = match started {
        Ok(j) => j,
        Err(e) => return (format!("job: {}", e.message), Vec::new()),
    };
    let job = Arc::new(job);
    let runtime = args["runtime"].as_str().filter(|r| *r != "unknown").unwrap_or("").to_string();
    let task_json = json!({"language": runtime, "graphical": args["graphical"].as_bool().unwrap_or(false),
                           "desktop": args["save_to_desktop"].as_bool().unwrap_or(false)});
    let endpoint = match jr::Endpoint::parse(&crate::chat_agent::ollama_url()) {
        Ok(e) => e,
        Err(e) => {
            let _ = job.finish(JobStatus::Failed, None, Some(e.clone()));
            return (e, Vec::new());
        }
    };
    let loop_name = crate::mcp::JobRunner::loop_name().map(str::to_string).unwrap_or_else(|_| "tool".into());
    // The hold lives as long as this function: released however the job ends.
    let (model, _hold) = match cloud_job {
        Some((model, hold)) => (model, hold),
        None => {
            if let Some(line) = &job_model.1 {
                let _ = sink.text(line);
            }
            (job_model.0.clone(), None)
        }
    };
    // The answer names the model the job runs on: the status bar and the answer's footer read it (6a,
    // trunk build 9b9198f22: a job on Qwen4 under a chat on Auto said «Arc Light» and «Loading Light»).
    let _ = sink.set_model(&model);
    let delegate = crate::developer_settings::current_path().map(|p| crate::developer_settings::delegate_at(&p)).unwrap_or(true);
    // The separate brief, as the app's own jobs choose it (runtime_env `configure_job`): off unless
    // Settings › Capacità or `EARENDEL_BRIEF` turns it on (B14: every chat job ran it, 9 minutes on rc.16).
    let brief = crate::developer_settings::current_path()
        .map(|p| crate::developer_settings::brief_for_job(std::env::var("EARENDEL_BRIEF").ok().as_deref(), &p))
        .unwrap_or(false);
    let (delegate, parallel, max_turns) = job_settings(&crate::arc_settings::ArcSettings::current(), delegate, crate::task_loop::runtime_env::engine_slots(&model).0);
    let board = begin_board(&dir, &input.conversation.id, &job.job_id, &model, &request);
    let stop = earendel_sandbox::exec::Event::default();
    let inbox: jr::Inbox = Arc::new(Mutex::new(Vec::new()));
    let asked = request.clone();
    let asked_task = task_json.clone();
    // What the Open WebUI chat's jobs read beside the request (runtime_env `job_future`): web search,
    // the connectors, and the context line with the person's Memoria and what earlier jobs taught.
    // The send's level, else the conversation's (§3), as the answer's own turn reads it.
    let chat_level = [input.options.reasoning.as_deref(), input.conversation.reasoning.as_deref()].into_iter().flatten().find(|r| !r.is_empty());
    let extras = jr::Extras {
        web: crate::web_search::shared(),
        connectors: crate::connectors::for_jobs(),
        today: Some(crate::task_loop::runtime_env::job_context_line(&dir, &input.conversation.id, !memory_on(&input.conversation), !super::cloud::is_cloud(&model), &request, &runtime)),
        // As the Open WebUI chat's jobs (runtime_env): the level the person chose in the chat, else
        // theirs for this model in Settings, else the model's job default in the engine's table
        // (Inkling 2 Mini: medium).
        think_level: crate::arc_settings::ArcSettings::current().job_level(job_level_of(chat_level).as_deref(), &model, crate::task_loop::runtime_env::engine_job_default(&model).as_deref()),
        // The Capacità switches, as the app's own jobs (C8); no settings folder: the job's defaults.
        switches: crate::developer_settings::current_path().ok().map(|p| crate::developer_settings::job_switches(&p)),
    };
    let ran_on = model.clone();
    let spec = jr::Spec {
        request,
        task: task_json,
        model,
        loop_name,
        project: dir.clone(),
        python: crate::task_loop::state::host_python(),
        scripts_dir: crate::task_loop::app::scripts_dir(),
        endpoint,
        review_model: None,
        brief,
        shell: true,
        delegate,
        parallel,
        board_log: None,
        board: Some(board.clone()),
        migrate: None,
        max_turns,
        trace: None,
        stop: Some(stop.clone()),
        chat: Some(super::gate::key(&input.conversation.id, &input.message_id, &job.job_id)),
        inbox: Some(inbox.clone()),
        // A chat's job opens its own journal (`chat`); the bench's is not asked for.
        journal: false,
        // The person's terminal level, as the Open WebUI chat's jobs run at (Settings › Protected or Ask).
        level: Some(job_level(&crate::arc_settings::ArcSettings::current(), std::env::var("EARENDEL_TERMINAL").ok().as_deref())),
        extras,
    };
    let before = snapshot(&dir);
    let started_at = std::time::SystemTime::now();
    let writer = Lines { buffer: Vec::new(), job: job.clone(), seq: 0, reasoning: Reasoning::default() };
    let worker = std::thread::spawn(move || {
        let out = jr::Out::to(Box::new(writer));
        earendel_job::bridge::block_on(jr::run(&spec, &out))
    });
    let mut seen = before.clone();
    let mut compared = Instant::now();
    while !worker.is_finished() {
        std::thread::sleep(Duration::from_millis(250));
        if job.stopped() {
            stop.set();
        }
        while let Ok(words) = rx.try_recv() {
            inbox.lock().unwrap_or_else(|e| e.into_inner()).push(words);
        }
        if compared.elapsed() >= Duration::from_secs(2) {
            compared = Instant::now();
            seen = changes(&dir, &before, &seen, &job);
        }
    }
    let outcome = worker.join();
    changes(&dir, &before, &seen, &job);
    // The whole change's lines, as Review or undo counts them: the card's «+X −Y» (0.5's answer line).
    let _ = job.line_counts(&line_counts(&dir, &super::gate::key(&input.conversation.id, &input.message_id, &job.job_id)));
    // Words the job never took: the runner answers them in this turn.
    let mut leftovers: Vec<String> = std::mem::take(&mut *inbox.lock().unwrap_or_else(|e| e.into_inner()));
    let (status, delivery, error, output) = match outcome {
        Ok(jr::Outcome::Result { result, learning, .. }) if result["ok"] == json!(true) => {
            learn_skill(&job.job_id, &result, &learning, &asked, &runtime, &ran_on);
            // The app's language now, not the job's start: the person may have changed it meanwhile
            // (rc.4, job e7e91c21: English notes in an Italian app).
            // The files asked for that the job made go to the chat as themselves (C7, as 0.5).
            let made = made_files(&dir, started_at, &asked, &result);
            let file_asked = !made.is_empty() && result["run_only"] != json!(true) && crate::developer_runtime::answer::file_asked(&asked);
            let facts: Vec<String> = made.iter().map(|m| m.fact.clone()).collect();
            let (handed, archive) = handed_over(&dir, &result, &asked_task, &asked, made, file_asked);
            let mut delivery = delivery(sink, &dir, &result, earendel_i18n::english(), &handed, archive.as_ref());
            for shot in app_screenshots(&dir, &result) {
                if let Ok(a) = sink.file(&shot.name, shot.media, &shot.data, AttachmentSource::Job, None) {
                    delivery.files.push(AttachmentRef { attachment_id: a.id.clone(), name: a.name.clone(), media_type: a.media_type.clone(), size: a.size });
                }
            }
            if let Some((head, how, run)) = headline_and_run(&dir, &result, &asked_task, &asked, crate::task_loop::project_server::terminal_open()) {
                delivery.headline = Some(file_headline(&result, &facts).filter(|_| file_asked).unwrap_or(head));
                // The job's own «How to use it» note first; else what the person types in their Terminal.
                delivery.how_to_run = delivery.how_to_run.take().or(how);
                delivery.run = run;
            }
            delivery.open_url = open_url(&dir, &result, &asked, crate::task_loop::project_server::terminal_open());
            let output = format!("The job delivered. {}", delivery.summary);
            (JobStatus::Delivered, Some(delivery), None, output)
        }
        Ok(jr::Outcome::Result { result, .. }) => {
            let reason = [result["stage"].as_str(), result["reason"].as_str()].into_iter().flatten().collect::<Vec<_>>().join(": ");
            let reason = if reason.is_empty() { "the job ended without a delivery".to_string() } else { reason };
            let reason = stopped_sentence(result["reason"].as_str().unwrap_or_default(), &result).unwrap_or(reason);
            (JobStatus::Failed, None, Some(reason.clone()), format!("The job did not deliver: {reason}"))
        }
        Ok(jr::Outcome::Harness(message)) => {
            let shown = refusal_sentence(&message, &asked_task, &asked);
            (JobStatus::Failed, None, Some(shown.clone()), format!("The job could not start: {shown}"))
        }
        Ok(jr::Outcome::Exception { kind, message, .. }) => {
            // The job's time ran out before it wrote anything: said, not «TimeoutError: developer_deadline».
            let limit = (kind == "TimeoutError").then(|| stopped_sentence(&message, &json!({}))).flatten();
            let text = limit.unwrap_or_else(|| format!("{kind}: {message}"));
            (JobStatus::Failed, None, Some(text.clone()), format!("The job failed: {text}"))
        }
        Err(_) => (JobStatus::Failed, None, Some("the job's thread panicked".into()), "The job failed.".into()),
    };
    let ended = job.finish(status, delivery, error.clone()).map(|j| j.status).unwrap_or(status);
    end_board(&board, ended, error.as_deref());
    record_lesson(&dir, &input.conversation.id, &job.job_id, &asked, &runtime, ended, error.as_deref(), started_at);
    while let Ok(words) = rx.try_recv() {
        leftovers.push(words);
    }
    (output, leftovers)
}

/// Answers a request for the conversation's delivered file or project ZIP with the attachment; false
/// when the message asks for something else or the conversation has no project.
fn hand_over(projects: &Path, input: &TurnInput, sink: &TurnSink) -> bool {
    let Some(said) = input.history.iter().rev().find(|m| m.role == Role::User).map(text_of) else { return false };
    let Some(root) = reference_root(projects, input.conversation.project.as_deref()) else { return false };
    let names = crate::chat_commands::delivered_sources(&root);
    let Some((file, english, zip)) = crate::chat_agent::asks_for_the_delivered_file(&said, &names) else { return false };
    let english = english.unwrap_or_else(earendel_i18n::english);
    let file = if zip { None } else { file };
    let payload = earendel_i18n::in_language(english, || crate::task_loop::completion::hand_over_payload(&root, file.as_deref(), false));
    let missing = || earendel_i18n::in_language(english, || earendel_i18n::trf!("Non riesco ad allegare il file: è nella cartella del progetto, `{}`.", root.display()));
    let Some((name, media, data, count, _)) = payload else {
        let _ = sink.text(&missing());
        return true;
    };
    // The sentence first, the attachment after it: the chat draws an answer's parts in order, and the
    // sentence says «below» (walk 2026-12-08, C2: the file came first and the text pointed under it).
    let text = earendel_i18n::in_language(english, || {
        if earendel_i18n::is_project_archive(&name) {
            format!("{}.", crate::task_loop::completion::archive_sentence(&name, count))
        } else {
            format!("{}.", earendel_i18n::trf!("Ecco `{}`, il file del progetto: scaricalo dall'allegato qui sotto", name))
        }
    });
    let _ = sink.text(&text);
    if sink.file(&name, media, &data, AttachmentSource::Job, None).is_err() {
        let _ = sink.replace_text(&missing());
    }
    true
}

/// The job's record for «Cosa ho imparato» (lessons.rs), as the Open WebUI chat's jobs leave it
/// (runtime_env `record_lesson_job`): the outcome stays pending until the person's next message in
/// this chat ([`person_spoke`]). Never fails the job.
fn record_lesson(dir: &Path, chat: &str, job_id: &str, request: &str, runtime: &str, status: JobStatus, error: Option<&str>, started: std::time::SystemTime) {
    let reason = match status {
        JobStatus::Delivered => String::new(),
        JobStatus::Stopped => "cancelled".into(),
        // The job's own reason, which lessons.rs reads (`needs_clarification` is not an outcome to learn from).
        _ => error.map(|e| if e.contains("needs_clarification") { "needs_clarification" } else { e }).unwrap_or("error").to_string(),
    };
    let finished = crate::lessons::Finished {
        job_id: job_id.to_string(),
        chat_id: chat.to_string(),
        request: request.to_string(),
        runtime: runtime.to_string(),
        ok: status == JobStatus::Delivered,
        reason,
        journal: job_journal(dir, started),
        ended_at: crate::lessons::now_s(),
    };
    crate::lessons::record_finished(&crate::task_loop::app::scripts_dir(), dir, finished, Box::new(idle), super::admission());
}

/// The journal this job wrote (`.earendel/journal/<id>.jsonl`, earendel_job::journal): the newest
/// written since it started.
fn job_journal(dir: &Path, started: std::time::SystemTime) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir.join(earendel_job::journal::DIR)).ok()?;
    entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(at, _)| *at >= started)
        .max_by_key(|(at, _)| *at)
        .map(|(_, p)| p)
}

/// A delivered job's skill reads, kept until the person's next message decides them, then the idle
/// drain that drafts a skill (developer_runtime `learn_after_job`, as the Open WebUI chat's jobs do).
/// Kept under the chat's job id (`job_id`), the id [`record_lesson`] gives lessons.rs, so the person's
/// next message finds it (with the journal's id it never did: 2026-12-10).
fn learn_skill(job_id: &str, result: &Value, learning: &jr::Learning, request: &str, runtime: &str, model: &str) {
    use crate::developer_runtime::learn::native;
    // Every chat job is a tool-loop job: no brief is the default since 0.5.0 (the separate brief is
    // off), and the digest takes none. Stopping on a null brief here learned nothing (2026-12-10).
    if result["reason"] == json!("needs_clarification") {
        return;
    }
    let scripts = crate::task_loop::app::scripts_dir();
    let history = result.get("history").cloned().unwrap_or_else(|| json!([]));
    let args = vec![json!(job_id), result.clone(), history, json!(request), json!(runtime), json!(model)];
    if native::after_job(&scripts, &args, &learning.brief).is_err() {
        return;
    }
    start_skill_drain(scripts);
}

/// The idle drain that drafts the skills of the jobs the person let stand: it waits until nothing of
/// the person's runs and yields to anything they start.
fn start_skill_drain(scripts: PathBuf) {
    use crate::developer_runtime::learn::native;
    use earendel_core::developer_skill_learning::{IDLE_POLL_S, IDLE_WAIT_S};
    let setup = native::Setup { scripts, port: port(), idle: Box::new(idle), lease: super::admission(), wait_s: IDLE_WAIT_S, poll_s: IDLE_POLL_S };
    let _ = native::start_drain(setup);
}

/// Nothing of the person's runs: what a lesson's writer waits for (as `Host::idle`).
fn idle() -> bool {
    super::admission().is_none_or(|a| a.try_lock().is_ok()) && !super::working()
}

/// What the person says after a delivery is that job's outcome (lessons.rs), recorded before the turn
/// it starts, as the Open WebUI chat's `handle_completion` does.
fn person_spoke(conversation: &str, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let scripts = crate::task_loop::app::scripts_dir();
    let spoke = crate::lessons::person_spoke(&scripts, conversation, text, Box::new(idle), super::admission());
    // A job the person let stand is drafted once this turn and anything else of theirs ended (the
    // drain waits for idle), not only after the next job.
    if spoke.skills_queued > 0 {
        start_skill_drain(scripts);
    }
}

/// Waits until the host admits a job (`gate`: the host's admission, None without a host) and gives
/// back its guard, held while the job starts; None when the person stopped the turn meanwhile.
pub fn wait_admission(gate: Option<Arc<tokio::sync::Mutex<()>>>, stopped: impl Fn() -> bool) -> Option<Option<tokio::sync::OwnedMutexGuard<()>>> {
    let Some(gate) = gate else { return Some(None) };
    loop {
        if let Ok(guard) = gate.clone().try_lock_owned() {
            return Some(Some(guard));
        }
        if stopped() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// What a chat's job takes from the person's settings, as the app's own jobs do (runtime_env
/// `construct_job`, `configure_job`): helpers unless `delegate` is off (the Capacità page), builder
/// parts at once up to the engine's `slots` and «Sotto-agenti in parallelo», the turns of «Limiti di
/// Arc». (delegate, parallel, max_turns).
fn job_settings(arc: &crate::arc_settings::ArcSettings, delegate: bool, slots: usize) -> (bool, usize, i64) {
    (delegate, slots.min(arc.max_helpers.max(1)).max(1), arc.max_turns)
}

/// The terminal level a chat's job runs at: the person's in Settings, unless the bench names one
/// (`project_server::terminal_level`, what «Apri» follows too).
fn job_level(arc: &crate::arc_settings::ArcSettings, bench: Option<&str>) -> String {
    crate::task_loop::project_server::terminal_level_in(bench, arc)
}

/// The job's row on the Agents board (`GET /earendel/agents`, 6d's G5), listed from its start and
/// named by its conversation; the job's steps and helpers land on it (`job_runner::Spec::board`).
fn begin_board(dir: &Path, conversation: &str, job_id: &str, model: &str, request: &str) -> Arc<earendel_job::agent_board::Board> {
    let board = Arc::new(earendel_job::agent_board::Board::default());
    board.begin(Some(dir), Some(conversation), Some(job_id), model, request);
    earendel_job::agent_board::remember(&board);
    board
}

/// The row ends with the job: delivered, stopped by the person, or failed with its reason.
fn end_board(board: &earendel_job::agent_board::Board, status: JobStatus, error: Option<&str>) {
    use earendel_job::agent_board::Status;
    let t = earendel_i18n::pick;
    match status {
        JobStatus::Delivered => board.end(Status::Done, t("Consegnato", "Delivered")),
        JobStatus::Stopped | JobStatus::Stopping => board.end(Status::Stopped, t("Fermato dalla persona", "Stopped by you")),
        JobStatus::Failed | JobStatus::Running => board.end(Status::Failed, error.unwrap_or("")),
    }
}

/// A page job's «Open» (6a's N7.5, as the app's `answer::page_link`): the delivered page (the one
/// `check_web` last passed, else the top `index.html` or first top page) as the Artifacts route that
/// serves it live, `POST /earendel/artifacts/{id}/live`; none when no page was delivered or the
/// request asked for a file, which is then the result.
fn open_url(dir: &Path, result: &Value, request: &str, open: bool) -> Option<String> {
    use crate::developer_runtime::answer;
    if answer::file_asked(request) {
        return None;
    }
    let rows = result["history"].as_array().map(Vec::as_slice).unwrap_or_default();
    let page = answer::page_to_open(Some(dir), rows, &this_jobs_files(result), open)?;
    Some(format!("/earendel/artifacts/{}/live", crate::task_loop::artifacts::chat_artifact_id(dir, &page)))
}

/// The delivery's first sentence as 0.5's answer wrote it (`owned.rs`: `delivery_headline`, then
/// `checked_file_directions` or `delivery_parts`): what happened, then what was made and how to open
/// or run it. Written now, so in the app's language at delivery. The contract is the one the job ran
/// with (`contract_for` on the same task and request); the level is the one «Apri» follows (`project_server::terminal_open`).
/// A run-only job's answer is Arc's account: its headline alone. With it, how to run what was made
/// (`delivery_parts`' second part: the `cd` and the command for the person's own Terminal), if any.
/// The delivered files this job made or changed (the job's `changed_files`), which the card is about: a
/// page, a program or a file an earlier job left in the project is not this delivery (rc.18 walk
/// 2026-12-10: a window app added beside the clock page of the job before was carded as that page, handed
/// over as project.zip, and the page opened). All the delivered files when the job changed none of them,
/// or for a result without the list.
fn this_jobs_files(result: &Value) -> Value {
    let delivered = result["delivered_files"].as_array().cloned().unwrap_or_default();
    let changed: Vec<&str> = result["changed_files"].as_array().map(|c| c.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mine: Vec<Value> = delivered.iter().filter(|f| f.as_str().is_some_and(|f| changed.contains(&f))).cloned().collect();
    if mine.is_empty() { Value::Array(delivered) } else { Value::Array(mine) }
}

#[cfg(test)]
fn headline(dir: &Path, result: &Value, task: &Value, request: &str, open: bool) -> Option<(String, Option<String>)> {
    headline_and_run(dir, result, task, request, open).map(|(head, how, _)| (head, how))
}

/// [`headline`], and the run its details quote with all that it printed (`Delivery.run`, 1.59.0): the
/// card shows a program's output on its face, not only in «What Arc did» (rc.18 gate, «mostrami
/// l'output»). None for a run-only job, whose headline already carries Arc's answer.
fn headline_and_run(dir: &Path, result: &Value, task: &Value, request: &str, open: bool) -> Option<(String, Option<String>, Option<DeliveredRun>)> {
    use crate::developer_runtime as dr;
    use earendel_core::developer_contract::Field;
    let rows = result["history"].as_array().map(Vec::as_slice).unwrap_or_default();
    let concerns = result.get("review_concerns").cloned().unwrap_or(Value::Null);
    let head = dr::delivery_headline(&json!(""), &concerns, &result["acceptance"]).ok()?;
    if result["run_only"] == json!(true) {
        // Arc's answer under the headline, as 0.5's `run_only_text` (C4): a question asked of a
        // project (a routine's «how many tests pass?») is answered in view, not in the folded row.
        let answer = result["finish_summary"].as_str().map(str::trim).filter(|a| !a.is_empty());
        return Some((answer.map_or_else(|| head.clone(), |a| format!("{head}\n\n{a}")), None, None));
    }
    let mine = this_jobs_files(result);
    let (what, how, run) = match dr::checked_file_directions(rows, &mine, true) {
        Some(directions) => (directions, Vec::new(), None),
        None => {
            let full = jr::contract_for(task, request).unwrap_or_else(|| json!({}));
            let mut contract = serde_json::Map::new();
            for field in [Field::Runtime, Field::NeedsLaunch, Field::Role, Field::WindowApp, Field::Request] {
                contract.insert(field.name().into(), full.get(field.name()).cloned().unwrap_or(Value::Null));
            }
            contract.insert(Field::CargoRun.name().into(), json!(dr::cargo_run(rows)));
            contract.insert(Field::OpenTerminal.name().into(), json!(open));
            if result["changed_files"].is_array() {
                contract.insert(dr::MADE_FILES.into(), mine.clone());
            }
            let example = dr::delivery_run(rows, &|path: &str| dir.join(path).exists());
            let (what, how, quoted) = dr::delivery_parts_run(&Value::Object(contract), None, &example, Some(&dir.to_string_lossy())).unwrap_or_default();
            // The quoted line is the first one printed; the card shows the run's whole output.
            let run = quoted.map(|(command, first)| DeliveredRun { command, output: dr::printed_whole(rows, &example).unwrap_or(first), exit_code: None });
            (what, how, run)
        }
    };
    // Only with a command to type (a ``` block): a list of build files alone is not how to run it.
    let typed = how.iter().any(|part| part.contains("```"));
    let how = how.iter().map(|part| part.trim()).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n");
    Some((format!("{head} {what}").trim().to_string(), typed.then_some(how), run))
}

/// What a job that stopped at a limit before writing anything shows in place of its code
/// (`turn_limit`, `no_tool_calls`, `correction_limit`, `developer_deadline`): 0.5's sentence
/// ([`crate::developer_runtime::failure_text`]). None for any other reason, which keeps its own words.
pub(super) fn stopped_sentence(code: &str, result: &Value) -> Option<String> {
    const AT_A_LIMIT: [&str; 4] = ["turn_limit", "no_tool_calls", "correction_limit", "developer_deadline"];
    if !AT_A_LIMIT.contains(&code) {
        return None;
    }
    let rows = result["history"].as_array().map(Vec::as_slice).unwrap_or_default();
    crate::developer_runtime::failure_text(code, result, rows).ok()
}

/// A file the job made that the request asked for: handed to the chat as itself.
pub(super) struct Made {
    pub name: String,
    pub media: &'static str,
    pub data: Vec<u8>,
    /// What the answer says of it (`media_fact`, `document_fact`): its name, kind and size.
    pub fact: String,
}

/// The pictures, sounds and videos the job made since `since` and the named documents it delivered, of a
/// kind the `request` asks for, as 0.5's `hand_over_media` and `hand_over_named` chose them (C7: the video
/// asked for went to the chat only inside the ZIP). The files made under `build/` are steps of the work when
/// one asked for was made outside it (C7: 240 frames in build/frames beside the video); the ZIP of the
/// sources is never one.
pub(super) fn made_files(dir: &Path, since: std::time::SystemTime, request: &str, result: &Value) -> Vec<Made> {
    use crate::developer_runtime as dr;
    let mut produced = dr::produced_media(dir, since);
    // The windows use_app saw go beside the delivery as what Arc saw ([`app_screenshots`]), never as
    // a file the request asked for.
    produced.retain(|(relative, _, _)| !earendel_i18n::is_project_archive(relative) && !relative.starts_with(earendel_job::app_use::PROJECT_DIR));
    let preferred = earendel_media::preferred_outputs(request, produced.iter().map(|(relative, _, kind)| (relative.as_str(), *kind)));
    let mut asked = std::collections::BTreeMap::new();
    let wanted: Vec<_> = produced.iter()
        .filter(|(relative, _, kind)| *asked.entry(*kind).or_insert_with(|| dr::hands_over(kind, request)) && preferred.contains(relative.as_str()))
        .collect();
    let outside = wanted.iter().any(|(relative, _, _)| !relative.starts_with("build/"));
    let mut made = Vec::new();
    for (relative, path, kind) in wanted {
        if outside && relative.starts_with("build/") {
            continue;
        }
        if made.len() >= dr::MEDIA_FILES || std::fs::metadata(path).map_or(true, |m| m.len() > dr::MEDIA_BYTES) {
            continue;
        }
        let Ok(data) = std::fs::read(path) else { continue };
        let name = relative.rsplit('/').next().unwrap_or(relative).to_string();
        made.push(Made { fact: dr::media_fact(&name, kind, &data), name, media: kind, data });
    }
    if result["run_only"] != json!(true) {
        for relative in dr::answer::named_documents(&result["delivered_files"], request) {
            let Some(data) = crate::task_loop::artifacts::project_attachment(dir, &relative, dr::MEDIA_BYTES) else { continue };
            let name = relative.rsplit('/').next().unwrap_or(&relative).to_string();
            if made.iter().any(|m| m.name == name) {
                continue;
            }
            made.push(Made { fact: dr::answer::document_fact(&name, &data), media: dr::answer::document_type(&name), name, data });
        }
    }
    made
}

/// The last windows use_app saw (`app_screenshots`, project-relative, under build/app-use) and the page
/// check_web last opened (`web_screenshot`), for the card beside the delivery: facts of what Arc saw, never a verdict. A path outside that folder or a
/// file past the media size is left out.
pub(super) fn app_screenshots(dir: &Path, result: &Value) -> Vec<Made> {
    let mut out = Vec::new();
    for relative in result["app_screenshots"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let inside = relative.starts_with(&format!("{}/", earendel_job::app_use::PROJECT_DIR)) && !relative.contains("..");
        if !inside || out.len() >= earendel_job::app_use::SHOTS_ON_CARD {
            continue;
        }
        let Some(data) = crate::task_loop::artifacts::project_attachment(dir, relative, crate::developer_runtime::MEDIA_BYTES) else { continue };
        let file = relative.rsplit('/').next().unwrap_or(relative);
        let media = if file.ends_with(".jpg") { "image/jpeg" } else { "image/png" };
        out.push(Made { name: format!("app-{file}"), media, data, fact: String::new() });
    }
    // The page check_web last opened (`web_screenshot`): only the host's own picture of it.
    let page = format!("{}/screenshot.png", earendel_sandbox::web::WEB_CHECK_DIR);
    if result["web_screenshot"].as_str() == Some(page.as_str()) {
        if let Some(data) = crate::task_loop::artifacts::project_attachment(dir, &page, crate::developer_runtime::MEDIA_BYTES) {
            out.push(Made { name: "page.png".into(), media: "image/png", data, fact: String::new() });
        }
    }
    out
}

/// A project of one source file hands over that file instead of its ZIP, as 0.5 (`owned.rs`: `single_source`
/// then `message_files`): not when the job made a file of its own, ran only, or the ZIP was asked for (rc.17
/// walk 2026-12-09: a one-file page came as project.zip).
/// What the card says when the job could not start: a refused request gets the sentence its contract
/// carries, in the app's language, never the code (rc.18 walk 2026-12-09: «request_rejected: input_invalid»
/// on the card). Other reasons keep their text.
pub(super) fn refusal_sentence(message: &str, task: &Value, request: &str) -> String {
    if !message.starts_with("request_rejected") {
        return message.to_string();
    }
    jr::contract_for(task, request)
        .and_then(|c| c["help"].as_str().filter(|h| !h.is_empty()).map(str::to_string))
        .unwrap_or_else(|| earendel_i18n::tr(earendel_core::developer_intent::DEVELOPER_INPUT_HELP).to_string())
}

pub(super) fn single_file(dir: &Path, result: &Value, task: &Value, request: &str) -> Option<Made> {
    use crate::developer_runtime::answer;
    if result["run_only"] == json!(true) {
        return None;
    }
    let zip_asked = jr::contract_for(task, request).is_some_and(|c| earendel_core::developer_contract::requests_project_archive(&c));
    if zip_asked {
        return None;
    }
    // Its tests are no second program: the one the card names is handed over (rc.18 b15 walk 2026-12-10:
    // cronometro.py and tests/test_cronometro.py came as the project's ZIP).
    let mine = this_jobs_files(result);
    let programs: Vec<&Value> = answer::list(&mine).iter().filter(|p| p.as_str().is_some_and(|p| !earendel_job::developer_brief::is_test_file(p))).collect();
    let relative = answer::single_source(&mine).or_else(|| answer::single_source(&json!(programs)))?;
    let data = crate::task_loop::artifacts::project_attachment(dir, &relative, crate::developer_runtime::MEDIA_BYTES)?;
    let name = relative.rsplit('/').next().unwrap_or(&relative).to_string();
    Some(Made { fact: answer::document_fact(&name, &data), media: answer::document_type(&name), name, data })
}

/// What the ZIP after a delivery holds: the project, as the job packed it, or only the files this job
/// added to a project that held earlier jobs' files too.
#[derive(Debug, PartialEq)]
pub(super) enum Archive {
    Project,
    Only(Vec<String>),
}

/// What a delivered job hands to the chat: the files made that were asked for, else the one program of
/// this job ([`single_file`]); and the ZIP after them, if any ([`archive_too`], [`whole_project_too`]).
pub(super) fn handed_over(dir: &Path, result: &Value, task: &Value, request: &str, made: Vec<Made>, file_asked: bool) -> (Vec<Made>, Option<Archive>) {
    // Nothing made: a project of one source file is that file, not its ZIP (as 0.5).
    let single: Vec<Made> = if made.is_empty() { single_file(dir, result, task, request).into_iter().collect() } else { Vec::new() };
    let scope = archive_scope(result);
    // After the one program, the ZIP only when it holds no earlier job's file: the program is this
    // delivery, and the person asks for the project's ZIP when they want it (`hand_over`).
    let zip = archive_too(&made, file_asked || result["run_only"] == json!(true)) && (single.is_empty() || (scope == Archive::Project && whole_project_too(result)));
    let handed = if made.is_empty() { single } else { made };
    let scope = match scope {
        Archive::Only(files) if files.is_empty() => None,
        scope => Some(scope),
    };
    (handed, scope.filter(|_| zip))
}

/// The ZIP a delivery hands over ([`Archive`]): only this job's files when it added files to a project
/// that held earlier jobs' files and changed none of those (rc.18 b15 walk 2026-12-10: a stopwatch app
/// came as project.zip with the Christmas script, the clock page and the pomodoro timer of the jobs
/// before). The project when the job changed a file it had (the project is what it delivers), when the
/// project holds nothing else, or for a result without the job's lists.
fn archive_scope(result: &Value) -> Archive {
    let sources = |v: &Value| -> Vec<String> {
        crate::developer_runtime::answer::list(v)
            .iter()
            .filter_map(Value::as_str)
            .filter(|p| !p.starts_with("build/") && !p.split('/').any(|part| part.starts_with('.')) && *p != earendel_core::developer_memory::FILE)
            .map(str::to_string)
            .collect()
    };
    if !result["changed_files"].is_array() || !result["added_files"].is_array() {
        return Archive::Project;
    }
    let (changed, added, delivered) = (sources(&result["changed_files"]), sources(&result["added_files"]), sources(&result["delivered_files"]));
    if changed.is_empty() || changed.iter().any(|c| !added.contains(c)) || delivered.iter().all(|d| changed.contains(d)) {
        return Archive::Project;
    }
    Archive::Only(changed.into_iter().filter(|c| delivered.contains(c)).collect())
}

/// The ZIP's bytes and how many files it holds: the job's own for the project, else one made now of
/// this job's files, read from the project folder.
pub(super) fn archive_bytes(dir: &Path, result: &Value, archive: &Archive) -> Option<(Vec<u8>, usize)> {
    match archive {
        Archive::Project => {
            let bytes = earendel_core::developer_context::pyobj::bytes_of(&result["payload"])?;
            Some((bytes, result["delivered_files"].as_array().map_or(0, Vec::len)))
        }
        Archive::Only(files) => crate::task_loop::completion::files_archive(dir, files),
    }
}

/// Whether the project's ZIP follows the one file this job made ([`single_file`]): when the project holds
/// other sources too (an earlier job's program or page), the file is this delivery and the ZIP the whole
/// project, as before.
pub(super) fn whole_project_too(result: &Value) -> bool {
    crate::developer_runtime::answer::single_source(&result["delivered_files"]).is_none()
}

/// Whether the project's ZIP goes to the chat beside the files made, as 0.5's `message_files`: not when
/// the request asked for the file made (founder decision 2026-11-30: the file is the answer) nor for a
/// run-only job that made one (0.5 handed over the files alone there too); a project
/// that also made a picture keeps its ZIP.
pub(super) fn archive_too(made: &[Made], file_asked: bool) -> bool {
    made.is_empty() || !file_asked
}

/// The headline of a delivery whose result is the file asked for, as 0.5's answer wrote it: the host's
/// sentence and «Ho creato …» with each file's facts; the program that made it is how it was made, not
/// what was delivered (C7: «It is a project. To use it: …» above a video).
pub(super) fn file_headline(result: &Value, facts: &[String]) -> Option<String> {
    let concerns = result.get("review_concerns").cloned().unwrap_or(Value::Null);
    let head = crate::developer_runtime::delivery_headline(&json!(""), &concerns, &result["acceptance"]).ok()?;
    Some(format!("{head} {}", earendel_i18n::trf!("Ho creato {}.", facts.join(", "))))
}

/// The facts of a delivered job (job_runner's result) as the protocol's delivery: the files made that
/// were asked for first, then the ZIP `archive` names ([`archive_bytes`]), if any.
fn delivery(sink: &TurnSink, dir: &Path, result: &Value, english: bool, made: &[Made], archive: Option<&Archive>) -> Delivery {
    let mut files = Vec::new();
    for m in made {
        if let Ok(a) = sink.file(&m.name, m.media, &m.data, AttachmentSource::Job, None) {
            files.push(AttachmentRef { attachment_id: a.id.clone(), name: a.name.clone(), media_type: a.media_type.clone(), size: a.size });
        }
    }
    if let Some((bytes, _)) = archive.and_then(|a| archive_bytes(dir, result, a)) {
        let name = result["name"].as_str().unwrap_or(earendel_i18n::project_archive());
        let media = if name.ends_with(".zip") { "application/zip" } else { "application/octet-stream" };
        if let Ok(a) = sink.file(name, media, &bytes, AttachmentSource::Job, None) {
            files.push(AttachmentRef { attachment_id: a.id.clone(), name: a.name.clone(), media_type: a.media_type.clone(), size: a.size });
        }
    }
    let facts = result["acceptance"]["facts"].as_array().cloned().unwrap_or_default();
    let mut commands = Vec::new();
    let mut checks = Vec::new();
    for f in facts.iter().filter(|f| f["what"] != "reasoning") {
        let what = f["what"].as_str().unwrap_or_default().to_string();
        let excerpt = f["excerpt"].as_str().filter(|e| !e.is_empty()).map(str::to_string);
        if f["by"] == "model" {
            commands.push(DeliveredCommand { command: what, exit_code: f["exit_code"].as_i64(), output_tail: excerpt });
        } else {
            checks.push(DeliveryCheck { name: what, ok: f["ok"] == json!(true), detail: excerpt });
        }
    }
    Delivery { headline: None, summary: summary_of(result, english), files, commands, checks, how_to_run: how_to_run_of(result), open_url: None, limit: limit_of(result), run: None, runs: runs_after_last_edit(result["history"].as_array().map(Vec::as_slice).unwrap_or_default()) }
}

/// The lines of each run the card shows ([`runs_after_last_edit`]).
pub(super) const RUN_TAIL_LINES: usize = 12;
/// At most this many runs go to the card (it shows 5 open, the rest folded).
pub(super) const RUNS_ON_CARD: usize = 20;

/// Every distinct command the job ran after its last change to a file (G2, founder 2026-12-10: all
/// runs open, as Hermes shows them): in the order they first ran, each with the last
/// [`RUN_TAIL_LINES`] lines it printed and its exit code; a command run again keeps its latest run.
/// Facts of what ran, never a verdict.
pub(super) fn runs_after_last_edit(rows: &[Value]) -> Vec<DeliveredRun> {
    let edit = |r: &Value| r["ok"] == json!(true) && (r["phase"] == "delete" || (r["phase"] == "tool" && matches!(r["tool"].as_str(), Some("write_file" | "apply_edit" | "delete_file"))));
    let start = rows.iter().rposition(edit).map_or(0, |at| at + 1);
    let mut runs: Vec<DeliveredRun> = Vec::new();
    for row in rows[start..].iter().filter(|r| r["phase"] == "command") {
        let command = pycompat::text::split_ws(row["command"].as_str().unwrap_or_default()).join(" ");
        if command.is_empty() || (row["exit_code"].is_null() && row["ok"] != json!(true)) {
            continue;
        }
        // What it printed, then what it wrote to stderr (`unittest` reports there): the order between the two
        // streams is not kept, so stderr comes last, as a terminal usually ends with it.
        let printed = row["stdout_long"].as_str().or(row["stdout_head"].as_str()).unwrap_or_default().trim_end();
        let errors = row["stderr_tail"].as_str().unwrap_or_default().trim_end();
        let both = [printed, errors].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
        let lines: Vec<&str> = both.lines().collect();
        let output = lines[lines.len().saturating_sub(RUN_TAIL_LINES)..].join("\n");
        let run = DeliveredRun { command, output, exit_code: row["exit_code"].as_i64() };
        if let Some(seen) = runs.iter_mut().find(|r| r.command == run.command) {
            *seen = run;
        } else if runs.len() < RUNS_ON_CARD {
            runs.push(run);
        }
    }
    runs
}

/// The limit a job stopped at before finishing, as its headline says it ([`earendel_job::developer_checker::headline`]):
/// checks that passed before quiet turns are a delivery like any other.
pub(super) fn limit_of(result: &Value) -> Option<String> {
    result["acceptance"]["limit"].as_str().filter(|l| !l.is_empty() && *l != "checks_passed_quiet").map(str::to_string)
}

/// The model's own summary, then the job's notes in the answer's language: a note is written in the
/// app's language when the job runs (6a: «parte dei comandi è girata nel terminale aperto…» under an
/// English request).
///
/// The card draws the summary as Markdown: the notes are a list of their own after a blank line, as
/// 0.5.0's answer lists its facts (6a, trunk build 9b9198f22: joined by one line break they ran into
/// the summary's paragraph). The «How to use it» note is the delivery's `how_to_run` instead.
pub(super) fn summary_of(result: &Value, english: bool) -> String {
    let summary = result["finish_summary"].as_str().unwrap_or_default().trim();
    let notes: Vec<String> = job_notes(result).filter(|n| !crate::developer_runtime::answer::how_to_use(n)).map(|n| format!("- {}", earendel_i18n::said_in(n, english))).collect();
    match (summary.is_empty(), notes.is_empty()) {
        (_, true) => summary.to_string(),
        (true, false) => notes.join("\n"),
        (false, false) => format!("{summary}\n\n{}", notes.join("\n")),
    }
}

/// What the job's «How to use it» note says ([`crate::developer_runtime::answer::how_to_use`]), without
/// its head: the card's «How to run it».
pub(super) fn how_to_run_of(result: &Value) -> Option<String> {
    let note = job_notes(result).find(|n| crate::developer_runtime::answer::how_to_use(n))?;
    let rest = note.split_once(": ").map_or(note, |(_, rest)| rest).trim();
    (!rest.is_empty()).then(|| rest.to_string())
}

fn job_notes(result: &Value) -> impl Iterator<Item = &str> {
    result["acceptance"]["notes"].as_array().into_iter().flatten().filter_map(Value::as_str)
}

/// The job's JSON lines (`job_runner::Out`) into the conversation.
struct Lines {
    buffer: Vec<u8>,
    job: Arc<JobSink>,
    seq: i64,
    reasoning: Reasoning,
}

/// The reasoning of the job's model turn under way, as one `thinking` step that grows (B13: the card
/// showed only step titles; 0.5's live answer showed each turn's reasoning, `developer_runtime::live`).
#[derive(Default)]
struct Reasoning {
    /// The step's seq and start (ms), and the reasoning so far.
    current: Option<(i64, i64, String)>,
    written: Option<Instant>,
}

/// How much of a turn's reasoning the step keeps (its end), as 0.5's live view kept.
const REASONING_CHARS: usize = 12_000;

impl Reasoning {
    /// More of the turn's reasoning: the step to write, at most once a second.
    fn thinking(&mut self, more: &str, next_seq: &mut dyn FnMut() -> i64, now_ms: i64, now: Instant) -> Option<JobStep> {
        let (_, _, text) = self.current.get_or_insert_with(|| (next_seq(), now_ms, String::new()));
        text.push_str(more);
        if text.chars().count() > REASONING_CHARS * 2 {
            *text = text.chars().skip(text.chars().count() - REASONING_CHARS).collect();
        }
        if self.written.is_some_and(|w| now.duration_since(w) < Duration::from_secs(1)) {
            return None;
        }
        let step = self.step(ToolStatus::Running)?;
        self.written = Some(now);
        Some(step)
    }

    /// The model answered or acted: the turn's reasoning ends (its last words written).
    fn close(&mut self) -> Option<JobStep> {
        let step = self.step(ToolStatus::Ok);
        self.current = None;
        self.written = None;
        step
    }

    fn step(&self, status: ToolStatus) -> Option<JobStep> {
        let (seq, at, text) = self.current.as_ref()?;
        let readable = crate::developer_runtime::live::readable_reasoning(text);
        if readable.is_empty() {
            return None;
        }
        let kept: String = if readable.chars().count() > REASONING_CHARS { readable.chars().skip(readable.chars().count() - REASONING_CHARS).collect() } else { readable.clone() };
        Some(JobStep { seq: *seq, at: *at, kind: JobStepKind::Thinking, title: first_sentence(&readable), detail: Some(kept), status, exit_code: None })
    }
}

/// A reasoning's first sentence, at most 120 characters: the step's title.
fn first_sentence(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let end = line.find(". ").map_or(line.len(), |i| i + 1);
    let sentence = &line[..end];
    if sentence.chars().count() > 120 {
        format!("{}…", sentence.chars().take(120).collect::<String>().trim_end())
    } else {
        sentence.to_string()
    }
}

impl Write for Lines {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buffer.extend_from_slice(data);
        while let Some(end) = self.buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let Ok(event) = serde_json::from_slice::<Value>(&line) else { continue };
            match event["event"].as_str() {
                // The model's stream (chat jobs only, `job_runner::LiveFn`): its reasoning, then its words.
                Some("live") => {
                    let more = event["text"].as_str().unwrap_or_default();
                    let step = if event["kind"] == "thinking" {
                        let seq = &mut self.seq;
                        self.reasoning.thinking(more, &mut || {
                            *seq += 1;
                            *seq
                        }, earendel_chat::store::now_ms(), Instant::now())
                    } else {
                        self.reasoning.close()
                    };
                    if let Some(step) = step {
                        let _ = self.job.step(step);
                    }
                }
                Some("progress") => {
                    if let Ok(p) = serde_json::from_value::<JobProgress>(event["value"].clone()) {
                        let _ = self.job.progress(p);
                    }
                }
                Some("notify") => {
                    let text = event["text"].as_str().unwrap_or_default().trim();
                    if let Some(step) = self.reasoning.close() {
                        let _ = self.job.step(step);
                    }
                    if !text.is_empty() {
                        self.seq += 1;
                        let title: String = text.chars().take(200).collect();
                        let _ = self.job.step(JobStep { seq: self.seq, at: earendel_chat::store::now_ms(), kind: JobStepKind::Note, title, detail: None, status: ToolStatus::Ok, exit_code: None });
                    }
                }
                _ => {}
            }
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Each file the job `chat` (its journal's `chat_id`) changed in `dir`, with the lines it added and removed over
/// the whole change, from the project's journal (the review Review or undo shows). Empty when the folder's last
/// job is another one or has no journal.
pub fn line_counts(dir: &Path, chat: &str) -> Vec<(String, Option<u64>, Option<u64>)> {
    let Ok(review) = earendel_job::journal::review(dir) else { return Vec::new() };
    let ours = earendel_job::journal::chat_ids(dir).unwrap_or_default().into_iter().any(|(id, key)| key == chat && review["job_id"].as_str() == Some(id.as_str()));
    if !ours {
        return Vec::new();
    }
    review["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| Some((f["path"].as_str()?.to_string(), f["plus"].as_u64(), f["minus"].as_u64())))
        .collect()
}

type Snapshot = BTreeMap<String, (u64, SystemTime)>;

fn skipped(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "node_modules" | "target" | "__pycache__" | "venv" | "dist" | "build")
}

/// The project's files (relative path → size and time), up to [`MAX_FILES`].
fn snapshot(dir: &Path) -> Snapshot {
    let mut out = Snapshot::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if skipped(&name) {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                stack.push(e.path());
            } else if meta.is_file() {
                if out.len() >= MAX_FILES {
                    return out;
                }
                let rel = e.path().strip_prefix(dir).map(|p| p.to_string_lossy().into_owned()).unwrap_or(name);
                // The project's ARC.md is memory the host writes, not the job's work: Review or undo leaves it
                // out (journal `manifest_of`), so the card's files and lines are one set, as 0.5's.
                if rel == earendel_sandbox::workspace::MEMORY_FILE {
                    continue;
                }
                out.insert(rel, (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
            }
        }
    }
    out
}

/// Reports what changed since the last look; the new look.
fn changes(dir: &Path, start: &Snapshot, seen: &Snapshot, job: &JobSink) -> Snapshot {
    let now = snapshot(dir);
    for (path, meta) in &now {
        if seen.get(path) == Some(meta) {
            continue;
        }
        let kind = if start.contains_key(path) { ChangeKind::Modified } else { ChangeKind::Added };
        let diff = (kind == ChangeKind::Added && meta.0 <= ADDED_DIFF_BYTES)
            .then(|| std::fs::read(dir.join(path)).ok())
            .flatten()
            .and_then(|b| String::from_utf8(b).ok())
            .map(|t| t.lines().map(|l| format!("+{l}\n")).collect::<String>());
        let _ = job.file_changed(FileChange { path: path.clone(), change: kind, diff, diff_truncated: false, plus: None, minus: None });
    }
    for path in seen.keys().filter(|p| !now.contains_key(*p)) {
        let _ = job.file_changed(FileChange { path: path.clone(), change: ChangeKind::Deleted, diff: None, diff_truncated: false, plus: None, minus: None });
    }
    now
}

#[cfg(test)]
mod named_folder_tests {
    use super::{choose_folder, gone_lane, named_folder};

    /// Live, 2026-12-10: a reply in a chat whose worktree lane was removed started its job in a new
    /// project («Add a Readme»), away from the project and its lanes. The lane that is gone is named
    /// instead; a lane or project still there, or a chat that never had a lane, names none.
    #[test]
    fn a_chat_whose_lane_was_removed_names_the_lane_instead_of_a_new_project() {
        let root = std::env::temp_dir().join(format!("earendel-gone-lane-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let projects = root.join("Projects");
        std::fs::create_dir_all(projects.join("chat/site-123456/.worktrees/kept")).unwrap();
        let gone = projects.join("chat/site-123456/.worktrees/try-red").to_string_lossy().into_owned();
        let kept = projects.join("chat/site-123456/.worktrees/kept").to_string_lossy().into_owned();
        let last = |dir: &str| Some(("try-red".to_string(), dir.to_string()));
        assert_eq!(gone_lane(&projects, "owner1", last(&gone).as_ref(), Some("chat/site-123456/.worktrees/try-red")), Some("try-red".into()), "the chip names the lane");
        assert_eq!(gone_lane(&projects, "owner1", last(&gone).as_ref(), None), Some("try-red".into()), "Auto: the last job's lane");
        assert_eq!(gone_lane(&projects, "owner1", None, Some("owner1/progetto-aaaaaaaaaaaa/.worktrees/fix")), Some("fix".into()), "an added project's lane");
        assert_eq!(gone_lane(&projects, "owner1", last(&kept).as_ref(), Some("chat/site-123456/.worktrees/kept")), None, "the lane is there");
        assert_eq!(gone_lane(&projects, "owner1", last(&gone).as_ref(), Some("chat/site-123456")), None, "the chip names the project: it wins");
        assert_eq!(gone_lane(&projects, "owner1", Some(&("old".into(), projects.join("chat/old-1").to_string_lossy().into_owned())), None), None, "a project that is gone is no lane");
        assert_eq!(gone_lane(&projects, "owner1", None, None), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_conversation_names_only_an_existing_folder_inside_projects() {
        let root = std::env::temp_dir().join(format!("earendel-named-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Projects/owner1/progetto-aaaaaaaaaaaa")).unwrap();
        std::fs::create_dir_all(root.join("Projects/chat/hello-4ac1e5")).unwrap();
        std::fs::create_dir_all(root.join("elsewhere")).unwrap();
        let projects = root.join("Projects");
        let base = projects.canonicalize().unwrap();
        // A routine's project, as the routine's conversation names it.
        let (name, dir) = named_folder(&projects, "owner1", Some("owner1/progetto-aaaaaaaaaaaa")).unwrap();
        assert_eq!(name, "progetto-aaaaaaaaaaaa");
        assert_eq!(dir, base.join("owner1/progetto-aaaaaaaaaaaa"));
        // The ids the composer's project menu sends (`projects/choices`): an imported or Arc-made
        // project of the person's own folder by its id, and a chat's project as `chat/<name>`.
        assert_eq!(named_folder(&projects, "owner1", Some("progetto-aaaaaaaaaaaa")), Some(("progetto-aaaaaaaaaaaa".into(), base.join("owner1/progetto-aaaaaaaaaaaa"))));
        assert_eq!(named_folder(&projects, "owner1", Some("chat/hello-4ac1e5")), Some(("hello-4ac1e5".into(), base.join("chat/hello-4ac1e5"))));
        assert_eq!(named_folder(&projects, "owner2", Some("progetto-aaaaaaaaaaaa")), None, "another person's folder");
        assert_eq!(named_folder(&projects, "owner1", Some("owner1/missing")), None, "not created");
        assert_eq!(named_folder(&projects, "owner1", Some("../elsewhere")), None, "outside Projects");
        assert_eq!(named_folder(&projects, "owner1", Some(".")), None, "the person's whole folder is no project");
        assert_eq!(named_folder(&projects, "owner1", Some("..")), None);
        assert_eq!(named_folder(&projects, "owner1", Some(root.join("elsewhere").to_str().unwrap())), None, "absolute");
        assert_eq!(named_folder(&projects, "owner1", Some("")), None);
        assert_eq!(named_folder(&projects, "owner1", None), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 6a, live on 1.21.0: in a chat that already had a job, the next job went to the old folder
    /// while the composer's chip named another project. The project the chat names wins; with
    /// none or one that is gone, a new one (option A, 2026-12-10: never the last job's folder).
    #[test]
    fn the_project_the_chat_names_wins_over_its_last_jobs_folder() {
        let root = std::env::temp_dir().join(format!("earendel-choose-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let projects = root.join("Projects");
        std::fs::create_dir_all(projects.join("owner1/progetto-aaaaaaaaaaaa")).unwrap();
        std::fs::create_dir_all(projects.join("chat/old-123456")).unwrap();
        let base = projects.canonicalize().unwrap();
        let chosen = choose_folder(&projects, "owner1", "game", Some("progetto-aaaaaaaaaaaa"));
        assert_eq!(chosen, ("progetto-aaaaaaaaaaaa".into(), base.join("owner1/progetto-aaaaaaaaaaaa")), "the chip's project");
        assert_eq!(choose_folder(&projects, "owner1", "game", Some("chat/old-123456")), ("old-123456".into(), base.join("chat/old-123456")), "the project its job made");
        for named in [None, Some("progetto-ffffffffffff")] {
            let (name, new) = choose_folder(&projects, "owner1", "game", named);
            assert!(name == "game" && new.starts_with(projects.join("chat")) && !new.exists(), "{named:?}: {name} {new:?}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A chat's project is a stored fact (Giuseppe, 2026-12-10, option A): a chat with none (the
    /// person moved it to «Chat») starts a new folder, never its last job's.
    #[test]
    fn a_chat_with_no_project_never_follows_its_last_jobs_folder() {
        let root = std::env::temp_dir().join(format!("earendel-no-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let projects = root.join("Projects");
        std::fs::create_dir_all(projects.join("chat/orione-123456")).unwrap();
        let old = projects.canonicalize().unwrap().join("chat/orione-123456");
        let (name, new) = choose_folder(&projects, "owner1", "a clock", None);
        assert!(new != old && new.starts_with(projects.join("chat")) && !new.exists(), "{name} {new:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The sidebar's projects (requirement 5): the ids the chat sends in `Conversation.project` —
    /// `chat/<name>-<hex>` for a chat-made project, a bare `progetto-<12 hex>` for an imported one,
    /// `<owner>/<id>` for a routine's — each make the job work in that very folder, none in a new one.
    #[test]
    fn the_ids_the_sidebar_sends_are_the_folders_the_job_works_in() {
        let root = std::env::temp_dir().join(format!("earendel-sidebar-ids-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let projects = root.join("Projects");
        for dir in ["chat/write-a-python-prog-ab12cd", "owner1/progetto-0123456789ab", "owner2/routine-42"] {
            std::fs::create_dir_all(projects.join(dir)).unwrap();
        }
        std::fs::create_dir_all(projects.join("chat/old-123456")).unwrap();
        let base = projects.canonicalize().unwrap();
        for (id, folder) in [
            ("chat/write-a-python-prog-ab12cd", "chat/write-a-python-prog-ab12cd"),
            ("progetto-0123456789ab", "owner1/progetto-0123456789ab"),
            ("owner2/routine-42", "owner2/routine-42"),
        ] {
            let before = std::fs::read_dir(projects.join("chat")).unwrap().count();
            let (_, dir) = choose_folder(&projects, "owner1", "a new game", Some(id));
            assert_eq!(dir, base.join(folder), "{id}");
            assert_eq!(std::fs::read_dir(projects.join("chat")).unwrap().count(), before, "{id}: no new folder");
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod delivery_language_tests {
    use super::{how_to_run_of, summary_of};
    use serde_json::json;

    /// C9 (bug-060): «Here is `project.zip`, the project's 1 files» (and «con i 1 file»): one file is
    /// said in the singular, in both languages.
    #[test]
    fn a_zip_of_one_file_is_said_in_the_singular() {
        let said = |english: bool, count: usize| earendel_i18n::in_language(english, || crate::task_loop::completion::archive_sentence("project.zip", count));
        for english in [true, false] {
            let one = said(english, 1);
            assert!(!one.contains("1 files") && !one.contains("i 1 file") && !one.contains(" 1 "), "{one}");
            assert!(one.contains("`project.zip`") && (one.contains("only file") || one.contains("unico file")), "{one}");
        }
        assert!(said(true, 3).contains("the project's 3 files"), "{}", said(true, 3));
        assert!(said(false, 3).contains("con i 3 file del progetto"), "{}", said(false, 3));
    }

    #[test]
    fn a_jobs_note_is_said_in_the_answers_language() {
        let italian = earendel_job::developer_checker::OPEN_TERMINAL_NOTE;
        let english = earendel_i18n::english_of(italian).expect("the note has its English");
        let result = |note: &str| json!({"finish_summary": "The QR generator is ready.", "acceptance": {"notes": [note, "Port 8080"]}});
        assert_eq!(summary_of(&result(italian), true), format!("The QR generator is ready.\n\n- {english}\n- Port 8080"));
        assert_eq!(summary_of(&result(english), false), format!("The QR generator is ready.\n\n- {italian}\n- Port 8080"));
        assert_eq!(summary_of(&result(italian), false), format!("The QR generator is ready.\n\n- {italian}\n- Port 8080"));
    }

    /// 6a, trunk build 9b9198f22: «…checks pass. some commands ran in the Mac's open terminal … only How
    /// to use it: Run: …» — the card draws the summary as Markdown, and the notes joined by one line
    /// break ran into the summary's paragraph. As 0.5.0's answer: the facts a list of their own, the
    /// «How to use it» note in the card's «How to run it».
    #[test]
    fn a_jobs_notes_are_a_list_and_how_to_use_it_is_how_to_run_it() {
        let note = earendel_job::developer_checker::OPEN_TERMINAL_NOTE;
        let english = earendel_i18n::english_of(note).expect("the note has its English");
        for usage in ["How to use it: Run: `python3 wordfreq.py words.txt`", "Come si usa: Run: `python3 wordfreq.py words.txt`"] {
            let result = json!({"finish_summary": "wordfreq counts words; its tests pass.", "acceptance": {"notes": [note, usage]}});
            assert_eq!(summary_of(&result, true), format!("wordfreq counts words; its tests pass.\n\n- {english}"), "{usage}");
            assert_eq!(how_to_run_of(&result).as_deref(), Some("Run: `python3 wordfreq.py words.txt`"), "{usage}");
        }
        let none = json!({"finish_summary": "Done.", "acceptance": {"notes": []}});
        assert_eq!(summary_of(&none, true), "Done.");
        assert_eq!(how_to_run_of(&none), None);
        let only_notes = json!({"finish_summary": "", "acceptance": {"notes": ["Port 8080"]}});
        assert_eq!(summary_of(&only_notes, true), "- Port 8080");
    }
}

#[cfg(test)]
mod routine_context_tests {
    use super::routine_context;
    use crate::routines::schedule::{Schedule, System};
    use crate::routines::{store, Monitor, Routine};

    fn routine(name: &str, request: &str, project: &str) -> Routine {
        Routine::new("r1".into(), name.into(), request.into(), project.into(), Schedule::EveryHours { hours: 1 }, 0, &System)
    }

    /// The Open WebUI path's two routine rules, kept by the new chat: a routine's question stays in
    /// the chat (final17: it rewrote the project's main.py), a request to run something may run on its
    /// project (final27), and a monitor's run is told only the lines that changed (final22).
    #[test]
    fn a_routines_question_stays_in_the_chat_and_a_monitor_run_is_told_what_changed() {
        let account = std::env::temp_dir().join(format!("earendel-routine-context-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&account);
        let project = "progetto-0123456789ab";
        std::fs::create_dir_all(account.join(project)).unwrap();

        let question = routine("Natale", "In one line: how many days to Christmas?", project);
        let text = crate::routines::service::run_text(&question);
        assert_eq!(routine_context(&text, || account.clone(), false), (None, false), "a question: no project job, no note");

        let run = routine("Nightly", "run the tests", project);
        let text = crate::routines::service::run_text(&run);
        assert_eq!(routine_context(&text, || account.clone(), false), (None, true), "a run request may start the project job");

        let mut watch = routine("Folder", "tell me what changed", project);
        watch.monitor = Some(Monitor { command: "ls".into(), hash: Some("h".into()), output: "main.py\nreport.csv".into(), previous: "main.py\nold.csv".into() });
        store::save(&account.join(project), std::slice::from_ref(&watch)).unwrap();
        let text = crate::routines::service::run_text(&watch);
        let (note, offer) = routine_context(&text, || account.clone(), false);
        let note = note.expect("the monitor's change as a note");
        assert!(note.contains("`ls`") && note.contains("report.csv") && note.contains("old.csv"), "{note}");
        assert!(!offer, "a question about the change stays in the chat");
        // A cloud model on a project without cloud consent: the note stays, without command and lines.
        let (withheld, _) = routine_context(&text, || account.clone(), true);
        let withheld = withheld.expect("a note for a cloud model too");
        assert!(!withheld.contains("`ls`") && !withheld.contains("report.csv") && !withheld.contains("old.csv"), "{withheld}");

        let write = routine("Data", "Write today's date into a file named date.txt.", project);
        let text = crate::routines::service::run_text(&write);
        assert_eq!(routine_context(&text, || account.clone(), false), (None, true), "a routine that writes a file works in its project");
        let update = routine("Note", "Aggiorna il file notes.md con le novità di oggi", project);
        let text = crate::routines::service::run_text(&update);
        assert_eq!(routine_context(&text, || account.clone(), false), (None, true), "an update to a project file too");

        assert_eq!(routine_context("Run the tests.", || unreachable!("a person's message asks no account"), false), (None, true), "a person's message: as before");
        assert_eq!(routine_context("Leggi (Routine «x» sul progetto ../fuori)", || account.clone(), false), (None, true), "not a routine's text");
        let _ = std::fs::remove_dir_all(&account);
    }
}

#[cfg(test)]
mod board_tests {
    use super::*;

    /// 6a's N7.5: a delivered page gets its «Open» (the page the web check passed, else the top
    /// index.html); a file asked for, or no page, gets none.
    #[test]
    fn a_page_job_opens_its_page_and_a_file_job_does_not() {
        let dir = Path::new("/P/chat/memory-abc123");
        let id = |page: &str| format!("/earendel/artifacts/{}/live", crate::task_loop::artifacts::chat_artifact_id(dir, page));
        let delivered = json!({"history": [], "delivered_files": ["about.html", "index.html", "app.js"]});
        assert_eq!(open_url(dir, &delivered, "Make a memory card game page", true), Some(id("index.html")));
        let checked = json!({"history": [{"phase": "check", "origin": "finish", "profile": "check_web", "ok": true, "path": "about.html"}],
            "delivered_files": ["about.html", "index.html"]});
        assert_eq!(open_url(dir, &checked, "Make a memory card game page", true), Some(id("about.html")));
        assert_eq!(open_url(dir, &delivered, "Write a CSV of the catalogue", true), None, "the file asked for is the result");
        assert_eq!(open_url(dir, &json!({"delivered_files": ["main.py"]}), "Write hello.py", true), None, "no page");
        // rc.5 walk: a Node server's page in public/ (or static/) is the page, never the server's folder alone.
        let served = json!({"history": [], "delivered_files": ["main.js", "main.test.js", "package.json", "public/index.html"]});
        assert_eq!(open_url(dir, &served, "Crea una piccola app web con un server Node", true), Some(id("public/index.html")));
        let flask = json!({"history": [], "delivered_files": ["app.py", "static/about.html", "static/index.html"]});
        assert_eq!(open_url(dir, &flask, "Make a small Flask site", true), Some(id("static/index.html")));
        let deep = json!({"history": [], "delivered_files": ["main.js", "docs/api/index.html"]});
        assert_eq!(open_url(dir, &deep, "Make a Node server", true), None, "a page elsewhere is not the delivery's page");
    }

    /// Rc.5 walk: a server whose own source holds its page (no .html) opens: its open_url names the
    /// server's source, whose live route starts it. A JSON API opens nothing.
    #[test]
    fn a_server_that_serves_its_own_page_opens_and_a_json_api_does_not() {
        let dir = std::env::temp_dir().join(format!("earendel-open-served-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("package.json"), r#"{"scripts": {"start": "node main.js"}}"#).unwrap();
        std::fs::write(dir.join("main.js"), crate::task_loop::project_server::tests::INLINE_NODE).unwrap();
        let id = |page: &str| format!("/earendel/artifacts/{}/live", crate::task_loop::artifacts::chat_artifact_id(&dir, page));
        let delivered = json!({"history": [], "delivered_files": ["main.js", "main.test.js", "package.json"]});
        assert_eq!(open_url(&dir, &delivered, "Crea una piccola app web con un server Node: una pagina con un contatore", true), Some(id("main.js")));
        for level in ["protected", "ask"] {
            assert_eq!(open_url(&dir, &delivered, "Crea una piccola app web con un server Node: una pagina con un contatore", level == "open"), None, "{level}: the host starts no project's server");
        }
        std::fs::write(dir.join("main.js"), "require('node:http').createServer((q, s) => s.end('{}')).listen(process.env.PORT || 3000);\n").unwrap();
        assert_eq!(open_url(&dir, &delivered, "Make a JSON API in Node", true), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Coordinator, rc.5 walk at Protected: «Scrivi un piccolo programma Node da riga di comando che usa la
    /// libreria dayjs…» ran `node main.js && node -e "…"` («Mancano 19 giorni a Natale») and was delivered
    /// as «Fatto. È un progetto in Node.» with no command. A command-line program says so and gives the
    /// command the person types, with what the job's run printed, at every level.
    #[test]
    fn a_command_line_program_says_how_to_run_it_at_every_level() {
        let dir = std::env::temp_dir().join(format!("earendel-cli-headline-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("node_modules/dayjs")).unwrap();
        std::fs::write(dir.join("package.json"), r#"{"dependencies": {"dayjs": "^1.11.13"}}"#).unwrap();
        std::fs::write(dir.join("main.js"), "const dayjs = require('dayjs');\nfunction giorniANatale(oggi) { return 19; }\nif (require.main === module) console.log(`Mancano ${giorniANatale(dayjs())} giorni a Natale`);\nmodule.exports = { giorniANatale };\n").unwrap();
        let request = "Scrivi un piccolo programma Node da riga di comando che usa la libreria dayjs per stampare quanti giorni mancano a Natale.";
        let task = json!({"language": "", "graphical": false, "desktop": false});
        for (level, backend) in [("protected", "protected"), ("ask", "protected"), ("open", "open")] {
            let rows = json!([
                {"step": 1, "phase": "command", "program": "sh", "command": "npm install dayjs 2>&1 | tail -3", "ok": true, "exit_code": 0, "backend": backend, "with_stdin": false, "stdout_head": "added 1 package in 1s\n"},
                {"step": 3, "phase": "command", "program": "sh", "command": "node main.js && node -e \"const {giorniANatale}=require('./main.js'); const dayjs=require('dayjs'); console.log('test 25/12:', giorniANatale(dayjs('2025-12-25')))\"", "ok": true, "exit_code": 0, "backend": backend, "with_stdin": false, "stdout_head": "Mancano 19 giorni a Natale\ntest 25/12: 0\n"},
                {"step": 4, "phase": "check", "origin": "finish", "profile": "node_check", "path": "main.js", "ok": true, "exit_code": 0}
            ]);
            let result = json!({"history": rows, "delivered_files": ["main.js", "package.json", "package-lock.json"], "acceptance": {}});
            let (said, how) = earendel_i18n::in_language(false, || headline(&dir, &result, &task, request, level == "open")).unwrap();
            assert!(said.contains("un programma da riga di comando in Node"), "{level}: {said}");
            assert!(said.contains("`node main.js`"), "{level}: {said}");
            // The card's «How to run it»: what the person types in their own Terminal.
            let how = how.expect("how to run it");
            assert!(how.contains(&format!("cd {}\n", dir.display())) && how.contains("\nnode main.js\n") && how.contains("Terminale"), "{level}: {how}");
        }
        // The same job on S2's copy at Protected: the package in build/ (the fenced level's copy), the run
        // `NODE_PATH=build/node_modules node main.js && date`; the person's Terminal needs the same NODE_PATH.
        std::fs::remove_dir_all(dir.join("node_modules")).unwrap();
        std::fs::rename(dir.join("package.json"), dir.join("build-package.json")).unwrap();
        std::fs::create_dir_all(dir.join("build/node_modules/dayjs")).unwrap();
        std::fs::rename(dir.join("build-package.json"), dir.join("build/package.json")).unwrap();
        let rows = json!([
            {"step": 2, "phase": "command", "program": "sh", "command": "NODE_PATH=build/node_modules node main.js && date", "ok": true, "exit_code": 0, "backend": "protected", "with_stdin": false, "stdout_head": "Mancano 19 giorni a Natale (2026-12-25).\nSun Dec  6 06:03:21 CET 2026\n"},
            {"step": 3, "phase": "check", "origin": "finish", "profile": "node_check", "path": "main.js", "ok": true, "exit_code": 0}
        ]);
        let result = json!({"history": rows, "delivered_files": ["main.js"], "acceptance": {}});
        let (said, how) = earendel_i18n::in_language(false, || headline(&dir, &result, &task, request, false)).unwrap();
        assert!(said.contains("un programma da riga di comando in Node") && said.contains("`NODE_PATH=build/node_modules node main.js`"), "{said}");
        let how = how.expect("how to run it");
        assert!(how.contains("\nNODE_PATH=build/node_modules node main.js\n"), "{how}");
        // A chain of runs, S2's copy at Protected again: each `node` finds the package copy.
        let rows = json!([{"step": 2, "phase": "command", "program": "sh", "command": "node main.js && node main.js --oggi 2026-12-25", "ok": true, "exit_code": 0, "backend": "protected", "with_stdin": false, "stdout_head": "Mancano 19 giorni a Natale.\nOggi è Natale!\n"}]);
        let result = json!({"history": rows, "delivered_files": ["main.js"], "acceptance": {}});
        let (said, _) = earendel_i18n::in_language(false, || headline(&dir, &result, &task, request, false)).unwrap();
        assert!(said.contains("`NODE_PATH=build/node_modules node main.js && NODE_PATH=build/node_modules node main.js --oggi 2026-12-25`"), "{said}");
        // No command, no «How to run it»: a list of build files is not how to run anything.
        let none = json!({"history": [], "delivered_files": ["main.js"], "acceptance": {}});
        let (_, how) = earendel_i18n::in_language(false, || headline(&dir, &none, &task, "Scrivi una libreria Node per le date.", false)).unwrap();
        assert!(how.as_deref().is_none_or(|h| h.contains("```")), "{how:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// rc.18 gate, point 9: «…mostrami l'output»: the job's run of the log counter printed a table, and
    /// the card showed it only inside «What Arc did», cut to its first line. The delivery now carries the
    /// run it quotes with all it printed (`Delivery.run`); a run that printed nothing carries none.
    #[test]
    fn a_delivered_programs_whole_output_goes_to_the_card() {
        let dir = std::env::temp_dir().join(format!("earendel-run-output-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("conteggio_log.py"), "import sys\nprint('x')\n").unwrap();
        std::fs::write(dir.join("esempio.log"), "INFO a\nERROR b\n").unwrap();
        // Longer than the 200 characters a row's `stdout_head` keeps (the live check's table stopped at «FINER»).
        let levels: String = ["DEBUG", "INFO", "NOTICE", "WARN", "ERROR", "CRIT", "ALERT", "EMERG", "AUDIT", "TRACE", "FINE", "FINER", "FINEST", "SEVERE", "CONFIG", "FATAL"]
            .iter().map(|l| format!("{l:<10}{:>6}\n", 1)).collect();
        let table = format!("Livello    Righe\n---------  -----\n{levels}Totale        16\n");
        let table = table.as_str();
        let task = json!({"language": "", "graphical": false, "desktop": false});
        let request = "Scrivi un programma Python che conta le righe di un file di log per livello e mostrami l'output.";
        let rows = json!([
            {"step": 2, "phase": "command", "program": "sh", "command": "python3 conteggio_log.py --help", "ok": true, "exit_code": 0, "backend": "open", "with_stdin": false, "stdout_head": "usage: conteggio_log.py [-h] file\n"},
            {"step": 3, "phase": "command", "program": "sh", "command": "python3 conteggio_log.py esempio.log", "ok": true, "exit_code": 0, "backend": "open", "with_stdin": false,
             "stdout_head": pycompat::text::head(&format!("\n{table}\n"), 200), "stdout_long": format!("\n{table}\n")},
            {"step": 4, "phase": "check", "origin": "finish", "profile": "python_check", "path": "conteggio_log.py", "ok": true, "exit_code": 0}
        ]);
        let result = json!({"history": rows, "delivered_files": ["conteggio_log.py", "esempio.log"], "acceptance": {}});
        for english in [false, true] {
            let (_, how, run) = earendel_i18n::in_language(english, || headline_and_run(&dir, &result, &task, request, true)).unwrap();
            let run = run.expect("the run the delivery quotes");
            assert_eq!(run.command, "python3 conteggio_log.py esempio.log");
            // The whole table, its columns as printed, not the one line the details quote.
            assert_eq!(run.output, table.trim_end());
            assert!(how.expect("how to run it").contains("`python3 conteggio_log.py esempio.log`"), "the same run as the details quote");
        }
        // A later run on a sample the job then removed prints the same header: the card keeps the quoted run's.
        let mut later = result.clone();
        later["history"].as_array_mut().unwrap().push(json!({"step": 5, "phase": "command", "program": "sh", "command": "python3 conteggio_log.py tolto.log", "ok": true, "exit_code": 0, "backend": "open", "with_stdin": false, "stdout_head": "Livello    Righe\n---------  -----\nDEBUG          9\n"}));
        let (_, _, run) = earendel_i18n::in_language(false, || headline_and_run(&dir, &later, &task, request, true)).unwrap();
        let run = run.expect("the run the delivery quotes");
        assert_eq!((run.command.as_str(), run.output.as_str()), ("python3 conteggio_log.py esempio.log", table.trim_end()));
        // A run that printed nothing quotes no run: no output on the card.
        let quiet = json!({"history": [
            {"step": 3, "phase": "command", "program": "sh", "command": "python3 conteggio_log.py esempio.log", "ok": true, "exit_code": 0, "backend": "open", "with_stdin": false, "stdout_head": ""}
        ], "delivered_files": ["conteggio_log.py"], "acceptance": {}});
        let (_, _, run) = earendel_i18n::in_language(false, || headline_and_run(&dir, &quiet, &task, request, true)).unwrap();
        assert_eq!(run, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// rc.18 walk (2026-12-10, eb7442658): Orione's chat 2 («Aggiungi a Orione un'opzione --en…») ran only
    /// «python3 orione.py; echo ---; python3 orione.py --en» and its card said «È un programma da riga di
    /// comando in Python.» with no command and no output, and offered progetto.zip, where chat 1 offered
    /// orione.py. That ZIP held ARC.md, the project memory chat 1 left, beside orione.py. The change's card
    /// shows the program's command and its own output as the first run's did, and hands over orione.py.
    #[test]
    fn a_change_jobs_card_shows_the_run_and_hands_over_the_one_program() {
        use super::single_file;
        let dir = std::env::temp_dir().join(format!("earendel-orione-change-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("build")).unwrap();
        let source = "import sys\nprint('Oggi è 10/12/2026')\nprint('Mancano 15 giorni a Natale.')\n";
        std::fs::write(dir.join("orione.py"), source).unwrap();
        std::fs::write(dir.join("ARC.md"), "# ARC.md\n").unwrap();
        let task = json!({"language": "", "graphical": false, "desktop": false});
        let request = "Aggiungi a Orione un'opzione --en che stampa le stesse due righe in inglese.";
        // The job's own run, as journal 20261210T120457122Z-a85e12a3 stream 3 holds it.
        let printed = "Oggi è 10/12/2026\nMancano 15 giorni a Natale.\n---\nToday is 10/12/2026\nThere are 15 days left until Christmas.\n";
        let rows = json!([
            {"step": 4, "phase": "command", "program": "sh", "command": "python3 orione.py; echo ---; python3 orione.py --en", "ok": true, "exit_code": 0, "backend": "open", "with_stdin": false, "stdout_head": printed},
            {"step": 6, "phase": "check", "origin": "finish", "profile": "python_check", "path": "", "ok": true, "exit_code": 0}
        ]);
        let result = json!({"history": rows, "delivered_files": ["ARC.md", "orione.py"], "acceptance": {}});
        // Chat 1's card, for the same program: its run was a plain `python3 orione.py`.
        let first = json!({"history": [
            {"step": 3, "phase": "command", "program": "sh", "command": "python3 orione.py", "ok": true, "exit_code": 0, "backend": "open", "with_stdin": false, "stdout_head": "Oggi è 10/12/2026\nMancano 15 giorni a Natale.\n"}
        ], "delivered_files": ["orione.py"], "acceptance": {}});
        for english in [false, true] {
            let (head, how, run) = earendel_i18n::in_language(english, || headline_and_run(&dir, &result, &task, request, true)).unwrap();
            let run = run.expect("the run the card shows");
            assert_eq!(run.command, "python3 orione.py");
            assert_eq!(run.output, "Oggi è 10/12/2026\nMancano 15 giorni a Natale.");
            let how = how.expect("how to run it");
            assert!(how.contains("```") && how.contains("python3 orione.py"), "{how}");
            let (head1, how1, _) = earendel_i18n::in_language(english, || headline_and_run(&dir, &first, &task, request, true)).unwrap();
            assert_eq!((head, Some(how)), (head1, how1), "the change's card reads as the first run's");
        }
        // The one program, not a ZIP of it and the project's memory.
        let one = single_file(&dir, &result, &task, request).expect("orione.py itself");
        assert_eq!((one.name.as_str(), one.data.as_slice()), ("orione.py", source.as_bytes()));
        assert!(!super::whole_project_too(&result), "the one program is the whole project: no ZIP beside it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// rc.18 walk 2026-12-10 (project «programma-da-riga», job 20261210T142231448Z-2d88355c): the project
    /// held natale.py and the clock page index.html of the job before; the next request asked for a window
    /// app and the job added pomodoro_timer.py alone. The card said «a web page: it opens by itself», handed
    /// over project.zip and opened the old page. The card is about what this job made or changed
    /// (`changed_files`): the window app, its command, the one file; no page to open. The page job before
    /// it (index.html added beside natale.py) hands over index.html, not the ZIP.
    #[test]
    fn the_card_is_about_the_files_this_job_made() {
        use super::{open_url, single_file};
        let dir = std::env::temp_dir().join(format!("earendel-card-this-job-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("build")).unwrap();
        let app = "#!/usr/bin/env python3\nimport tkinter as tk\n\nradice = tk.Tk()\nradice.title(\"Timer Pomodoro\")\nradice.mainloop()\n";
        std::fs::write(dir.join("pomodoro_timer.py"), app).unwrap();
        std::fs::write(dir.join("natale.py"), "print('Mancano 15 giorni a Natale.')\n").unwrap();
        std::fs::write(dir.join("index.html"), "<!DOCTYPE html>\n<title>Orologi Roma e Tokyo</title>\n").unwrap();
        std::fs::write(dir.join("ARC.md"), "# ARC.md\n\n## The file the person opens (a change they ask for goes in it)\nindex.html\n").unwrap();
        let task = json!({"language": "", "graphical": true, "desktop": false});
        let request = "Adesso fammi un'app per Mac con una finestra: un timer pomodoro da 25 minuti con i pulsanti Avvia e Pausa.";
        // The job's runs and its finish check, as its journal holds them (streams 1, 5, 8, 9, 10).
        let rows = json!([
            {"step": 2, "phase": "command", "program": "sh", "command": "python3 -c \"import tkinter; print(tkinter.TkVersion)\"", "ok": true, "exit_code": 0, "backend": "open", "with_stdin": false, "stdout_head": "8.5\n"},
            {"step": 7, "phase": "command", "program": "sh", "command": "cat > build/tk_probe.py <<'EOF'\nimport tkinter as tk\nr = tk.Tk()\nr.after(500, r.destroy)\nr.mainloop()\nEOF\nmkdir -p build && python3 build/tk_probe.py; echo \"exit=$?\"", "ok": true, "exit_code": 0, "backend": "open", "with_stdin": false, "stdout_head": "creo finestra...\nexit=0\n"},
            {"step": 11, "phase": "command", "program": "sh", "command": "python3 build/test_logica.py; echo \"exit=$?\"", "ok": true, "exit_code": 0, "backend": "open", "with_stdin": false, "stdout_head": "tick immediato: 00:02\nexit=0\n"},
            {"step": 12, "phase": "command", "program": "sh", "command": "python3 pomodoro_timer.py & APP_PID=$!; sleep 4; if kill -0 $APP_PID 2>/dev/null; then echo \"finestra aperta e app viva (pid $APP_PID)\"; kill $APP_PID; echo \"chiusa senza errori\"; else wait $APP_PID; echo \"app terminata con codice $?\"; fi", "ok": true, "exit_code": 0, "backend": "open", "with_stdin": false, "stdout_head": "finestra aperta e app viva (pid 81515)\nchiusa senza errori\n"},
            {"step": 13, "phase": "check", "origin": "finish", "profile": "python_check", "path": "pomodoro_timer.py", "ok": true, "exit_code": 0}
        ]);
        let result = json!({"history": rows, "delivered_files": ["index.html", "natale.py", "pomodoro_timer.py"], "changed_files": ["pomodoro_timer.py"], "acceptance": {}});
        for english in [false, true] {
            let (head, how, _) = earendel_i18n::in_language(english, || headline_and_run(&dir, &result, &task, request, true)).unwrap();
            let page = if english { "web page" } else { "pagina web" };
            let window = if english { "an app with a window" } else { "un’app con finestra" };
            assert!(!head.contains(page) && head.contains(window), "{head}");
            let how = how.expect("how to open it");
            assert!(how.contains("```") && how.contains("python3 pomodoro_timer.py"), "{how}");
        }
        assert_eq!(open_url(&dir, &result, request, true), None, "the old clock page is not this job's");
        let one = single_file(&dir, &result, &task, request).expect("pomodoro_timer.py itself");
        assert_eq!((one.name.as_str(), one.data.as_slice()), ("pomodoro_timer.py", app.as_bytes()));
        // Never the earlier jobs' files (coordinator, rc.18 b15 walk 2026-12-10): the window app alone.
        let mut added = result.clone();
        added["added_files"] = json!(["pomodoro_timer.py"]);
        let (files, zip) = super::handed_over(&dir, &added, &task, request, Vec::new(), false);
        assert_eq!((files.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), zip), (vec!["pomodoro_timer.py"], None));
        // Without the job's own list (an older result) the card reads the project as before.
        let mut older = result.clone();
        older.as_object_mut().unwrap().remove("changed_files");
        assert!(single_file(&dir, &older, &task, request).is_none(), "three sources: the ZIP");
        // The window run moved to the background after the wait and stopped at the job's end (a window
        // does not end by itself): its row is no failure of the delivered program.
        let mut moved = result.clone();
        moved["history"].as_array_mut().unwrap().push(json!({"step": 14, "phase": "command", "program": "sh", "command": "python3 pomodoro_timer.py",
            "ok": false, "exit_code": -9, "timed_out": true, "cancelled": false, "backend": "open", "with_stdin": false, "moved": true, "stdout_head": ""}));
        for english in [false, true] {
            let (head, how, _) = earendel_i18n::in_language(english, || headline_and_run(&dir, &moved, &task, request, true)).unwrap();
            let window = if english { "an app with a window" } else { "un’app con finestra" };
            assert!(head.contains(window) && !head.contains("-9") && !head.to_lowercase().contains("error") && !head.contains("errore"), "{head}");
            assert!(how.is_some_and(|how| how.contains("python3 pomodoro_timer.py")), "{head}");
        }

        // The page job before it: index.html added beside natale.py is a page, handed over as itself.
        std::fs::remove_file(dir.join("pomodoro_timer.py")).unwrap();
        let ask = "Ora fammi una pagina web con un grande orologio che mostra l'ora di Roma e di Tokyo, con un pulsante per passare al tema scuro.";
        let page = json!({"history": [{"step": 9, "phase": "check", "origin": "finish", "profile": "check_web", "path": "index.html", "ok": true}],
            "delivered_files": ["index.html", "natale.py"], "changed_files": ["index.html"], "acceptance": {}});
        let one = single_file(&dir, &page, &task, ask).expect("index.html itself");
        assert_eq!(one.name, "index.html");
        assert!(open_url(&dir, &page, ask, true).is_some(), "its page opens");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// rc.18 final walk 2026-12-10 (release build 017c57809): «Make me a Mac app with a window that rolls
    /// two dice when I press Roll.» The job started its window app with run_command background="true"
    /// (a history row of phase «background»), and that was the only run of it. The card said «Done. It is
    /// an app with a window.» and no command: a person did not know how to open it.
    #[test]
    fn a_window_app_started_in_the_background_says_how_to_open_it() {
        use super::headline_and_run;
        let dir = std::env::temp_dir().join(format!("earendel-window-bg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        std::fs::write(dir.join("main.py"), "import tkinter as tk\nroot = tk.Tk()\nroot.title('Two Dice')\nroot.mainloop()\n").unwrap();
        std::fs::write(dir.join("tests/test_dice.py"), "def test_roll():\n    assert True\n").unwrap();
        let task = json!({"language": "", "graphical": true, "desktop": false});
        let request = "Make me a Mac app with a window that rolls two dice when I press Roll.";
        let rows = json!([
            {"step": 2, "phase": "command", "program": "sh", "command": "python3 -c \"import tkinter; print(tkinter.TkVersion)\" 2>&1; python3 --version", "ok": true, "exit_code": 0, "backend": "open", "with_stdin": false, "stdout_head": "9.0\nPython 3.14.0\n"},
            {"step": 6, "phase": "background", "id": 1, "command": "python3 main.py"},
            {"step": 9, "phase": "check", "origin": "finish", "profile": "python_check", "path": "main.py", "ok": true, "exit_code": 0}
        ]);
        let result = json!({"history": rows, "delivered_files": ["main.py", "tests/test_dice.py"], "changed_files": ["main.py", "tests/test_dice.py"], "acceptance": {}});
        for english in [true, false] {
            let (head, how, _) = earendel_i18n::in_language(english, || headline_and_run(&dir, &result, &task, request, true)).unwrap();
            let how = how.unwrap_or_else(|| panic!("how to open it: {head}"));
            assert!(how.contains("```") && how.contains("python3 main.py"), "{how}");
        }
        // A background run that is no plain program run (a server chain, a pipe) is still not quoted.
        let mut piped = result.clone();
        piped["history"][1]["command"] = json!("python3 main.py | tee build/out.txt");
        let (_, how, _) = earendel_i18n::in_language(true, || headline_and_run(&dir, &piped, &task, request, true)).unwrap();
        assert!(!how.unwrap_or_default().contains("tee"), "a piped run is not how to open it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// rc.18 b15 walk 2026-12-10 (same project, release build e5626296d): the next request asked for a
    /// stopwatch window app; the job added cronometro.py and tests/test_cronometro.py beside natale.py,
    /// index.html and pomodoro_timer.py. The card named cronometro.py, but the file handed over was
    /// project.zip with all six files. What goes to the chat is this job's: the program the card names
    /// (its tests are no second program), never the earlier jobs' files. A job that adds several programs
    /// hands over a ZIP of those alone; a job that changes a file the project had hands over the project.
    #[test]
    fn the_handed_file_is_this_jobs_program_never_the_old_files() {
        use super::{handed_over, Archive};
        let dir = std::env::temp_dir().join(format!("earendel-handed-this-job-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        let app = "import tkinter as tk\nradice = tk.Tk()\nradice.title('Cronometro')\nradice.mainloop()\n";
        std::fs::write(dir.join("cronometro.py"), app).unwrap();
        std::fs::write(dir.join("tests/test_cronometro.py"), "def test_zero():\n    assert True\n").unwrap();
        std::fs::write(dir.join("natale.py"), "print('Mancano 15 giorni a Natale.')\n").unwrap();
        std::fs::write(dir.join("pomodoro_timer.py"), "import tkinter\n").unwrap();
        std::fs::write(dir.join("index.html"), "<!DOCTYPE html>\n<title>Orologi</title>\n").unwrap();
        std::fs::write(dir.join("ARC.md"), "# ARC.md\n").unwrap();
        let task = json!({"language": "", "graphical": true, "desktop": false});
        let request = "Ora fammi un'altra app per Mac con una finestra: un cronometro con i pulsanti Avvia, Stop e Azzera, che mostri minuti, secondi e decimi.";
        let names = |files: &[super::Made]| files.iter().map(|m| m.name.clone()).collect::<Vec<_>>();
        let delivered = json!(["cronometro.py", "index.html", "natale.py", "pomodoro_timer.py", "tests/test_cronometro.py"]);
        let result = json!({"history": [], "delivered_files": delivered, "changed_files": ["cronometro.py", "tests/test_cronometro.py"],
            "added_files": ["cronometro.py", "tests/test_cronometro.py"], "acceptance": {}});
        let (files, zip) = handed_over(&dir, &result, &task, request, Vec::new(), false);
        assert_eq!(names(&files), vec!["cronometro.py"], "the program the card names");
        assert_eq!(files[0].data, app.as_bytes());
        assert_eq!(zip, None, "no ZIP with the earlier jobs' files");

        // Two programs added beside the earlier ones: a ZIP of those two, nothing older in it.
        std::fs::write(dir.join("cronometro_cli.py"), "print('0:00.0')\n").unwrap();
        let two = json!({"history": [], "delivered_files": ["cronometro.py", "cronometro_cli.py", "index.html", "natale.py", "pomodoro_timer.py"],
            "changed_files": ["cronometro.py", "cronometro_cli.py"], "added_files": ["cronometro.py", "cronometro_cli.py"], "acceptance": {}});
        let (files, zip) = handed_over(&dir, &two, &task, request, Vec::new(), false);
        assert!(files.is_empty());
        assert_eq!(zip, Some(Archive::Only(vec!["cronometro.py".to_string(), "cronometro_cli.py".to_string()])));
        let (bytes, count) = super::archive_bytes(&dir, &result, zip.as_ref().unwrap()).expect("the ZIP of this job's files");
        assert_eq!(count, 2);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("cronometro_cli.py") && !text.contains("natale.py") && !text.contains("index.html"), "only this job's files");

        // A change to a program the project had: the project is the delivery, its ZIP after the file.
        let edit = json!({"history": [], "delivered_files": delivered, "changed_files": ["pomodoro_timer.py"], "added_files": [], "acceptance": {}});
        let (files, zip) = handed_over(&dir, &edit, &task, "Nel timer pomodoro aggiungi un pulsante Azzera.", Vec::new(), false);
        assert_eq!((names(&files), zip), (vec!["pomodoro_timer.py".to_string()], Some(Archive::Project)));

        // A new project of one program and its tests: the program, then the ZIP with its tests.
        let fresh = json!({"history": [], "delivered_files": ["cronometro.py", "tests/test_cronometro.py"],
            "changed_files": ["cronometro.py", "tests/test_cronometro.py"], "added_files": ["cronometro.py", "tests/test_cronometro.py"], "acceptance": {}});
        let (files, zip) = handed_over(&dir, &fresh, &task, request, Vec::new(), false);
        assert_eq!((names(&files), zip), (vec!["cronometro.py".to_string()], Some(Archive::Project)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 6a, rc.5: a delivery begins with 0.5's sentence, the host's headline and what was made, in the
    /// language it is written in; a job stopped at a limit says so first; a run-only job's is the
    /// headline and then Arc's answer, as 0.5's `run_only_text` (C4: a routine that asked a question
    /// showed «Done.» alone, its answer folded away).
    #[test]
    fn a_delivery_begins_with_the_hosts_sentence() {
        let dir = std::env::temp_dir().join(format!("earendel-headline-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "<p>hello</p>").unwrap();
        let task = json!({"language": "", "graphical": false, "desktop": false});
        let page = json!({"history": [], "delivered_files": ["index.html"], "acceptance": {}});
        let said = |english: bool, result: &Value| earendel_i18n::in_language(english, || headline(&dir, result, &task, "Make a page that says hello", true)).unwrap().0;
        let (it, en) = (said(false, &page), said(true, &page));
        assert!(it.starts_with("Fatto. È una pagina web"), "{it}");
        assert!(en.starts_with("Done. ") && en.contains("web page"), "{en}");
        let checked = json!({"history": [{"phase": "check", "origin": "finish", "profile": "check_web", "ok": true, "path": "index.html"}],
            "delivered_files": ["index.html"], "acceptance": {}});
        assert!(said(true, &checked).starts_with("Done. Open the file"), "{}", said(true, &checked));
        let limited = json!({"history": [], "delivered_files": ["index.html"], "acceptance": {"limit": "time_limit"}});
        assert!(said(true, &limited).starts_with("I stopped at the job's time limit"), "{}", said(true, &limited));
        // The card's state (1.58.0): the limit it stopped at; a quiet stop after passed checks and a
        // finished job have none.
        assert_eq!(super::limit_of(&limited).as_deref(), Some("time_limit"));
        assert_eq!(super::limit_of(&json!({"acceptance": {"limit": "turn_limit"}})).as_deref(), Some("turn_limit"));
        assert_eq!(super::limit_of(&json!({"acceptance": {"limit": "checks_passed_quiet"}})), None);
        assert_eq!(super::limit_of(&page), None);
        let run_only = json!({"history": [], "delivered_files": [], "run_only": true, "acceptance": {"state": "run_only"},
            "finish_summary": "Result: 7 passed, 0 failed.\n"});
        let answer = said(true, &run_only);
        assert!(answer.starts_with("Run only, as you asked:") && answer.ends_with(".\n\nResult: 7 passed, 0 failed.") && !answer.contains("web page"), "{answer}");
        let silent = json!({"history": [], "delivered_files": [], "run_only": true, "acceptance": {"state": "run_only"}});
        assert!(!said(true, &silent).contains('\n'), "no answer, the headline alone: {}", said(true, &silent));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 6d's G5: a chat's job is on the Agents board from its start, named by its conversation,
    /// and its row ends with the job's own outcome (never left «working» after a stop or failure).
    #[test]
    fn a_chats_job_is_on_the_board_until_it_ends_with_its_outcome() {
        let mut outcomes = Vec::new();
        for (status, error) in [(JobStatus::Delivered, None), (JobStatus::Stopped, None), (JobStatus::Failed, Some("engine: no answer"))] {
            let board = begin_board(Path::new("/P/chat/hello-abc123"), "conv-1", "job-1", "qwen3.6:35b-coding", "Write hello.py");
            assert!(board.running());
            assert!(earendel_job::agent_board::boards_where(|b| b.job_id() == "job-1").iter().any(|b| Arc::ptr_eq(b, &board)), "listed from its start");
            let tree = board.snapshot(earendel_job::jobs_host::monotonic());
            assert_eq!((tree["chat_id"].clone(), tree["goal"].clone(), tree["status"].clone()), (json!("conv-1"), json!("Write hello.py"), json!("working")));
            end_board(&board, status, error);
            assert!(!board.running());
            let tree = board.snapshot(earendel_job::jobs_host::monotonic());
            outcomes.push((tree["status"].as_str().unwrap().to_string(), tree["summary"].as_str().unwrap_or("").to_string()));
        }
        assert_eq!(outcomes[0].0, "done");
        assert_eq!(outcomes[1].0, "stopped");
        assert_eq!(outcomes[2], ("failed".to_string(), "engine: no answer".to_string()));
    }

    /// The chat's job takes the person's settings as the app's own jobs do (runtime_env
    /// `construct_job`, `configure_job`): helpers unless the Capacità page turned them off, builder
    /// parts up to «Sotto-agenti in parallelo» and the engine's slots, the turns of «Limiti di Arc».
    #[test]
    fn a_chats_job_reads_the_journal_it_wrote_not_an_older_one() {
        let dir = std::env::temp_dir().join(format!("earendel-job-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let journal = dir.join(earendel_job::journal::DIR);
        std::fs::create_dir_all(&journal).unwrap();
        std::fs::write(journal.join("old.jsonl"), "{}").unwrap();
        let started = std::time::SystemTime::now() + Duration::from_millis(5);
        assert_eq!(job_journal(&dir, started), None);
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(journal.join("new.jsonl"), "{}").unwrap();
        assert_eq!(job_journal(&dir, started), Some(journal.join("new.jsonl")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_chats_job_gets_the_context_line_with_today() {
        let dir = std::env::temp_dir();
        let arc = crate::arc_settings::ArcSettings::current();
        let line = crate::task_loop::runtime_env::job_context_line(&dir, "conv-1", true, true, "a game", "python");
        assert!(line.starts_with(&arc.today_line()), "{line}");
    }

    #[test]
    fn a_chats_job_takes_the_persons_helpers_and_limits() {
        let mut arc = crate::arc_settings::ArcSettings::from_value(&json!({"max_turns": 120, "max_helpers": 2}));
        assert_eq!(job_settings(&arc, true, 4), (true, 2, 120));
        assert_eq!(job_settings(&arc, false, 1), (false, 1, 120));
        arc.max_helpers = 0;
        assert_eq!(job_settings(&arc, true, 3).1, 1, "always one part at least");
    }

    /// Coordinator, rc.5: a new-chat job ran at «open» whatever the person chose in Settings (the job read
    /// only the bench's EARENDEL_TERMINAL, which the app never sets). Its spec now carries the person's
    /// level, as the Open WebUI chat's jobs run at; the bench's level wins only when it names one.
    #[test]
    fn a_chats_job_runs_at_the_persons_terminal_level() {
        let setting = |level: &str| crate::arc_settings::ArcSettings::from_value(&json!({"terminal_level": level}));
        for level in ["protected", "ask", "open"] {
            assert_eq!(job_level(&setting(level), None), level);
        }
        assert_eq!(job_level(&crate::arc_settings::ArcSettings::from_value(&json!({})), None), "open", "nothing set: open");
        assert_eq!(job_level(&setting("protected"), Some("")), "protected", "an empty bench level is none");
        assert_eq!(job_level(&setting("protected"), Some("open")), "open", "the bench names one");
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A restore, a data change or a recipe edit holds the host's admission while it writes a
    /// project: a chat's job waits for it, holds it while it starts, and gives up when the person
    /// stops the turn meanwhile.
    #[test]
    fn a_job_starts_only_when_the_host_admits_it() {
        assert!(matches!(wait_admission(None, || false), Some(None)), "no host, no gate");

        let gate = Arc::new(tokio::sync::Mutex::new(()));
        let held = gate.clone().try_lock_owned().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let g = gate.clone();
        let waiter = std::thread::spawn(move || {
            let got = wait_admission(Some(g), || false);
            tx.send(()).unwrap();
            got
        });
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "it waits while the admission is held");
        drop(held);
        rx.recv_timeout(Duration::from_secs(5)).expect("it starts once the admission is free");
        let guard = waiter.join().unwrap().expect("not stopped").expect("a guard");
        assert!(gate.try_lock().is_err(), "held while the job starts");
        drop(guard);
        assert!(gate.try_lock().is_ok());

        let held = gate.clone().try_lock_owned().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let g = gate.clone();
        let waiter = std::thread::spawn(move || wait_admission(Some(g), move || s.load(Ordering::SeqCst)).is_none());
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::SeqCst);
        assert!(waiter.join().unwrap(), "a stopped turn starts no job");
        drop(held);
    }
}

#[cfg(test)]
mod think_tests {
    use super::*;

    /// host-workspace's finding: Automatico was «on» for every message. Now the host decides per
    /// message, as the Open WebUI chat's Automatico does; a chosen level is kept as chosen.
    #[test]
    fn automatico_thinks_only_when_the_message_asks_for_it() {
        for auto in [None, Some("auto"), Some("")] {
            assert_eq!(think_for(auto, None, "Ciao!", false), json!(false), "{auto:?}: a greeting");
            assert_eq!(think_for(auto, None, "What is the capital of France?", false), json!(false), "{auto:?}: a short plain question");
            assert_eq!(think_for(auto, None, "Think carefully, step by step: compare two designs for a cache", false), json!(true), "{auto:?}: asked to reason");
            assert_eq!(think_for(auto, None, "Why does this function fail? def f(xs): return xs[0] / len(xs)", false), json!(true), "{auto:?}: code");
        }
        // A short question over a file or a delivered project reads it: not without reasoning.
        assert_eq!(think_for(None, None, "What is the total?", true), json!(true));
        // What the person chose stays.
        assert_eq!(think_for(Some("off"), Some("high"), "Think carefully, step by step: compare two designs", false), json!(false));
        assert_eq!(think_for(Some("high"), Some("low"), "Ciao!", false), json!("high"));
    }

    /// 6a's live loop, 2026-12-06: under «Auto · Qwen4 · High» a sum went out without thinking. Automatico
    /// holds the default the page shows before deciding per message; «spento» as a default is off.
    #[test]
    fn automatico_holds_the_default_the_page_shows() {
        let train = "Ho un treno alle 7:42 e ci metto 25 minuti a piedi. A che ora esco con 5 minuti di margine?";
        for auto in [None, Some("auto"), Some("")] {
            assert_eq!(think_for(auto, Some("high"), train, false), json!("high"), "{auto:?}");
            assert_eq!(think_for(auto, Some("spento"), "Think carefully, step by step: compare two designs", false), json!(false), "{auto:?}");
            assert_eq!(think_for(auto, Some("auto"), "Ciao!", false), json!(false), "{auto:?}: an Automatic default decides per message");
        }
    }
}

#[cfg(test)]
mod think_clock_tests {
    use super::ThinkClock;
    use std::time::{Duration, Instant};

    #[test]
    fn a_rounds_thinking_counts_from_when_it_was_sent_as_the_live_line_does() {
        // Five seconds of load and prompt reading, then a moment of reasoning: «Thought for 5 seconds».
        let sent = Instant::now().checked_sub(Duration::from_secs(5)).expect("the clock goes back 5 s");
        let mut clock = ThinkClock::new(sent);
        clock.think();
        let ms = clock.close().expect("it thought");
        assert!((5000..6000).contains(&ms), "{ms} ms");
        assert_eq!(clock.close(), None, "said once");
    }

    #[test]
    fn a_round_that_never_thought_says_nothing() {
        assert_eq!(ThinkClock::new(Instant::now()).close(), None);
    }
}

#[cfg(test)]
mod job_level_tests {
    use super::job_level_of;

    /// 0.5's jobs ran at the level the person chose in the chat (arc_settings `job_level`, «the one the
    /// person chose for it in the chat»); the 0.6 chat names its levels its own way («off», «low»,
    /// «on», «auto»), the job reads «spento», «effort:low», «acceso». Automatico is no choice: the
    /// person's setting for the model, else the engine's table.
    #[test]
    fn the_chats_level_is_the_jobs_level_in_the_jobs_words() {
        for (chat, job) in [
            (None, None),
            (Some(""), None),
            (Some("auto"), None),
            (Some("off"), Some("spento")),
            (Some("none"), Some("spento")),
            (Some("false"), Some("spento")),
            (Some("spento"), Some("spento")),
            (Some("on"), Some("acceso")),
            (Some("true"), Some("acceso")),
            (Some("acceso"), Some("acceso")),
            (Some("low"), Some("effort:low")),
            (Some("medium"), Some("effort:medium")),
            (Some("high"), Some("effort:high")),
            (Some("xhigh"), Some("effort:xhigh")),
            (Some("max"), Some("effort:max")),
            (Some("effort:low"), Some("effort:low")),
        ] {
            assert_eq!(job_level_of(chat).as_deref(), job, "{chat:?}");
        }
        // What the job then sends: the effort itself, off as false, on as true.
        use earendel_job::developer_tools::chosen_thinking;
        assert_eq!(job_level_of(Some("low")).as_deref().and_then(chosen_thinking), Some(serde_json::json!("low")));
        assert_eq!(job_level_of(Some("off")).as_deref().and_then(chosen_thinking), Some(serde_json::json!(false)));
        assert_eq!(job_level_of(Some("on")).as_deref().and_then(chosen_thinking), Some(serde_json::json!(true)));
    }
}

#[cfg(test)]
mod reasoning_tests {
    use super::*;

    /// B13: a job's model reasoned (13 KB in a Bauhaus job) and its card showed only step titles. Each of
    /// its turns' reasoning is a `thinking` step that grows while it thinks, as 0.5's live answer showed
    /// it (`developer_runtime::live`), written at most once a second and once more when the turn answers.
    #[test]
    fn each_turns_reasoning_is_a_step_that_grows_then_ends() {
        let start = Instant::now();
        let mut r = Reasoning::default();
        let mut seq = 0;
        let mut next = || {
            seq += 1;
            seq
        };
        let first = r.thinking("The page needs a grid. ", &mut next, 1_000, start).expect("the first words show at once");
        assert_eq!((first.seq, first.kind, first.status), (1, JobStepKind::Thinking, ToolStatus::Running));
        assert_eq!(first.title, "The page needs a grid.");
        assert!(r.thinking("Then a header.", &mut next, 1_100, start + Duration::from_millis(100)).is_none(), "not twice a second");
        let grown = r.thinking(" Then a footer.", &mut next, 2_200, start + Duration::from_millis(1200)).expect("a second later");
        assert_eq!(grown.seq, 1);
        assert_eq!(grown.detail.as_deref(), Some("The page needs a grid. Then a header. Then a footer."));
        let done = r.close().expect("the answer ends the turn's reasoning");
        assert_eq!((done.seq, done.status, done.at), (1, ToolStatus::Ok, 1_000));
        assert!(r.close().is_none(), "once");
        // The next turn's reasoning is a step of its own.
        let second = r.thinking("Now the tests.", &mut next, 5_000, start + Duration::from_secs(5)).unwrap();
        assert_eq!(second.seq, 2);
        // Control markers only: nothing to read, no step.
        let mut quiet = Reasoning::default();
        assert!(quiet.thinking("<|channel|>", &mut next, 6_000, start).is_none());
        assert!(quiet.close().is_none());
    }

    #[test]
    fn a_long_first_sentence_is_cut_for_the_title() {
        let mut r = Reasoning::default();
        let mut next = || 1;
        let long = "word ".repeat(60);
        let step = r.thinking(&long, &mut next, 0, Instant::now()).unwrap();
        assert!(step.title.chars().count() <= 121 && step.title.ends_with('…'), "{}", step.title);
    }
}

/// C7 (bug-060, Giuseppe's job of 2026-12-09): he asked for an animated illustration as a short video; the
/// job made it (an MP4 at the project's top, its 240 frames in build/frames), but the chat handed over only
/// the project's ZIP under «It is a project. To use it: …». 0.5 handed the file asked for to the chat as
/// itself (`hand_over_media`, `message_files`) and said «Ho creato …» in the headline.
#[cfg(test)]
mod made_file_tests {
    use super::{archive_too, file_headline, made_files};
    use serde_json::json;

    #[test]
    fn a_video_asked_for_is_handed_over_as_itself_and_named_in_the_headline() {
        let dir = std::env::temp_dir().join(format!("earendel-made-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("build/frames")).unwrap();
        let mp4 = [b"\x00\x00\x00\x18ftypmp42".as_slice(), &[0u8; 64]].concat();
        std::fs::write(dir.join("loop.mp4"), &mp4).unwrap();
        std::fs::write(dir.join("animate.py"), "print('frames')\n").unwrap();
        for n in 1..=12 {
            std::fs::write(dir.join(format!("build/frames/frame_{n:04}.png")), b"\x89PNG\r\n\x1a\n0000").unwrap();
        }
        let result = json!({"history": [], "delivered_files": ["animate.py", "loop.mp4"], "acceptance": {"state": "facts"}});
        let request = "Make a 10 second video of an animated geometric illustration";
        let made = made_files(&dir, std::time::UNIX_EPOCH, request, &result);
        let names: Vec<(&str, &str)> = made.iter().map(|m| (m.name.as_str(), m.media)).collect();
        assert_eq!(names, [("loop.mp4", "video/mp4")], "the video, never the frames it was made of");
        assert_eq!(made[0].data, mp4);
        let facts: Vec<String> = made.iter().map(|m| m.fact.clone()).collect();
        let head = earendel_i18n::in_language(true, || file_headline(&result, &facts)).unwrap();
        assert!(head.contains("loop.mp4") && !head.contains("It is a project"), "{head}");
        assert!(!archive_too(&made, crate::developer_runtime::answer::file_asked(request)), "the video is the answer, not the ZIP");
        assert!(archive_too(&[], true), "nothing made: the ZIP is the delivery");

        // A project that made a picture by the way, for a request that asks for no file: nothing handed over.
        assert!(made_files(&dir, std::time::UNIX_EPOCH, "Make a command-line tool that counts words in a file", &result).is_empty());
        // The ZIP of the sources is never one of the files made.
        std::fs::write(dir.join("project.zip"), b"PK\x03\x04").unwrap();
        assert!(made_files(&dir, std::time::UNIX_EPOCH, request, &result).iter().all(|m| m.name != "project.zip"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2026-12-10: the windows use_app saw go beside the delivery (the last three, as pictures), and are
    /// never taken for a file the request asked for; a path outside build/app-use is not read.
    #[test]
    fn the_windows_use_app_saw_go_beside_the_delivery_not_as_the_file_asked_for() {
        use super::app_screenshots;
        let dir = std::env::temp_dir().join(format!("earendel-app-shots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("build/app-use")).unwrap();
        let png = b"\x89PNG\r\n\x1a\n0000".to_vec();
        for n in 1..=4 {
            std::fs::write(dir.join(format!("build/app-use/{n:02}.png")), &png).unwrap();
        }
        std::fs::write(dir.join("build/app-use/05.jpg"), b"\xff\xd8\xff0000").unwrap();
        std::fs::write(dir.join("secret.png"), &png).unwrap();
        let result = json!({"delivered_files": ["app.py"], "app_screenshots": ["build/app-use/03.png", "build/app-use/04.png", "build/app-use/05.jpg", "secret.png", "build/app-use/../../secret.png"]});
        let shots = app_screenshots(&dir, &result);
        let names: Vec<(&str, &str)> = shots.iter().map(|m| (m.name.as_str(), m.media)).collect();
        assert_eq!(names, [("app-03.png", "image/png"), ("app-04.png", "image/png"), ("app-05.jpg", "image/jpeg")]);
        assert_eq!(shots[0].data, png);
        let request = "Make a window app that shows a picture of a cat";
        assert!(made_files(&dir, std::time::UNIX_EPOCH, request, &result).iter().all(|m| !m.name.starts_with("0")), "a screenshot is not the picture asked for");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// G2 (founder 2026-12-10, «all runs open, at most 5, as Hermes»): every distinct command the job ran
    /// after its last edit, each with its last 12 printed lines, in the order they first ran; a command
    /// run again keeps its latest output; runs before the last edit and refused ones are not there.
    #[test]
    fn the_runs_after_the_last_edit_go_on_the_card() {
        use super::runs_after_last_edit;
        let long: String = (1..=40).map(|n| format!("line {n}\n")).collect();
        let rows = json!([
            {"phase": "command", "command": "python3 app.py --old", "ok": true, "exit_code": 0, "stdout_head": "before"},
            {"phase": "tool", "tool": "write_file", "ok": true},
            {"phase": "command", "command": "python3 -m pytest -q", "ok": true, "exit_code": 1, "stdout_head": "1 failed"},
            {"phase": "tool", "tool": "apply_edit", "ok": false},
            {"phase": "tool", "tool": "apply_edit", "ok": true},
            {"phase": "command", "command": "python3 -m pytest -q", "ok": true, "exit_code": 0, "stdout_head": "first"},
            {"phase": "command", "command": "python3 app.py 80", "ok": true, "exit_code": 0, "stdout_head": &long[..200], "stdout_long": long},
            {"phase": "command_denied", "command": "rm -rf /"},
            {"phase": "command", "command": "python3   -m pytest -q", "ok": true, "exit_code": 0, "stdout_head": "3 passed\n"},
            {"phase": "command", "command": "python3 app.py", "ok": false, "exit_code": 2, "stdout_head": ""},
        ]);
        let runs = runs_after_last_edit(rows.as_array().unwrap());
        let shown: Vec<(&str, &str)> = runs.iter().map(|r| (r.command.as_str(), r.output.as_str())).collect();
        let tail: String = (29..=40).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
        assert_eq!(shown, [("python3 -m pytest -q", "3 passed"), ("python3 app.py 80", tail.as_str()), ("python3 app.py", "")]);
        assert_eq!(runs.iter().map(|r| r.exit_code).collect::<Vec<_>>(), [Some(0), Some(0), Some(2)]);
        assert!(runs_after_last_edit(&[json!({"phase": "tool", "tool": "write_file", "ok": true})]).is_empty());
        // `python3 -m unittest` reports on stderr: its lines are there, after what it printed.
        let unittest = json!([{"phase": "command", "command": "python3 -m unittest -v", "ok": true, "exit_code": 0, "stdout_head": "", "stderr_tail": "test_a ... ok\n\nRan 1 test in 0.001s\n\nOK\n"}]);
        assert_eq!(runs_after_last_edit(unittest.as_array().unwrap())[0].output, "test_a ... ok\n\nRan 1 test in 0.001s\n\nOK");
    }

    /// The page check_web last opened goes on the card too (Hermes put the page's screenshot in the chat,
    /// 2026-12-10), after the app windows; only the host's own build/web-check picture.
    #[test]
    fn the_page_check_web_saw_goes_beside_the_delivery() {
        use super::app_screenshots;
        let dir = std::env::temp_dir().join(format!("earendel-web-shot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("build/web-check")).unwrap();
        let png = b"\x89PNG\r\n\x1a\n0000".to_vec();
        std::fs::write(dir.join("build/web-check/screenshot.png"), &png).unwrap();
        std::fs::write(dir.join("secret.png"), &png).unwrap();
        let shots = app_screenshots(&dir, &json!({"web_screenshot": "build/web-check/screenshot.png"}));
        assert_eq!(shots.iter().map(|m| (m.name.as_str(), m.media)).collect::<Vec<_>>(), [("page.png", "image/png")]);
        assert!(app_screenshots(&dir, &json!({"web_screenshot": "secret.png"})).is_empty(), "only the host's own picture of the page");
        assert!(app_screenshots(&dir, &json!({})).is_empty(), "no check_web, nothing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// rc.17 walk (2026-12-09): a multiplication page that is one index.html came as project.zip with that
    /// one file inside. 0.5 handed over the project's one source file itself (`single_source`,
    /// `message_files`), the ZIP only for a project of several files or when the ZIP was asked for.
    #[test]
    fn a_refused_request_shows_a_sentence_not_its_code() {
        use super::refusal_sentence;
        let task = json!({"language": "python"});
        let text = "Crea il progetto nella cartella /Users/giuseppe/Progetti/budget, in Python.";
        earendel_i18n::FORCED.with(|f| f.set(Some(true)));
        let english = refusal_sentence("request_rejected: input_invalid", &task, text);
        earendel_i18n::FORCED.with(|f| f.set(Some(false)));
        let italian = refusal_sentence("request_rejected: input_invalid", &task, text);
        earendel_i18n::FORCED.with(|f| f.set(None));
        assert!(english.starts_with("Arc makes projects in its own folder"), "{english}");
        assert!(italian.starts_with("Arc crea i progetti nella propria cartella"), "{italian}");
        for shown in [&english, &italian] {
            assert!(!shown.contains("request_rejected") && !shown.contains("input_invalid"), "{shown}");
        }
        assert_eq!(refusal_sentence("the engine is not running", &task, text), "the engine is not running");
    }

    /// Live 2026-12-10 (fake engine, rc.18 branch): a job that reached the turn limit having written
    /// nothing showed «Failed» and «turn_limit» in red; one at the time limit would show
    /// «TimeoutError: developer_deadline». Its card says why it stopped, in the app's language, as 0.5's
    /// answer did (`developer_runtime::failure_text`); any other reason keeps its words.
    #[test]
    fn a_job_stopped_at_a_limit_without_files_says_why_not_its_code() {
        use super::stopped_sentence;
        let result = json!({"ok": false, "reason": "turn_limit", "history": []});
        let said = |english: bool, code: &str| earendel_i18n::in_language(english, || stopped_sentence(code, &result));
        assert_eq!(said(true, "turn_limit").as_deref(), Some("The work stopped before delivery: it used all the steps a job can take."));
        assert_eq!(said(false, "turn_limit").as_deref(), Some("Il lavoro si è fermato prima della consegna: ha usato tutti i passi che un lavoro può fare."));
        assert!(said(true, "developer_deadline").unwrap().contains("the work's total time ran out"));
        assert!(said(true, "no_tool_calls").unwrap().contains("without working on the project"));
        for code in ["turn_limit", "developer_deadline", "no_tool_calls", "correction_limit"] {
            let shown = said(true, code).unwrap();
            assert!(!shown.contains(code), "{shown}");
        }
        assert_eq!(said(true, "cloud_project_failed"), None, "another reason keeps its own words");
    }

    #[test]
    fn a_project_of_one_file_hands_over_that_file_not_its_zip() {
        use super::single_file;
        let dir = std::env::temp_dir().join(format!("earendel-single-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("build/web-check")).unwrap();
        let page = "<!doctype html><title>Multiplication Practice</title><input id=a>";
        std::fs::write(dir.join("index.html"), page).unwrap();
        std::fs::write(dir.join("build/web-check/screenshot.png"), b"\x89PNG\r\n\x1a\n0000").unwrap();
        let task = json!({"language": "", "graphical": false, "desktop": false});
        let result = json!({"history": [], "delivered_files": ["index.html"], "acceptance": {"state": "facts"}});
        let request = "I'd like a small web page for practising mental arithmetic with a running score";
        let one = single_file(&dir, &result, &task, request).expect("the page itself");
        assert_eq!((one.name.as_str(), one.media, one.data.as_slice()), ("index.html", "text/html", page.as_bytes()));
        assert!(!archive_too(std::slice::from_ref(&one), true), "the page stands for the ZIP");

        // Several sources: the ZIP, as 0.5.
        std::fs::write(dir.join("app.js"), "1").unwrap();
        let two = json!({"history": [], "delivered_files": ["index.html", "app.js"], "acceptance": {"state": "facts"}});
        assert!(single_file(&dir, &two, &task, request).is_none());
        // The ZIP asked for: the ZIP, as 0.5's `archive_requested`.
        assert!(single_file(&dir, &result, &task, "Build a Rust program with separate modules. Deliver the sources as a ZIP.").is_none());
        // A run-only job hands over no source.
        let run_only = json!({"run_only": true, "history": [], "delivered_files": ["index.html"], "acceptance": {"state": "facts"}});
        assert!(single_file(&dir, &run_only, &task, request).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
