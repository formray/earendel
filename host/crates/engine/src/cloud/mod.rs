//! The cloud gate (design docs/design/cloud-models.md, recommendation C): cloud models are names in
//! the same model list every caller already uses, `cloud/<provider>/<model>`, answered here, in the
//! one process that owns the model port. One place decides whether a request may leave the Mac,
//! keeps the key, counts the money and writes what left.
//!
//! A request for a cloud model leaves the Mac only when all of these hold, in this order:
//! cloud models are on (`cloud.json`, off by default), the provider is on, the model has both
//! prices, the provider's key is in the Keychain, and today's budget has room. Otherwise, and
//! when the provider fails before answering, the facade answers with the local model and says why
//! ([`crate::facade`]); it never goes the other way (a local request never goes to the cloud).
//! Every answer that did come from the cloud starts with a line saying so.
//!
//! The ChatGPT plan (`cloud/chatgpt/<model>`, [`chatgpt`]) is a second kind of credential: a
//! sign-in instead of a key, the plan's own limit instead of the dollar budget (set in ChatGPT's
//! settings), the same switch, egress record and local fallback.

pub mod anthropic;
pub mod chatgpt;
pub mod config;
pub mod egress;
pub mod keys;
pub mod openai;
pub mod prices;
pub mod redact;
pub mod usage;

use earendel_i18n::{tr, trf};
use crate::http::Response;
use crate::translate::{self, Mode, Stream};
use config::{CloudConfig, ModelPrice};
use earendel_setup::http as net;
use keys::KeyStore;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A ChatGPT provider's identifier arrives after streaming starts. The
/// facade keeps the same slot with the model applied to this call only.
pub(crate) type ReportedModel = Arc<std::sync::OnceLock<String>>;

/// Tracks only attempts to send this turn's inference payload, excluding sign-in and catalog requests.
pub(crate) enum PayloadDispatch {
    NotAttempted,
    Unconfirmed,
    BudgetRefused,
    HttpResponse(&'static str),
}

impl PayloadDispatch {
    fn send(&mut self, request: &net::Request) -> net::PyResult<net::Response> {
        let response = net::urlopen(request);
        // Keep evidence from an earlier attempt (e.g. a 401 before a token refresh).
        match &response {
            Ok(_) => *self = Self::HttpResponse("cloud_rejected"),
            Err(e) if e.http.is_some() => *self = Self::HttpResponse(chat_refusal(e)),
            Err(_) if matches!(self, Self::NotAttempted) => *self = Self::Unconfirmed,
            Err(_) => {}
        }
        response
    }

    // A native chat stores this error. Never forward provider text, headers or ids.
    pub(crate) fn chat_error(&self) -> &'static str {
        match self {
            Self::BudgetRefused => "cloud_budget",
            Self::NotAttempted => "cloud_not_sent",
            Self::Unconfirmed => "cloud_unavailable",
            Self::HttpResponse(code) => code,
        }
    }

    pub(crate) fn fallback_note(&self, reason: &str) -> String {
        match self {
            Self::NotAttempted | Self::BudgetRefused => trf!("_Richiesta non inviata al modello cloud. Risposta generata sul Mac. Motivo: {}._\n\n", reason),
            Self::Unconfirmed => trf!("_Invio al modello cloud tentato. Ricezione non confermata. Risposta generata sul Mac. Motivo: {}._\n\n", reason),
            Self::HttpResponse(_) => trf!("_L’endpoint cloud ha risposto alla richiesta. Risposta generata sul Mac. Motivo: {}._\n\n", reason),
        }
    }
}

/// The prefix of every cloud model name.
pub const PREFIX: &str = "cloud/";
/// The token the host sends (`X-Earendel-Admin`) to change settings or keys: a random 64-hex
/// file readable only by this account, made by the engine at its first start.
pub const ADMIN_FILE: &str = "engine-admin-key";
pub const ADMIN_HEADER: &str = "x-earendel-admin";
/// A job's turn as the estimate counts it: measured developer jobs reach 56,632 prompt tokens and
/// average far less (docs/LEARNINGS.md 2026-11-02, 397 job histories); 20,000 in and 800 out per turn
/// is a prudent mean. The hold is only the plan: each call still reserves its own cost.
pub const JOB_TURN_INPUT_TOKENS: u64 = 20_000;
pub const JOB_TURN_OUTPUT_TOKENS: u64 = 800;
/// A hold its host has just asked for waits this long for the host's job to open in the engine.
pub const JOB_OPEN_GRACE_SECONDS: u64 = 300;
/// Seconds a read from the provider may wait (between two events of a stream).
const READ_TIMEOUT: f64 = 120.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provider {
    Anthropic,
    OpenAI,
    /// xAI's Grok (docs.x.ai, read 2026-10-31): OpenAI's Chat Completions shape, its legacy endpoint.
    XAI,
    /// Impostazioni › Fornitori › Endpoint personalizzati: any server with OpenAI's Chat Completions
    /// and models list (LM Studio, a company proxy…), at the address the person gives; a key only
    /// if it wants one. Its prices are not known: on this Mac they are 0, elsewhere the highest
    /// known OpenAI price counts against the budget.
    Custom,
}

impl Provider {
    pub const ALL: [Provider; 4] = [Provider::Anthropic, Provider::OpenAI, Provider::XAI, Provider::Custom];

    pub fn id(self) -> &'static str {
        match self {
            Provider::Anthropic => "anthropic",
            Provider::OpenAI => "openai",
            Provider::XAI => "xai",
            Provider::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Provider::Anthropic => "Anthropic",
            Provider::OpenAI => "OpenAI",
            Provider::XAI => "xAI",
            Provider::Custom => "Endpoint personalizzato",
        }
    }

    pub fn parse(s: &str) -> Option<Provider> {
        match s {
            "anthropic" => Some(Provider::Anthropic),
            "openai" => Some(Provider::OpenAI),
            "xai" => Some(Provider::XAI),
            "custom" => Some(Provider::Custom),
            _ => None,
        }
    }

    pub fn default_base(self) -> &'static str {
        match self {
            Provider::Anthropic => "https://api.anthropic.com",
            Provider::OpenAI => "https://api.openai.com",
            Provider::XAI => "https://api.x.ai",
            Provider::Custom => "",
        }
    }
}

