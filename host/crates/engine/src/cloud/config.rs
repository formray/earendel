//! `cloud.json` in Earendel's support folder: whether cloud models may be used at all, which
//! providers and models, their prices and the daily budget. A missing or damaged file means the
//! defaults, and the defaults are **off** (design docs/design/cloud-models.md §5 rule 1).
//!
//! Prices are the providers' own, in US dollars per million tokens, because that is how they bill.
//! Anthropic's come from its model table (Claude Opus 5.5 and 5.6 $4 / $20, Claude
//! Sonnet 5.5 and 5.6 $2 / $10, Claude Haiku 5.5 $0.10 / $0.50 up to 100K prompt tokens); OpenAI ships with
//! no model, the person adds the ones they use with their prices. A model without both prices is
//! never called, so the budget always holds.

use super::Provider;
use serde_json::{json, Map, Value};
use std::path::Path;

pub const FILE: &str = "cloud.json";
/// The default daily budget in dollars.
pub const DEFAULT_BUDGET_USD: f64 = 2.0;
/// The most the budget can be set to (a typo of 2000 instead of 20 is refused).
pub const MAX_BUDGET_USD: f64 = 500.0;
/// The local model a refused or failed cloud request falls back to: Light is installed first.
pub const DEFAULT_FALLBACK: &str = "qwen3.5:9b";

#[derive(Debug, Clone, PartialEq)]
pub struct ModelPrice {
    pub id: String,
    pub label: String,
    pub input_per_mtok: Option<f64>,
    pub output_per_mtok: Option<f64>,
    /// A price tier: from a prompt of this many tokens on, both prices are [`Self::long_factor`]
    /// times higher (Anthropic's Haiku 5.5 over 100,000, xAI's Grok from 200,000).
    pub long_from_tokens: Option<u64>,
    pub long_factor: Option<f64>,
}

impl ModelPrice {
    pub fn new(id: &str, label: &str, input: Option<f64>, output: Option<f64>) -> ModelPrice {
        ModelPrice { id: id.into(), label: label.into(), input_per_mtok: input, output_per_mtok: output, long_from_tokens: None, long_factor: None }
    }

    /// This price with a tier: `factor` times from a prompt of `from_tokens` on.
    pub fn long(mut self, from_tokens: u64, factor: f64) -> ModelPrice {
        self.long_from_tokens = Some(from_tokens);
        self.long_factor = Some(factor);
        self
    }

    /// The prices that apply to a prompt of `prompt_tokens`.
    pub fn for_prompt(&self, prompt_tokens: u64) -> ModelPrice {
        match (self.long_from_tokens, self.long_factor) {
            (Some(from), Some(factor)) if prompt_tokens >= from => ModelPrice {
                input_per_mtok: self.input_per_mtok.map(|p| p * factor),
                output_per_mtok: self.output_per_mtok.map(|p| p * factor),
                ..self.clone()
            },
            _ => self.clone(),
        }
    }

    /// Both prices known: the only models the gate calls.
    pub fn priced(&self) -> bool {
        self.input_per_mtok.is_some() && self.output_per_mtok.is_some()
    }

    /// Dollars for this many tokens.
    pub fn cost(&self, input_tokens: u64, output_tokens: u64) -> f64 {
        (input_tokens as f64 * self.input_per_mtok.unwrap_or(0.0) + output_tokens as f64 * self.output_per_mtok.unwrap_or(0.0)) / 1e6
    }

    fn to_json(&self) -> Value {
        let mut v = json!({"id": self.id, "label": self.label, "input_per_mtok": self.input_per_mtok, "output_per_mtok": self.output_per_mtok});
        if let (Some(from), Some(factor)) = (self.long_from_tokens, self.long_factor) {
            v["long_from_tokens"] = json!(from);
            v["long_factor"] = json!(factor);
        }
        v
    }

    fn from_json(v: &Value) -> Result<ModelPrice, String> {
        let id = v["id"].as_str().unwrap_or("").trim().to_string();
        if !model_id_ok(&id) {
            return Err(earendel_i18n::trf!("nome di modello non valido: {}", format!("{id:?}")));
        }
        let label = v["label"].as_str().map(str::trim).filter(|l| !l.is_empty() && l.chars().count() <= 60).unwrap_or(&id).to_string();
        let price = |k: &str| -> Result<Option<f64>, String> {
            match &v[k] {
                Value::Null => Ok(None),
                p => match p.as_f64() {
                    Some(n) if n.is_finite() && (0.0..=1000.0).contains(&n) => Ok(Some(n)),
                    _ => Err(earendel_i18n::trf!("prezzo non valido per {}", id)),
                },
            }
        };
        // A tier is both fields or neither: from 1,000 tokens on, at most ten times.
        let (from, factor) = match (&v["long_from_tokens"], &v["long_factor"]) {
            (Value::Null, Value::Null) => (None, None),
            (f, x) => match (f.as_u64().filter(|n| *n >= 1000), x.as_f64().filter(|n| n.is_finite() && (1.0..=10.0).contains(n))) {
                (Some(f), Some(x)) => (Some(f), Some(x)),
                _ => return Err(earendel_i18n::trf!("fascia di prezzo non valida per {}: soglia da 1000 token e moltiplicatore da 1 a 10, insieme", id)),
            },
        };
        Ok(ModelPrice { input_per_mtok: price("input_per_mtok")?, output_per_mtok: price("output_per_mtok")?, id, label, long_from_tokens: from, long_factor: factor })
    }
}

