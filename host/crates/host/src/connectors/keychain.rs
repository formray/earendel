//! Where connector credentials live: the macOS Keychain, service `it.formray.earendel.connector`,
//! one item per connector (docs/design/cloud-models.md §4). Nothing else in Earendel stores one.

use std::collections::HashMap;
use std::sync::Mutex;

pub const SERVICE: &str = "it.formray.earendel.connector";

/// The signed preview shell sets this before starting either of its helpers.
/// Never let a caller provide an arbitrary Keychain service name.
pub fn preview() -> bool {
    std::env::var("EARENDEL_PREVIEW_PROFILE").as_deref() == Ok("080")
}

fn service(private: bool) -> &'static str {
    if private { "it.formray.earendel.connector.preview080" } else { SERVICE }
}

#[test]
fn preview_credentials_never_share_the_release_service() {
    assert_eq!(service(false), SERVICE);
    assert_eq!(service(true), "it.formray.earendel.connector.preview080");
    assert_ne!(service(true), SERVICE);
}

pub trait TokenStore: Send + Sync {
    fn get(&self, account: &str) -> Option<String>;
    fn set(&self, account: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, account: &str);
}

/// The login keychain of the person running the host.
pub struct Keychain;

impl TokenStore for Keychain {
    fn get(&self, account: &str) -> Option<String> {
        let bytes = security_framework::passwords::get_generic_password(service(preview()), account).ok()?;
        String::from_utf8(bytes).ok()
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        security_framework::passwords::set_generic_password(service(preview()), account, secret.as_bytes()).map_err(|e| format!("Portachiavi: {e}"))
    }

    fn delete(&self, account: &str) {
        let _ = security_framework::passwords::delete_generic_password(service(preview()), account);
    }
}

/// Tests: a store that never touches the Keychain.
#[derive(Default)]
pub struct Memory(pub Mutex<HashMap<String, String>>);

impl TokenStore for Memory {
    fn get(&self, account: &str) -> Option<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get(account).cloned()
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(account.into(), secret.into());
        Ok(())
    }

    fn delete(&self, account: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(account);
    }
}

/// A shared store (tests keep a handle to look inside).
impl<T: TokenStore> TokenStore for std::sync::Arc<T> {
    fn get(&self, account: &str) -> Option<String> {
        (**self).get(account)
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        (**self).set(account, secret)
    }

    fn delete(&self, account: &str) {
        (**self).delete(account)
    }
}
