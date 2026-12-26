//! «Continua con ChatGPT»: the person's ChatGPT Plus or Pro plan as a cloud credential, through
//! OpenAI's documented flow for open-source apps that run locally ("Sign in with ChatGPT", ChatGPT
//! plan usage; developers.openai.com/siwc, read 2026-11-01; the requirements and how Earendel
//! meets them: docs/chatgpt-sign-in.md). Written from that documentation alone: none of the
//! DevKit's code is used (its licence is noncommercial, not AGPL-compatible).
//!
//! - Sign-in: Authorization Code with PKCE (S256) in the system browser, the callback on
//!   `http://127.0.0.1:<port>/auth/callback`. The first sign-in registers the client dynamically
//!   (`client_id=dynamic_agent_client`, `agent_name_hint=Earendel`, the host's `ext_agent_host_id`);
//!   the issued `client_id` is kept and reused. No client secret exists.
//! - Scopes: `openid profile email offline_access resource.invoke chatgpt.tokens.use.direct`, with
//!   `resource=https://api.openai.com/v1`. Plan usage is on only when the token response grants
//!   `chatgpt.tokens.use.direct`.
//! - The ID token is checked (RS256 against OpenAI's JWKS, issuer, audience, expiry, nonce) before
//!   anything is saved. Tokens live in the login Keychain (item `chatgpt` of the gate's service),
//!   read only by this process: never in a file, a log, the egress record, the app or a model.
//!   `chatgpt.json` keeps what is not secret: the host id, the issued client id, the account's email.
//! - Access tokens last an hour: refreshed before a request when less than five minutes are left,
//!   one refresh at a time. Disconnecting revokes the refresh token at the revocation endpoint,
//!   then deletes the tokens; the host id and client id stay for the next sign-in, as documented.
//! - Models come from `GET /v1/models` (`visibility: "list"`), answers from `POST /v1/responses`
//!   with `store: false` and `stream: true`. Diagnostics uses the same plan transport for
//!   an explicitly submitted preview, without the chat's tools or local fallback.

mod diagnosis;

use earendel_i18n::{tr, trf};
use super::egress;
use crate::http::Response;
use crate::translate::{self, Mode, Stream};
use earendel_setup::http as net;
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The provider id in model names (`cloud/chatgpt/<slug>`), the egress record and the status.
pub const ID: &str = "chatgpt";
pub const LABEL: &str = "ChatGPT";
/// Model names served with the plan.
pub const PREFIX: &str = "cloud/chatgpt/";
/// The Keychain account (service [`super::keys::SERVICE`]) holding the tokens.
pub const SECRET: &str = "chatgpt";
/// What is not secret: host id, issued client id, account email and subject, granted scopes.
pub const FILE: &str = "chatgpt.json";
pub const ISSUER: &str = "https://auth.openai.com";
pub const API_BASE: &str = "https://api.openai.com";
/// The protected resource of every token in this flow.
pub const RESOURCE: &str = "https://api.openai.com/v1";
pub const SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
pub const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
/// The first-registration entry point, never saved as the client id.
pub const DYNAMIC_CLIENT: &str = "dynamic_agent_client";
/// The app's own name at registration (the terms: "use your app's own name").
pub const AGENT_NAME: &str = "Earendel";
/// Where the person sees and limits what Earendel uses of the plan.
pub const USAGE_URL: &str = "https://chatgpt.com/settings/usage";
/// The documented example port; any free one is accepted, only the port may vary.
pub const PREFERRED_PORT: u16 = 1455;
pub const CALLBACK_PATH: &str = "/auth/callback";
/// How long the browser has to come back.
const SIGN_IN_WINDOW: Duration = Duration::from_secs(600);
/// Refresh when less than this is left of the access token.
const REFRESH_MARGIN: u64 = 300;
/// The model list is asked again after this.
const MODELS_TTL: Duration = Duration::from_secs(600);
const READ_TIMEOUT: f64 = 120.0;
/// Refresh errors after which the tokens are unusable (Errors and recovery › Refresh errors).
const DEAD_REFRESH: [&str; 6] = ["invalid_grant", "invalid_refresh_token", "token_expired", "refresh_token_expired", "refresh_token_invalidated", "refresh_token_reused"];

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// MARK: - Small encodings

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url without padding (RFC 7636 §4.2).
pub fn b64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 2);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (*b as u32) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(B64URL[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

/// Base64url (padding and the standard alphabet tolerated).
pub fn b64url_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        } as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn random(n: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; n];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).expect("system random");
    bytes
}

/// A fresh random value for `state`, `nonce` or the PKCE verifier (32 bytes, 43 characters).
pub fn random_token() -> String {
    b64url(&random(32))
}

/// The S256 challenge of a PKCE verifier.
pub fn challenge(verifier: &str) -> String {
    b64url(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()).as_ref())
}

