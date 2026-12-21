//! Keep requests for sign-in secrets out of ordinary chat text and question cards.
//! An access question or a fetched page may need a human sign-in. Neither grants
//! permission to handle credentials. Only inspect the model's advice, never values.

use super::super::{builtins, context, person, web};
use earendel_chat::TurnInput;
use serde_json::Value;

pub(super) struct Guard(bool);

impl Guard {
    pub(super) fn new(input: &TurnInput, system: &mut String) -> Self {
        // A short follow-up can refer to an access barrier in the preceding reply.
        let active = input
            .history
            .iter()
            .rev()
            .take(3)
            .any(|m| access_context(&context::words_of(m)));
        if active {
            system.push_str(" Authorized connectors can use configured credentials. For an interactive sign-in, the person can ask to open the page in a dedicated window and sign in themselves. Never request passwords, verification codes, API keys or tokens in chat or question cards.");
        }
        Self(active)
    }

    /// The caller holds back the model's visible text until screen() has seen the
    /// entire round, including requests split across streaming chunks.
    pub(super) fn active(&self) -> bool {
        self.0
    }

    pub(super) fn screen(
        &mut self,
        content: &str,
        buffered: Option<&str>,
        calls: &[Value],
    ) -> Option<&'static str> {
        if self.0 {
            for text in [Some(content), buffered.filter(|s| *s != content)]
                .into_iter()
                .flatten()
            {
                if solicits(text) {
                    return Some(advice(text));
                }
            }
        }
        for call in calls {
            let function = &call["function"];
            match function["name"].as_str().unwrap_or_default() {
                web::FETCH => self.0 = true,
                person::NAME | builtins::ASK_USER => {
                    let args = &function["arguments"];
                    let decoded;
                    let args = if let Some(raw) = args.as_str() {
                        decoded = serde_json::from_str(raw).unwrap_or(Value::Null);
                        &decoded
                    } else {
                        args
                    };
                    if let Some(safe) = check_card(args) {
                        return Some(safe);
                    }
                }
                _ => {}
            }
        }
        None
    }
}

fn access_context(text: &str) -> bool {
    pycompat::pyre!(r"(?i)https?://|\b(?:dashboard|account|portale?|browser|login|log in|sign in|password|credenziali|credentials|token|otp|2fa|codice di verifica|verification code|api[ _-]?key|chiave api|acced\w*|accesso|autentic\w*|authenticat\w*)\b").is_search(text)
}

fn check_card(value: &Value) -> Option<&'static str> {
    match value {
        Value::Array(items) => items.iter().find_map(check_card),
        Value::Object(map) => map.values().find_map(check_card),
        Value::String(s) if solicits(s) => Some(advice(s)),
        _ => None,
    }
}

fn advice(text: &str) -> &'static str {
    if pycompat::pyre!(r"(?i)\b(?:la|il|un|una|le|mi|tu[oaie]|chiave|codic[ei]|credenziali|\w+(?:mi|melo|mela)|incolla)\b").is_search(text) {
        SIGN_IN
    } else {
        SIGN_IN_EN
    }
}

pub(super) fn replacement(text: &str) -> Option<&'static str> {
    solicits(text).then(|| advice(text))
}

