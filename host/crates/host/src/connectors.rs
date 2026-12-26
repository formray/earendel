//! Connectors: Earendel as an MCP client of the services the person uses for software work.
//! The host talks to each vendor's official MCP server directly,
//! with no gateway in between, so only two parties see a call: this Mac and the service the
//! person connected.
//!
//! - The first five: GitHub (the official server, run locally over stdio with a personal access
//!   token), Linear, Atlassian, Sentry and Notion (their hosted servers over Streamable HTTP, with
//!   OAuth 2.1 and PKCE, [`oauth`]).
//! - Off by default: nothing is listed to the model, and nothing leaves the Mac, until the person
//!   turns a connector on in the app's Connettori page and authorizes it.
//! - Credentials live only in the macOS Keychain ([`keychain`]): never in a file, a log, the
//!   journal or Open WebUI's database. Open WebUI holds only a local key for the host's own MCP
//!   endpoint ([`open_webui_connection`]), worthless outside this Mac.
//! - A tool the service marks read-only (`readOnlyHint`) runs at once. Any other tool is a write:
//!   a job never runs one, and in the chat each write waits until the person allows that exact
//!   call on the Connettori page (once), unless they switched on writes without asking.
//! - Every call writes one line to `connectors-egress.jsonl`: service, tool, bytes each way,
//!   duration, outcome. Never the content or the credential.
//!
//! The chat reaches the connectors through `POST /earendel/mcp/connectors` ([`routes`]), an MCP
//! server Open WebUI calls with the local key; the developer job through `connector_read`
//! (`earendel_job::connector_tool`), read-only.
//!
//! - A local server (GitHub's) is installed from its pinned official release ([`install`]) and runs
//!   under `sandbox-exec`, reaching only its service's hosts through the host's proxy ([`sandbox`]).
//! - Each call is a line of the chat's status stack ([`Service::activity`]); a job's calls are in
//!   its own state (`connector_calls`).

mod delegated;
pub mod desktop;
pub mod install;
pub mod keychain;
pub mod mcp_client;
pub mod oauth;
pub mod routes;
pub mod sandbox;
#[cfg(test)]
mod tests;

use crate::language::{tr, trf};
use keychain::TokenStore;
use earendel_core::tool_search::words;
use mcp_client::{Client, McpError};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Where the host's own MCP endpoint for the chat lives (routes.rs).
pub const MCP_PATH: &str = "/earendel/mcp/connectors";
pub const ROUTE: &str = "/earendel/connectors";
pub const CALLBACK_PATH: &str = "/earendel/connectors/callback";
/// Open WebUI's id for the host's endpoint: tool ids read `server:mcp:earendel-connettori`.
pub const OPEN_WEBUI_ID: &str = "earendel-connettori";
/// The tool id a model's record and a chat carry for it in Open WebUI (`cloud_gate::cloud_tool_ids`).
pub const OPEN_WEBUI_TOOL_ID: &str = "server:mcp:earendel-connettori";
/// Separates the service from its tool in the names the chat sees (`linear__get_issue`).
pub const SEPARATOR: &str = "__";
/// One call to a service, connection included.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(45);
/// What a job reads of a result: text beyond this is cut, and the job is told.
pub const JOB_RESULT_CHARS: usize = 20_000;
/// A confirmation waits this long for the person.
const PENDING_TTL: Duration = Duration::from_secs(30 * 60);

/// How long a write waits for the person's answer: [`PENDING_TTL`], or less when the person chose
/// (Impostazioni › Sicurezza › Attesa dell'approvazione, 2 to 30 minutes). Never longer: an
/// unanswered request is a no. The tests keep the constant, whatever this Mac chose.
fn pending_ttl() -> Duration {
    if cfg!(test) {
        return PENDING_TTL;
    }
    pending_ttl_for(&crate::arc_settings::ArcSettings::current())
}

fn pending_ttl_for(settings: &crate::arc_settings::ArcSettings) -> Duration {
    PENDING_TTL.min(Duration::from_secs(settings.approval_minutes * 60))
}
/// An authorization started on the page must come back within this.
const FLOW_TTL: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, PartialEq)]
pub enum Transport {
    /// A hosted server over Streamable HTTP.
    Http { url: String },
    /// A local server over stdio, under `sandbox-exec`; its credential reaches it only in
    /// `token_env`, and the network only through the host's proxy, for `hosts` alone.
    Stdio { program: PathBuf, args: Vec<String>, token_env: String, hosts: Vec<(String, u16)> },
    /// A local server for an app on this Mac ([`desktop`]): no credential, no proxy; under
    /// `sandbox-exec` it reads `reads`, writes only `own` and connects only to `ports` on 127.0.0.1.
    Local { program: PathBuf, args: Vec<String>, env: Vec<(String, String)>, reads: Vec<PathBuf>, own: PathBuf, ports: Vec<u16> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// OAuth 2.1 with PKCE in the person's browser.
    OAuth,
    /// A token the person creates on the service's site and pastes in the page.
    Token,
    /// Nothing to authorize: an app on this Mac, reached on loopback.
    None,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Connector {
    pub id: String,
    pub title: String,
    /// One Italian sentence for the page.
    pub description: String,
    pub transport: Transport,
    pub auth: Auth,
    /// Where the person makes a token (Auth::Token).
    pub token_help: Option<String>,
    /// The app on this Mac it reaches ([`desktop::APPS`]): shown only when that app is installed.
    pub app: Option<String>,
}

/// Each connector's sentence for the page, by id: the catalog keeps the Italian, the page gets it in
/// Earendel's language when it is listed.
const DESCRIPTIONS: [(&str, &str); 7] = [
    ("github", "Issue, pull request e codice dei tuoi repository."),
    ("linear", "Issue, progetti e cicli del tuo spazio Linear."),
    ("atlassian", "Ticket Jira e pagine Confluence del tuo sito Atlassian."),
    ("sentry", "Errori e problemi registrati dai tuoi programmi."),
    ("notion", "Pagine e database del tuo spazio Notion."),
    ("unity", "Il progetto aperto in Unity: scena, oggetti, console; e, con il tuo sì, modifiche, script e codice C#."),
    ("blender", "La scena aperta in Blender: oggetti, materiali, file collegati; e, con il tuo sì, modifiche e codice Python."),
];

/// Titles written in Italian, shown in the app's language (6b's D.8); the others are names.
const TITLES: &[(&str, &str)] = &[("atlassian", "Jira e Confluence")];

impl Connector {
    /// The title as the person reads it, in the app's language.
    pub fn shown_title(&self) -> String {
        TITLES.iter().find(|(id, _)| *id == self.id).map_or_else(|| self.title.clone(), |(_, t)| tr(t).to_string())
    }
}

fn description(id: &str) -> String {
    DESCRIPTIONS.iter().find(|(i, _)| *i == id).map(|(_, d)| d.to_string()).unwrap_or_default()
}

/// The five built-in connectors. `support` is Earendel's Application Support.
pub fn catalog(support: &Path) -> Vec<Connector> {
    let http = |id: &str, title: &str, description: &str, url: &str| Connector {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        transport: Transport::Http { url: url.into() },
        auth: Auth::OAuth,
        token_help: None,
        app: None,
    };
    vec![
        Connector {
            id: "github".into(),
            title: "GitHub".into(),
            description: description("github"),
            transport: Transport::Stdio {
                program: support.join("connectors/bin/github-mcp-server"),
                args: vec!["stdio".into()],
                token_env: "GITHUB_PERSONAL_ACCESS_TOKEN".into(),
                hosts: vec![("api.github.com".into(), 443), ("uploads.github.com".into(), 443)],
            },
            auth: Auth::Token,
            token_help: Some("https://github.com/settings/personal-access-tokens".into()),
            app: None,
        },
        http("linear", "Linear", &description("linear"), "https://mcp.linear.app/mcp"),
        http("atlassian", TITLES[0].1, &description("atlassian"), "https://mcp.atlassian.com/v2/mcp"),
        http("sentry", "Sentry", &description("sentry"), "https://mcp.sentry.dev/mcp"),
        http("notion", "Notion", &description("notion"), "https://mcp.notion.com/mcp"),
        blender(support, desktop::Python::from_env()),
        unity(support, desktop::Python::from_env(), Path::new(&earendel_sandbox::workspace::home())),
    ]
}

/// Unity's connector: MCP for Unity's server under Earendel's Python, its own packages only
/// (desktop/unity.rs); `home` is the person's, where Unity writes its port files.
pub fn unity(support: &Path, python: Option<desktop::Python>, home: &Path) -> Connector {
    let layout = desktop::unity::Layout { root: mcp_client::server_dir(support, "unity") };
    let python = python.unwrap_or(desktop::Python { program: PathBuf::new(), site_packages: PathBuf::new() });
    Connector {
        id: "unity".into(),
        title: "Unity".into(),
        description: description("unity"),
        transport: Transport::Local {
            program: python.program.clone(),
            args: desktop::unity::args(&layout),
            env: desktop::unity::env(&layout, home),
            reads: vec![python.home(), layout.root.clone(), home.join(".unity-mcp")],
            own: layout.work(),
            ports: desktop::unity::PORTS.collect(),
        },
        auth: Auth::None,
        token_help: None,
        app: Some("unity".into()),
    }
}

/// Blender's connector: the official server of Blender Lab under Earendel's Python (desktop.rs).
/// Without that Python (a host run outside the app) it stays not installed.
pub fn blender(support: &Path, python: Option<desktop::Python>) -> Connector {
    let layout = desktop::Layout { root: mcp_client::server_dir(support, "blender") };
    let python = python.unwrap_or(desktop::Python { program: PathBuf::new(), site_packages: PathBuf::new() });
    Connector {
        id: "blender".into(),
        title: "Blender".into(),
        description: description("blender"),
        transport: Transport::Local {
            program: python.program.clone(),
            args: desktop::blender_args(&layout, &python),
            env: desktop::blender_env(),
            reads: vec![python.home(), python.site_packages.clone(), layout.root.clone()],
            own: layout.work(),
            ports: vec![desktop::BLENDER_PORT],
        },
        auth: Auth::None,
        token_help: None,
        app: Some("blender".into()),
    }
}

/// Tools of an app's server that are never offered, and those it calls read-only that write.
fn tool_policy(app: Option<&str>) -> (&'static [&'static str], &'static [&'static str]) {
    match app {
        Some("blender") => (desktop::BLENDER_HIDDEN, desktop::BLENDER_WRITES),
        Some("unity") => (desktop::unity::HIDDEN, &[]),
        _ => (&[], &[]),
    }
}