/// A version-4 UUID as the documented host id: `urn:uuid:…`.
pub fn new_host_id() -> String {
    let mut b = random(16);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("urn:uuid:{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn form(pairs: &[(&str, &str)]) -> Vec<u8> {
    pairs.iter().map(|(k, v)| format!("{}={}", pct(k), pct(v))).collect::<Vec<_>>().join("&").into_bytes()
}

/// Percent-encoding of a query or form value (unreserved characters kept).
pub fn pct(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn unpct(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = if b[i] == b'%' { s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) } else { None };
        match (b[i], hex) {
            (b'+', _) => out.push(b' '),
            (b'%', Some(v)) => {
                out.push(v);
                i += 2;
            }
            (c, _) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `a=1&b=2` → pairs, decoded.
pub fn query(q: &str) -> Vec<(String, String)> {
    q.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').unwrap_or((p, ""))).map(|(k, v)| (unpct(k), unpct(v))).collect()
}

// MARK: - HTTP

/// One call: `Ok((status, body))` for any HTTP answer, `Err` when nothing came back.
fn call(url: &str, method: &str, data: Option<Vec<u8>>, headers: Vec<(String, String)>, timeout: f64) -> Result<(u16, Vec<u8>), String> {
    let mut h = headers;
    h.push(("User-Agent".into(), format!("Earendel/{}", env!("CARGO_PKG_VERSION"))));
    let req = net::Request { url: url.to_string(), method: Some(method.into()), data, headers: h, timeout: Some(timeout) };
    match net::urlopen(&req) {
        Ok(mut r) => {
            let mut body = vec![];
            loop {
                let chunk = r.read(64 * 1024).map_err(|e| e.message.clone())?;
                if chunk.is_empty() {
                    break;
                }
                body.extend(chunk);
            }
            Ok((200, body))
        }
        Err(e) => match &e.http {
            Some((_, code, _, body)) => Ok((*code, body.clone())),
            None => Err(e.message.clone()),
        },
    }
}

fn json_of(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap_or(Value::Null)
}

// MARK: - Saved state

/// `chatgpt.json`: nothing here is a credential (the host id "is not an authentication credential").
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Account {
    pub host_id: String,
    pub client_id: String,
    pub email: String,
    pub subject: String,
    pub scopes: Vec<String>,
    /// The last sign-in or refresh said the tokens cannot be used: sign in again.
    pub needs_sign_in: bool,
}

impl Account {
    fn read(path: &Path) -> Account {
        let v: Value = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Account {
            host_id: s("ext_agent_host_id"),
            client_id: s("client_id"),
            email: s("email"),
            subject: s("subject"),
            scopes: v["scopes"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            needs_sign_in: v["needs_sign_in"] == json!(true),
        }
    }

    fn write(&self, path: &Path) -> Result<(), String> {
        let v = json!({"ext_agent_host_id": self.host_id, "client_id": self.client_id, "email": self.email, "subject": self.subject,
                       "issuer": ISSUER, "scopes": self.scopes, "needs_sign_in": self.needs_sign_in});
        super::write_private(path, format!("{v}\n").as_bytes()).map_err(|e| trf!("{} non salvato: {}", FILE, e))
    }

    pub fn plan_usage(&self) -> bool {
        self.scopes.iter().any(|s| s == PLAN_SCOPE)
    }
}

/// The Keychain item: the token set, replaced together.
#[derive(Debug, Clone, Default)]
struct Tokens {
    access: String,
    refresh: String,
    id_token: String,
    expires_at: u64,
    earliest_refresh_at: u64,
}

impl Tokens {
    fn from_response(v: &Value, previous: Option<&Tokens>) -> Option<Tokens> {
        let access = v["access_token"].as_str()?.to_string();
        let t = now();
        Some(Tokens {
            access,
            refresh: v["refresh_token"].as_str().map(str::to_string).or_else(|| previous.map(|p| p.refresh.clone())).unwrap_or_default(),
            id_token: v["id_token"].as_str().map(str::to_string).or_else(|| previous.map(|p| p.id_token.clone())).unwrap_or_default(),
            expires_at: t + v["expires_in"].as_u64().unwrap_or(3600),
            earliest_refresh_at: v["earliest_refresh_at"].as_u64().unwrap_or(0),
        })
    }

    fn to_text(&self) -> String {
        json!({"access_token": self.access, "refresh_token": self.refresh, "id_token": self.id_token,
               "expires_at": self.expires_at, "earliest_refresh_at": self.earliest_refresh_at}).to_string()
    }

    fn parse(text: &str) -> Option<Tokens> {
        let v: Value = serde_json::from_str(text).ok()?;
        Some(Tokens {
            access: v["access_token"].as_str()?.to_string(),
            refresh: v["refresh_token"].as_str().unwrap_or("").to_string(),
            id_token: v["id_token"].as_str().unwrap_or("").to_string(),
            expires_at: v["expires_at"].as_u64().unwrap_or(0),
            earliest_refresh_at: v["earliest_refresh_at"].as_u64().unwrap_or(0),
        })
    }
}

// MARK: - The ID token

/// The OpenID configuration the flow needs (from `<issuer>/.well-known/openid-configuration`).
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub issuer: String,
    pub authorize: String,
    pub token: String,
    pub revocation: String,
    pub jwks: String,
}

fn discover(issuer: &str) -> Result<Endpoints, String> {
    let (code, body) = call(&format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/')), "GET", None, vec![], 15.0)
        .map_err(|e| trf!("OpenAI non risponde ({})", e))?;
    let v = json_of(&body);
    if code != 200 || v["issuer"].as_str() != Some(issuer) {
        return Err(trf!("configurazione di accesso di OpenAI non valida ({})", code));
    }
    let s = |k: &str| v[k].as_str().map(str::to_string).ok_or_else(|| trf!("configurazione di accesso senza {}", k));
    Ok(Endpoints { issuer: issuer.to_string(), authorize: s("authorization_endpoint")?, token: s("token_endpoint")?, revocation: s("revocation_endpoint")?, jwks: s("jwks_uri")? })
}

/// The ID token's claims once its signature (RS256, a key of `jwks`), issuer, audience, expiry
/// and nonce are right; `Err` says which check failed.
pub fn verify_id_token(token: &str, jwks: &Value, issuer: &str, client_id: &str, nonce: &str, at: u64) -> Result<Value, String> {
    let mut parts = token.split('.');
    let (Some(h), Some(p), Some(s), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return Err("ID token malformato".into()) };
    let header: Value = b64url_decode(h).and_then(|b| serde_json::from_slice(&b).ok()).ok_or("ID token malformato")?;
    if header["alg"].as_str() != Some("RS256") {
        return Err(tr("ID token con un algoritmo non accettato").into());
    }
    let kid = header["kid"].as_str().unwrap_or("");
    let key = jwks["keys"]
        .as_array()
        .and_then(|keys| keys.iter().find(|k| k["kty"] == "RSA" && (kid.is_empty() || k["kid"].as_str() == Some(kid))))
        .ok_or("chiave dell'ID token sconosciuta")?;
    let n = key["n"].as_str().and_then(b64url_decode).ok_or("chiave RSA senza modulo")?;
    let e = key["e"].as_str().and_then(b64url_decode).ok_or("chiave RSA senza esponente")?;
    let signature = b64url_decode(s).ok_or("firma dell'ID token malformata")?;
    ring::signature::RsaPublicKeyComponents { n: &n, e: &e }
        .verify(&ring::signature::RSA_PKCS1_2048_8192_SHA256, format!("{h}.{p}").as_bytes(), &signature)
        .map_err(|_| tr("firma dell'ID token non valida"))?;
    let claims: Value = b64url_decode(p).and_then(|b| serde_json::from_slice(&b).ok()).ok_or("ID token malformato")?;
    if claims["iss"].as_str() != Some(issuer) {
        return Err(tr("ID token di un altro emittente").into());
    }
    let aud_ok = match &claims["aud"] {
        Value::String(a) => a == client_id,
        Value::Array(a) => a.iter().any(|x| x.as_str() == Some(client_id)),
        _ => false,
    };
    if !aud_ok {
        return Err(tr("ID token per un altro client").into());
    }
    // A small clock skew is allowed (the documentation's example uses five seconds).
    if claims["exp"].as_u64().is_none_or(|exp| exp + 5 < at) {
        return Err("ID token scaduto".into());
    }
    if claims["nonce"].as_str() != Some(nonce) {
        return Err(tr("ID token di un altro tentativo (nonce)").into());
    }
    if claims["sub"].as_str().is_none_or(str::is_empty) {
        return Err("ID token senza soggetto".into());
    }
    Ok(claims)
}

// MARK: - The sign-in

/// Opens the authorization URL in the system browser (tests record it instead).
pub type Opener = Box<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

pub fn system_browser() -> Opener {
    Box::new(|url: &str| {
        // `open` hands the URL to the default browser; the URL is never logged (it may carry an id_token_hint).
        let status = std::process::Command::new("/usr/bin/open").arg(url).status().map_err(|e| trf!("browser non aperto ({})", e))?;
        status.success().then_some(()).ok_or_else(|| tr("browser non aperto").to_string())
    })
}

/// Account-specific model metadata from the same authorized listing as the picker.
#[derive(Clone)]
struct PlanModel {
    slug: String,
    label: String,
    efforts: Vec<String>,
    default_effort: Option<String>,
}

impl PlanModel {
    fn from_listing(row: &Value) -> Option<Self> {
        let slug = row["slug"].as_str().filter(|s| super::config::model_id_ok(s))?;
        let efforts = row["supported_reasoning_levels"].as_array().into_iter().flatten()
            .filter_map(|level| level["effort"].as_str())
            // Match the effort token the chat header and filter can carry.
            .filter(|s| !s.is_empty() && s.len() <= 16 && s.as_bytes()[0].is_ascii_alphanumeric()
                && s.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c)))
            .map(str::to_owned).collect();
        Some(Self { slug: slug.into(), label: row["display_name"].as_str().unwrap_or(slug).into(),
            efforts, default_effort: row["default_reasoning_level"].as_str().map(str::to_owned) })
    }

    fn effort_for(&self, think: &Value) -> Option<&str> {
        let asked = match think {
            Value::Bool(false) => "none",
            Value::Bool(true) => self.default_effort.as_deref().filter(|v| *v != "none")?,
            Value::String(s) => s.as_str(),
            _ => return None,
        };
        self.efforts.iter().find(|level| level.as_str() == asked).map(String::as_str)
    }

    fn picker_pair(self) -> (String, String) { (self.slug, self.label) }
}

type ModelList = Vec<PlanModel>;

/// One attempt in progress.
struct Pending {
    cancelled: Arc<AtomicBool>,
}

/// Where the sign-in stands, for the Settings row.
#[derive(Debug, Clone, PartialEq)]
enum Phase {
    Idle,
    Waiting,
    Failed(String),
    Declined,
}

pub struct ChatGpt {
    dir: PathBuf,
    keys: Arc<dyn super::keys::KeyStore>,
    issuer: String,
    api_base: String,
    opener: Opener,
    endpoints: Mutex<Option<Endpoints>>,
    pending: Mutex<Option<Pending>>,
    phase: Mutex<Phase>,
    /// One refresh at a time (the refresh token rotates).
    refreshing: Mutex<()>,
    models: Mutex<Option<(Instant, ModelList)>>,
    /// A background read of the model list is under way.
    listing: AtomicBool,
    /// After a usage-limit answer: when it came, so the row can say so.
    limit_reached: Mutex<Option<u64>>,
}

/// Ordinary chat can explain a failure to the person. A diagnosis only
/// returns the fixed category, never an upstream error body.
struct PlanError {
    kind: &'static str,
    reason: String,
}

impl PlanError {
    fn new(kind: &'static str, reason: impl Into<String>) -> Self {
        Self { kind, reason: reason.into() }
    }

    fn category(status: u16, code: &str) -> &'static str {
        match code {
            "subscription_sharing_usage_limit_exceeded" | "insufficient_quota" => "quota",
            "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => "unavailable",
            "subscription_sharing_invalid_user" | "subscription_sharing_user_not_eligible"
            | "subscription_sharing_route_not_supported" | "chatpass_v2_scope_not_authorized"
            | "chatpass_v2_invalid_authorization_context" => "permission",
            _ => match status {
                401 | 403 => "permission",
                429 => "quota",
                408 | 504 => "network",
                _ => "unavailable",
            },
        }
    }
}

/// A single plan request, including a possible 401 renewal. Record its
/// outcome even on a failed connection, a cut stream or a dropped reader.
struct PlanCall {
    guard: super::Out,
    started: Instant,
    record: egress::Record,
    label: String,
}

impl Drop for PlanCall {
    fn drop(&mut self) {
        self.guard.0.finish_plan(&mut self.record, self.started, &self.label);
    }
}

impl ChatGpt {
    pub fn new(dir: &Path, keys: Arc<dyn super::keys::KeyStore>, issuer: &str, api_base: &str, opener: Opener) -> ChatGpt {
        ChatGpt {
            dir: dir.to_path_buf(),
            keys,
            issuer: issuer.trim_end_matches('/').to_string(),
            api_base: api_base.trim_end_matches('/').to_string(),
            opener,
            endpoints: Mutex::new(None),
            pending: Mutex::new(None),
            phase: Mutex::new(Phase::Idle),
            refreshing: Mutex::new(()),
            models: Mutex::new(None),
            listing: AtomicBool::new(false),
            limit_reached: Mutex::new(None),
        }
    }

    fn path(&self) -> PathBuf {
        self.dir.join(FILE)
    }

    pub fn account(&self) -> Account {
        Account::read(&self.path())
    }

    fn tokens(&self) -> Option<Tokens> {
        self.keys.get_secret(SECRET).and_then(|t| Tokens::parse(&t))
    }

    fn endpoints(&self) -> Result<Endpoints, String> {
        let mut cached = self.endpoints.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = cached.as_ref() {
            return Ok(e.clone());
        }
        let e = discover(&self.issuer)?;
        *cached = Some(e.clone());
        Ok(e)
    }

    fn set_phase(&self, p: Phase) {
        *self.phase.lock().unwrap_or_else(|e| e.into_inner()) = p;
    }

    /// Signed in with tokens in the Keychain and plan usage granted: the models may be offered.
    pub fn usable(&self) -> bool {
        let a = self.account();
        a.plan_usage() && !a.needs_sign_in && self.tokens().is_some()
    }

    /// The Settings row's state. Never a token.
    pub fn status(&self) -> Value {
        let a = self.account();
        let connected = self.tokens().is_some() && !a.needs_sign_in;
        let phase = self.phase.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let state = match (&phase, connected) {
            (Phase::Waiting, _) => "connecting",
            (_, true) if a.plan_usage() => "connected",
            (_, true) => "plan_disabled",
            (_, false) if a.needs_sign_in => "needs_sign_in",
            _ => "disconnected",
        };
        let error = match &phase {
            Phase::Failed(e) => json!(e),
            Phase::Declined => json!(tr("l'uso del piano non è stato concesso")),
            _ => Value::Null,
        };
        json!({"label": LABEL, "state": state, "email": if connected || a.needs_sign_in { json!(a.email) } else { Value::Null },
               "plan_usage": connected && a.plan_usage(), "error": error, "usage_url": USAGE_URL,
               "limit_reached_at": *self.limit_reached.lock().unwrap_or_else(|e| e.into_inner())})
    }

    /// `POST /earendel/cloud/chatgpt/connect`: starts a sign-in and opens the browser. The URL
    /// never leaves this process; the Settings row follows [`Self::status`].
    pub fn connect(self: &Arc<Self>) -> Result<Value, String> {
        let endpoints = self.endpoints()?;
        let mut account = self.account();
        if account.host_id.is_empty() {
            // Chosen and kept before the first sign-in, reused for every later one.
            account.host_id = new_host_id();
            account.write(&self.path())?;
        }
        if let Some(p) = self.pending.lock().unwrap_or_else(|e| e.into_inner()).take() {
            p.cancelled.store(true, Ordering::SeqCst);
        }
        let listener = TcpListener::bind(("127.0.0.1", PREFERRED_PORT)).or_else(|_| TcpListener::bind(("127.0.0.1", 0))).map_err(|e| trf!("porta locale non disponibile ({})", e))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let redirect = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");
        let (state, nonce, verifier) = (random_token(), random_token(), random_token());
        let returning = !account.client_id.is_empty();
        let client = if returning { account.client_id.clone() } else { DYNAMIC_CLIENT.to_string() };
        let mut params: Vec<(&str, String)> = vec![
            ("client_id", client.clone()),
            ("response_type", "code".into()),
            ("redirect_uri", redirect.clone()),
            ("scope", SCOPES.into()),
            ("resource", RESOURCE.into()),
            ("state", state.clone()),
            ("nonce", nonce.clone()),
            ("code_challenge_method", "S256".into()),
            ("code_challenge", challenge(&verifier)),
            ("ext_agent_host_id", account.host_id.clone()),
        ];
        if returning {
            if let Some(t) = self.tokens().filter(|t| !t.id_token.is_empty()) {
                params.push(("id_token_hint", t.id_token));
            }
            if !account.email.is_empty() {
                params.push(("login_hint", account.email.clone()));
            }
            // Enabling plan usage after an earlier decline asks for consent again (Errors and recovery).
            if !account.plan_usage() && !account.subject.is_empty() {
                params.push(("prompt", "consent".into()));
            }
        } else {
            params.push(("agent_name_hint", AGENT_NAME.into()));
        }
        let url = format!("{}?{}", endpoints.authorize, params.iter().map(|(k, v)| format!("{k}={}", pct(v))).collect::<Vec<_>>().join("&"));
        let cancelled = Arc::new(AtomicBool::new(false));
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pending { cancelled: cancelled.clone() });
        self.set_phase(Phase::Waiting);
        let attempt = Attempt { state, nonce, verifier, redirect, client, returning };
        let me = self.clone();
        std::thread::spawn(move || me.wait(listener, attempt, endpoints, cancelled));
        if let Err(e) = (self.opener)(&url) {
            self.set_phase(Phase::Failed(e.clone()));
            return Err(e);
        }
        Ok(self.status())
    }

    /// The callback listener: one valid callback ends it, or the window, or a newer attempt.
    fn wait(&self, listener: TcpListener, attempt: Attempt, endpoints: Endpoints, cancelled: Arc<AtomicBool>) {
        let deadline = Instant::now() + SIGN_IN_WINDOW;
        while Instant::now() < deadline && !cancelled.load(Ordering::SeqCst) {
            let stream = match listener.accept() {
                Ok((s, _)) => s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                Err(_) => continue,
            };
            let Some(params) = read_callback(&stream) else {
                reply_page(stream, 404, tr("Pagina non trovata."));
                continue;
            };
            let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
            // A callback for another attempt (or a stray request) is not this one's answer.
            if get("state").as_deref() != Some(attempt.state.as_str()) {
                reply_page(stream, 400, tr("Richiesta non riconosciuta: torna a Earendel e riprova."));
                continue;
            }
            let outcome = self.finish_sign_in(&attempt, &endpoints, &get);
            match &outcome {
                Ok(()) => reply_page(stream, 200, tr("Earendel è collegato a ChatGPT. Puoi chiudere questa finestra.")),
                Err(Phase::Declined) => reply_page(stream, 200, tr("Nessun collegamento: puoi chiudere questa finestra.")),
                Err(Phase::Failed(why)) => reply_page(stream, 400, &trf!("Collegamento non riuscito: {}.", why)),
                Err(_) => reply_page(stream, 400, tr("Collegamento non riuscito.")),
            }
            self.set_phase(outcome.err().unwrap_or(Phase::Idle));
            self.pending.lock().unwrap_or_else(|e| e.into_inner()).take();
            return;
        }
        if !cancelled.load(Ordering::SeqCst) {
            self.set_phase(Phase::Failed(tr("il browser non è tornato a Earendel entro dieci minuti").into()));
            self.pending.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
    }

    /// The documented callback steps: error, issued client id, code exchange, ID token, scopes, save.
    fn finish_sign_in(&self, attempt: &Attempt, endpoints: &Endpoints, get: &dyn Fn(&str) -> Option<String>) -> Result<(), Phase> {
        if let Some(err) = get("error") {
            return Err(if err == "access_denied" { Phase::Declined } else { Phase::Failed(format!("OpenAI ha risposto {}", short(&err))) });
        }
        let code = get("code").filter(|c| !c.is_empty()).ok_or_else(|| Phase::Failed(tr("risposta senza codice").into()))?;
        let mut account = self.account();
        let client = match (attempt.returning, get("client_id")) {
            // A new registration must name its issued client.
            (false, Some(id)) if !id.is_empty() && id != DYNAMIC_CLIENT => id,
            (false, _) => return Err(Phase::Failed(tr("registrazione incompleta: OpenAI non ha indicato il client").into())),
            (true, Some(id)) if !id.is_empty() && id != attempt.client => return Err(Phase::Failed("OpenAI ha indicato un client diverso da quello registrato".into())),
            (true, _) => attempt.client.clone(),
        };
        if !attempt.returning {
            // Saved before the exchange, so a later attempt reuses it if this code expires.
            account.client_id = client.clone();
            account.write(&self.path()).map_err(Phase::Failed)?;
        }
        let body = form(&[("grant_type", "authorization_code"), ("client_id", &client), ("code", &code), ("code_verifier", &attempt.verifier),
                          ("redirect_uri", &attempt.redirect), ("resource", RESOURCE)]);
        let (status, reply) = call(&endpoints.token, "POST", Some(body), vec![("Content-Type".into(), "application/x-www-form-urlencoded".into()), ("Accept".into(), "application/json".into())], 30.0)
            .map_err(|e| Phase::Failed(trf!("OpenAI non risponde ({})", e)))?;
        let v = json_of(&reply);
        if status != 200 {
            let code = v["error"].as_str().unwrap_or("errore");
            return Err(Phase::Failed(trf!("scambio del codice rifiutato ({}, {})", status, short(code))));
        }
        let tokens = Tokens::from_response(&v, None).ok_or_else(|| Phase::Failed(tr("risposta senza token").into()))?;
        let id_token = v["id_token"].as_str().ok_or_else(|| Phase::Failed(tr("risposta senza ID token").into()))?;
        let (_, jwks) = call(&endpoints.jwks, "GET", None, vec![], 15.0).map_err(|e| Phase::Failed(trf!("chiavi di OpenAI non lette ({})", e)))?;
        let claims = verify_id_token(id_token, &json_of(&jwks), &endpoints.issuer, &client, &attempt.nonce, now()).map_err(Phase::Failed)?;
        let subject = claims["sub"].as_str().unwrap_or("").to_string();
        if attempt.returning && !account.subject.is_empty() && account.subject != subject {
            return Err(Phase::Failed("hai scelto un account ChatGPT diverso da quello collegato".into()));
        }
        // The token response's granted scopes decide; the callback's are only a fallback.
        let granted = v["scope"].as_str().map(str::to_string).or_else(|| get("scope")).unwrap_or_default();
        let scopes: Vec<String> = granted.split_whitespace().map(str::to_string).collect();
        if tokens.refresh.is_empty() {
            return Err(Phase::Failed(tr("OpenAI non ha concesso il rinnovo dell'accesso").into()));
        }
        self.keys.set_secret(SECRET, &tokens.to_text()).map_err(Phase::Failed)?;
        account.subject = subject;
        account.email = claims["email"].as_str().unwrap_or("").to_string();
        account.scopes = scopes;
        account.needs_sign_in = false;
        account.write(&self.path()).map_err(Phase::Failed)?;
        *self.models.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.limit_reached.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if account.plan_usage() {
            Ok(())
        } else {
            // Signed in without plan usage: kept, marked off, offered again in Settings.
            Err(Phase::Declined)
        }
    }

    /// A valid access token, refreshed first when less than five minutes are left.
    pub fn access_token(&self) -> Result<String, String> {
        self.access_token_forced(false)
    }

    fn access_token_forced(&self, force: bool) -> Result<String, String> {
        let _one = self.refreshing.lock().unwrap_or_else(|e| e.into_inner());
        let tokens = self.tokens().ok_or(tr("ChatGPT non è collegato"))?;
        let t = now();
        let due = force || tokens.expires_at <= t + REFRESH_MARGIN;
        if !due || (tokens.earliest_refresh_at > t && tokens.expires_at > t) {
            return Ok(tokens.access);
        }
        let mut account = self.account();
        let endpoints = self.endpoints()?;
        let body = form(&[("grant_type", "refresh_token"), ("client_id", &account.client_id), ("refresh_token", &tokens.refresh), ("resource", RESOURCE)]);
        let (status, reply) = call(&endpoints.token, "POST", Some(body), vec![("Content-Type".into(), "application/x-www-form-urlencoded".into()), ("Accept".into(), "application/json".into())], 30.0)
            .map_err(|e| trf!("rinnovo dell'accesso a ChatGPT non riuscito ({})", e))?;
        let v = json_of(&reply);
        if status == 200 {
            let next = Tokens::from_response(&v, Some(&tokens)).ok_or(tr("rinnovo senza token"))?;
            self.keys.set_secret(SECRET, &next.to_text())?;
            if let Some(s) = v["scope"].as_str() {
                account.scopes = s.split_whitespace().map(str::to_string).collect();
                account.write(&self.path())?;
            }
            return Ok(next.access);
        }
        let code = v["error"].as_str().unwrap_or("");
        if DEAD_REFRESH.contains(&code) {
            // Unusable: cleared, and the person signs in again with the same client.
            let _ = self.keys.delete_secret(SECRET);
            account.needs_sign_in = true;
            let _ = account.write(&self.path());
            return Err(tr("l'accesso a ChatGPT è scaduto: ricollega l'account nelle Impostazioni").into());
        }
        Err(trf!("rinnovo dell'accesso a ChatGPT rifiutato ({}{})", status, if code.is_empty() { String::new() } else { format!(", {}", short(code)) }))
    }

    /// `POST /earendel/cloud/chatgpt/disconnect`: revokes the renewable session, then forgets the
    /// tokens (the host id and the client id stay). `revoked` false: OpenAI did not confirm, and
    /// the person can disconnect Earendel in ChatGPT's settings.
    pub fn disconnect(&self) -> Result<Value, String> {
        if let Some(p) = self.pending.lock().unwrap_or_else(|e| e.into_inner()).take() {
            p.cancelled.store(true, Ordering::SeqCst);
        }
        let _one = self.refreshing.lock().unwrap_or_else(|e| e.into_inner());
        let mut revoked = true;
        if let Some(tokens) = self.tokens().filter(|t| !t.refresh.is_empty()) {
            revoked = false;
            let account = self.account();
            if let Ok(endpoints) = self.endpoints() {
                let body = form(&[("token", &tokens.refresh), ("token_type_hint", "refresh_token"), ("client_id", &account.client_id)]);
                for wait in [0u64, 500, 1500] {
                    std::thread::sleep(Duration::from_millis(wait));
                    match call(&endpoints.revocation, "POST", Some(body.clone()), vec![("Content-Type".into(), "application/x-www-form-urlencoded".into())], 15.0) {
                        Ok((200, _)) => {
                            revoked = true;
                            break;
                        }
                        Ok((code, _)) if code < 500 => break,
                        _ => continue,
                    }
                }
            }
        }
        self.keys.delete_secret(SECRET)?;
        let mut account = self.account();
        account.needs_sign_in = false;
        account.scopes.clear();
        account.write(&self.path())?;
        *self.models.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.set_phase(Phase::Idle);
        let mut s = self.status();
        s["revoked"] = json!(revoked);
        Ok(s)
    }

    /// The models of the signed-in account (`slug`, `display_name`), in the server's order.
    pub fn models(&self) -> Vec<(String, String)> {
        self.model_catalog().into_iter().map(PlanModel::picker_pair).collect()
    }

    fn model_catalog(&self) -> ModelList {
        if !self.usable() {
            return vec![];
        }
        let mut cached = self.models.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, list)) = cached.as_ref() {
            if at.elapsed() < MODELS_TTL {
                return list.clone();
            }
        }
        let list = self.fetch_models().unwrap_or_else(|e| {
            eprintln!("[earendel-engine] chatgpt: model list not read: {e}");
            cached.as_ref().map(|(_, l)| l.clone()).unwrap_or_default()
        });
        *cached = Some((Instant::now(), list.clone()));
        list
    }

    /// The model list without waiting: the last one read, a new read started in the background
    /// when it is missing or old (the status bar asks often and must not wait on the network).
    pub fn models_soon(self: &Arc<Self>) -> Vec<(String, String)> {
        if !self.usable() {
            return vec![];
        }
        let cached = self.models.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let fresh = cached.as_ref().is_some_and(|(at, _)| at.elapsed() < MODELS_TTL);
        if !fresh && !self.listing.swap(true, Ordering::SeqCst) {
            let me = self.clone();
            std::thread::spawn(move || {
                me.models();
                me.listing.store(false, Ordering::SeqCst);
            });
        }
        cached.into_iter().flat_map(|(_, l)| l).map(PlanModel::picker_pair).collect()
    }

    /// Reuse the picker's account catalog. Reading the local reasoning menu never waits on the provider.
    pub(crate) fn add_reasoning_rows(&self, rows: &mut serde_json::Map<String, Value>) {
        let Ok(cache) = self.models.try_lock() else { return };
        let Some((_, models)) = cache.as_ref() else { return };
        for model in models {
            let levels: Vec<Value> = model.efforts.iter().map(|effort| {
                let id = if effort == "none" { "spento" } else { effort.as_str() };
                json!({"id":id, "it":effort, "en":effort})
            }).collect();
            rows.insert(format!("{PREFIX}{}", model.slug), json!({"title":model.label, "levels":levels}));
        }
    }

    fn fetch_models(&self) -> Result<ModelList, String> {
        let mut token = self.access_token()?;
        for attempt in 0..2 {
            let (status, body) = call(&format!("{}/v1/models", self.api_base), "GET", None, vec![("Authorization".into(), format!("Bearer {token}"))], 20.0)?;
            if status == 401 && attempt == 0 {
                token = self.access_token_forced(true)?;
                continue;
            }
            if status != 200 {
                return Err(format!("{status}"));
            }
            let v = json_of(&body);
            return Ok(v["models"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter(|m| m["visibility"] == "list")
                        .filter_map(PlanModel::from_listing)
                        .collect()
                })
                .unwrap_or_default());
        }
        Err("401".into())
    }

    fn open_plan(&self, cloud: &Arc<super::Cloud>, name: &str, body: &Value, dispatch: &mut super::PayloadDispatch, tools: bool) -> Result<(PlanCall, net::Response), PlanError> {
        let slug = name.strip_prefix(PREFIX).filter(|s| super::config::model_id_ok(s))
            .ok_or_else(|| PlanError::new("invalid", tr("nome di modello ChatGPT non valido")))?;
        if !self.usable() {
            let a = self.account();
            let reason = if a.needs_sign_in { tr("l'accesso a ChatGPT è scaduto: ricollega l'account nelle Impostazioni") }
                else if self.tokens().is_some() { tr("l'uso del piano ChatGPT non è concesso: abilitalo nelle Impostazioni") }
                else { tr("ChatGPT non è collegato") };
            return Err(PlanError::new("permission", reason));
        }
        let model = self.model_catalog().into_iter().find(|m| m.slug == slug)
            .ok_or_else(|| PlanError::new("unavailable", trf!("{} non è tra i modelli del tuo account ChatGPT", slug)))?;
        let mut payload = responses_request_with(body, slug, tools).map_err(|why| PlanError::new("invalid", why))?;
        if let Some(effort) = model.effort_for(&body["think"]) {
            payload["reasoning"] = json!({"effort": effort});
        }
        let bytes = payload.to_string().into_bytes();
        let token_error = |why| PlanError::new(if self.usable() { "network" } else { "permission" }, why);
        let mut token = self.access_token().map_err(token_error)?;
        let check_grant = || {
            // Refresh can remove the plan scope. Do not retry under that new authorization.
            if !cloud.config().enabled {
                return Err(PlanError::new("disabled", tr("i modelli cloud sono spenti nelle Impostazioni")));
            }
            if !self.usable() {
                return Err(PlanError::new("permission", tr("l'uso del piano ChatGPT non è concesso: abilitalo nelle Impostazioni")));
            }
            Ok(())
        };
        check_grant()?;
        let mut call = PlanCall {
            guard: cloud.out(),
            started: Instant::now(),
            record: egress::Record { provider: ID.into(), model: slug.into(), bytes_out: bytes.len() as u64, outcome: "failed_before_answer".into(), ..Default::default() },
            label: model.label,
        };
        for attempt in 0..2 {
            let req = net::Request {
                url: format!("{}/v1/responses", self.api_base),
                method: Some("POST".into()),
                data: Some(bytes.clone()),
                headers: vec![("Content-Type".into(), "application/json".into()), ("Accept".into(), "text/event-stream".into()),
                              ("Authorization".into(), format!("Bearer {token}")), ("User-Agent".into(), format!("Earendel/{}", env!("CARGO_PKG_VERSION")))],
                timeout: Some(READ_TIMEOUT),
            };
            match dispatch.send(&req) {
                Ok(up) => {
                    call.record.request_id = up.header("x-request-id").unwrap_or("").to_string();
                    call.record.outcome = "interrupted".into();
                    return Ok((call, up));
                }
                Err(e) if attempt == 0 && e.http.as_ref().is_some_and(|h| h.1 == 401) => {
                    token = self.access_token_forced(true).map_err(token_error)?;
                    check_grant()?;
                }
                Err(e) => {
                    call.record.request_id = net::error_header(&e, "x-request-id").unwrap_or("").to_string();
                    let kind = e.http.as_ref().map_or("network", |(_, status, _, reply)| {
                        PlanError::category(*status, json_of(reply)["error"]["code"].as_str().unwrap_or(""))
                    });
                    return Err(PlanError::new(kind, self.failure(&e)));
                }
            }
        }
        Err(PlanError::new("permission", tr("ChatGPT non ha accettato l'accesso")))
    }

    fn read_events(&self, call: &mut PlanCall, up: &mut net::Response, mut emit: impl FnMut(Value) -> std::io::Result<()>) -> std::io::Result<Events> {
        let mut events = Events::default();
        loop {
            let line = up.readline().unwrap_or_default();
            if line.is_empty() {
                break;
            }
            call.record.bytes_in += line.len() as u64;
            let text = String::from_utf8_lossy(&line);
            let Some(data) = text.trim_end().strip_prefix("data:").map(str::trim) else { continue };
            let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
            for c in events.push(&v) {
                emit(c)?;
            }
            if events.ended() {
                break;
            }
        }
        call.record.input_tokens = events.input_tokens;
        call.record.output_tokens = events.output_tokens;
        if events.limit {
            *self.limit_reached.lock().unwrap_or_else(|e| e.into_inner()) = Some(now());
        }
        if events.completed {
            call.record.outcome = "ok".into();
        }
        Ok(events)
    }

    /// Answers `body` (Ollama's chat or generate) with ChatGPT model `name` (`cloud/chatgpt/<slug>`),
    /// or says why it may not: `Err` is the reason the person reads, and the facade answers locally.
    pub fn start(self: &Arc<Self>, cloud: Arc<super::Cloud>, name: &str, body: &Value, mode: Mode) -> Result<(Response, Value), String> {
        self.start_tracked(cloud, name, body, mode, &mut super::PayloadDispatch::NotAttempted, None)
    }

    pub(crate) fn start_tracked(self: &Arc<Self>, cloud: Arc<super::Cloud>, name: &str, body: &Value, mode: Mode, dispatch: &mut super::PayloadDispatch, reported: Option<super::ReportedModel>) -> Result<(Response, Value), String> {
        let (mut call, mut up) = self.open_plan(&cloud, name, body, dispatch, cloud.config().chatgpt_tools).map_err(|e| e.reason)?;
        let label = &call.label;
        let identity = json!({"id": name, "model": label, "provider": LABEL});
        let notice = body["format"].is_null().then(|| trf!("_Risposta da {} (ChatGPT, con il tuo piano): la conversazione è uscita dal Mac._\n\n", label));
        let streaming = body["stream"].as_bool().unwrap_or(true);
        let me = self.clone();
        let model_name = name.to_string();
        let mut run = move |send: &mut dyn FnMut(Value) -> std::io::Result<()>| -> std::io::Result<Stream> {
            let mut s = Stream::new(&model_name, mode);
            let events = me.read_events(&mut call, &mut up, |c| {
                for f in s.push(&c) {
                    send(f)?;
                }
                Ok(())
            })?;
            if let Some(note) = events.problem() {
                send(super::note_frame(&model_name, mode, &format!("\n\n_{note}_")))?;
            }
            if let (Some(model), Some(slot)) = (events.provider_model, &reported) {
                let _ = slot.set(model);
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
            })
            .map_err(|e| e.to_string())?;
            let mut answer = s.response();
            if let (Mode::Chat, Some(c)) = (mode, calls) {
                answer["message"]["tool_calls"] = c;
            }
            match mode {
                Mode::Chat => answer["message"]["content"] = json!(text),
                Mode::Generate => answer["response"] = json!(text),
            }
            return Ok((Response::json(200, &answer), identity));
        }
        let name = name.to_string();
        let response = Response::stream(
            "application/x-ndjson",
            Box::new(move |out| {
                if let Some(n) = &notice {
                    out.send(format!("{}\n", super::note_frame(&name, mode, n)).as_bytes())?;
                }
                let mut s = run(&mut |f: Value| out.send(format!("{f}\n").as_bytes()))?;
                out.send(format!("{}\n", s.finish()).as_bytes())
            }),
        );
        Ok((response, identity))
    }

    /// Why a request failed before any answer, in the person's words (Errors and recovery).
    fn failure(&self, e: &earendel_host::resident_model::io::PyExc) -> String {
        let Some((_, status, _, body)) = &e.http else { return tr("ChatGPT non ha risposto").into() };
        let v = json_of(body);
        let code = v["error"]["code"].as_str().unwrap_or("");
        if code == "subscription_sharing_usage_limit_exceeded" {
            *self.limit_reached.lock().unwrap_or_else(|e| e.into_inner()) = Some(now());
        }
        if let Some(text) = plan_error(code) {
            return text;
        }
        let detail = v["error"]["message"].as_str().or_else(|| v["detail"].as_str()).map(short).unwrap_or_default();
        match *status {
            401 => tr("ChatGPT non ha accettato l'accesso: ricollega l'account nelle Impostazioni").into(),
            403 if detail.is_empty() => tr("ChatGPT ha rifiutato la richiesta (403)").into(),
            403 => trf!("ChatGPT ha rifiutato la richiesta (403): {}", detail),
            503 => tr("ChatGPT non è disponibile in questo momento (503)").into(),
            s if detail.is_empty() => trf!("ChatGPT ha rifiutato la richiesta ({})", s),
            s => trf!("ChatGPT ha rifiutato la richiesta ({}): {}", s, detail),
        }
    }
}