/// Provider model ids: letters, digits and `.-_:`; no slash (the slash separates the name parts).
pub fn model_id_ok(id: &str) -> bool {
    (1..=80).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProviderConfig {
    pub enabled: bool,
    pub base_url: String,
    pub models: Vec<ModelPrice>,
}

impl ProviderConfig {
    pub fn model(&self, id: &str) -> Option<&ModelPrice> {
        self.models.iter().find(|m| m.id == id)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CloudConfig {
    pub enabled: bool,
    pub daily_budget_usd: f64,
    pub fallback_model: String,
    pub anthropic: ProviderConfig,
    pub openai: ProviderConfig,
    pub xai: ProviderConfig,
    /// Impostazioni › Fornitori › Endpoint personalizzati (Provider::Custom): no address until given.
    pub custom: ProviderConfig,
    /// Arc's tools with the ChatGPT plan (design docs/design/cloud-tools.md §3.2), the format of
    /// OpenAI's documentation and Codex CLI's source. On since the live proof of 2026-11-02 (GPT-6.1
    /// Sol: two web-search calls, answer with its source, no error); false sends no tools.
    pub chatgpt_tools: bool,
}

impl Default for CloudConfig {
    fn default() -> CloudConfig {
        CloudConfig {
            enabled: false,
            daily_budget_usd: DEFAULT_BUDGET_USD,
            fallback_model: DEFAULT_FALLBACK.into(),
            anthropic: ProviderConfig {
                enabled: false,
                base_url: Provider::Anthropic.default_base().into(),
                models: vec![
                    ModelPrice::new("claude-sonnet-5-5", "Claude Sonnet 5.5", Some(2.0), Some(10.0)),
                    ModelPrice::new("claude-opus-5-5", "Claude Opus 5.5", Some(4.0), Some(20.0)),
                    // Five times for prompts over 100,000 tokens (platform.claude.com pricing, 2026-11-01).
                    ModelPrice::new("claude-haiku-5-5", "Claude Haiku 5.5", Some(0.10), Some(0.50)).long(100_001, 5.0),
                    ModelPrice::new("claude-opus-5-6", "Claude Opus 5.6", Some(4.0), Some(20.0)),
                    ModelPrice::new("claude-sonnet-5-6", "Claude Sonnet 5.6", Some(2.0), Some(10.0)),
                ],
            },
            openai: ProviderConfig { enabled: false, base_url: Provider::OpenAI.default_base().into(), models: vec![] },
            // docs.x.ai's prices (read 2026-10-31), $ per million tokens below 200k of prompt.
            xai: ProviderConfig {
                enabled: false,
                base_url: Provider::XAI.default_base().into(),
                models: vec![
                    ModelPrice::new("grok-4.7", "Grok 4.7", Some(2.0), Some(6.0)).long(200_000, 2.0),
                    ModelPrice::new("grok-4.3", "Grok 4.3", Some(1.25), Some(2.5)).long(200_000, 2.0),
                ],
            },
            custom: ProviderConfig { enabled: false, base_url: String::new(), models: vec![] },
            chatgpt_tools: true,
        }
    }
}

/// `https://` anywhere, plain `http://` only on this Mac (the tests' fake providers).
pub fn base_url_ok(url: &str) -> bool {
    let url = url.trim();
    if url.contains(char::is_whitespace) || url.contains('@') || url.contains('?') || url.contains('#') {
        return false;
    }
    if let Some(rest) = url.strip_prefix("https://") {
        return !rest.is_empty();
    }
    match url.strip_prefix("http://") {
        Some(rest) => {
            let host = rest.split('/').next().unwrap_or("");
            // A bracketed IPv6 host without a port still contains colons.
            let name = if host.ends_with(']') { host } else { host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host) };
            matches!(name, "127.0.0.1" | "localhost" | "[::1]")
        }
        None => false,
    }
}

#[test]
fn custom_endpoint_accepts_ipv6_loopback_with_or_without_a_port() {
    assert!(base_url_ok("http://[::1]"));
    assert!(base_url_ok("http://[::1]/api"));
    assert!(base_url_ok("http://[::1]:8000"));
    assert!(!base_url_ok("http://[::2]"));
    assert!(!base_url_ok("http://[::1].example"));
    assert!(!base_url_ok("http://[::1]@example.com"));
}

impl CloudConfig {
    pub fn provider(&self, p: Provider) -> &ProviderConfig {
        match p {
            Provider::Anthropic => &self.anthropic,
            Provider::OpenAI => &self.openai,
            Provider::XAI => &self.xai,
            Provider::Custom => &self.custom,
        }
    }

    pub fn provider_mut(&mut self, p: Provider) -> &mut ProviderConfig {
        match p {
            Provider::Anthropic => &mut self.anthropic,
            Provider::OpenAI => &mut self.openai,
            Provider::XAI => &mut self.xai,
            Provider::Custom => &mut self.custom,
        }
    }

    /// The file, or the defaults when it is missing or damaged.
    pub fn read(path: &Path) -> CloudConfig {
        let Ok(text) = std::fs::read_to_string(path) else { return CloudConfig::default() };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return CloudConfig::default() };
        let mut c = CloudConfig::default().merged(&v).unwrap_or_default();
        // A list saved before price tiers: a default model keeps its tier.
        let defaults = CloudConfig::default();
        for p in Provider::ALL {
            for m in c.provider_mut(p).models.iter_mut().filter(|m| m.long_factor.is_none()) {
                if let Some(d) = defaults.provider(p).model(&m.id) {
                    m.long_from_tokens = d.long_from_tokens;
                    m.long_factor = d.long_factor;
                }
            }
        }
        c
    }

    /// Written whole (temporary file, then rename), readable only by this account.
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        super::write_private(path, format!("{:#}\n", self.to_json()).as_bytes())
    }

    pub fn to_json(&self) -> Value {
        let p = |c: &ProviderConfig| json!({"enabled": c.enabled, "base_url": c.base_url, "models": c.models.iter().map(ModelPrice::to_json).collect::<Vec<_>>()});
        json!({
            "enabled": self.enabled,
            "daily_budget_usd": self.daily_budget_usd,
            "fallback_model": self.fallback_model,
            "anthropic": p(&self.anthropic),
            "openai": p(&self.openai),
            "xai": p(&self.xai),
            "custom": p(&self.custom),
            "chatgpt_tools": self.chatgpt_tools,
        })
    }

    /// This configuration with the fields `v` gives replaced; anything invalid refuses the whole
    /// change (nothing is half applied).
    pub fn merged(&self, v: &Value) -> Result<CloudConfig, String> {
        let Value::Object(o) = v else { return Err(earendel_i18n::tr("la configurazione deve essere un oggetto").into()) };
        let mut c = self.clone();
        if let Some(e) = o.get("enabled") {
            c.enabled = e.as_bool().ok_or("enabled deve essere vero o falso")?;
        }
        if let Some(t) = o.get("chatgpt_tools") {
            c.chatgpt_tools = t.as_bool().ok_or("chatgpt_tools deve essere vero o falso")?;
        }
        if let Some(b) = o.get("daily_budget_usd") {
            let n = b.as_f64().filter(|n| n.is_finite() && (0.0..=MAX_BUDGET_USD).contains(n));
            c.daily_budget_usd = n.ok_or_else(|| earendel_i18n::trf!("il budget va da 0 a {} dollari", MAX_BUDGET_USD))?;
        }
        if let Some(f) = o.get("fallback_model") {
            let name = f.as_str().unwrap_or("").trim();
            if name.is_empty() || name.starts_with("cloud/") || name.len() > 80 {
                return Err(earendel_i18n::tr("il modello di riserva deve essere un modello locale").into());
            }
            c.fallback_model = name.to_string();
        }
        for p in Provider::ALL {
            if let Some(pv) = o.get(p.id()) {
                merge_provider(c.provider_mut(p), pv)?;
            }
        }
        Ok(c)
    }
}