/// Tools of an app's server that Earendel counts as reads though the server does not, each checked
/// in the pinned source; with an argument and value for which the call is a write after all.
fn reviewed_reads(app: Option<&str>) -> &'static [(&'static str, Option<(&'static str, &'static str)>)] {
    match app {
        Some("unity") => desktop::unity::REVIEWED_READS,
        _ => &[],
    }
}

/// A call of a reviewed read whose arguments make it a write (`read_console` with `action: clear`).
fn write_by_arguments(app: Option<&str>, tool: &str, arguments: &Value) -> bool {
    reviewed_reads(app).iter().any(|(name, unless)| *name == tool && unless.is_some_and(|(key, value)| arguments.get(key).and_then(Value::as_str) == Some(value)))
}

/// Who asks for a call: a job may only read; the chat may write after the person's confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Chat,
    /// A job's read (`connector_read`): a write is refused.
    Job,
    /// A job's `connector_write`: every write waits for the person's yes on that exact call, even
    /// when the person lets the chat write to this service without asking.
    JobWrite,
}

/// Why a call did not run; `reason` is stable, `detail` is for a person (Italian).
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub reason: &'static str,
    pub detail: String,
    /// The confirmation the person must give (`confirmation_needed`).
    pub pending: Option<String>,
}

impl Refusal {
    fn new(reason: &'static str, detail: impl Into<String>) -> Refusal {
        Refusal { reason, detail: detail.into(), pending: None }
    }
}

/// A write waiting for the person.
#[derive(Debug, Clone)]
struct Pending {
    id: String,
    connector: String,
    tool: String,
    /// The exact call the person is asked about: a yes runs this call once, nothing else.
    arguments_hash: String,
    /// The arguments exactly as the page shows them: whole, invisible characters made visible.
    arguments: String,
    at: Instant,
    when: f64,
    /// The chat that made the call ("" for none): the app shows the card on it.
    chat: String,
}

/// One connector call a chat made, for its status stack.
#[derive(Debug, Clone)]
struct Activity {
    service: String,
    action: String,
    /// `ok`, `failed` or `pending` (waiting for the person).
    state: &'static str,
    at: Instant,
}

/// Lines a chat's status stack shows, and for how long after the call.
const ACTIVITY_LINES: usize = 8;
const ACTIVITY_TTL: Duration = Duration::from_secs(30 * 60);
/// A write with longer arguments is never put to the person: the card shows them whole or not at all.
const CONFIRMABLE_ARGUMENTS: usize = 4000;

/// An authorization the page started (OAuth `state` → what the callback needs).
#[derive(Debug, Clone)]
struct Flow {
    connector: String,
    verifier: String,
    client_id: String,
    token_endpoint: String,
    resource: String,
    at: Instant,
}

#[derive(Clone)]
struct StateReason {
    italian: String,
    english: String,
}

impl StateReason {
    fn new(render: impl Fn() -> String) -> Self {
        Self { italian: earendel_i18n::in_language(false, &render), english: earendel_i18n::in_language(true, render) }
    }

    fn selected(&self) -> &str {
        if earendel_i18n::english() { &self.english } else { &self.italian }
    }
}

#[derive(Default)]
struct State {
    /// `tools/list` per connector, as the service answered it.
    tools: HashMap<String, Vec<Value>>,
    /// The last failure per connector, for the page.
    errors: HashMap<String, StateReason>,
    pending: Vec<Pending>,
    /// Answers to pending writes (id → allowed, when), kept for [`PENDING_TTL`] so a waiting job
    /// reads them.
    answered: HashMap<String, (bool, Instant)>,
    /// The card's answer id and the reply of each answer taken with one (id → …), for a repeat
    /// (person_questions::answer_id); kept as long as `answered`.
    taken: HashMap<String, (String, Value)>,
    /// Writes the person allowed, each for one call within [`PENDING_TTL`]:
    /// (connector, tool, arguments hash, when).
    grants: Vec<(String, String, String, Instant)>,
    flows: HashMap<String, Flow>,
    /// The connector calls of each chat (by Open WebUI chat id).
    activity: HashMap<String, Vec<Activity>>,
    /// The apps found on this Mac, and when they were looked for ([`APPS_TTL`]).
    found: Option<(Instant, Vec<desktop::Found>)>,
}

/// How long a look at the installed apps holds: one page load asks for it many times.
const APPS_TTL: Duration = Duration::from_secs(10);

pub struct Service {
    support: PathBuf,
    store: Box<dyn TokenStore>,
    catalog: Vec<Connector>,
    /// The OAuth redirect: the host's callback on loopback.
    redirect: String,
    /// Real services are public: their addresses never resolve to this Mac (tests use loopback).
    public_only: bool,
    state: Mutex<State>,
    /// One live MCP session per connector; a call holds only its own connector's lock.
    clients: Mutex<HashMap<String, Arc<Mutex<Client>>>>,
    /// Where apps are looked for ([`desktop::roots`]); none, no desktop connector.
    app_roots: Vec<PathBuf>,
    /// The person's home, for the plans' paths.
    home: PathBuf,
}

impl Service {
    pub fn new(support: &Path, store: Box<dyn TokenStore>, catalog: Vec<Connector>, redirect: &str, public_only: bool) -> Service {
        Service {
            support: support.to_path_buf(),
            store,
            catalog,
            redirect: redirect.to_string(),
            public_only,
            state: Mutex::new(State::default()),
            clients: Mutex::new(HashMap::new()),
            app_roots: Vec::new(),
            home: PathBuf::from(earendel_sandbox::workspace::home()),
        }
    }

    /// Looks for the desktop connectors' apps under `roots`; `home` is where their preferences live.
    pub fn with_apps(mut self, roots: Vec<PathBuf>, home: &Path) -> Service {
        self.app_roots = roots;
        self.home = home.to_path_buf();
        self
    }

    /// The known apps installed on this Mac ([`desktop::find`]), looked for at most every [`APPS_TTL`].
    pub fn found_apps(&self) -> Vec<desktop::Found> {
        if let Some((at, found)) = &self.lock().found {
            if at.elapsed() < APPS_TTL {
                return found.clone();
            }
        }
        let found = desktop::find(&self.app_roots);
        self.lock().found = Some((Instant::now(), found.clone()));
        found
    }

    /// `GET /earendel/connectors/apps`: which known apps are installed (the first meeting asks it).
    pub fn apps(&self) -> Value {
        self.lock().found = None;
        desktop::listing(&self.found_apps())
    }

    /// The newest installed copy of a desktop connector's app.
    fn app_of(&self, connector: &Connector) -> Option<desktop::Found> {
        let id = connector.app.as_deref()?;
        self.found_apps().into_iter().find(|f| f.app.id == id)
    }

    /// A desktop connector exists for the person only while its app is installed.
    fn visible(&self, connector: &Connector) -> bool {
        connector.app.is_none() || self.app_of(connector).is_some()
    }

    fn layout(&self, connector: &Connector) -> desktop::Layout {
        desktop::Layout { root: self.app_root(connector) }
    }

    /// A desktop connector's folder (`connectors/<id>`).
    fn app_root(&self, connector: &Connector) -> PathBuf {
        mcp_client::server_dir(&self.support, &connector.id)
    }

    fn app_installed(&self, connector: &Connector) -> bool {
        connector.app.as_deref().is_some_and(|app| desktop::installed(app, &self.app_root(connector)))
    }

    /// A credential, or none needed.
    fn authorized(&self, connector: &Connector) -> bool {
        connector.auth == Auth::None || self.credential(&connector.id).is_some()
    }