/// The documented plan-usage error codes, in the person's words; `None` for any other code.
pub fn plan_error(code: &str) -> Option<String> {
    Some(match code {
        "subscription_sharing_usage_limit_exceeded" => trf!("limite di utilizzo del piano ChatGPT raggiunto (del piano o di Earendel): lo vedi e lo cambi in ChatGPT › Impostazioni › Utilizzo, {}", USAGE_URL),
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => tr("ChatGPT non può verificare il tuo piano adesso: riprova tra poco").into(),
        "subscription_sharing_user_not_eligible" => tr("il tuo account o piano ChatGPT non può essere usato da Earendel (serve Plus o Pro)").into(),
        "subscription_sharing_invalid_user" => tr("ChatGPT non riconosce l'account collegato: ricollegalo nelle Impostazioni").into(),
        "subscription_sharing_unsupported_capability" => tr("questa richiesta usa qualcosa che il piano ChatGPT non supporta").into(),
        "subscription_sharing_route_not_supported" | "chatpass_v2_scope_not_authorized" | "chatpass_v2_invalid_authorization_context" => tr("ChatGPT non autorizza questa richiesta con il tuo piano").into(),
        _ => return None,
    })
}

struct Attempt {
    state: String,
    nonce: String,
    verifier: String,
    redirect: String,
    client: String,
    returning: bool,
}