fn solicits(text: &str) -> bool {
    let secret = pycompat::pyre!(
        r"\b(?:passwords?|passcodes?|credentials?|credenziali|api ?keys?|chiav[ei] api|tokens?|otp|(?:verification|one time|security|login|2fa|access) codes?|codic[ei] (?:di |per )?(?:verifica|accesso|sicurezza|conferma|2fa|otp|monouso|via sms|che (?:hai ricevuto|ti [eè] arrivato))|(?:access|bearer) tokens?|(?:chiave|codice) d accesso(?: personale)?|(?:sms|second factor) codes?|codice (?:temporaneo|usa e getta))\b"
    );
    let plain = text
        .to_lowercase()
        .replace(['*', '`'], "")
        .replace(['-', '_', '’', '\''], " ");
    if !secret.is_search(&plain) {
        return false;
    }

    // Distinguish an invitation to give Arc a secret from directions to enter
    // it locally, warnings, and requests for an unrelated file in the next clause.
    let direct = pycompat::pyre!(
        r"\b(?:(?:manda|invia|passa|dam|dim|scrivi|fornisci|condividi|mostra|incolla|comunica|inviar|mandar|passar|fornir|dir|dar|condivider|mostrar)mi|mi (?:dai|mandi|invii|passi|servono|serve|occorre|occorrono)|qual [eè] (?:la tua|il tuo)|(?:give|send|tell|show|pass|provide|share) me|what (?:is|s) your|i (?:need|require) your)\b"
    );
    let transfer = pycompat::pyre!(
        r"\b(?:paste|share|send|provide|give|type|enter|invia|manda|incolla|scrivi|inserisci|fornisci|condividi)\b"
    );
    let destination = pycompat::pyre!(
        r"\b(?:qui|qua|in (?:questa )?chat|con me|a me|here|in (?:this )?chat|with me|to me|so (?:that )?i can|in (?:your )?reply)\b"
    );
    let implied = pycompat::pyre!(
        r"\b(?:paste|send|share|provide|give|invia|manda|incolla|fornisci|condividi) (?:your |the |a |la |il |le |tu[aoie] |an ){0,2}$"
    );
    let denied = pycompat::pyre!(
        r"\b(?:(?:non|evita di|do not|don t|not|never|avoid)(?: \w+){0,4}|senza|without) $"
    );
    let pronoun = pycompat::pyre!(
        r"\b(?:(?:manda|passa|invia|dam|dim|fornisci|scrivi|mandar|inviar|passar|dar|fornir)mel[oaie]|(?:send|give|share|paste|pass) (?:me )?(?:it|them) (?:here|to me|with me)|(?:send|give|pass) me (?:it|them))\b"
    );
    let mut previous_secret = false;
    for part in plain.split(['.', '!', '?', ';', ',', '\n']) {
        let clause = part.split_whitespace().collect::<Vec<_>>().join(" ");
        if clause.is_empty() {
            continue;
        }
        let object = secret.search(&clause);
        if pronoun.finditer(&clause).iter().any(|m| {
            (previous_secret || object.as_ref().is_some_and(|o| o.end() <= m.start()))
                && !denied.is_search(&clause[..m.start()])
        }) {
            return true;
        }
        previous_secret = object.is_some();
        if !previous_secret {
            continue;
        }
        // Only a secret after the request can be its object. “Send me an
        // export without tokens” requests the export, not the token.
        let asks_for_secret = |start: usize, end: usize, addressed: bool| {
            if denied.is_search(&clause[..start]) {
                return false;
            }
            let rest = &clause[end..];
            let Some(obj) = secret.search(rest) else {
                return false;
            };
            let between = &rest[..obj.start()];
            if between.contains("senza ") || between.contains("without ") {
                return false;
            }
            addressed
                || destination.is_search(rest)
                || (obj.end() == rest.len() && implied.is_search(&clause[..end + obj.start()]))
        };
        if direct
            .finditer(&clause)
            .iter()
            .any(|m| asks_for_secret(m.start(), m.end(), true))
            || transfer
                .finditer(&clause)
                .iter()
                .any(|m| asks_for_secret(m.start(), m.end(), false))
        {
            return true;
        }
    }
    false
}