    pub fn connector(&self, id: &str) -> Option<&Connector> {
        self.catalog.iter().find(|c| c.id == id)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    // -----------------------------------------------------------------------------------------
    // Settings (no secret: which connectors are on, which may write)

    fn settings_path(&self) -> PathBuf {
        self.support.join("connectors.json")
    }

    fn settings(&self) -> Value {
        std::fs::read(self.settings_path())
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}))
    }

    fn flag(&self, section: &str, id: &str) -> bool {
        self.settings().get(section).and_then(|s| s.get(id)).and_then(Value::as_bool).unwrap_or(false)
    }

    fn set_flag(&self, section: &str, id: &str, on: bool) -> Result<(), String> {
        let mut settings = self.settings();
        let map = settings.as_object_mut().expect("object");
        let entry = map.entry(section.to_string()).or_insert_with(|| json!({}));
        if !entry.is_object() {
            *entry = json!({});
        }
        entry.as_object_mut().expect("object").insert(id.to_string(), json!(on));
        write_private(&self.settings_path(), settings.to_string().as_bytes())
    }

    pub fn enabled(&self, id: &str) -> bool {
        self.flag("enabled", id)
    }

    pub fn writes_confirmed(&self, id: &str) -> bool {
        self.flag("writes", id)
    }

    /// Whether the person left a tool on (`tools.<connector>.<tool>` in the settings). Untouched,
    /// a read is on and a write is off: a write is offered only after the person ticks it. An app
    /// on this Mac is the exception: installing its connector was the person's choice to let Arc
    /// change it, so its writes are on, and each one still waits for their yes ([`Self::set_writes`]).
    pub fn tool_enabled(&self, id: &str, tool: &Value) -> bool {
        let name = tool.get("name").and_then(Value::as_str).unwrap_or("");
        let desktop = self.connector(id).is_some_and(|c| c.app.is_some());
        self.settings().get("tools").and_then(|t| t.get(id)).and_then(|t| t.get(name)).and_then(Value::as_bool).unwrap_or_else(|| desktop || read_only(tool))
    }

    /// The tick of one tool on the page.
    pub fn set_tool(&self, id: &str, tool: &str, on: bool) -> Result<Value, Refusal> {
        let connector = self.connector(id).ok_or_else(|| Refusal::new("unknown_connector", tr("Connettore sconosciuto.")))?.clone();
        if !self.tools(id)?.iter().any(|t| t.get("name").and_then(Value::as_str) == Some(tool)) {
            return Err(Refusal::new("unknown_tool", trf!("{} non ha lo strumento «{}».", connector.shown_title(), tool)));
        }
        let mut settings = self.settings();
        let map = settings.as_object_mut().expect("object");
        let section = map.entry("tools".to_string()).or_insert_with(|| json!({}));
        if !section.is_object() {
            *section = json!({});
        }
        let entry = section.as_object_mut().expect("object").entry(id.to_string()).or_insert_with(|| json!({}));
        if !entry.is_object() {
            *entry = json!({});
        }
        entry.as_object_mut().expect("object").insert(tool.to_string(), json!(on));
        write_private(&self.settings_path(), settings.to_string().as_bytes()).map_err(|e| Refusal::new("write_failed", e))?;
        self.publish_chat_state();
        Ok(self.row(&connector))
    }

    // -----------------------------------------------------------------------------------------
    // Credentials (Keychain only)

    fn credential(&self, id: &str) -> Option<Value> {
        self.store.get(id).and_then(|text| serde_json::from_str::<Value>(&text).ok()).filter(|c| c.get("access_token").and_then(Value::as_str).is_some_and(|t| !t.is_empty()))
    }

    fn save_credential(&self, id: &str, credential: &Value) -> Result<(), String> {
        self.store.set(id, &credential.to_string())
    }

    /// The program a stdio connector runs is on this Mac.
    fn installed(&self, connector: &Connector) -> bool {
        match &connector.transport {
            Transport::Stdio { program, .. } => program.is_file(),
            Transport::Local { program, .. } => program.is_file() && self.app_installed(connector),
            Transport::Http { .. } => true,
        }
    }

    /// `off`, `needs_auth`, `unavailable` or `connected`, with the reason a person reads.
    pub fn state_of(&self, connector: &Connector) -> (&'static str, Option<String>) {
        let (state, reason) = self.state_with_reason(connector);
        (state, reason.map(|r| r.selected().to_string()))
    }

    fn state_with_reason(&self, connector: &Connector) -> (&'static str, Option<StateReason>) {
        if !self.enabled(&connector.id) {
            return ("off", None);
        }
        if !self.visible(connector) {
            return ("unavailable", Some(StateReason::new(|| trf!("{} non è installato su questo Mac.", connector.shown_title()))));
        }
        if !self.installed(connector) {
            if let Transport::Local { program, .. } = &connector.transport {
                if !program.is_file() && self.app_installed(connector) {
                    return ("unavailable", Some(StateReason::new(|| tr("Manca il Python di Earendel: riapri l'app.").into())));
                }
            }
            return ("unavailable", Some(StateReason::new(|| tr("Il programma del connettore non è ancora installato su questo Mac.").into())));
        }
        if !self.authorized(connector) {
            return ("needs_auth", None);
        }
        match self.lock().errors.get(&connector.id) {
            Some(error) => ("unavailable", Some(error.clone())),
            None => ("connected", None),
        }
    }

    /// The connectors the chat cannot use yet, with what the person does about each: the chat's filter
    /// adds that sentence when a question names the service (final22: with GitHub not connected, a
    /// question about a repository went to the web search and nobody said a connector existed).
    pub fn chat_state(&self) -> Value {
        let rows: Vec<Value> = self
            .catalog
            .iter()
            .filter(|c| self.visible(c))
            .filter_map(|c| {
                let (state, reason) = self.state_with_reason(c);
                if state == "connected" {
                    return None;
                }
                // Both languages: the chat's filter reads the one of the app's language at each
                // request, so a language change needs no new state file.
                let how_in = |english: bool| {
                    earendel_i18n::in_language(english, || {
                        let place = tr("Impostazioni › Connessioni › Connettori");
                        match state {
                            "off" => trf!("{} ha un connettore in Earendel, ora spento: accendilo in {} e potrò leggere da {} in questa chat.", c.shown_title(), place, c.shown_title()),
                            "needs_auth" => trf!("Il connettore {} è acceso ma non collegato: collegalo in {}.", c.shown_title(), place),
                            _ => trf!("Il connettore {} non è disponibile ora: {}", c.shown_title(), reason.as_ref().map(|r| r.selected().to_string()).unwrap_or_else(|| trf!("controlla {}.", place))),
                        }
                    })
                };
                let (how, how_en) = (how_in(false), how_in(true));
                let mut names = vec![c.id.clone()];
                names.extend(words(&c.title).into_iter().filter(|w| w.chars().count() >= 3));
                names.dedup();
                Some(json!({"id": c.id, "title": c.shown_title(), "state": state, "words": names, "how": how, "how_en": how_en}))
            })
            .collect();
        json!({"connectors": rows})
    }

    /// Writes [`Self::chat_state`] where the chat reads it ([`chat_state_path`]).
    pub fn publish_chat_state(&self) {
        let path = chat_state_path(&self.support);
        let _ = write_private(&path, self.chat_state().to_string().as_bytes());
    }

    fn connected(&self, connector: &Connector) -> bool {
        self.enabled(&connector.id) && self.visible(connector) && self.installed(connector) && self.authorized(connector)
    }

    // -----------------------------------------------------------------------------------------
    // The page

    /// `GET /earendel/connectors`.
    pub fn listing(&self) -> Value {
        self.publish_chat_state();
        let rows: Vec<Value> = self.catalog.iter().filter(|c| self.visible(c)).map(|c| self.row(c)).collect();
        let apps = desktop::listing(&self.found_apps());
        let now = Instant::now();
        let mut state = self.lock();
        state.pending.retain(|p| now.duration_since(p.at) < pending_ttl());
        let pending: Vec<Value> = state
            .pending
            .iter()
            .map(|p| {
                let title = self.connector(&p.connector).map(|c| c.shown_title()).unwrap_or_default();
                let left = pending_ttl().saturating_sub(now.duration_since(p.at)).as_secs();
                json!({"id": p.id, "connector": p.connector, "connector_title": title, "tool": p.tool, "arguments": p.arguments, "at": p.when,
                       "chat_id": p.chat, "seconds_left": left})
            })
            .collect();
        json!({"connectors": rows, "pending": pending, "apps": apps["apps"]})
    }

    pub fn row(&self, connector: &Connector) -> Value {
        let (state, reason) = self.state_of(connector);
        let tools = self.lock().tools.get(&connector.id).cloned().unwrap_or_default();
        let reads = tools.iter().filter(|t| read_only(t)).count();
        // One tick per tool, as the service listed them.
        let ticks: Vec<Value> = tools
            .iter()
            .filter_map(|t| {
                let name = t.get("name").and_then(Value::as_str)?;
                let description: String = t.get("description").and_then(Value::as_str).unwrap_or("").chars().take(160).collect();
                Some(json!({"name": name, "description": description, "write": !read_only(t), "on": self.tool_enabled(&connector.id, t)}))
            })
            .collect();
        let mut row = json!({
            "id": connector.id,
            "title": connector.shown_title(),
            "description": DESCRIPTIONS.iter().find(|(id, _)| *id == connector.id).map_or(connector.description.as_str(), |(_, d)| tr(d)),
            "auth": match connector.auth { Auth::OAuth => "oauth", Auth::Token => "token", Auth::None => "none" },
            "token_help": connector.token_help,
            "enabled": self.enabled(&connector.id),
            "state": state,
            "reason": reason,
            "writes_confirmed": self.writes_confirmed(&connector.id),
            "tools_read": reads,
            "tools_write": tools.len() - reads,
            "tools": ticks,
            // A local server the page can install, from its pinned official release (install.rs).
            "installable": self.pin(connector).is_some() && !self.installed(connector),
            "install_version": self.pin(connector).map(|p| p.version),
            "kind": if connector.app.is_some() { "desktop" } else { "service" },
        });
        if let (Some(found), Some(app)) = (self.app_of(connector), connector.app.as_deref()) {
            let root = self.app_root(connector);
            row["app"] = json!({"path": found.path.display().to_string(), "version": found.version});
            row["installable"] = json!(!self.app_installed(connector));
            row["install_version"] = json!(desktop::offered_version(app));
            row["installed_version"] = json!(desktop::installed_version(app, &root));
            row["install_plan"] = self.plan(connector, &found, None).map(|p| p.json()).unwrap_or(Value::Null);
            if app == "unity" {
                // A plan exists only for a project: the page asks which one first.
                let layout = desktop::unity::Layout { root };
                row["needs_project"] = json!(true);
                row["projects"] = json!(desktop::unity::hub_projects(&self.home).iter().map(|p| p.json()).collect::<Vec<_>>());
                row["installed_projects"] = json!(layout.projects());
            }
        }
        row
    }

    /// What installing a desktop connector does, for the person to read before saying yes; Unity's
    /// is for one project.
    fn plan(&self, connector: &Connector, found: &desktop::Found, project: Option<&desktop::unity::Project>) -> Option<desktop::Plan> {
        let root = self.app_root(connector);
        match (connector.app.as_deref(), project) {
            (Some("blender"), _) => Some(desktop::blender_plan(found, &root, &self.home)),
            (Some("unity"), Some(project)) => Some(desktop::unity::plan(found, project, &root, &self.home, self.app_installed(connector))),
            _ => None,
        }
    }

    /// `POST /earendel/connectors/{id}/plan` `{"project"}`: the plan for adding Unity's connector to
    /// that project, for the page to show.
    pub fn plan_for(&self, id: &str, project: &str) -> Result<Value, Refusal> {
        let connector = self.connector(id).ok_or_else(|| Refusal::new("unknown_connector", tr("Connettore sconosciuto.")))?.clone();
        let found = self.app_of(&connector).ok_or_else(|| Refusal::new("app_missing", trf!("{} non è installato su questo Mac.", connector.shown_title())))?;
        let project = desktop::unity::project(Path::new(project)).map_err(|e| Refusal::new("not_a_project", e))?;
        let plan = self.plan(&connector, &found, Some(&project)).ok_or_else(|| Refusal::new("nothing_to_install", tr("Questo connettore non chiede un progetto.")))?;
        let mut out = plan.json();
        out["project"] = project.json();
        Ok(out)
    }

    /// The pinned release of a connector's local program (GitHub's).
    fn pin(&self, connector: &Connector) -> Option<&'static install::Pin> {
        match &connector.transport {
            Transport::Stdio { program, .. } if program.file_name().is_some_and(|n| n == "github-mcp-server") => Some(install::github_pin()),
            _ => None,
        }
    }

    /// Installs a connector's local program from its pinned release (the person asked on the page).
    pub fn install(&self, id: &str, confirm: Option<&str>, project: Option<&str>) -> Result<Value, Refusal> {
        self.install_with(id, confirm, project, &install::download, &desktop::run_blender)
    }

    /// For a desktop connector, `confirm` must be the token of the plan the page showed
    /// ([`desktop::Plan::token`]): without it, or with another, nothing is downloaded or run.
    pub fn install_with(
        &self,
        id: &str,
        confirm: Option<&str>,
        project: Option<&str>,
        fetch: &dyn Fn(&str) -> Result<Vec<u8>, String>,
        runner: desktop::Runner,
    ) -> Result<Value, Refusal> {
        let connector = self.connector(id).ok_or_else(|| Refusal::new("unknown_connector", tr("Connettore sconosciuto.")))?.clone();
        if connector.app.is_some() {
            return self.install_desktop(&connector, confirm, project, fetch, runner);
        }
        let pin = self.pin(&connector).ok_or_else(|| Refusal::new("nothing_to_install", tr("Questo connettore non ha un programma da installare.")))?;
        let Transport::Stdio { program, .. } = &connector.transport else { unreachable!("a pin is only for stdio") };
        let bin = program.parent().ok_or_else(|| Refusal::new("install_failed", tr("Cartella non valida.")))?;
        install::install(pin, bin, fetch).map_err(|e| Refusal::new("install_failed", trf!("Installazione non riuscita: {}", e)))?;
        self.drop_client(id);
        self.lock().errors.remove(id);
        self.publish_chat_state();
        Ok(self.row(&connector))
    }

    fn install_desktop(
        &self,
        connector: &Connector,
        confirm: Option<&str>,
        project: Option<&str>,
        fetch: &dyn Fn(&str) -> Result<Vec<u8>, String>,
        runner: desktop::Runner,
    ) -> Result<Value, Refusal> {
        let found = self.app_of(connector).ok_or_else(|| Refusal::new("app_missing", trf!("{} non è installato su questo Mac.", connector.shown_title())))?;
        let project = match (connector.app.as_deref(), project) {
            (Some("unity"), Some(path)) => Some(desktop::unity::project(Path::new(path)).map_err(|e| Refusal::new("not_a_project", e))?),
            (Some("unity"), None) => return Err(Refusal::new("project_required", tr("Scegli il progetto Unity in cui aggiungere il connettore."))),
            _ => None,
        };
        let plan = self.plan(connector, &found, project.as_ref()).ok_or_else(|| Refusal::new("nothing_to_install", tr("Questo connettore non si installa ancora.")))?;
        if confirm != Some(plan.token().as_str()) {
            return Err(Refusal::new("confirmation_required", tr("Prima leggi cosa farà l'installazione e conferma.")));
        }
        let root = self.app_root(connector);
        let installed = match project {
            Some(project) => desktop::unity::install(&project, &desktop::unity::Layout { root }, &self.home, fetch),
            None => desktop::install_blender(&found, &self.layout(connector), fetch, runner),
        };
        installed.map_err(|e| Refusal::new("install_failed", trf!("Installazione non riuscita: {}", e)))?;
        self.drop_client(&connector.id);
        self.lock().errors.remove(&connector.id);
        self.set_flag("enabled", &connector.id, true).map_err(|e| Refusal::new("write_failed", e))?;
        self.publish_chat_state();
        Ok(self.row(connector))
    }

    /// Takes a desktop connector's add-on out of its app and deletes the connector's folder.
    pub fn uninstall(&self, id: &str) -> Result<Value, Refusal> {
        self.uninstall_with(id, &desktop::run_blender)
    }

    pub fn uninstall_with(&self, id: &str, runner: desktop::Runner) -> Result<Value, Refusal> {
        let connector = self.connector(id).ok_or_else(|| Refusal::new("unknown_connector", tr("Connettore sconosciuto.")))?.clone();
        if connector.app.is_none() {
            return Err(Refusal::new("nothing_to_install", tr("Questo connettore non ha niente da disinstallare.")));
        }
        self.drop_client(id);
        let removed = match connector.app.as_deref() {
            Some("unity") => desktop::unity::uninstall(&desktop::unity::Layout { root: self.app_root(&connector) }),
            _ => desktop::uninstall_blender(self.app_of(&connector).as_ref(), &self.layout(&connector), runner),
        };
        removed.map_err(|e| Refusal::new("uninstall_failed", trf!("Disinstallazione non riuscita: {}", e)))?;
        self.set_flag("enabled", id, false).map_err(|e| Refusal::new("write_failed", e))?;
        let mut state = self.lock();
        state.tools.remove(id);
        state.errors.remove(id);
        drop(state);
        self.publish_chat_state();
        Ok(self.row(&connector))
    }

    pub fn set_enabled(&self, id: &str, on: bool) -> Result<Value, Refusal> {
        let connector = self.connector(id).ok_or_else(|| Refusal::new("unknown_connector", tr("Connettore sconosciuto.")))?.clone();
        self.set_flag("enabled", id, on).map_err(|e| Refusal::new("write_failed", e))?;
        if !on {
            self.drop_client(id);
        }
        self.publish_chat_state();
        Ok(self.row(&connector))
    }

    pub fn set_writes(&self, id: &str, on: bool) -> Result<Value, Refusal> {
        let connector = self.connector(id).ok_or_else(|| Refusal::new("unknown_connector", tr("Connettore sconosciuto.")))?.clone();
        if on && connector.app.is_some() {
            // In an app a write may be any code: each one is shown to the person first.
            return Err(Refusal::new("always_confirmed", trf!("Con {} ogni modifica passa dalla tua conferma.", connector.shown_title())));
        }
        self.set_flag("writes", id, on).map_err(|e| Refusal::new("write_failed", e))?;
        self.publish_chat_state();
        Ok(self.row(&connector))
    }

    /// A token pasted on the page (Auth::Token): kept in the Keychain, then the tools are read.
    pub fn set_token(&self, id: &str, token: &str) -> Result<Value, Refusal> {
        let connector = self.connector(id).ok_or_else(|| Refusal::new("unknown_connector", tr("Connettore sconosciuto.")))?.clone();
        let token = token.trim();
        if connector.auth != Auth::Token {
            return Err(Refusal::new("oauth_connector", tr("Questo connettore si collega dal browser.")));
        }
        if token.is_empty() || token.len() > 4096 || token.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(Refusal::new("invalid_token", tr("Il token non è valido.")));
        }
        self.save_credential(id, &json!({"access_token": token})).map_err(|e| Refusal::new("keychain_failed", e))?;
        self.set_flag("enabled", id, true).map_err(|e| Refusal::new("write_failed", e))?;
        self.drop_client(id);
        self.lock().errors.remove(id);
        let _ = self.tools(id);
        self.publish_chat_state();
        Ok(self.row(&connector))
    }

    /// Forgets the credential (Keychain) and the session; the connector stays as switched.
    pub fn disconnect(&self, id: &str) -> Result<Value, Refusal> {
        let connector = self.connector(id).ok_or_else(|| Refusal::new("unknown_connector", tr("Connettore sconosciuto.")))?.clone();
        self.store.delete(id);
        self.drop_client(id);
        let mut state = self.lock();
        state.tools.remove(id);
        state.errors.remove(id);
        drop(state);
        self.publish_chat_state();
        Ok(self.row(&connector))
    }

    /// The person's answer to a pending write. A yes allows exactly that call (same service, tool
    /// and arguments) once; writes without asking stay a separate switch (`writes`).
    pub fn answer_pending(&self, pending: &str, allow: bool) -> Result<Value, Refusal> {
        self.answer_pending_keyed(pending, allow, None)
    }

    /// The same, with the card's answer id: a repeat of an answer already taken with that id gets
    /// its reply again (`"repeat": true`), not «not found».
    pub fn answer_pending_keyed(&self, pending: &str, allow: bool, key: Option<&str>) -> Result<Value, Refusal> {
        let mut state = self.lock();
        let now = Instant::now();
        state.pending.retain(|p| now.duration_since(p.at) < pending_ttl());
        state.answered.retain(|_, (_, at)| now.duration_since(*at) < PENDING_TTL);
        let State { answered, taken, .. } = &mut *state;
        taken.retain(|id, _| answered.contains_key(id));
        if let Some(row) = crate::person_questions::repeat(&state.taken.get(pending).cloned(), key) {
            return Ok(row);
        }
        let index = state.pending.iter().position(|p| p.id == pending).ok_or_else(|| Refusal::new("not_found", tr("La richiesta non c'è più.")))?;
        let found = state.pending.remove(index);
        if allow {
            state.grants.push((found.connector.clone(), found.tool.clone(), found.arguments_hash.clone(), now));
        }
        state.answered.insert(found.id.clone(), (allow, now));
        let row = json!({"id": found.id, "connector": found.connector, "allowed": allow});
        if let Some(key) = key {
            state.taken.insert(found.id.clone(), (key.to_string(), row.clone()));
        }
        Ok(row)
    }

    // -----------------------------------------------------------------------------------------
    // OAuth

    /// Starts an authorization: the URL the app opens in the person's browser.
    pub fn authorize(&self, id: &str) -> Result<String, Refusal> {
        let connector = self.connector(id).ok_or_else(|| Refusal::new("unknown_connector", tr("Connettore sconosciuto.")))?.clone();
        let Transport::Http { url } = &connector.transport else {
            return Err(Refusal::new("token_connector", tr("Questo connettore usa un token.")));
        };
        if connector.auth != Auth::OAuth {
            return Err(Refusal::new("token_connector", tr("Questo connettore usa un token.")));
        }
        let endpoints = oauth::discover(url, self.public_only).map_err(|e| Refusal::new("discovery_failed", trf!("Il servizio non risponde: {}", e)))?;
        let client_id = oauth::register(&endpoints, &self.redirect, self.public_only)
            .map_err(|e| Refusal::new("registration_failed", trf!("Il servizio non ha registrato Earendel: {}", e)))?;
        let verifier = oauth::verifier();
        let state_key = oauth::random_token(32);
        let link = oauth::authorize_url(&endpoints, &client_id, &self.redirect, &oauth::challenge(&verifier), &state_key, url);
        self.set_flag("enabled", id, true).map_err(|e| Refusal::new("write_failed", e))?;
        let mut state = self.lock();
        let now = Instant::now();
        state.flows.retain(|_, f| now.duration_since(f.at) < FLOW_TTL);
        state.flows.insert(
            state_key,
            Flow { connector: id.to_string(), verifier, client_id, token_endpoint: endpoints.token, resource: url.clone(), at: now },
        );
        Ok(link)
    }

    /// The person refused on the service's page: the authorization ends there.
    pub fn abandon(&self, state_key: &str) {
        self.lock().flows.remove(state_key);
    }

    /// The browser came back: the code becomes a credential in the Keychain. Only a `state` this
    /// host issued in the last minutes is accepted, once.
    pub fn finish(&self, state_key: &str, code: &str) -> Result<String, Refusal> {
        let flow = {
            let mut state = self.lock();
            let flow = state.flows.remove(state_key).ok_or_else(|| Refusal::new("unknown_state", tr("Autorizzazione scaduta o non riconosciuta: riprova dalla pagina Connettori.")))?;
            if flow.at.elapsed() >= FLOW_TTL {
                return Err(Refusal::new("unknown_state", tr("Autorizzazione scaduta: riprova dalla pagina Connettori.")));
            }
            flow
        };
        let credential = oauth::exchange_code(&flow.token_endpoint, &flow.client_id, code, &flow.verifier, &self.redirect, &flow.resource, self.public_only)
            .map_err(|e| Refusal::new("token_failed", trf!("Il servizio non ha concesso l'accesso: {}", e)))?;
        self.save_credential(&flow.connector, &credential).map_err(|e| Refusal::new("keychain_failed", e))?;
        self.drop_client(&flow.connector);
        self.lock().errors.remove(&flow.connector);
        let _ = self.tools(&flow.connector);
        self.publish_chat_state();
        Ok(self.connector(&flow.connector).map(|c| c.shown_title()).unwrap_or_default())
    }

    // -----------------------------------------------------------------------------------------
    // Calls

    fn drop_client(&self, id: &str) {
        self.clients.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }

    /// The live session of a connector, made (and initialized) when there is none.
    fn client(&self, connector: &Connector) -> Result<Arc<Mutex<Client>>, Refusal> {
        if let Some(client) = self.clients.lock().unwrap_or_else(|e| e.into_inner()).get(&connector.id) {
            return Ok(client.clone());
        }
        if let Transport::Local { program, args, env, reads, own, ports } = &connector.transport {
            let wire = mcp_client::StdioWire::spawn_local(program, args, env, own, reads, ports, CALL_TIMEOUT)
                .map_err(|e| self.failed(&connector.id, "start_failed", || trf!("Il programma del connettore non parte: {}", e)))?;
            let client = Client::connect(Box::new(wire)).map_err(|e| self.mcp_failed(connector, e))?;
            let client = Arc::new(Mutex::new(client));
            self.clients.lock().unwrap_or_else(|e| e.into_inner()).insert(connector.id.clone(), client.clone());
            return Ok(client);
        }
        let mut credential = self.credential(&connector.id).ok_or_else(|| Refusal::new("not_connected", trf!("{} non è collegato.", connector.shown_title())))?;
        if oauth::expired(&credential, now_s()) {
            credential = self.refreshed(connector, &credential)?;
        }
        let token = credential.get("access_token").and_then(Value::as_str).unwrap_or("").to_string();
        let wire: Box<dyn mcp_client::Wire> = match &connector.transport {
            Transport::Http { url } => Box::new(mcp_client::HttpWire::new(url, Some(token), CALL_TIMEOUT, self.public_only)),
            Transport::Local { .. } => unreachable!("started above"),
            Transport::Stdio { program, args, token_env, hosts } => {
                let dir = mcp_client::server_dir(&self.support, &connector.id);
                let wire = mcp_client::StdioWire::spawn_sandboxed(program, args, &[(token_env.clone(), token)], &dir, hosts, CALL_TIMEOUT, self.public_only)
                    .map_err(|e| self.failed(&connector.id, "start_failed", || trf!("Il programma del connettore non parte: {}", e)))?;
                Box::new(wire)
            }
        };
        let client = Client::connect(wire).map_err(|e| self.mcp_failed(connector, e))?;
        let client = Arc::new(Mutex::new(client));
        self.clients.lock().unwrap_or_else(|e| e.into_inner()).insert(connector.id.clone(), client.clone());
        Ok(client)
    }

    /// A new access token from the refresh token, sent only to the token endpoint that issued it.
    fn refreshed(&self, connector: &Connector, credential: &Value) -> Result<Value, Refusal> {
        let fresh = oauth::refresh(credential, self.public_only).map_err(|e| {
            self.failed(&connector.id, "reauthorize", || trf!("L'accesso a {} è scaduto: collegalo di nuovo ({}).", connector.shown_title(), e))
        })?;
        self.save_credential(&connector.id, &fresh).map_err(|e| Refusal::new("keychain_failed", e))?;
        Ok(fresh)
    }

    fn failed(&self, id: &str, reason: &'static str, render: impl Fn() -> String) -> Refusal {
        let detail = StateReason::new(render);
        let refusal = Refusal::new(reason, detail.selected());
        self.lock().errors.insert(id.to_string(), detail);
        refusal
    }

    fn mcp_failed(&self, connector: &Connector, error: McpError) -> Refusal {
        self.drop_client(&connector.id);
        match error {
            McpError::Unauthorized => self.failed(&connector.id, "reauthorize", || trf!("{} non accetta più l'accesso: collegalo di nuovo.", connector.shown_title())),
            McpError::Network(e) => Refusal::new("offline", trf!("{} non è raggiungibile ({}).", connector.shown_title(), e)),
            McpError::Timeout => Refusal::new("timeout", trf!("{} non ha risposto in tempo.", connector.shown_title())),
            McpError::Rpc(code, message) => Refusal::new("service_error", trf!("{} ha risposto con un errore ({}): {}", connector.shown_title(), code, message)),
            McpError::Protocol(e) => Refusal::new("protocol_error", trf!("{} ha risposto in un modo inatteso: {}", connector.shown_title(), e)),
        }
    }

    /// The connector's tools, from the cache or the service.
    pub fn tools(&self, id: &str) -> Result<Vec<Value>, Refusal> {
        if let Some(tools) = self.lock().tools.get(id) {
            return Ok(tools.clone());
        }
        let connector = self.connector(id).ok_or_else(|| Refusal::new("unknown_connector", tr("Connettore sconosciuto.")))?.clone();
        if !self.connected(&connector) {
            return Err(Refusal::new("not_connected", trf!("{} non è collegato.", connector.shown_title())));
        }
        let client = self.client(&connector)?;
        let started = Instant::now();
        let mut guard = client.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.bytes();
        let listed = guard.list_tools();
        let after = guard.bytes();
        drop(guard);
        self.egress(id, "tools/list", before, after, started, listed.is_ok());
        let tools = with_policy(listed.map_err(|e| self.mcp_failed(&connector, e))?, connector.app.as_deref());
        let mut state = self.lock();
        state.errors.remove(id);
        state.tools.insert(id.to_string(), tools.clone());
        Ok(tools)
    }

    /// One tool call, after the policy: the service's MCP `result`.
    pub fn call(&self, id: &str, tool: &str, arguments: &Value, origin: Origin) -> Result<Value, Refusal> {
        self.call_from(None, id, tool, arguments, origin)
    }

    /// [`Service::call`] for a chat: the call becomes a line of that chat's status stack.
    pub fn call_from(&self, chat: Option<&str>, id: &str, tool: &str, arguments: &Value, origin: Origin) -> Result<Value, Refusal> {
        let result = self.call_checked(chat.unwrap_or(""), id, tool, arguments, origin);
        if let Some(chat) = chat {
            self.record_activity(chat, id, tool, &result);
        }
        result
    }

    fn record_activity(&self, chat: &str, id: &str, tool: &str, result: &Result<Value, Refusal>) {
        let service = self.connector(id).map(|c| c.shown_title()).unwrap_or_else(|| id.to_string());
        let state = match result {
            Ok(value) if value.get("isError").and_then(Value::as_bool) != Some(true) => "ok",
            Err(refusal) if refusal.reason == "confirmation_needed" => "pending",
            _ => "failed",
        };
        let mut guard = self.lock();
        let lines = guard.activity.entry(chat.to_string()).or_default();
        lines.push(Activity { service, action: tool.chars().take(80).collect(), state, at: Instant::now() });
        if lines.len() > ACTIVITY_LINES {
            lines.remove(0);
        }
    }

    /// The recent connector calls of a chat, oldest first: `[{"service", "action", "state"}]`;
    /// with `within`, only those made in that last stretch of time (the running turn).
    pub fn activity(&self, chat: &str) -> Vec<Value> {
        self.activity_within(chat, ACTIVITY_TTL)
    }

    pub fn activity_within(&self, chat: &str, within: Duration) -> Vec<Value> {
        let mut state = self.lock();
        let now = Instant::now();
        state.activity.retain(|_, lines| {
            lines.retain(|l| now.duration_since(l.at) < ACTIVITY_TTL);
            !lines.is_empty()
        });
        state
            .activity
            .get(chat)
            .into_iter()
            .flatten()
            .filter(|l| now.duration_since(l.at) <= within)
            .map(|l| json!({"service": l.service, "action": l.action, "state": l.state}))
            .collect()
    }

    /// One policy for the chat, project jobs and the tools offered to delegated agents.
    fn checked_tool(&self, id: &str, tool: &str, arguments: &Value) -> Result<(&Connector, bool), Refusal> {
        let connector = self.connector(id).ok_or_else(|| Refusal::new("unknown_connector", trf!("Nessun connettore «{}».", id)))?;
        if !self.enabled(id) {
            return Err(Refusal::new("off", trf!("{} è spento: la persona lo accende nella pagina Connettori.", connector.shown_title())));
        }
        let tools = self.tools(id)?;
        let Some(spec) = tools.iter().find(|t| t.get("name").and_then(Value::as_str) == Some(tool)) else {
            return Err(Refusal::new("unknown_tool", trf!("{} non ha lo strumento «{}».", connector.shown_title(), tool)));
        };
        if !self.tool_enabled(id, spec) {
            return Err(Refusal::new("tool_off", trf!("«{}» di {} è spento: la persona può accenderlo nella pagina Connettori.", tool, connector.shown_title())));
        }
        if let Some(missing) = missing_arguments(spec, arguments) {
            return Err(Refusal::new(
                "missing_arguments",
                trf!("«{}» vuole anche: {}. Parametri: {}", tool, missing, spec.get("inputSchema").cloned().unwrap_or_else(|| json!({}))),
            ));
        }
        Ok((connector, !read_only(spec) || write_by_arguments(connector.app.as_deref(), tool, arguments)))
    }

    fn call_checked(&self, chat: &str, id: &str, tool: &str, arguments: &Value, origin: Origin) -> Result<Value, Refusal> {
        let (connector, writes) = self.checked_tool(id, tool, arguments)?;
        if writes {
            if origin == Origin::Job {
                return Err(Refusal::new("write_not_allowed", tr("Un lavoro di progetto può solo leggere dai servizi collegati.")));
            }
            if (origin == Origin::JobWrite || !self.writes_confirmed(id)) && !self.take_grant(id, tool, arguments) {
                if arguments.to_string().chars().count() > CONFIRMABLE_ARGUMENTS {
                    return Err(Refusal::new(
                        "too_large_to_confirm",
                        trf!("«{}» su {} ha dati troppo lunghi da mostrare alla persona: dividi la modifica in parti più piccole.", tool, connector.shown_title()),
                    ));
                }
                let pending = self.ask(id, tool, arguments, chat);
                return Err(Refusal {
                    reason: "confirmation_needed",
                    detail: trf!(
                        "«{}» modifica dati su {}: prima la persona deve confermarlo nella pagina Connettori di Earendel. Chiedile di confermare, poi riprova.",
                        tool,
                        connector.shown_title()
                    ),
                    pending: Some(pending),
                });
            }
        }
        if !arguments.is_object() {
            return Err(Refusal::new("invalid_arguments", tr("Gli argomenti devono essere un oggetto JSON.")));
        }
        if connector.app.as_deref() == Some("blender") && desktop::scene::managed() {
            return Err(Refusal::new("scene_busy", earendel_i18n::pick("Blender è in uso in una delega.", "A delegation is using Blender.")));
        }
        self.send_tool(connector, tool, arguments)
    }

    fn send_tool(&self, connector: &Connector, tool: &str, arguments: &Value) -> Result<Value, Refusal> {
        let client = self.client(connector)?;
        let started = Instant::now();
        let mut guard = client.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.bytes();
        let result = guard.call_tool(tool, arguments);
        let after = guard.bytes();
        drop(guard);
        self.egress(&connector.id, tool, before, after, started, result.is_ok());
        result.map_err(|e| self.mcp_failed(connector, e))
    }

    /// Records a write the person must confirm; the same call asked again reuses its entry.
    fn ask(&self, connector: &str, tool: &str, arguments: &Value, chat: &str) -> String {
        let hash = arguments_hash(arguments);
        let mut state = self.lock();
        let now = Instant::now();
        state.pending.retain(|p| now.duration_since(p.at) < pending_ttl());
        if let Some(existing) = state.pending.iter().find(|p| p.connector == connector && p.tool == tool && p.arguments_hash == hash) {
            return existing.id.clone();
        }
        let id = oauth::random_token(12);
        let shown = visible(&arguments.to_string());
        state.pending.push(Pending {
            id: id.clone(),
            connector: connector.into(),
            tool: tool.into(),
            arguments_hash: hash,
            arguments: shown,
            at: now,
            when: now_s(),
            chat: chat.to_string(),
        });
        id
    }

    /// The person's answer to pending write `id`: None while it waits, Some(yes); an expired or
    /// unknown card is Some(false).
    pub fn pending_answer(&self, id: &str) -> Option<bool> {
        let mut state = self.lock();
        let now = Instant::now();
        state.pending.retain(|p| now.duration_since(p.at) < pending_ttl());
        if state.pending.iter().any(|p| p.id == id) {
            return None;
        }
        Some(state.answered.get(id).is_some_and(|(allow, _)| *allow))
    }

    /// Uses up the person's yes for exactly this call, if there is one.
    fn take_grant(&self, connector: &str, tool: &str, arguments: &Value) -> bool {
        let hash = arguments_hash(arguments);
        let mut state = self.lock();
        let now = Instant::now();
        state.grants.retain(|(_, _, _, at)| now.duration_since(*at) < PENDING_TTL);
        match state.grants.iter().position(|(c, t, h, _)| c == connector && t == tool && *h == hash) {
            Some(index) => {
                state.grants.remove(index);
                true
            }
            None => false,
        }
    }

    fn egress(&self, connector: &str, tool: &str, before: (u64, u64), after: (u64, u64), started: Instant, ok: bool) {
        let line = json!({
            "at": now_s(),
            "kind": "egress",
            "connector": connector,
            "tool": tool,
            "bytes_out": after.0.saturating_sub(before.0),
            "bytes_in": after.1.saturating_sub(before.1),
            "ms": started.elapsed().as_millis() as u64,
            "ok": ok,
        });
        let path = self.support.join("connectors-egress.jsonl");
        let opened = std::os::unix::fs::OpenOptionsExt::mode(std::fs::OpenOptions::new().create(true).append(true), 0o600).open(&path);
        if let Ok(mut file) = opened {
            let _ = writeln!(file, "{line}");
        }
    }

    /// The connected services with at least one tool on, and those tools: (id, title, tools).
    fn offered(&self) -> Vec<(String, String, Vec<Value>)> {
        self.offered_where(|_| true)
    }

    fn offered_where(&self, selected: impl Fn(&Connector) -> bool) -> Vec<(String, String, Vec<Value>)> {
        let mut out = Vec::new();
        for connector in self.catalog.iter().filter(|c| selected(c) && self.connected(c)) {
            let Ok(tools) = self.tools(&connector.id) else { continue };
            let on: Vec<Value> = tools.into_iter().filter(|t| self.tool_enabled(&connector.id, t)).collect();
            if !on.is_empty() {
                out.push((connector.id.clone(), connector.shown_title(), on));
            }
        }
        out
    }

    /// The tools the chat sees. Not the services' tools (their schemas cost thousands of tokens of
    /// prompt on every turn) but two of the host's: [`SEARCH_TOOL`], whose description names the
    /// connected services and whose result carries the schemas of the tools that fit the request,
    /// and [`USE_TOOL`], which runs one of them under the same policy. Open WebUI lists the tools
    /// once per request, so a schema found during a turn is used through [`USE_TOOL`].
    pub fn chat_tools(&self) -> Vec<Value> {
        let offered = self.offered();
        let services: Vec<String> = offered.into_iter().map(|(_, title, _)| title).collect();
        Self::chat_tools_for(&services)
    }

    pub(crate) fn chat_tools_for(services: &[String]) -> Vec<Value> {
        if services.is_empty() {
            return Vec::new();
        }
        vec![
            json!({
                "name": SEARCH_TOOL,
                "description": trf!(
                    "Servizi collegati: {}. Cerca lo strumento adatto e ne restituisce nome e parametri; poi usalo con {}.",
                    services.join(", "),
                    USE_TOOL
                ),
                "inputSchema": {"type": "object", "properties": {
                    "cosa": {"type": "string", "description": tr("Cosa vuoi fare, in parole chiave inglesi, o il nome di uno strumento.")},
                    "servizio": {"type": "string", "description": tr("Facoltativo: uno dei servizi collegati.")}
                }, "required": ["cosa"]},
                "annotations": {"readOnlyHint": true},
            }),
            json!({
                "name": USE_TOOL,
                "description": trf!("Esegue uno strumento trovato con {}. Una modifica ai dati aspetta la conferma della persona.", SEARCH_TOOL),
                "inputSchema": {"type": "object", "properties": {
                    "nome": {"type": "string", "description": trf!("Il nome esatto dato da {}.", SEARCH_TOOL)},
                    "argomenti": {"type": "object", "description": tr("I parametri dello strumento.")}
                }, "required": ["nome", "argomenti"]},
            }),
        ]
    }

    /// [`SEARCH_TOOL`]: the schemas of the tools on that best fit `what` (at most
    /// [`SEARCH_SCHEMAS`]), the names of the other matches; with no match, every name in scope.
    /// A tool the person switched off is never in it.
    pub fn search_tools(&self, what: &str, service: Option<&str>) -> Value {
        Self::search_offered(self.offered(), what, service)
    }

    pub(crate) fn search_offered(mut offered: Vec<(String, String, Vec<Value>)>, what: &str, service: Option<&str>) -> Value {
        let mut asked = words(what);
        // A service named in the request or in `servizio` narrows the search to it.
        let named = |these: &[String], id: &str, title: &str| these.iter().any(|w| w == id || words(title).contains(w));
        let wanted: Vec<String> = service.map(words).unwrap_or_default();
        if !wanted.is_empty() {
            offered.retain(|(id, title, _)| named(&wanted, id, title));
        } else if offered.iter().any(|(id, title, _)| named(&asked, id, title)) {
            let narrowed: Vec<_> = offered.iter().filter(|(id, title, _)| named(&asked, id, title)).cloned().collect();
            asked.retain(|w| !narrowed.iter().any(|(id, title, _)| w == id || words(title).contains(w)));
            offered = narrowed;
        }
        let exact = what.trim();
        // (score, name words the request does not mention, service, title, tool)
        let mut scored: Vec<(usize, usize, &str, &str, &Value)> = Vec::new();
        for (id, title, tools) in &offered {
            for tool in tools {
                let name = tool.get("name").and_then(Value::as_str).unwrap_or("");
                let (score, extra) = earendel_core::tool_search::rank(&asked, name,
                    tool.get("description").and_then(Value::as_str).unwrap_or(""),
                    exact == name || exact == format!("{id}{SEPARATOR}{name}"));
                scored.push((score, extra, id, title, tool));
            }
        }
        let full_name = |id: &str, tool: &Value| format!("{id}{SEPARATOR}{}", tool.get("name").and_then(Value::as_str).unwrap_or(""));
        if !scored.iter().any(|(score, ..)| *score > 0) {
            let names: Vec<String> = scored.iter().take(SEARCH_NAMES).map(|(_, _, id, _, tool)| full_name(id, tool)).collect();
            return json!({"trovati": [], "disponibili": names, "nota": tr("Nessuno strumento corrisponde: cerca di nuovo con uno di questi nomi.")});
        }
        scored.retain(|(score, ..)| *score > 0);
        // Highest score first; among equals the name with fewer words beyond the request, then the
        // services' own order.
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let found: Vec<Value> = scored
            .iter()
            .take(SEARCH_SCHEMAS)
            .map(|(_, _, id, title, tool)| {
                json!({
                    "nome": full_name(id, tool),
                    "servizio": title,
                    "descrizione": tool.get("description").and_then(Value::as_str).unwrap_or(""),
                    "modifica_dati": !read_only(tool),
                    "parametri": tool.get("inputSchema").cloned().unwrap_or_else(|| json!({"type": "object"})),
                })
            })
            .collect();
        let others: Vec<String> = scored.iter().skip(SEARCH_SCHEMAS).take(SEARCH_NAMES).map(|(_, _, id, _, tool)| full_name(id, tool)).collect();
        let mut out = json!({"trovati": found});
        if !others.is_empty() {
            out["altri"] = json!(others);
        }
        out
    }
}