/// The callback's query, when the request is `GET /auth/callback?…`.
fn read_callback(stream: &TcpStream) -> Option<Vec<(String, String)>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.take(16 * 1024));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    let target = parts.next()?;
    let (path, q) = target.split_once('?').unwrap_or((target, ""));
    (path == CALLBACK_PATH).then(|| query(q))
}

fn reply_page(mut stream: TcpStream, status: u16, text: &str) {
    let page = format!("<!doctype html><html lang=\"it\"><meta charset=\"utf-8\"><title>Earendel</title><body style=\"font:16px -apple-system,sans-serif;margin:3em\"><p>{}</p></body></html>",
                       text.replace('&', "&amp;").replace('<', "&lt;"));
    let _ = write!(stream, "HTTP/1.1 {status} {}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
                   if status == 200 { "OK" } else { "Error" }, page.len());
}

fn short(s: &str) -> String {
    let t: String = s.chars().take(160).collect();
    t.trim_end_matches('.').to_string()
}

// MARK: - The Responses API

/// The namespace Codex CLI puts every function tool in on this route (`DEFAULT_FUNCTION_NAMESPACE`,
/// codex-rs/protocol/src/tool_name.rs).
pub const TOOL_NAMESPACE: &str = "functions";

/// Ollama's chat or generate body as a Responses request (Models and inference; Preview
/// limitations): `instructions` from the system messages, the rest as `input`, `store: false`,
/// `stream: true`, none of the unsupported fields. Images go as `input_image`. Tools are not sent and
/// earlier tool calls and results are kept as text; [`responses_request_with_tools`] sends them.
pub fn responses_request(body: &Value, slug: &str) -> Result<Value, String> {
    responses_request_with(body, slug, false)
}

