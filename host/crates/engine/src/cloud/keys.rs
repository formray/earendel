//! Where provider API keys live: the macOS Keychain, nowhere else (design
//! docs/design/cloud-models.md §4). The engine process is the only one that writes and reads the
//! items, so the login keychain's access list names one program; the app hands a key to it once,
//! through the host, when the person types it in Settings.
//!
//! Generic-password items, service [`SERVICE`], one account per provider. Never written to a
//! file, a log or the egress record; [`MemoryKeys`] stands in for tests.

use super::Provider;
use std::collections::HashMap;
use std::sync::Mutex;

pub const SERVICE: &str = "it.formray.earendel.cloud";

fn service(private: bool) -> &'static str {
    if private { "it.formray.earendel.cloud.preview080" } else { SERVICE }
}

#[test]
fn preview_chatgpt_and_provider_keys_use_a_separate_service() {
    assert_eq!(service(false), SERVICE);
    assert_eq!(service(true), "it.formray.earendel.cloud.preview080");
    assert_ne!(service(true), SERVICE);
}

pub trait KeyStore: Send + Sync {
    fn get(&self, p: Provider) -> Option<String>;
    fn set(&self, p: Provider, key: &str) -> Result<(), String>;
    fn delete(&self, p: Provider) -> Result<(), String>;
    /// Another item of the same service, named `account` (the ChatGPT sign-in's tokens, chatgpt.rs):
    /// any length, never checked as an API key.
    fn get_secret(&self, account: &str) -> Option<String>;
    fn set_secret(&self, account: &str, value: &str) -> Result<(), String>;
    fn delete_secret(&self, account: &str) -> Result<(), String>;
}

/// A key as providers issue them: printable ASCII, no spaces, 20 to 300 characters.
pub fn key_ok(key: &str) -> bool {
    (20..=300).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
}

/// Tests only: keys in memory.
#[derive(Default)]
pub struct MemoryKeys(Mutex<HashMap<String, String>>);

impl KeyStore for MemoryKeys {
    fn get(&self, p: Provider) -> Option<String> {
        self.get_secret(p.id())
    }

    fn set(&self, p: Provider, key: &str) -> Result<(), String> {
        if !key_ok(key) {
            return Err(earendel_i18n::tr("chiave non valida").into());
        }
        self.set_secret(p.id(), key)
    }

    fn delete(&self, p: Provider) -> Result<(), String> {
        self.delete_secret(p.id())
    }

    fn get_secret(&self, account: &str) -> Option<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get(account).cloned()
    }

    fn set_secret(&self, account: &str, value: &str) -> Result<(), String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(account.to_string(), value.to_string());
        Ok(())
    }

    fn delete_secret(&self, account: &str) -> Result<(), String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(account);
        Ok(())
    }
}

/// The login keychain through Security.framework's SecItem API (`security-framework`, MIT OR
/// Apache-2.0, already pinned by the workspace through rustls-platform-verifier).
pub struct Keychain {
    service: String,
}

impl Keychain {
    pub fn new() -> Keychain {
        Keychain::with_service(service(earendel_host::connectors::keychain::preview()))
    }

    pub fn with_service(service: &str) -> Keychain {
        Keychain { service: service.to_string() }
    }
}

impl Default for Keychain {
    fn default() -> Keychain {
        Keychain::new()
    }
}

impl KeyStore for Keychain {
    fn get(&self, p: Provider) -> Option<String> {
        let bytes = security_framework::passwords::get_generic_password(&self.service, p.id()).ok()?;
        String::from_utf8(bytes).ok().filter(|k| key_ok(k))
    }

    fn set(&self, p: Provider, key: &str) -> Result<(), String> {
        if !key_ok(key) {
            return Err(earendel_i18n::tr("chiave non valida").into());
        }
        // The error says which call failed, never the key.
        security_framework::passwords::set_generic_password(&self.service, p.id(), key.as_bytes())
            .map_err(|e| earendel_i18n::trf!("Portachiavi: salvataggio non riuscito ({})", e.code()))
    }

    fn delete(&self, p: Provider) -> Result<(), String> {
        self.delete_secret(p.id())
    }

    fn get_secret(&self, account: &str) -> Option<String> {
        let bytes = security_framework::passwords::get_generic_password(&self.service, account).ok()?;
        String::from_utf8(bytes).ok()
    }

    fn set_secret(&self, account: &str, value: &str) -> Result<(), String> {
        security_framework::passwords::set_generic_password(&self.service, account, value.as_bytes())
            .map_err(|e| earendel_i18n::trf!("Portachiavi: salvataggio non riuscito ({})", e.code()))
    }

    fn delete_secret(&self, account: &str) -> Result<(), String> {
        match security_framework::passwords::delete_generic_password(&self.service, account) {
            Ok(()) => Ok(()),
            // errSecItemNotFound: there was nothing to remove.
            Err(e) if e.code() == -25300 => Ok(()),
            Err(e) => Err(earendel_i18n::trf!("Portachiavi: rimozione non riuscita ({})", e.code())),
        }
    }
}