/// `cloud/anthropic/claude-sonnet-5-5` → (Anthropic, "claude-sonnet-5-5").
pub fn parse_name(name: &str) -> Option<(Provider, String)> {
    let rest = name.strip_prefix(PREFIX)?;
    let (p, model) = rest.split_once('/')?;
    let provider = Provider::parse(p)?;
    config::model_id_ok(model).then(|| (provider, model.to_string()))
}

pub fn name_of(p: Provider, model: &str) -> String {
    format!("{PREFIX}{}/{model}", p.id())
}

/// Only the first hop is known. A server listening on this Mac may itself be a proxy.
fn loopback_endpoint(base: &str) -> bool {
    let Some(rest) = base.strip_prefix("http://").or_else(|| base.strip_prefix("https://")) else { return false };
    let authority = rest.split('/').next().unwrap_or("");
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => host,
        _ => authority,
    };
    host.eq_ignore_ascii_case("localhost") || matches!(host, "127.0.0.1" | "[::1]")
}

/// Written whole (temporary file in the same folder, then rename), mode 0600.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no parent folder"))?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{}.{}.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("file"), std::process::id()));
    {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// The engine's admin token in `dir`, made on first use.
pub fn admin_token(dir: &Path) -> std::io::Result<String> {
    let path = dir.join(ADMIN_FILE);
    if let Ok(text) = std::fs::read_to_string(&path) {
        let t = text.trim();
        if t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(t.to_string());
        }
    }
    let mut bytes = [0u8; 32];
    use std::io::Read;
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    write_private(&path, format!("{token}\n").as_bytes())?;
    Ok(token)
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub struct Cloud {
    dir: PathBuf,
    keys: Arc<dyn KeyStore>,
    admin: String,
    /// The cloud pass ([`earendel_address::CLOUD_PASS_FILE`]): empty when it could not be made, and
    /// then every cloud request is refused.
    pass: String,
    chatgpt: Arc<chatgpt::ChatGpt>,
    usage: usage::Usage,
    egress: egress::Egress,
    active: AtomicU32,
    /// Whether each provider has a key (asked once, then kept current by set/delete).
    has_key: Mutex<HashMap<Provider, bool>>,
    /// The last call, for the status bar: provider, model, outcome, when.
    last: Mutex<Option<Value>>,
}

/// While a request is out, the status bar shows data leaving the Mac.
struct Out(Arc<Cloud>);

impl Drop for Out {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A call that ended: what to write in the egress record and the usage.
struct Ended {
    provider: Provider,
    price: ModelPrice,
    bytes_out: u64,
    bytes_in: u64,
    input_tokens: u64,
    output_tokens: u64,
    cost_in_usd_ticks: Option<u64>,
    anthropic_cost: Option<f64>,
    request_id: String,
    outcome: &'static str,
    started: Instant,
    reservation: usage::Reservation,
}

impl Cloud {
    pub fn new(dir: &Path, keys: Box<dyn KeyStore>, admin: String) -> Cloud {
        let keys: Arc<dyn KeyStore> = Arc::from(keys);
        let chatgpt = Arc::new(chatgpt::ChatGpt::new(dir, keys.clone(), chatgpt::ISSUER, chatgpt::API_BASE, chatgpt::system_browser()));
        Cloud {
            dir: dir.to_path_buf(),
            keys,
            admin,
            pass: earendel_address::cloud_pass_in(dir).unwrap_or_else(|e| {
                eprintln!("[earendel-engine] cloud: no cloud pass in {}: {e}; cloud models answer nobody", dir.display());
                String::new()
            }),
            chatgpt,
            usage: usage::Usage::open(dir),
            egress: egress::Egress::open(dir),
            active: AtomicU32::new(0),
            has_key: Mutex::new(HashMap::new()),
            last: Mutex::new(None),
        }
    }

    /// The app's gate: keys in the login Keychain, admin token in `dir`.
    pub fn open(dir: &Path) -> std::io::Result<Cloud> {
        Ok(Cloud::new(dir, Box::new(keys::Keychain::new()), admin_token(dir)?))
    }

    pub fn keys(&self) -> &dyn KeyStore {
        self.keys.as_ref()
    }

    /// This gate with the ChatGPT sign-in pointed at other servers (tests: fakes on loopback) and
    /// another way to open the browser.
    pub fn with_chatgpt(mut self, issuer: &str, api_base: &str, opener: chatgpt::Opener) -> Cloud {
        self.chatgpt = Arc::new(chatgpt::ChatGpt::new(&self.dir, self.keys.clone(), issuer, api_base, opener));
        self
    }

    pub fn chatgpt(&self) -> &Arc<chatgpt::ChatGpt> {
        &self.chatgpt
    }

    /// The ChatGPT plan's models a person may choose now: (name, label). Cloud models must be on.
    pub fn plan_models(&self) -> Vec<(String, String)> {
        if !self.config().enabled {
            return vec![];
        }
        self.chatgpt.models_soon().into_iter().map(|(slug, label)| (format!("{}{slug}", chatgpt::PREFIX), label)).collect()
    }

    /// Every cloud model the engine lists: (name, label, family).
    pub fn listed(&self) -> Vec<(String, String, &'static str)> {
        let mut all: Vec<_> = self.usable_models().into_iter().map(|(n, l, p)| (n, l, p.id())).collect();
        all.extend(self.plan_models().into_iter().map(|(n, l)| (n, l, chatgpt::ID)));
        all
    }

    /// While the returned guard lives, the status bar shows data leaving the Mac.
    fn out(self: &Arc<Self>) -> Out {
        self.active.fetch_add(1, Ordering::SeqCst);
        Out(self.clone())
    }

    /// A ChatGPT plan call ended: the egress record and the status bar, never the dollar budget
    /// (the plan's own limit applies, managed in ChatGPT's settings).
    fn finish_plan(&self, r: &mut egress::Record, started: Instant, label: &str) {
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        r.cost_usd = 0.0;
        r.cost_source = "plan";
        self.egress.append(r);
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(json!({
            "provider": chatgpt::LABEL, "model": label, "outcome": r.outcome, "cost_usd": 0.0, "plan": true,
            "t": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        }));
    }

    /// `POST /earendel/cloud/chatgpt/connect` (admin).
    pub fn chatgpt_connect(&self) -> Result<Value, String> {
        self.chatgpt.connect()?;
        Ok(self.status())
    }

    /// `POST /earendel/cloud/chatgpt/disconnect` (admin): `revoked` says whether OpenAI confirmed.
    pub fn chatgpt_disconnect(&self) -> Result<Value, String> {
        let done = self.chatgpt.disconnect()?;
        let mut s = self.status();
        s["revoked"] = done["revoked"].clone();
        Ok(s)
    }

    pub fn config(&self) -> CloudConfig {
        CloudConfig::read(&self.dir.join(config::FILE))
    }

    fn has_key(&self, p: Provider) -> bool {
        let mut known = self.has_key.lock().unwrap_or_else(|e| e.into_inner());
        *known.entry(p).or_insert_with(|| self.keys.get(p).is_some())
    }

    /// True when the request carries this engine's admin token.
    pub fn admin(&self, given: Option<&str>) -> bool {
        given.is_some_and(|g| !self.admin.is_empty() && same(g.trim(), &self.admin))
    }

    /// True when the request comes from Earendel itself: it carries the cloud pass that only the host
    /// and the chat Earendel configures can read.
    pub fn from_earendel(&self, given: Option<&str>) -> bool {
        given.is_some_and(|g| !self.pass.is_empty() && same(g.trim(), &self.pass))
    }

    /// True while a developer job on cloud model `name` holds its estimate ([`Cloud::job_hold`]): the
    /// host asks for the hold only once the person has consented to the cloud for the job's project.
    /// A hold its host bound to its job (`owner`, `host` in [`Cloud::job_hold`]) stays in force as
    /// long as that job is open, idle or not: `open(owner, host)` says whether it is
    /// ([`Cloud::prune_holds`]).
    pub fn job_in_force(&self, name: &str) -> bool {
        self.usage.holds(name)
    }

    /// Drops the holds whose host no longer has its job open in the engine (released at the job's end
    /// as a rule; this covers a host that is gone).
    pub fn prune_holds(&self, open: &dyn Fn(&str, &str) -> bool) {
        self.usage.prune(open, JOB_OPEN_GRACE_SECONDS);
    }

    pub fn declare_turn_holds(&self, owner: &str, ids: &[String]) {
        self.usage.declare_turns(owner, ids, JOB_OPEN_GRACE_SECONDS);
    }

    /// Today's figures and holds, for the engine's own tests.
    #[doc(hidden)]
    pub fn usage_for_tests(&self) -> &usage::Usage {
        &self.usage
    }

    /// The cloud models a person may choose now: (name, label, provider).
    pub fn usable_models(&self) -> Vec<(String, String, Provider)> {
        let cfg = self.config();
        if !cfg.enabled {
            return vec![];
        }
        let mut out = vec![];
        for p in Provider::ALL {
            let pc = cfg.provider(p);
            // An address makes a custom endpoint usable, not a saved Keychain credential.
            let key_optional = p == Provider::Custom && !pc.base_url.is_empty();
            if !pc.enabled || (!key_optional && !self.has_key(p)) {
                continue;
            }
            for m in pc.models.iter().filter(|m| m.priced()) {
                out.push((name_of(p, &m.id), m.label.clone(), p));
            }
        }
        out
    }

    /// `GET /earendel/cloud`: settings, today's spending and what is happening. Never a key.
    pub fn status(&self) -> Value {
        let cfg = self.config();
        let usable = self.usable_models();
        let plan = self.plan_models();
        let provider = |p: Provider| {
            let pc = cfg.provider(p);
            let models: Vec<Value> = pc
                .models
                .iter()
                .map(|m| {
                    let name = name_of(p, &m.id);
                    json!({"id": m.id, "label": m.label, "name": name, "input_per_mtok": m.input_per_mtok, "output_per_mtok": m.output_per_mtok,
                           "long_from_tokens": m.long_from_tokens, "long_factor": m.long_factor,
                           "usable": usable.iter().any(|(n, _, _)| *n == name)})
                })
                .collect();
            json!({"label": p.label(), "enabled": pc.enabled, "has_key": self.has_key(p), "base_url": pc.base_url, "models": models})
        };
        json!({
            "enabled": cfg.enabled,
            "daily_budget_usd": cfg.daily_budget_usd,
            "fallback_model": cfg.fallback_model,
            "today": self.usage.to_json(),
            "active": self.active.load(Ordering::SeqCst),
            "last": self.last.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            "providers": Provider::ALL.iter().map(|p| (p.id().to_string(), provider(*p))).collect::<serde_json::Map<String, Value>>(),
            "models": usable.iter().map(|(n, l, p)| json!({"name": n, "label": l, "provider": p.label()}))
                .chain(plan.iter().map(|(n, l)| json!({"name": n, "label": l, "provider": chatgpt::LABEL, "plan": true}))).collect::<Vec<_>>(),
            "chatgpt": self.chatgpt.status(),
        })
    }

    /// `POST /earendel/cloud/config` (admin): the fields given replace the saved ones.
    pub fn set_config(&self, v: &Value) -> Result<Value, String> {
        let current = self.config();
        let mut next = current.merged(v)?;
        if v["custom"]["forget_address"] == true {
            next.custom = CloudConfig::default().custom;
        }
        if current.custom.base_url != next.custom.base_url {
            if self.has_key(Provider::Custom) {
                return Err(earendel_i18n::pick("Prima rimuovi la chiave dell’endpoint.", "Remove the endpoint key first.").into());
            }
            if v["custom"]["models"].is_null() {
                next.custom.models.clear();
            }
        }
        // Prices come from the verified table, never from the request (final26 point 25); a model the
        // table does not know costs the provider's highest known price.
        let custom_base = next.custom.base_url.clone();
        for p in Provider::ALL {
            for m in next.provider_mut(p).models.iter_mut() {
                let label = m.label.clone();
                *m = match prices::known(p, &m.id) {
                    Some(k) => k.price(),
                    None => {
                        let (input, output) = if p == Provider::Custom { prices::custom_price(&custom_base) } else { prices::prudent(p) };
                        config::ModelPrice::new(&m.id, if label.is_empty() { &m.id } else { &label }, Some(input), Some(output))
                    }
                };
            }
        }
        next.write(&self.dir.join(config::FILE)).map_err(|e| trf!("impostazioni non salvate: {}", e))?;
        Ok(self.status())
    }

    /// `POST /earendel/cloud/key` (admin): `{provider, key}` saves, `{provider, remove: true}` removes.
    pub fn set_key(&self, v: &Value) -> Result<Value, String> {
        let p = v["provider"].as_str().and_then(Provider::parse).ok_or(tr("fornitore sconosciuto"))?;
        if v["remove"] == json!(true) {
            self.keys.delete(p)?;
        } else {
            let key = v["key"].as_str().map(str::trim).unwrap_or("");
            if !keys::key_ok(key) {
                return Err(tr("la chiave non sembra valida: controlla di averla copiata intera").into());
            }
            self.keys.set(p, key)?;
        }
        self.has_key.lock().unwrap_or_else(|e| e.into_inner()).insert(p, self.keys.get(p).is_some());
        Ok(self.status())
    }

    /// `POST /earendel/cloud/connect` (admin) `{provider}`: «Collega». Asks the provider which models
    /// the saved key can use (its official models list: `GET /v1/models`) and answers each chat
    /// model with its name, a line about it and its price from [`prices::TABLE`]; nothing is saved
    /// until the person chooses (`set_config`). Only the key leaves, to the provider itself.
    pub fn connect(&self, v: &Value) -> Result<Value, String> {
        let p = v["provider"].as_str().and_then(Provider::parse).ok_or(tr("fornitore sconosciuto"))?;
        // An endpoint of one's own may need no key.
        let key = match (self.keys.get(p), p) {
            (Some(k), _) => k,
            (None, Provider::Custom) => String::new(),
            (None, _) => return Err(trf!("manca la chiave di {}: incollala e premi Salva", p.label())),
        };
        let cfg = self.config();
        let base = cfg.provider(p).base_url.trim_end_matches('/').to_string();
        let mut headers = vec![("User-Agent".to_string(), format!("Earendel/{}", env!("CARGO_PKG_VERSION")))];
        match p {
            Provider::Anthropic => {
                headers.push(("x-api-key".into(), key));
                headers.push(("anthropic-version".into(), anthropic::VERSION.into()));
            }
            Provider::OpenAI | Provider::XAI | Provider::Custom => {
                if !key.is_empty() {
                    headers.push(("Authorization".into(), format!("Bearer {key}")));
                }
            }
        }
        if base.is_empty() {
            return Err(tr("scrivi prima l'indirizzo dell'endpoint").into());
        }
        let request = net::Request { url: format!("{base}/v1/models?limit=1000"), method: Some("GET".into()), data: None, headers, timeout: Some(20.0) };
        let mut response = net::urlopen(&request).map_err(|e| failure(&e, p))?;
        drop(request);
        let body = response.read_all().map_err(|e| trf!("{} non ha risposto per intero: {}", p.label(), e.message))?;
        let listed: Value = serde_json::from_slice(&body).map_err(|_| trf!("{} ha risposto qualcosa che non è un elenco di modelli", p.label()))?;
        let chosen: Vec<String> = cfg.provider(p).models.iter().map(|m| m.id.clone()).collect();
        let mut rows = connect_rows(p, &listed, &chosen);
        if p == Provider::Custom {
            // Its own server says what it serves; the price is Earendel's rule, said in the row.
            let (input, output) = prices::custom_price(&base);
            for r in &mut rows {
                r["input_per_mtok"] = json!(input);
                r["output_per_mtok"] = json!(output);
                r["about"] = json!(if input == 0.0 { tr("Sul tuo endpoint, su questo Mac: non costa niente.") } else { tr("Prezzo non noto: conta il più alto di OpenAI nel budget.") });
            }
        }
        Ok(json!({"provider": p.id(), "models": rows, "verified_on": prices::VERIFIED_ON}))
    }

    /// A developer job on cloud model `name` (`POST /earendel/cloud/job`, admin, design
    /// docs/design/cloud-tools.md §4): checks the model may be used now, estimates the job's cost
    /// from its turn limit and the model's prices ([`JOB_TURN_INPUT_TOKENS`], [`JOB_TURN_OUTPUT_TOKENS`])
    /// and holds it in today's budget. `{id, estimate_usd}`; `id` is empty for the ChatGPT plan,
    /// whose own limit applies. `Err` is why the job stays on the Mac.
    pub fn job_hold(&self, v: &Value) -> Result<Value, String> {
        let name = v["model"].as_str().unwrap_or("");
        let turns = v["turns"].as_u64().filter(|t| (1..=1000).contains(t)).ok_or(tr("numero di turni non valido"))?;
        let seconds = v["seconds"].as_u64().unwrap_or(4 * 3600).clamp(60, 24 * 3600);
        let cfg = self.config();
        if !cfg.enabled {
            return Err(tr("i modelli cloud sono spenti nelle Impostazioni").into());
        }
        if name.starts_with(chatgpt::PREFIX) {
            if !self.plan_models().iter().any(|(n, _)| n == name) {
                return Err(tr("questo modello del piano ChatGPT non è disponibile ora").into());
            }
            // The plan's own limit applies, not the dollar budget: a hold of nothing, which still says
            // that a job on this model is in force.
            let id = self.usage.hold_without_budget(name, seconds);
            bind_to_job(&self.usage, &id, v);
            return Ok(json!({"id": id, "estimate_usd": 0.0, "plan": true}));
        }
        let (provider, model_id) = parse_name(name).ok_or(tr("nome di modello cloud non valido"))?;
        if !self.usable_models().iter().any(|(n, _, _)| n == name) {
            return Err(trf!("{} non è utilizzabile ora (fornitore, chiave o prezzo nelle Impostazioni)", model_id));
        }
        let price = cfg.provider(provider).model(&model_id).cloned().ok_or(tr("modello senza prezzo"))?.for_prompt(JOB_TURN_INPUT_TOKENS);
        let estimate = turns as f64 * price.cost(JOB_TURN_INPUT_TOKENS, JOB_TURN_OUTPUT_TOKENS);
        let id = self.usage.hold(cfg.daily_budget_usd, name, estimate, seconds)?;
        bind_to_job(&self.usage, &id, v);
        Ok(json!({"id": id, "estimate_usd": estimate}))
    }

    /// `POST /earendel/cloud/job/release` (admin) `{id}`: the job ended, its unspent hold is free.
    pub fn job_release(&self, v: &Value) -> Result<Value, String> {
        let id = v["id"].as_str().unwrap_or("");
        Ok(json!({"released": !id.is_empty() && self.usage.release(id)}))
    }

    /// The fallback's local model and its role's name ("Light").
    pub fn fallback_model(&self) -> String {
        self.config().fallback_model
    }

    fn finish(&self, mut e: Ended) {
        // A call that answered but reported no usage is never free (live final27o: every xAI call
        // was recorded at 0 tokens and $0, outside the budget): tokens from the bytes each way, one
        // per 3 bytes as the reservation counts, at the provider's highest known price.
        let estimated = e.outcome != "failed_before_answer" && e.input_tokens == 0 && e.output_tokens == 0;
        let price = if estimated {
            e.input_tokens = e.bytes_out.div_ceil(3);
            e.output_tokens = e.bytes_in.div_ceil(3);
            prudent_price(e.provider, &e.price)
        } else {
            e.price.clone()
        };
        // https://docs.x.ai/developers/cost-tracking — the final usage frame
        // is cumulative. Do not add a tariff estimate on top of the receipt.
        use usage::CostSource;
        let counted = e.outcome != "failed_before_answer";
        let token_cost = e.anthropic_cost.filter(|_| !estimated).unwrap_or_else(|| price.cost(e.input_tokens, e.output_tokens));
        let (cost, source, label) = match e.cost_in_usd_ticks {
            Some(ticks) => (ticks as f64 / 10_000_000_000.0, CostSource::Provider, "provider"),
            None if !counted => (0.0, CostSource::Estimated, "none"),
            None if estimated || e.outcome == "interrupted" || e.provider == Provider::Custom =>
                (token_cost, CostSource::Estimated, "estimated"),
            None => (token_cost, CostSource::Calculated, "calculated"),
        };
        self.usage.settle_with_source(e.reservation, &name_of(e.provider, &e.price.id), cost,
                                      e.input_tokens, e.output_tokens, counted, source);
        self.egress.append(&egress::Record {
            provider: e.provider.id().into(),
            model: e.price.id.clone(),
            bytes_out: e.bytes_out,
            bytes_in: e.bytes_in,
            input_tokens: e.input_tokens,
            output_tokens: e.output_tokens,
            cost_usd: cost,
            cost_source: label,
            cost_in_usd_ticks: e.cost_in_usd_ticks,
            request_id: e.request_id.clone(),
            outcome: e.outcome.into(),
            elapsed_ms: e.started.elapsed().as_millis() as u64,
            usage_estimated: estimated,
        });
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(json!({
            "provider": e.provider.label(), "model": e.price.label, "outcome": e.outcome, "cost_usd": cost, "cost_source": label,
            "t": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        }));
    }

    /// Answers `body` (Ollama's chat or generate) with cloud model `name`, or says why it may not
    /// or could not: `Err` is the reason the person reads, and the facade then answers locally.
    /// Once the provider has begun to answer, failures end the answer with a note instead.
    pub fn start(self: &Arc<Self>, name: &str, body: &Value, mode: Mode) -> Result<(Response, Value), String> {
        self.start_tracked(name, body, mode, &mut PayloadDispatch::NotAttempted, None)
    }

    pub(crate) fn start_tracked(self: &Arc<Self>, name: &str, body: &Value, mode: Mode, dispatch: &mut PayloadDispatch, reported: Option<ReportedModel>) -> Result<(Response, Value), String> {
        let cfg = self.config();
        if name.starts_with(chatgpt::PREFIX) {
            if !cfg.enabled {
                return Err(tr("i modelli cloud sono spenti nelle Impostazioni").into());
            }
            let mut copy;
            let body = if redact::enabled(&self.dir) {
                copy = body.clone();
                redact::request(&mut copy);
                &copy
            } else {
                body
            };
            return self.chatgpt.start_tracked(self.clone(), name, body, mode, dispatch, reported);
        }
        let (provider, model_id) = parse_name(name).ok_or(tr("nome di modello cloud non valido"))?;
        if !cfg.enabled {
            return Err(tr("i modelli cloud sono spenti nelle Impostazioni").into());
        }
        let pc = cfg.provider(provider);
        if !pc.enabled {
            return Err(trf!("{} è spento nelle Impostazioni", provider.label()));
        }
        let price = pc.model(&model_id).filter(|m| m.priced()).cloned().ok_or_else(|| trf!("{} non ha un prezzo nelle Impostazioni", model_id))?;
        let key = match self.keys.get(provider) {
            Some(k) => k,
            None if provider == Provider::Custom => String::new(),
            None => return Err(trf!("manca la chiave di {}", provider.label())),
        };
        // Impostazioni › Sicurezza › Oscura i segreti (redact.rs), before anything is converted.
        let redacted;
        let body = if redact::enabled(&self.dir) {
            let mut copy = body.clone();
            redact::request(&mut copy);
            redacted = copy;
            &redacted
        } else {
            body
        };
        let mut payload = match provider {
            Provider::Anthropic => anthropic::request(body, &model_id),
            Provider::OpenAI => openai::request(body, &model_id),
            Provider::XAI => openai::xai_request(body, &model_id),
            Provider::Custom => openai::xai_request(body, &model_id),
        }
        .map_err(|e| trf!("richiesta non convertibile ({})", e))?;
        // A streamed Grok response only includes its receipt if explicitly requested.
        // Leave unmarked requests to third-party compatible endpoints alone.
        if provider == Provider::XAI && (pc.base_url.trim_end_matches('/') == "https://api.x.ai"
            || body[earendel_job::ollama::JOB_MARK] == true || body["options"][earendel_job::ollama::PERSON_MARK] == true)
        {
            payload["stream_options"] = json!({"include_usage": true});
        }
        // The budget: the prompt at one token per 3 bytes (more than providers count for text) and
        // the answer's whole bound are reserved before anything leaves; the bound is lowered to
        // what the budget left pays for (usage.rs).
        let bound_key = match provider {
            Provider::Anthropic => "max_tokens",
            Provider::OpenAI => "max_completion_tokens",
            Provider::XAI | Provider::Custom => "max_tokens",
        };
        let wanted = payload[bound_key].as_u64().unwrap_or(translate::DEFAULT_OUTPUT_TOKENS as u64);
        let prompt_tokens = (payload.to_string().len() / 3) as u64;
        // A long prompt may cost more (the model's price tier, config.rs).
        let reserved_price = price.for_prompt(prompt_tokens);
        let input_usd = reserved_price.cost(prompt_tokens, 0);
        let per_token = reserved_price.output_per_mtok.unwrap_or(0.0) / 1e6;
        let reservation = self.usage.reserve(cfg.daily_budget_usd, &name_of(provider, &model_id), input_usd, per_token, wanted)
            .inspect_err(|_| *dispatch = PayloadDispatch::BudgetRefused)?;
        payload[bound_key] = json!(reservation.max_tokens);
        let bytes = payload.to_string().into_bytes();
        let base = pc.base_url.trim_end_matches('/');
        let mut headers = vec![("Content-Type".to_string(), "application/json".to_string()), ("Accept".to_string(), "text/event-stream".to_string()),
                               ("User-Agent".to_string(), format!("Earendel/{}", env!("CARGO_PKG_VERSION")))];
        let url = match provider {
            Provider::Anthropic => {
                headers.push(("x-api-key".into(), key));
                headers.push(("anthropic-version".into(), anthropic::VERSION.into()));
                format!("{base}/v1/messages")
            }
            Provider::OpenAI | Provider::XAI | Provider::Custom => {
                // An endpoint of one's own may take no key.
                if !key.is_empty() {
                    headers.push(("Authorization".into(), format!("Bearer {key}")));
                }
                format!("{base}/v1/chat/completions")
            }
        };
        let request = net::Request { url, method: Some("POST".into()), data: Some(bytes.clone()), headers, timeout: Some(READ_TIMEOUT) };
        let started = Instant::now();
        let out_guard = self.out();
        let mut ended = Ended { provider, price: if provider == Provider::Anthropic { price.clone() } else { reserved_price },
                                bytes_out: bytes.len() as u64, bytes_in: 0, input_tokens: 0, output_tokens: 0, cost_in_usd_ticks: None, anthropic_cost: None,
                                request_id: String::new(), outcome: "failed_before_answer", started, reservation };
        let mut up = match dispatch.send(&request) {
            Ok(r) => r,
            Err(e) => {
                let why = failure(&e, provider);
                ended.request_id = request_id_of_error(&e);
                drop(request);
                self.finish(ended);
                drop(out_guard);
                return Err(why);
            }
        };
        drop(request);
        ended.request_id = up.header("request-id").or_else(|| up.header("x-request-id")).unwrap_or("").to_string();
        let identity = json!({"id": name, "model": price.label, "provider": provider.label()});
        let notice = body["format"].is_null().then(|| {
            if provider == Provider::Custom && loopback_endpoint(base) {
                trf!("_Risposta da {} tramite un endpoint su questo Mac. L’endpoint può inoltrare i messaggi._\n\n", price.label)
            } else {
                trf!("_Risposta da {} ({}): la conversazione è uscita dal Mac._\n\n", price.label, provider.label())
            }
        });
        let streaming = body["stream"].as_bool().unwrap_or(true);
        let cloud = self.clone();
        let model_name = name.to_string();
        let mut run = move |send: &mut dyn FnMut(Value) -> std::io::Result<()>, ended: &mut Ended| -> std::io::Result<Stream> {
            let mut s = Stream::new(&model_name, mode);
            let mut events = anthropic::Events::default();
            loop {
                let line = match up.readline() {
                    Ok(l) => l,
                    Err(_) => {
                        ended.outcome = "interrupted";
                        send(note_frame(&model_name, mode, &trf!("\n\n_La risposta di {} si è interrotta._", provider.label())))?;
                        break;
                    }
                };
                if line.is_empty() {
                    if provider == Provider::Anthropic && !events.finished() {
                        ended.outcome = "interrupted";
                        send(note_frame(&model_name, mode, &trf!("\n\n_La risposta di {} si è interrotta._", provider.label())))?;
                    }
                    break;
                }
                ended.bytes_in += line.len() as u64;
                let text = String::from_utf8_lossy(&line);
                let Some(data) = text.trim_end().strip_prefix("data:").map(str::trim) else { continue };
                if data == "[DONE]" {
                    break;
                }
                let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
                let chunks = match provider {
                    Provider::Anthropic => match events.push(&v) {
                        Ok(c) => c,
                        Err(msg) => {
                            ended.outcome = "interrupted";
                            send(note_frame(&model_name, mode, &trf!("\n\n_{} ha interrotto la risposta: {}._", provider.label(), short(&msg))))?;
                            break;
                        }
                    },
                    Provider::OpenAI | Provider::XAI | Provider::Custom => {
                        if let Some(err) = v.get("error") {
                            ended.outcome = "interrupted";
                            let msg = err["message"].as_str().unwrap_or(tr("errore"));
                            send(note_frame(&model_name, mode, &trf!("\n\n_{} ha interrotto la risposta: {}._", provider.label(), short(msg))))?;
                            break;
                        }
                        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
                            ended.input_tokens = u["prompt_tokens"].as_u64().unwrap_or(ended.input_tokens);
                            ended.output_tokens = u["completion_tokens"].as_u64().unwrap_or(ended.output_tokens);
                            if provider == Provider::XAI {
                                // Some Grok models report reasoning outside completion_tokens.
                                if let Some(total) = u["total_tokens"].as_u64() {
                                    ended.output_tokens = ended.output_tokens.max(total.saturating_sub(ended.input_tokens));
                                }
                                if let Some(ticks) = u["cost_in_usd_ticks"].as_u64() {
                                    ended.cost_in_usd_ticks = Some(ticks);
                                }
                            }
                        }
                        vec![v]
                    }
                };
                for c in chunks {
                    for f in s.push(&c) {
                        send(f)?;
                    }
                }
            }
            if provider == Provider::Anthropic {
                ended.input_tokens = events.input_tokens;
                ended.output_tokens = events.output_tokens;
                ended.anthropic_cost = Some(events.cost(&ended.price));
                if ended.outcome == "failed_before_answer" {
                    ended.outcome = if events.refused { "refused_by_provider" } else { "ok" };
                }
            } else if ended.outcome == "failed_before_answer" {
                ended.outcome = "ok";
            }
            Ok(s)
        };
        if !streaming {
            let mut text = notice.clone().unwrap_or_default();
            let mut calls: Option<Value> = None;
            let mut s = run(&mut |f: Value| -> std::io::Result<()> {
                if let Some(t) = f["message"]["content"].as_str().or_else(|| f["response"].as_str()) {
                    text.push_str(t);
                }
                if let Some(c) = f["message"].get("tool_calls") {
                    calls = Some(c.clone());
                }
                Ok(())
            }, &mut ended)
            .map_err(|e| e.to_string())?;
            cloud.finish(ended);
            drop(out_guard);
            let mut answer = s.response();
            match mode {
                Mode::Chat => {
                    answer["message"]["content"] = json!(text);
                    if let Some(c) = calls {
                        answer["message"]["tool_calls"] = c;
                    }
                }
                Mode::Generate => answer["response"] = json!(text),
            }
            return Ok((Response::json(200, &answer), identity));
        }
        let name = name.to_string();
        let response = Response::stream(
            "application/x-ndjson",
            Box::new(move |out| {
                let _out = out_guard;
                if let Some(n) = &notice {
                    out.send(format!("{}\n", note_frame(&name, mode, n)).as_bytes())?;
                }
                let result = run(&mut |f: Value| out.send(format!("{f}\n").as_bytes()), &mut ended);
                match result {
                    Ok(mut s) => {
                        // Publish the receipt before the UI can observe completion.
                        cloud.finish(ended);
                        out.send(format!("{}\n", s.finish()).as_bytes())
                    }
                    Err(e) => {
                        // The caller went away: what was spent still counts.
                        ended.outcome = "interrupted";
                        cloud.finish(ended);
                        Err(e)
                    }
                }
            }),
        );
        Ok((response, identity))
    }
}

/// A hold asked for with `owner` and `host` (the host's name for its jobs and its process id) lasts as
/// long as that host has its job open in the engine.
fn bind_to_job(usage: &usage::Usage, id: &str, v: &Value) {
    let name = |k: &str| v[k].as_str().map(str::trim).filter(|s| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)).map(str::to_string);
    if let (Some(owner), Some(host)) = (name("owner"), name("host")) {
        if v["declare_hold"] == true {
            usage.bind_turn(id, &owner, JOB_OPEN_GRACE_SECONDS);
        } else {
            usage.bind(id, &owner, &host);
        }
    }
}