/// [`responses_request`] with the body's function tools (`chatgpt_tools` in cloud.json, design
/// docs/design/cloud-tools.md §3.2). The preview limits say: «Group function/custom tools in
/// namespaces or supply them through `additional_tools` input items». Done as Codex CLI does it
/// (codex-rs/core/src/client.rs, `use_responses_lite`): one `additional_tools` item with
/// `role: developer` first in `input`, holding one namespace `functions` with every tool, and no
/// top-level `tools`. Earlier calls and results become `function_call` and `function_call_output`
/// items paired by `call_id` (codex-rs/protocol/src/models.rs).
pub fn responses_request_with_tools(body: &Value, slug: &str) -> Result<Value, String> {
    responses_request_with(body, slug, true)
}

fn namespace_of(tools: &[Value]) -> Option<Value> {
    let functions: Vec<Value> = tools
        .iter()
        .filter_map(|t| {
            let f = if t["function"].is_object() { &t["function"] } else { t };
            let name = f["name"].as_str().filter(|n| !n.is_empty())?;
            let parameters = if f["parameters"].is_object() { f["parameters"].clone() } else { json!({"type": "object", "properties": {}}) };
            Some(json!({"type": "function", "name": name, "description": f["description"].as_str().unwrap_or(""), "strict": false, "parameters": parameters}))
        })
        .collect();
    (!functions.is_empty()).then(|| json!({"type": "additional_tools", "role": "developer",
        "tools": [{"type": "namespace", "name": TOOL_NAMESPACE, "description": "", "tools": functions}]}))
}