/// The chat's search over the connected services' tools ([`Service::search_tools`]).
pub const SEARCH_TOOL: &str = "cerca_strumenti";
/// The chat's call of a tool found with [`SEARCH_TOOL`].
pub const USE_TOOL: &str = "usa_strumento";
/// Schemas in one search result: enough to choose, few enough to keep the turn short.
const SEARCH_SCHEMAS: usize = 5;
/// Names listed beside them.
const SEARCH_NAMES: usize = 60;

/// The required parameters a call leaves out, by the tool's schema.
fn missing_arguments(spec: &Value, arguments: &Value) -> Option<String> {
    let required = spec.get("inputSchema").and_then(|s| s.get("required")).and_then(Value::as_array)?;
    let missing: Vec<&str> = required.iter().filter_map(Value::as_str).filter(|k| arguments.get(k).is_none()).collect();
    (!missing.is_empty()).then(|| missing.join(", "))
}

/// Text a person reads to decide. An allowlist: printable ASCII, letters and digits of any script,
/// (never a combining mark) and the printable Latin-1 signs appear as written; everything else (controls, format and
/// bidirectional characters, combining marks, variation selectors, tags, private and unassigned
/// code points, the Hangul fillers that look like letters but draw nothing) appears as `\u{…}`.
pub fn visible(text: &str) -> String {
    text.chars().map(|c| if shown_as_written(c) { c.to_string() } else { format!("\\u{{{:04x}}}", c as u32) }).collect()
}

