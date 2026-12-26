//! The cloud models' prices, verified on the providers' official pages on 2026-11-01 (Anthropic's
//! Opus 4.5/4.6/4.7 on 2026-11-02, Opus and Sonnet 5.6 on 2026-12-26) and shipped
//! with the app (final26 point 25: the person never types a model name or a price):
//! - Anthropic: https://platform.claude.com/docs/en/about-claude/pricing and models/overview (ids);
//! - OpenAI: https://developers.openai.com/api/docs/pricing (Standard tier);
//! - xAI: https://docs.x.ai/docs/models.
//! Dollars per million tokens. A tier multiplies both prices from a prompt of that size on; where a
//! provider multiplies input and output differently (OpenAI: 2× and 1.5× over 272K) the higher
//! factor is used, so a budget is never spent faster than it shows. A model the provider lists but
//! this table does not know is priced, prudently, at that provider's highest known price.

use super::config::ModelPrice;
use super::Provider;

pub struct Known {
    pub provider: Provider,
    pub id: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub input: f64,
    pub output: f64,
    pub tier: Option<(u64, f64)>,
    /// The provider's suggested model, chosen first after «Collega».
    pub default: bool,
}

const fn m(provider: Provider, id: &'static str, label: &'static str, about: &'static str, input: f64, output: f64, tier: Option<(u64, f64)>, default: bool) -> Known {
    Known { provider, id, label, about, input, output, tier, default }
}

use Provider::{Anthropic as A, OpenAI as O, XAI as X};

pub const VERIFIED_ON: &str = "2026-11-01";

pub const TABLE: &[Known] = &[
    m(A, "claude-fable-5-1", "Claude Fable 5.1", "Il più capace di Anthropic: ragionamento difficile e lavori lunghi.", 10.0, 50.0, None, false),
    m(A, "claude-opus-5-6", "Claude Opus 5.6", "Per la maggior parte dei lavori: codice e conoscenza.", 4.0, 20.0, None, false),
    m(A, "claude-sonnet-5-6", "Claude Sonnet 5.6", "Veloce e intelligente insieme.", 2.0, 10.0, None, false),
    m(A, "claude-opus-5-5", "Claude Opus 5.5", "Per la maggior parte dei lavori: codice e conoscenza.", 4.0, 20.0, None, true),
    m(A, "claude-sonnet-5-5", "Claude Sonnet 5.5", "Veloce e intelligente insieme.", 2.0, 10.0, None, false),
    m(A, "claude-haiku-5-5", "Claude Haiku 5.5", "Il più rapido ed economico; 5 volte il prezzo oltre 100.000 token di richiesta.", 0.10, 0.50, Some((100_001, 5.0)), false),
    m(A, "claude-fable-5", "Claude Fable 5", "Generazione precedente di Fable.", 10.0, 50.0, None, false),
    m(A, "claude-opus-5", "Claude Opus 5", "Generazione precedente di Opus.", 5.0, 25.0, None, false),
    m(A, "claude-opus-4-8", "Claude Opus 4.8", "Generazione precedente di Opus.", 5.0, 25.0, None, false),
    m(A, "claude-opus-4-7", "Claude Opus 4.7", "Generazione precedente di Opus.", 5.0, 25.0, None, false),
    m(A, "claude-opus-4-6", "Claude Opus 4.6", "Generazione precedente di Opus.", 5.0, 25.0, None, false),
    m(A, "claude-opus-4-5", "Claude Opus 4.5", "Generazione precedente di Opus.", 5.0, 25.0, None, false),
    m(A, "claude-sonnet-4-6", "Claude Sonnet 4.6", "Generazione precedente di Sonnet.", 3.0, 15.0, None, false),
    m(A, "claude-haiku-4-5", "Claude Haiku 4.5", "Generazione precedente di Haiku.", 1.0, 5.0, None, false),
    m(O, "gpt-6-astra", "GPT-6 Astra", "Il più capace di OpenAI; prezzi doppi oltre 272.000 token.", 10.0, 50.0, Some((272_001, 2.0)), false),
    m(O, "gpt-6.1-sol", "GPT-6.1 Sol", "Equilibrato; prezzi doppi oltre 272.000 token.", 2.0, 10.0, Some((272_001, 2.0)), true),
    m(O, "gpt-6.1-terra", "GPT-6.1 Terra", "Più economico; prezzi doppi oltre 272.000 token.", 1.0, 5.0, Some((272_001, 2.0)), false),
    m(O, "gpt-6-luna", "GPT-6 Luna", "Il più rapido ed economico; prezzi doppi oltre 272.000 token.", 0.10, 0.50, Some((272_001, 2.0)), false),
    m(O, "gpt-6-sol", "GPT-6 Sol", "Generazione precedente di Sol.", 2.0, 10.0, Some((272_001, 2.0)), false),
    m(O, "gpt-5.6-sol", "GPT-5.6 Sol", "Generazione precedente.", 4.0, 20.0, Some((272_001, 2.0)), false),
    m(O, "gpt-5.6-terra", "GPT-5.6 Terra", "Generazione precedente.", 2.0, 12.0, Some((272_001, 2.0)), false),
    m(O, "gpt-5.6-luna", "GPT-5.6 Luna", "Generazione precedente.", 0.20, 1.20, Some((272_001, 2.0)), false),
    m(O, "gpt-5.5", "GPT-5.5", "Generazione precedente.", 5.0, 30.0, Some((272_001, 2.0)), false),
    m(O, "gpt-5.4-mini", "GPT-5.4 mini", "Piccolo ed economico.", 0.75, 4.50, None, false),
    m(O, "gpt-5.4-nano", "GPT-5.4 nano", "Il più piccolo.", 0.20, 1.25, None, false),
    m(X, "grok-4.7", "Grok 4.7", "Il più recente di xAI; prezzi doppi da 200.000 token.", 2.0, 6.0, Some((200_000, 2.0)), true),
    m(X, "grok-4.6", "Grok 4.6", "Generazione precedente; prezzi doppi da 200.000 token.", 2.0, 6.0, Some((200_000, 2.0)), false),
    m(X, "grok-4.5", "Grok 4.5", "Generazione precedente; prezzi doppi da 200.000 token.", 2.0, 6.0, Some((200_000, 2.0)), false),
    m(X, "grok-4.3", "Grok 4.3", "Più economico; prezzi doppi da 200.000 token.", 1.25, 2.5, Some((200_000, 2.0)), false),
    m(X, "grok-build-0.1", "Grok Build 0.1", "Per il codice; prezzi doppi da 200.000 token.", 1.0, 2.0, Some((200_000, 2.0)), false),
];