/// Close each fixed object for Responses structured outputs. An explicitly open
/// dictionary or an optional property cannot preserve its contract in strict mode:
/// making the property nullable still requires it to appear in every answer.
fn close_response_objects(schema: &mut Value) -> bool {
    let Some(node) = schema.as_object_mut() else { return false };
    let unsupported = ["allOf", "oneOf", "not", "if", "then", "else", "patternProperties", "dependentSchemas", "dependentRequired"];
    if unsupported.iter().any(|key| node.contains_key(*key)) {
        return false;
    }
    if node.get("type").is_some_and(|ty| ty == "object" || ty.as_array().is_some_and(|types| types.iter().any(|t| t == "object")))
        || node.contains_key("properties")
    {
        if node.get("additionalProperties").is_some_and(|additional| additional != false) {
            return false;
        }
        let Some(properties) = node.get("properties").and_then(Value::as_object) else {
            // Without a property list this may be a free-form dictionary.
            return false;
        };
        let required = node.get("required").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        if required.len() != properties.len() || !properties.keys().all(|key| required.iter().any(|name| name.as_str() == Some(key))) {
            return false;
        }
        node.entry("required").or_insert_with(|| json!([]));
        node.insert("additionalProperties".into(), json!(false));
    }
    for key in ["properties", "$defs", "definitions"] {
        if let Some(children) = node.get_mut(key).and_then(Value::as_object_mut) {
            if !children.values_mut().all(close_response_objects) { return false; }
        }
    }
    if let Some(children) = node.get_mut("anyOf").and_then(Value::as_array_mut) {
        if !children.iter_mut().all(close_response_objects) { return false; }
    }
    node.get_mut("items").is_none_or(close_response_objects)
}