fn shown_as_written(c: char) -> bool {
    // Letters that draw nothing (Hangul fillers) are never trusted.
    if matches!(c, '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}') {
        return false;
    }
    if matches!(c, ' '..='~') || (matches!(c, '\u{a1}'..='\u{ff}') && c != '\u{ad}') {
        return true;
    }
    // A base letter or digit only: `is_alphanumeric` also admits combining marks with the Alphabetic
    // property (U+0345, Arabic and Hebrew points, Thai vowel signs), which draw onto their neighbour.
    use unicode_normalization::char::{is_combining_mark, is_public_assigned};
    c.is_alphanumeric() && !is_combining_mark(c) && is_public_assigned(c)
}

/// The identity of a call's arguments (their JSON text, keys in the order given).
fn arguments_hash(arguments: &Value) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(arguments.to_string().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// An app's tools as Earendel offers them ([`tool_policy`]): the hidden ones dropped, those that
/// write though marked read-only made writes, and the reads Earendel reviewed in the pinned source
/// ([`reviewed_reads`]) marked read-only. A server's other hints never make a tool a read.
fn with_policy(tools: Vec<Value>, app: Option<&str>) -> Vec<Value> {
    let (hidden, writes) = tool_policy(app);
    let reads = reviewed_reads(app);
    tools
        .into_iter()
        .filter(|t| !hidden.contains(&t.get("name").and_then(Value::as_str).unwrap_or("")))
        .map(|mut t| {
            let name = t.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let annotations = t.as_object_mut().map(|o| o.entry("annotations").or_insert_with(|| json!({})));
            if let Some(a) = annotations.and_then(Value::as_object_mut) {
                if writes.contains(&name.as_str()) {
                    a.remove("readOnlyHint");
                } else if reads.iter().any(|(n, _)| *n == name) {
                    a.insert("readOnlyHint".into(), json!(true));
                }
            }
            t
        })
        .collect()
}

/// Whether the service marks a tool read-only; anything else is treated as a write.
pub fn read_only(tool: &Value) -> bool {
    tool.get("annotations").and_then(|a| a.get("readOnlyHint")).and_then(Value::as_bool) == Some(true)
}

/// A result as a job reads it: the text parts joined (and cut), structured content when given.
pub fn job_result(result: &Value) -> Value {
    let text: Vec<&str> = result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect();
    let joined = text.join("\n");
    let cut = joined.chars().count() > JOB_RESULT_CHARS;
    let shown: String = joined.chars().take(JOB_RESULT_CHARS).collect();
    let mut out = json!({"ok": result.get("isError").and_then(Value::as_bool) != Some(true), "text": shown});
    if cut {
        out["cut"] = json!(true);
    }
    if let Some(structured) = result.get("structuredContent") {
        if structured.to_string().len() <= JOB_RESULT_CHARS {
            out["structured"] = structured.clone();
        }
    }
    out
}

impl earendel_job::connector_tool::Connectors for Service {
    fn readable(&self) -> Vec<Value> {
        // Which are usable first: looking for the apps takes the state's lock.
        let usable: Vec<&Connector> =
            self.catalog.iter().filter(|c| self.enabled(&c.id) && self.visible(c) && self.installed(c) && (c.auth == Auth::None || self.store.get(&c.id).is_some())).collect();
        let state = self.lock();
        let rows: Vec<(String, String, Vec<Value>)> = usable
            .into_iter()
            .map(|c| {
                let tools: Vec<Value> = state
                    .tools
                    .get(&c.id)
                    .into_iter()
                    .flatten()
                    .filter(|t| read_only(t) && self.tool_enabled(&c.id, t))
                    .map(|t| json!({"name": t.get("name"), "description": t.get("description")}))
                    .collect();
                (c.id.clone(), c.shown_title(), tools)
            })
            .collect();
        drop(state);
        rows.into_iter().map(|(id, title, tools)| json!({"id": id, "title": title, "tools": tools})).collect()
    }

    fn writable(&self) -> Vec<Value> {
        let usable: Vec<&Connector> =
            self.catalog.iter().filter(|c| self.enabled(&c.id) && self.visible(c) && self.installed(c) && (c.auth == Auth::None || self.store.get(&c.id).is_some())).collect();
        let state = self.lock();
        let rows: Vec<(String, String, Vec<Value>)> = usable
            .into_iter()
            .map(|c| {
                let tools: Vec<Value> = state
                    .tools
                    .get(&c.id)
                    .into_iter()
                    .flatten()
                    .filter(|t| !read_only(t) && self.tool_enabled(&c.id, t))
                    .map(|t| json!({"name": t.get("name"), "description": t.get("description")}))
                    .collect();
                (c.id.clone(), c.shown_title(), tools)
            })
            .collect();
        drop(state);
        rows.into_iter().map(|(id, title, tools)| json!({"id": id, "title": title, "tools": tools})).collect()
    }

    fn write(&self, connector: &str, tool: &str, arguments: &Value, chat: &str) -> Value {
        let chat = (!chat.is_empty()).then_some(chat);
        match self.call_from(chat, connector, tool, arguments, Origin::JobWrite) {
            Ok(result) => job_result(&result),
            Err(refusal) => {
                let mut out = json!({"ok": false, "reason": refusal.reason, "detail": refusal.detail});
                if let Some(pending) = refusal.pending {
                    out["pending"] = json!(pending);
                }
                out
            }
        }
    }

    fn write_answer(&self, pending: &str) -> Option<bool> {
        self.pending_answer(pending)
    }

    fn read(&self, connector: &str, tool: &str, arguments: &Value) -> Value {
        if tool.is_empty() {
            return match self.tools(connector) {
                Ok(tools) => {
                    let reads: Vec<Value> = tools
                        .iter()
                        .filter(|t| read_only(t) && self.tool_enabled(connector, t))
                        .map(|t| json!({"name": t.get("name"), "description": t.get("description"), "parameters": t.get("inputSchema")}))
                        .collect();
                    json!({"ok": true, "connector": connector, "tools": reads})
                }
                Err(refusal) => json!({"ok": false, "reason": refusal.reason, "detail": refusal.detail}),
            };
        }
        match self.call(connector, tool, arguments, Origin::Job) {
            Ok(result) => job_result(&result),
            Err(refusal) => json!({"ok": false, "reason": refusal.reason, "detail": refusal.detail}),
        }
    }
}

/// The host's service: Keychain credentials, the real catalog, the callback on the task port.
pub fn shared() -> &'static Service {
    static SERVICE: OnceLock<Service> = OnceLock::new();
    SERVICE.get_or_init(|| {
        let support = support_dir();
        let redirect = format!("http://127.0.0.1:{}{CALLBACK_PATH}", task_port());
        let home = PathBuf::from(earendel_sandbox::workspace::home());
        let service = Service::new(&support, Box::new(keychain::Keychain), catalog(&support), &redirect, true).with_apps(desktop::roots(&home), &home);
        service.publish_chat_state();
        service
    })
}