pub fn known(provider: Provider, id: &str) -> Option<&'static Known> {
    TABLE.iter().find(|k| k.provider == provider && same_model(provider, k.id, id))
}

/// `listed` is the table's `id`, or for Anthropic its dated snapshot (`claude-haiku-4-5-20251001`),
/// the id the provider's models list gives for some models.
pub fn same_model(provider: Provider, id: &str, listed: &str) -> bool {
    listed == id
        || (provider == Provider::Anthropic
            && listed.strip_prefix(id).and_then(|rest| rest.strip_prefix('-')).is_some_and(|d| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit())))
}

/// The provider's highest known prices, for a model the table does not know. An endpoint of one's
/// own counts as OpenAI's highest, unless it runs on this Mac ([`custom_price`]).
pub fn prudent(provider: Provider) -> (f64, f64) {
    let provider = if provider == Provider::Custom { Provider::OpenAI } else { provider };
    TABLE.iter().filter(|k| k.provider == provider).fold((0.0, 0.0), |(i, o), k| (f64::max(i, k.input), f64::max(o, k.output)))
}

/// An endpoint of one's own: free on this Mac (nothing is billed), else prudent.
pub fn custom_price(base_url: &str) -> (f64, f64) {
    let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|p| base_url.starts_with(p));
    if local { (0.0, 0.0) } else { prudent(Provider::Custom) }
}

impl Known {
    pub fn price(&self) -> ModelPrice {
        let p = ModelPrice::new(self.id, self.label, Some(self.input), Some(self.output));
        match self.tier {
            Some((from, factor)) => p.long(from, factor),
            None => p,
        }
    }
}