/// The price an unreported call is counted at: the provider's highest known (never below the model's
/// own); an endpoint on this Mac stays free, as its model's own price says.
fn prudent_price(p: Provider, own: &ModelPrice) -> ModelPrice {
    if own.input_per_mtok == Some(0.0) && own.output_per_mtok == Some(0.0) {
        return own.clone();
    }
    let (high_in, high_out) = prices::prudent(p);
    let input = own.input_per_mtok.unwrap_or(0.0).max(high_in);
    let output = own.output_per_mtok.unwrap_or(0.0).max(high_out);
    ModelPrice::new(&own.id, &own.label, Some(input), Some(output))
}

/// One frame of text written by Earendel inside a cloud answer.
pub(crate) fn note_frame(name: &str, mode: Mode, text: &str) -> Value {
    let mut f = json!({"model": name, "created_at": translate::now_rfc3339(), "done": false});
    match mode {
        Mode::Chat => f["message"] = json!({"role": "assistant", "content": text}),
        Mode::Generate => f["response"] = json!(text),
    }
    f
}

fn short(s: &str) -> String {
    let t: String = s.chars().take(160).collect();
    t.trim_end_matches('.').to_string()
}

fn request_id_of_error(e: &earendel_host::resident_model::io::PyExc) -> String {
    net::error_header(e, "request-id").or_else(|| net::error_header(e, "x-request-id")).unwrap_or("").to_string()
}

