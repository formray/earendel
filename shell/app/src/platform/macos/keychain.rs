//! The Keychain's generic password by service, as the Swift app read Chrome's and Brave's «… Safe Storage»
//! item (ChatBrowser.swift `CookieSource.password`): macOS asks the person once. The password is never logged.

use security_framework::item::{ItemClass, ItemSearchOptions, SearchResult};

/// The item's password, or None (no item, refused, not text).
pub fn password(service: &str) -> Option<String> {
    let found = ItemSearchOptions::new().class(ItemClass::generic_password()).service(service).load_data(true).limit(1i64).search().ok()?;
    found.into_iter().find_map(|r| match r {
        SearchResult::Data(bytes) => String::from_utf8(bytes).ok(),
        _ => None,
    })
}