fn merge_provider(c: &mut ProviderConfig, v: &Value) -> Result<(), String> {
    let o: &Map<String, Value> = v.as_object().ok_or("un fornitore deve essere un oggetto")?;
    if let Some(e) = o.get("enabled") {
        c.enabled = e.as_bool().ok_or("enabled deve essere vero o falso")?;
    }
    // An empty address is no change (an endpoint of one's own has none until given).
    if let Some(u) = o.get("base_url").filter(|u| !u.as_str().unwrap_or("").trim().is_empty()) {
        let url = u.as_str().unwrap_or("").trim().trim_end_matches('/');
        if !base_url_ok(url) {
            return Err(earendel_i18n::tr("l'indirizzo del fornitore deve iniziare con https://").into());
        }
        c.base_url = url.to_string();
    }
    if let Some(m) = o.get("models") {
        let list = m.as_array().ok_or("models deve essere un elenco")?;
        if list.len() > 20 {
            return Err(earendel_i18n::tr("al massimo 20 modelli per fornitore").into());
        }
        let mut models: Vec<ModelPrice> = Vec::new();
        for item in list {
            let model = ModelPrice::from_json(item)?;
            if models.iter().any(|x| x.id == model.id) {
                return Err(format!("modello ripetuto: {}", model.id));
            }
            models.push(model);
        }
        c.models = models;
    }
    Ok(())
}