fn chat_refusal(e: &earendel_host::resident_model::io::PyExc) -> &'static str {
    let Some((_, status, _, body)) = &e.http else { return "cloud_unavailable" };
    match *status {
        400 => {
            let error = serde_json::from_slice::<Value>(body).unwrap_or_default();
            let message = error["error"]["message"].as_str().unwrap_or("").to_ascii_lowercase();
            if message.contains("max_tokens") && ["maximum", "exceed", "too large", "greater than", ">"].iter().any(|s| message.contains(*s)) {
                "cloud_response_limit"
            } else if message.contains("credit balance is too low") {
                "cloud_credit"
            } else {
                "cloud_rejected"
            }
        }
        401 | 403 => "cloud_auth",
        402 => "cloud_credit",
        429 => "cloud_rate_limit",
        500..=599 => "cloud_unavailable",
        _ => "cloud_rejected",
    }
}

/// Why a call failed before any answer, in the person's words.
fn failure(e: &earendel_host::resident_model::io::PyExc, p: Provider) -> String {
    let label = p.label();
    let Some((_, code, _, body)) = &e.http else { return trf!("{} non ha risposto", label) };
    let message = serde_json::from_slice::<Value>(body).ok().and_then(|v| v["error"]["message"].as_str().map(short)).unwrap_or_default();
    match *code {
        401 | 403 => trf!("la chiave di {} non è valida o non ha i permessi", label),
        429 => match net::error_header(e, "retry-after") {
            Some(s) => trf!("troppe richieste: {} chiede di riprovare tra {} secondi", label, s.trim()),
            None => trf!("troppe richieste: {} chiede di riprovare più tardi", label),
        },
        402 => trf!("il credito presso {} è esaurito", label),
        500..=599 => trf!("{} non è disponibile in questo momento ({})", label, code),
        _ if message.is_empty() => trf!("{} ha rifiutato la richiesta ({})", label, code),
        _ => trf!("{} ha rifiutato la richiesta ({}): {}", label, code, message),
    }
}