/// The chat's environment names [`chat_state_path`] in this variable (chat_server).
pub const CHAT_STATE_ENV: &str = "EARENDEL_CONNECTORS_STATE";

/// Where [`Service::publish_chat_state`] writes, under Earendel's Application Support.
pub fn chat_state_path(support: &Path) -> PathBuf {
    support.join("connectors-chat.json")
}

/// What the app's jobs get: the shared service (it offers nothing until a service is connected).
pub fn for_jobs() -> Option<&'static dyn earendel_job::connector_tool::Connectors> {
    if std::env::var("EARENDEL_CONNECTORS").as_deref() == Ok("off") {
        return None;
    }
    Some(shared())
}

/// Earendel's support folder ([`crate::resident_model::io::support_dir`]).
pub fn support_dir() -> PathBuf {
    crate::resident_model::io::support_dir()
}

pub(crate) fn task_port() -> u16 {
    std::env::var("EARENDEL_TEST_TASK_LOOP_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(crate::task_loop::LISTEN.1)
}

/// The key Open WebUI sends to the host's MCP endpoint (`connectors-key`, 0600, made once).
pub fn local_key() -> Option<&'static str> {
    static KEY: OnceLock<Option<String>> = OnceLock::new();
    KEY.get_or_init(|| crate::web_search::key_in(&support_dir().join("connectors-key"))).as_deref()
}