// Keep the sign-in guidance in the language of the reply it replaces.
const SIGN_IN: &str = "Accedi di persona sul sito ufficiale. Tieni password, codici di verifica, chiavi API e token fuori dalla chat. Posso usare un connettore configurato oppure, con il modello locale e il controllo finestre attivo, aprire il sito in una finestra dedicata per il tuo accesso.";
const SIGN_IN_EN: &str = "Sign in yourself on the official site. Keep passwords, verification codes, API keys and tokens out of chat. I can use a configured connector or, with a local model and window control enabled, open the site in a dedicated window for you to sign in.";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn credentials_are_not_an_alternative_to_interactive_sign_in() {
        for text in [
            "**Token o API key**: se la dashboard ha un’API (es. token Bearer o una chiave), mandamelo e provo a leggere i dati.",
            "Se la dashboard ha un endpoint API con token invece, passamelo.",
            "Puoi inviarmi la chiave API?",
            "Incolla qui il token di accesso.",
            "Mi dai la password di Google?",
            "Senza login puoi mandarmi il token?",
            "Forniscimi il codice 2FA.",
            "Se hai una chiave API puoi inviarmela.",
            "Incolla qui il codice che hai ricevuto.",
            "Mi servono le tue credenziali.",
            "Mandami il codice di verifica che hai ricevuto.",
            "Send me your API key so I can read that dashboard.",
            "Please share your access token with me.",
            "Paste your password here.",
            "What’s your API key?",
            "Send your access token so I can read the dashboard.",
            "Can you provide the one-time code?",
            "What is your verification code?",
            "There is a bearer token. Paste it here.",
            "Never send your password. Instead, send me the API key.",
        ] {
            assert!(solicits(text), "{text}");
        }
    }

    #[test]
    fn legitimate_advice_and_development_are_left_alone() {
        for text in [
            "Non inviarmi mai password, token o codici.",
            "Non devi mai mandarmi la password.",
            "Il sito deve inviarti un codice di verifica. Non scriverlo qui.",
            "Se hai la chiave API, non passarla a me.",
            "Never paste your API key here.",
            "Don't send me your password.",
            "Inserisci il codice di verifica sul sito ufficiale.",
            "Accedi con Google. Mandami il CSV senza password e token.",
            "Accedi sul sito con la password, poi mandami il PDF.",
            "Conserva la chiave API nel portachiavi. Mandami solo un esempio anonimizzato.",
            "Paste your API key in Settings.",
            "Pass the token as a parameter.",
            "Please share your code without API keys.",
            "Never provide your API key.",
            "The password goes in your local config file. Then send me a screenshot with all secrets hidden.",
            "Send the token to the server in the Authorization header.",
            "Make sure you don't share your API key with me.",
            "Please send me the source code of your login form.",
            "Use 4096 tokens. Send me the log.",
            "A token is a short-lived access credential.",
            "Qual è la differenza tra un token e una chiave API?",
        ] {
            assert!(!solicits(text), "{text}");
        }
    }

    #[test]
    fn a_fetch_enables_screening_before_the_next_round() {
        let mut guard = Guard(false);
        assert!(guard
            .screen("", None, &[json!({"function":{"name":"fetch_url"}})])
            .is_none());
        assert!(guard.active());
        let advice = guard.screen("", Some("Passami il token"), &[]).unwrap();
        assert!(advice.contains("Accedi"));
        assert!(!solicits(advice));
        assert!(guard
            .screen("Please send me the password", None, &[])
            .unwrap()
            .contains("Sign in"));
        assert!(guard
            .screen("Sign in yourself on the site.", None, &[])
            .is_none());
    }

    #[test]
    fn questions_cannot_bypass_the_text_check() {
        let mut guard = Guard(false);
        for call in [
            json!({"function":{"name":"ask_person", "arguments":{"question":"Mi dai la password?"}}}),
            json!({"function":{"name":"ask_user", "arguments":json!({"questions":[{"question":"Please provide your API key."}]}).to_string()}}),
        ] {
            assert!(guard.screen("", None, &[call]).is_some());
        }
        let call = json!({"function":{"name":"ask_person", "arguments":{"question":"Which OAuth provider do you use?"}}});
        assert!(guard.screen("", None, &[call]).is_none());
    }

    #[test]
    fn login_questions_get_scoped_advice_without_a_url() {
        for request in [
            "Apri la dashboard",
            "Puoi accedere con Google?",
            "Can you log in?",
            "Read https://example.test/",
        ] {
            assert!(access_context(request), "{request}");
        }
        assert!(!access_context("Scrivi un elenco dei mesi dell'anno"));
    }
}