/// The provider's models list (`{"data": [{"id", "display_name"?}]}`) as «Collega» shows it: chat
/// models only, known ones first in the table's order, each with its price; an unknown one at the
/// provider's highest known price, said so. `chosen` are the ones already in cloud.json.
pub fn connect_rows(p: Provider, listed: &Value, chosen: &[String]) -> Vec<Value> {
    let ids: Vec<(String, String)> = listed["data"].as_array().map(|a| a.iter().filter_map(|m| {
        let id = m["id"].as_str()?.trim();
        (!id.is_empty() && id.len() <= 120 && prices::chat_model(p, id)).then(|| (id.to_string(), m["display_name"].as_str().unwrap_or("").to_string()))
    }).collect()).unwrap_or_default();
    let (high_in, high_out) = prices::prudent(p);
    // A known model keeps the id the provider listed (a dated snapshot, for some): a chat sends it.
    let mut known: Vec<Value> = prices::TABLE.iter().filter(|k| k.provider == p).filter_map(|k| {
        let (id, _) = ids.iter().find(|(id, _)| prices::same_model(p, k.id, id))?;
        Some(json!({
            "id": id, "label": k.label, "about": k.about, "input_per_mtok": k.input, "output_per_mtok": k.output,
            "long_from_tokens": k.tier.map(|t| t.0), "long_factor": k.tier.map(|t| t.1), "price_known": true, "default": k.default,
            "chosen": chosen.iter().any(|c| c == id),
        }))
    }).collect();
    let mut unknown: Vec<Value> = ids.iter().filter(|(id, _)| prices::known(p, id).is_none()).map(|(id, name)| json!({
        "id": id, "label": if name.is_empty() { id.clone() } else { name.clone() },
        "about": tr("Prezzo non ancora nella tabella di Earendel: si conta il più alto noto del fornitore."),
        "input_per_mtok": high_in, "output_per_mtok": high_out, "long_from_tokens": null, "long_factor": null, "price_known": false, "default": false,
        "chosen": chosen.iter().any(|c| c == id),
    })).collect();
    unknown.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    known.append(&mut unknown);
    known
}