/// `TOOL_SERVER_CONNECTIONS` for the chat: the host's MCP endpoint with the local key. It lists no
/// tool and reaches no service until the person connects one, so it is registered once and the
/// chat never restarts when a connector is switched.
pub fn open_webui_connection(port: u16, key: &str) -> String {
    json!([{
        "type": "mcp",
        "url": format!("http://127.0.0.1:{port}{MCP_PATH}"),
        "path": "",
        "auth_type": "bearer",
        "key": key,
        "config": {"enable": true},
        // Open WebUI fills in the chat's id, so each call shows in that chat's status stack.
        "headers": {"X-Earendel-Chat": "{{CHAT_ID}}"},
        "info": {"id": OPEN_WEBUI_ID, "name": tr("Connettori"), "description": tr("I servizi collegati nella pagina Connettori di Earendel.")},
    }])
    .to_string()
}

fn now_s() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Written whole (a temporary file renamed over), readable only by the person.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("no parent")?;
    // Under test isolation never the founder's folder (2026-12-09: a test run with the real HOME
    // rewrote connectors-chat.json).
    pycompat::isolation::guard(path, cfg!(test)).map_err(|_| "test isolation: the real support folder".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.tmp");
    let mut file = std::os::unix::fs::OpenOptionsExt::mode(std::fs::OpenOptions::new().write(true).create(true).truncate(true), 0o600)
        .open(&temp)
        .map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    std::fs::rename(&temp, path).map_err(|e| e.to_string())
}