/// Model ids a chat cannot use (embeddings, images, audio, moderation…), from a provider's list.
pub fn chat_model(provider: Provider, id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    let starts = match provider {
        Provider::Anthropic => id.starts_with("claude-"),
        Provider::OpenAI => id.starts_with("gpt-") || (id.starts_with('o') && id[1..].starts_with(|c: char| c.is_ascii_digit())),
        Provider::XAI => id.starts_with("grok-"),
        // An endpoint of one's own lists what it serves: every model, but the obvious non-chat ones.
        Provider::Custom => true,
    };
    let other = ["embedding", "image", "audio", "tts", "whisper", "transcribe", "realtime", "moderation", "search", "dall-e", "vision", "imagine", "video", "codex"];
    starts && !other.iter().any(|w| id.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_provider_has_one_default_and_prices_are_positive() {
        for p in [Provider::Anthropic, Provider::OpenAI, Provider::XAI] {
            assert_eq!(TABLE.iter().filter(|k| k.provider == p && k.default).count(), 1, "{p:?}");
        }
        assert!(TABLE.iter().all(|k| k.input > 0.0 && k.output >= k.input && !k.label.is_empty() && !k.about.is_empty()));
        let ids: std::collections::HashSet<_> = TABLE.iter().map(|k| (k.provider.id(), k.id)).collect();
        assert_eq!(ids.len(), TABLE.len(), "no model twice");
    }

    #[test]
    fn claude_56_offers_use_exact_catalog_prices_and_keep_explicit_choices() {
        let listed = serde_json::json!({"data":[
            {"id":"claude-opus-5-6"}, {"id":"claude-sonnet-5-6"},
            {"id":"claude-opus-5-5"}, {"id":"claude-sonnet-5-6-preview"}
        ]});
        let defaults = super::super::config::CloudConfig::default();
        assert!(!defaults.enabled && !defaults.anthropic.enabled);
        assert_eq!(defaults.anthropic.models[0].id, "claude-sonnet-5-5");
        let saved = defaults.merged(&serde_json::json!({"anthropic":{"models":[
            {"id":"claude-opus-5-5", "label":"Claude Opus 5.5", "input_per_mtok":4, "output_per_mtok":20}
        ]}})).unwrap();
        let chosen: Vec<_> = saved.anthropic.models.iter().map(|m| m.id.clone()).collect();
        assert_eq!(chosen, ["claude-opus-5-5"]);
        let offers = super::super::connect_rows(A, &listed, &chosen);
        for (id, label, input, output) in [
            ("claude-opus-5-6", "Claude Opus 5.6", 4.0, 20.0),
            ("claude-sonnet-5-6", "Claude Sonnet 5.6", 2.0, 10.0),
        ] {
            let offer = offers.iter().find(|r| r["id"] == id).unwrap();
            assert_eq!(offer["price_known"], true);
            assert_eq!(offer["label"], label);
            assert_eq!(offer["chosen"], false);
            assert_eq!(offer["default"], false);
            assert_eq!(offer["input_per_mtok"].as_f64(), Some(input));
            assert_eq!(offer["output_per_mtok"].as_f64(), Some(output));
            assert_eq!(defaults.anthropic.model(id).unwrap(), &known(A, id).unwrap().price());
        }
        assert!(offers.iter().any(|r| r["id"] == "claude-opus-5-5" && r["chosen"] == true && r["default"] == true));
        assert!(offers.iter().any(|r| r["id"] == "claude-sonnet-5-6-preview" && r["price_known"] == false));
    }

    #[test]
    fn the_prices_are_the_official_ones_of_2026_11_01() {
        let price = |p, id| known(p, id).map(|k| (k.input, k.output)).unwrap();
        assert_eq!(price(Provider::Anthropic, "claude-opus-5-5"), (4.0, 20.0));
        assert_eq!(price(Provider::Anthropic, "claude-sonnet-5-5"), (2.0, 10.0));
        assert_eq!(known(Provider::Anthropic, "claude-haiku-5-5").unwrap().tier, Some((100_001, 5.0)));
        assert_eq!(price(Provider::OpenAI, "gpt-6.1-sol"), (2.0, 10.0));
        assert_eq!(price(Provider::XAI, "grok-4.3"), (1.25, 2.5));
        assert_eq!(prudent(Provider::Anthropic), (10.0, 50.0));
        assert_eq!(prudent(Provider::XAI), (2.0, 6.0));
    }

    #[test]
    fn the_older_claude_models_have_their_official_prices() {
        // final27d: Haiku 4.5 and Opus 4.5/4.6/4.7 were «prezzo prudente» at Fable's price. The
        // provider lists some under a dated id (`claude-haiku-4-5-20251001`); it is the same model.
        for (id, price) in [("claude-haiku-4-5-20251001", (1.0, 5.0)), ("claude-opus-4-5-20251101", (5.0, 25.0)), ("claude-opus-4-6", (5.0, 25.0)),
                            ("claude-opus-4-7", (5.0, 25.0)), ("claude-haiku-4-5", (1.0, 5.0))] {
            let k = known(Provider::Anthropic, id).unwrap_or_else(|| panic!("{id} unknown"));
            assert_eq!((k.input, k.output), price, "{id}");
        }
        assert!(known(Provider::Anthropic, "claude-opus-4-5-2025").is_none() && known(Provider::Anthropic, "claude-opus-4-5-x0251101").is_none());
        assert!(known(Provider::OpenAI, "gpt-6.1-sol-20251101").is_none(), "only Anthropic dates its ids so");
    }

    #[test]
    fn only_chat_models_are_offered() {
        assert!(chat_model(Provider::OpenAI, "gpt-6.1-sol") && chat_model(Provider::OpenAI, "o3"));
        for id in ["text-embedding-3-large", "gpt-image-1", "gpt-4o-realtime-preview", "tts-1", "omni-moderation-latest", "gpt-4o-audio-preview", "dall-e-3"] {
            assert!(!chat_model(Provider::OpenAI, id), "{id}");
        }
        assert!(chat_model(Provider::Anthropic, "claude-opus-5-5") && !chat_model(Provider::Anthropic, "other"));
        assert!(chat_model(Provider::XAI, "grok-4.7") && !chat_model(Provider::XAI, "grok-imagine-image"));
    }
}