fn responses_request_with(body: &Value, slug: &str, tools: bool) -> Result<Value, String> {
    let empty = Map::new();
    let translated = if body["messages"].is_array() { translate::chat_request(body, &empty, slug)? } else { translate::generate_request(body, &empty, slug)? };
    let mut instructions = vec![];
    let mut input = vec![];
    for m in translated["messages"].as_array().cloned().unwrap_or_default() {
        let role = m["role"].as_str().unwrap_or("user");
        let mut text = String::new();
        let mut parts = vec![];
        match &m["content"] {
            Value::String(s) => text.push_str(s),
            Value::Array(items) => {
                for it in items {
                    match it["type"].as_str() {
                        Some("text") => {
                            if !text.is_empty() {
                                text.push('\n');
                            }
                            text.push_str(it["text"].as_str().unwrap_or(""));
                        }
                        Some("image_url") => {
                            if let Some(url) = it["image_url"]["url"].as_str().or_else(|| it["image_url"].as_str()) {
                                parts.push(json!({"type": "input_image", "image_url": url}));
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        match role {
            "system" | "developer" => {
                if !text.is_empty() {
                    instructions.push(text);
                }
            }
            "assistant" if tools => {
                if !text.is_empty() {
                    input.push(json!({"role": "assistant", "content": text}));
                }
                for c in m["tool_calls"].as_array().into_iter().flatten() {
                    let f = &c["function"];
                    let arguments = f["arguments"].as_str().map(str::to_string).unwrap_or_else(|| f["arguments"].to_string());
                    input.push(json!({"type": "function_call", "name": f["name"].as_str().unwrap_or(""), "namespace": TOOL_NAMESPACE,
                                      "arguments": arguments, "call_id": c["id"].as_str().unwrap_or("")}));
                }
            }
            "tool" if tools => input.push(json!({"type": "function_call_output", "call_id": m["tool_call_id"].as_str().unwrap_or(""), "output": text})),
            "assistant" => {
                let mut t = text;
                for c in m["tool_calls"].as_array().into_iter().flatten() {
                    let f = &c["function"];
                    t.push_str(&format!("{}[{} {} {} {}]", if t.is_empty() { "" } else { "\n" }, earendel_i18n::pick("strumento", "tool"), f["name"].as_str().unwrap_or("?"), earendel_i18n::pick("con", "with"), f["arguments"].as_str().map(str::to_string).unwrap_or_else(|| f["arguments"].to_string())));
                }
                if !t.is_empty() {
                    input.push(json!({"role": "assistant", "content": t}));
                }
            }
            "tool" => input.push(json!({"role": "user", "content": format!("[risultato dello strumento]\n{text}")})),
            _ => {
                if parts.is_empty() {
                    input.push(json!({"role": "user", "content": text}));
                } else {
                    let mut content = vec![];
                    if !text.is_empty() {
                        content.push(json!({"type": "input_text", "text": text}));
                    }
                    content.extend(parts);
                    input.push(json!({"role": "user", "content": content}));
                }
            }
        }
    }
    let mut forbid = false;
    if tools {
        if let Some(item) = body["tools"].as_array().and_then(|t| namespace_of(t)) {
            input.insert(0, item);
            // The facade's answer-now stop (`answer_now`): no further call.
            forbid = body["tool_choice"] == "none";
        }
    }
    let mut out = json!({"model": slug, "input": input, "store": false, "stream": true});
    if forbid {
        out["tool_choice"] = json!("none");
    }
    if !instructions.is_empty() {
        out["instructions"] = json!(instructions.join("\n\n"));
    }
    match &body["format"] {
        Value::String(f) if f == "json" => out["text"] = json!({"format": {"type": "json_object"}}),
        Value::Object(_) => {
            let mut schema = body["format"].clone();
            if schema["type"] == "object" && (schema.get("anyOf").is_some() || !close_response_objects(&mut schema)) {
                // JSON mode preserves omission, explicit dynamic keys and the original schema.
                // Keep the entire schema as data in a separate message; host validators still run.
                let guide = format!("Return a JSON object following this JSON Schema:\n{}", body["format"]);
                out["input"].as_array_mut().expect("input array").push(json!({"role":"user","content":guide}));
                out["text"] = json!({"format":{"type":"json_object"}});
            } else if schema["type"] == "object" {
                out["text"] = json!({"format":{"type":"json_schema","name":"answer","schema":schema,"strict":true}});
            } else {
                // A non-object root cannot be represented in object-only JSON mode.
                out["text"] = json!({"format":{"type":"json_schema","name":"answer","schema":schema}});
            }
        }
        _ => {}
    }
    Ok(out)
}

/// The Responses stream's events as Chat Completions chunks for [`translate::Stream`]; success
/// only on `response.completed` (Models and inference §3).
#[derive(Default)]
pub struct Events {
    /// Function calls seen so far (each becomes one Ollama tool call).
    calls: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    completed: bool,
    /// Never inferred from the requested slug or model-generated text.
    provider_model: Option<String>,
    failure_kind: Option<&'static str>,
    problem: Option<String>,
    /// A usage limit stopped the answer.
    pub limit: bool,
}

impl Events {
    pub fn push(&mut self, v: &Value) -> Vec<Value> {
        let kind = v["type"].as_str().unwrap_or("");
        match kind {
            "response.output_text.delta" => {
                let d = v["delta"].as_str().unwrap_or("");
                if d.is_empty() { vec![] } else { vec![json!({"choices": [{"index": 0, "delta": {"content": d}}]})] }
            }
            "response.reasoning_summary_text.delta" => {
                let d = v["delta"].as_str().unwrap_or("");
                if d.is_empty() { vec![] } else { vec![json!({"choices": [{"index": 0, "delta": {"reasoning_content": d}}]})] }
            }
            // A finished function call (codex-rs/codex-api/src/sse/responses.rs reads calls here too):
            // its arguments are whole, so it goes out as one tool call with its `call_id`.
            "response.output_item.done" if v["item"]["type"] == "function_call" => {
                let item = &v["item"];
                let index = self.calls;
                self.calls += 1;
                vec![json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": index, "id": item["call_id"], "type": "function",
                    "function": {"name": item["name"].as_str().unwrap_or(""), "arguments": item["arguments"].as_str().unwrap_or("{}")}}]}}]})]
            }
            "response.completed" => {
                self.completed = true;
                self.provider_model = v["response"]["model"].as_str().filter(|s| super::config::model_id_ok(s)).map(str::to_string);
                self.usage(&v["response"]["usage"]);
                let finish = if self.calls > 0 { "tool_calls" } else { "stop" };
                vec![json!({"choices": [{"index": 0, "delta": {}, "finish_reason": finish}]})]
            }
            "response.incomplete" => {
                self.failure_kind = Some("invalid");
                self.usage(&v["response"]["usage"]);
                let why = v["response"]["incomplete_details"]["reason"].as_str().unwrap_or(tr("motivo non indicato"));
                self.problem = Some(trf!("La risposta di ChatGPT è incompleta ({}).", why));
                vec![]
            }
            "response.failed" | "error" => {
                let err = if kind == "error" { v.get("error").unwrap_or(v) } else { &v["response"]["error"] };
                let code = err["code"].as_str().unwrap_or("");
                self.failure_kind = Some(PlanError::category(0, code));
                self.limit = code == "subscription_sharing_usage_limit_exceeded";
                self.problem = Some(match plan_error(code) {
                    Some(t) => trf!("ChatGPT ha interrotto la risposta: {}.", t),
                    None => trf!("ChatGPT ha interrotto la risposta: {}.", short(err["message"].as_str().unwrap_or(if code.is_empty() { tr("errore") } else { code }))),
                });
                vec![]
            }
            _ => vec![],
        }
    }

    fn usage(&mut self, u: &Value) {
        self.input_tokens = u["input_tokens"].as_u64().unwrap_or(self.input_tokens);
        self.output_tokens = u["output_tokens"].as_u64().unwrap_or(self.output_tokens);
    }

    /// A terminal event arrived.
    pub fn ended(&self) -> bool {
        self.completed || self.problem.is_some()
    }

    /// What the person reads at the end when the answer did not complete.
    pub fn problem(&self) -> Option<String> {
        match (&self.problem, self.completed) {
            (Some(p), _) => Some(p.clone()),
            (None, true) => None,
            (None, false) => Some(tr("La risposta di ChatGPT si è interrotta.").into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_rfc_7636_appendix_b() {
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let v = random_token();
        assert_eq!(v.len(), 43);
        assert_ne!(v, random_token());
    }

    #[test]
    fn base64url_round_trips() {
        for n in 0..40 {
            let b: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(b64url_decode(&b64url(&b)).unwrap(), b);
        }
        assert_eq!(b64url(b"\xfb\xff"), "-_8");
    }

    #[test]
    fn host_id_is_a_uuid_v4_urn() {
        let h = new_host_id();
        assert!(h.starts_with("urn:uuid:") && h.len() == 45, "{h}");
        assert_eq!(&h[23..24], "4");
        assert_ne!(h, new_host_id());
    }

    #[test]
    fn query_values_are_decoded() {
        let q = query("code=a%2Bb&scope=chatgpt.tokens.use.direct+email&state=x");
        assert_eq!(q[0], ("code".into(), "a+b".into()));
        assert_eq!(q[1].1, "chatgpt.tokens.use.direct email");
        assert_eq!(pct("http://127.0.0.1:1455/auth/callback"), "http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback");
    }

    #[test]
    fn the_request_follows_the_preview_limits() {
        let r = responses_request(&json!({"model": "cloud/chatgpt/m", "messages": [
            {"role": "system", "content": "Sei Arc."},
            {"role": "user", "content": "Ciao"},
            {"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "look", "arguments": {"q": "x"}}}]},
            {"role": "tool", "content": "trovato"},
            {"role": "user", "content": "e poi?", "images": ["iVBORw0KGgo="]},
        ], "tools": [{"type": "function", "function": {"name": "f", "parameters": {}}}], "options": {"temperature": 0.2, "num_predict": 10}}), "m").unwrap();
        assert_eq!(r["store"], false);
        assert_eq!(r["stream"], true);
        assert_eq!(r["instructions"], "Sei Arc.");
        for k in ["temperature", "top_p", "max_output_tokens", "previous_response_id", "tools", "metadata", "user", "truncation"] {
            assert!(r.get(k).is_none(), "{k}");
        }
        let input = r["input"].as_array().unwrap();
        assert!(input.iter().all(|m| m["role"] != "system"), "no system items");
        assert_eq!(input[0], json!({"role": "user", "content": "Ciao"}));
        assert!(input[1]["content"].as_str().unwrap().contains("look"));
        assert_eq!(input[3]["content"][1]["type"], "input_image");
        assert!(input[3]["content"][1]["image_url"].as_str().unwrap().starts_with("data:image/png;base64,"));
    }

    #[test]
    fn with_tools_a_finished_call_is_one_tool_call_and_the_answer_ends_for_tools() {
        let mut e = Events::default();
        assert!(e.push(&json!({"type": "response.output_item.done", "item": {"type": "message", "content": []}})).is_empty());
        let c = e.push(&json!({"type": "response.output_item.done", "item": {"type": "function_call", "call_id": "call_1", "name": "f", "namespace": "functions", "arguments": "{}"}}));
        assert_eq!(c[0]["choices"][0]["delta"]["tool_calls"][0]["id"], "call_1");
        let end = e.push(&json!({"type": "response.completed", "response": {"usage": {}}}));
        assert_eq!(end[0]["choices"][0]["finish_reason"], "tool_calls");
        let plain = responses_request_with_tools(&json!({"messages": [{"role": "user", "content": "x"}]}), "m").unwrap();
        assert_eq!(plain["input"], json!([{"role": "user", "content": "x"}]), "no tools, no additional_tools item");
    }

    /// The engine's answer-now stop (facade `answer_now`, audit 2026-11-29): with the tools sent, a
    /// turn past its rounds forbids another call; without them (text history) nothing names a tool.
    #[test]
    fn a_turn_past_its_tool_rounds_forbids_another_call() {
        let body = json!({"messages": [{"role": "user", "content": "x"}], "tool_choice": "none",
                          "tools": [{"type": "function", "function": {"name": "f", "parameters": {"type": "object", "properties": {}}}}]});
        assert_eq!(responses_request_with_tools(&body, "m").unwrap()["tool_choice"], "none");
        assert!(responses_request(&body, "m").unwrap().get("tool_choice").is_none());
        let free = json!({"messages": [{"role": "user", "content": "x"}], "tools": body["tools"].clone()});
        assert!(responses_request_with_tools(&free, "m").unwrap().get("tool_choice").is_none());
    }

    #[test]
    fn only_response_completed_is_success() {
        let mut e = Events::default();
        let c = e.push(&json!({"type": "response.output_text.delta", "delta": "Ciao"}));
        assert_eq!(c[0]["choices"][0]["delta"]["content"], "Ciao");
        assert!(!e.ended());
        assert!(e.problem().is_some(), "a stream that just stops is interrupted");
        e.push(&json!({"type": "response.completed", "response": {"usage": {"input_tokens": 7, "output_tokens": 2}}}));
        assert!(e.ended() && e.problem().is_none());
        assert_eq!((e.input_tokens, e.output_tokens), (7, 2));
        let mut f = Events::default();
        f.push(&json!({"type": "response.failed", "response": {"error": {"code": "subscription_sharing_usage_limit_exceeded"}}}));
        assert!(f.limit && f.problem().unwrap().contains(USAGE_URL));
    }
}