#[test]
fn loopback_endpoint_matches_the_host_not_a_prefix_or_path() {
    for base in ["http://127.0.0.1:8000", "https://localhost/api", "http://[::1]", "https://[::1]:4000/proxy"] {
        assert!(loopback_endpoint(base), "{base}");
    }
    for base in ["https://localhost.example", "https://127.0.0.1.example", "https://localhost@elsewhere", "https://remote/localhost"] {
        assert!(!loopback_endpoint(base), "{base}");
    }
}

#[test]
fn custom_endpoint_status_distinguishes_a_saved_key_from_a_usable_address() {
    let dir = std::env::temp_dir().join(format!("earendel-endpoint-status-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let cloud = Cloud::new(&dir, Box::new(keys::MemoryKeys::default()), String::new());
    let without = cloud.set_config(&json!({
        "enabled": true,
        "custom": {"enabled": true, "base_url": "http://localhost:1234", "models": [{"id": "local-model", "label": "Local"}]}
    })).unwrap();
    let with = cloud.set_key(&json!({"provider": "custom", "key": "fake-key-for-this-test-only"})).unwrap();
    assert!(cloud.set_config(&json!({"custom":{"forget_address":true}})).is_err());
    let removed = cloud.set_key(&json!({"provider": "custom", "remove": true})).unwrap();
    let changed = cloud.set_config(&json!({"custom":{"base_url":"http://127.0.0.1:8899"}})).unwrap();
    assert_eq!(changed["providers"]["custom"]["models"], json!([]));
    let reset = cloud.set_config(&json!({"custom":{"forget_address":true}})).unwrap();
    assert_eq!(reset["providers"]["custom"]["base_url"], "");
    assert_eq!(reset["providers"]["custom"]["enabled"], false);
    assert_eq!(reset["providers"]["custom"]["models"], json!([]));
    assert_eq!(reset["providers"]["openai"], without["providers"]["openai"]);
    std::fs::remove_dir_all(&dir).unwrap();
    for (status, saved) in [(without, false), (with, true), (removed, false)] {
        let endpoint = &status["providers"]["custom"];
        assert_eq!(endpoint["has_key"], saved);
        assert_eq!(endpoint["models"][0]["usable"], true);
    }
}
