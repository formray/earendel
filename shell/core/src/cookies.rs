//! The Browser panel's «Import cookies from Chrome / Brave» (N6.5), as the Swift app did it (ChatBrowser.swift):
//! the default profile's cookie database (a copy: the browser keeps it open), the key from the «… Safe Storage»
//! Keychain password (PBKDF2-HMAC-SHA1, salt «saltysalt», 1003 rounds, 16 bytes), each `v10` value opened with
//! AES-128-CBC and an IV of 16 spaces; since database version 24 the clear text begins with the SHA-256 of the
//! cookie's host, checked and dropped. Expired cookies and those that do not open are left out. The Keychain and
//! WebKit's cookie store are the app's (browser.rs); everything here is plain data, tested without a real cookie.

use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// A Chromium browser whose cookies can be imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Chrome,
    Brave,
}

impl Source {
    /// The page's name for it (`importCookies("chrome" | "brave")`).
    pub fn from_page(name: &str) -> Option<Source> {
        match name {
            "chrome" => Some(Source::Chrome),
            "brave" => Some(Source::Brave),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Source::Chrome => "Google Chrome",
            Source::Brave => "Brave",
        }
    }

    /// Under ~/Library/Application Support.
    fn folder(self) -> &'static str {
        match self {
            Source::Chrome => "Google/Chrome",
            Source::Brave => "BraveSoftware/Brave-Browser",
        }
    }

    /// The Keychain item (a generic password, by service) that holds the key's password.
    pub fn keychain(self) -> &'static str {
        match self {
            Source::Chrome => "Chrome Safe Storage",
            Source::Brave => "Brave Safe Storage",
        }
    }

    /// The default profile's cookie database, when the browser is on this Mac.
    pub fn database(self, home: &Path) -> Option<PathBuf> {
        let base = home.join("Library/Application Support").join(self.folder()).join("Default");
        ["Network/Cookies", "Cookies"].iter().map(|p| base.join(p)).find(|p| p.is_file())
    }
}

/// One cookie for WebKit's store (NSHTTPCookie's properties).
#[derive(Debug, Clone, PartialEq)]
pub struct Cookie {
    pub domain: String,
    pub name: String,
    pub value: String,
    pub path: String,
    /// Seconds since 1970; None for a session cookie.
    pub expires: Option<f64>,
    pub secure: bool,
    pub http_only: bool,
}

/// Seconds between 1601-01-01 (Chromium's epoch) and 1970-01-01.
const WINDOWS_EPOCH: f64 = 11_644_473_600.0;

/// PBKDF2-HMAC-SHA1's first block (20 bytes), which is all a 16-byte key needs.
fn pbkdf2_sha1_block(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 20] {
    let prf = || <Hmac<Sha1> as Mac>::new_from_slice(password).expect("HMAC takes any key length");
    let mut mac = prf();
    mac.update(salt);
    mac.update(&1u32.to_be_bytes());
    let mut u: [u8; 20] = mac.finalize().into_bytes().into();
    let mut out = u;
    for _ in 1..rounds {
        let mut mac = prf();
        mac.update(&u);
        u = mac.finalize().into_bytes().into();
        out.iter_mut().zip(u).for_each(|(o, b)| *o ^= b);
    }
    out
}

/// Chromium's cookie key on macOS from the Safe Storage password.
pub fn key(password: &str) -> [u8; 16] {
    let block = pbkdf2_sha1_block(password.as_bytes(), b"saltysalt", 1003);
    block[..16].try_into().unwrap()
}

const IV: [u8; 16] = [b' '; 16];

/// AES-128-CBC with Chromium's IV and PKCS7: `seal` true encrypts, false decrypts (None when it does not open).
pub fn aes(data: &[u8], key: &[u8; 16], seal: bool) -> Option<Vec<u8>> {
    if seal {
        Some(cbc::Encryptor::<aes::Aes128>::new(key.into(), &IV.into()).encrypt_padded_vec_mut::<Pkcs7>(data))
    } else {
        cbc::Decryptor::<aes::Aes128>::new(key.into(), &IV.into()).decrypt_padded_vec_mut::<Pkcs7>(data).ok()
    }
}

/// A cookie's value from its `encrypted_value`.
pub fn open(encrypted: &[u8], key: &[u8; 16], host: &str, version: i64) -> Option<String> {
    let sealed = encrypted.strip_prefix(b"v10").filter(|s| !s.is_empty())?;
    let clear = aes(sealed, key, false)?;
    let value = if version >= 24 {
        if clear.len() < 32 || clear[..32] != Sha256::digest(host.as_bytes())[..] {
            return None;
        }
        &clear[32..]
    } else {
        &clear[..]
    };
    String::from_utf8(value.to_vec()).ok()
}

/// Only `domain` and its subdomains, when one is given (none or blank: every site).
fn wanted(host: &str, domain: Option<&str>) -> bool {
    let Some(want) = domain.map(|d| d.trim_matches(|c| c == '.' || c == ' ').to_lowercase()).filter(|d| !d.is_empty()) else {
        return true;
    };
    let bare = host.trim_matches('.').to_lowercase();
    bare == want || bare.ends_with(&format!(".{want}"))
}

/// The live cookies of a Chromium cookie database, read from a copy in `scratch` (removed after).
/// `now` is seconds since 1970.
pub fn read(database: &Path, key: &[u8; 16], domain: Option<&str>, now: f64, scratch: &Path) -> Result<Vec<Cookie>, String> {
    let copy = scratch.join(format!("earendel-cookies-{}-{}.db", std::process::id(), now.to_bits()));
    std::fs::copy(database, &copy).map_err(|e| format!("the cookie database could not be copied: {e}"))?;
    let result = read_copy(&copy, key, domain, now);
    let _ = std::fs::remove_file(&copy);
    result
}

fn read_copy(copy: &Path, key: &[u8; 16], domain: Option<&str>, now: f64) -> Result<Vec<Cookie>, String> {
    use rusqlite::{Connection, OpenFlags};
    let db = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())?;
    let version: i64 = db
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut rows = db
        .prepare("SELECT host_key, name, value, encrypted_value, path, expires_utc, is_secure, is_httponly FROM cookies")
        .map_err(|e| e.to_string())?;
    let found = rows
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                r.get::<_, Option<Vec<u8>>>(3)?.unwrap_or_default(),
                r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                r.get::<_, Option<i64>>(5)?.unwrap_or(0),
                r.get::<_, Option<i64>>(6)?.unwrap_or(0) != 0,
                r.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut cookies = Vec::new();
    for row in found {
        let (host, name, mut value, encrypted, path, micro, secure, http_only) = row.map_err(|e| e.to_string())?;
        if !wanted(&host, domain) {
            continue;
        }
        if value.is_empty() && !encrypted.is_empty() {
            let Some(opened) = open(&encrypted, key, &host, version) else { continue };
            value = opened;
        }
        let expires = (micro > 0).then(|| micro as f64 / 1_000_000.0 - WINDOWS_EPOCH);
        if expires.is_some_and(|e| e < now) {
            continue;
        }
        let path = if path.is_empty() { "/".to_string() } else { path };
        cookies.push(Cookie { domain: host, name, value, path, expires, secure, http_only });
    }
    Ok(cookies)
}

/// The question the shell asks before importing (the Swift app's alert): title, text, the two buttons.
pub fn prompt(source: Source, domain: Option<&str>, english: bool) -> (String, String, &'static str, &'static str) {
    let site = domain.map(str::trim).filter(|d| !d.is_empty());
    let name = source.name();
    if english {
        let what = site.map_or("the cookies of every site".to_string(), |d| format!("the cookies of {d} only"));
        (
            format!("Import cookies from {name}"),
            format!("Earendel's browser gets {what} from {name}. macOS may ask for the Keychain's permission."),
            "Import",
            "Cancel",
        )
    } else {
        let what = site.map_or("i cookie di tutti i siti".to_string(), |d| format!("solo i cookie di {d}"));
        (
            format!("Importa i cookie da {name}"),
            format!("Il browser di Earendel riceve {what} da {name}. macOS può chiedere il permesso del Portachiavi."),
            "Importa",
            "Annulla",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn pbkdf2_matches_rfc_6070() {
        assert_eq!(hex(&pbkdf2_sha1_block(b"password", b"salt", 1)), "0c60c80f961f0e71f3a9b524af6012062fe037a6");
        assert_eq!(hex(&pbkdf2_sha1_block(b"password", b"salt", 2)), "ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957");
        assert_eq!(hex(&pbkdf2_sha1_block(b"password", b"salt", 4096)), "4b007901b765489abead49d926f721d065a429c1");
        assert_ne!(key("test-safe-storage"), key("other"), "a 16-byte key from the password");
    }

    fn sealed(value: &str, host: &str, key: &[u8; 16], version: i64) -> Vec<u8> {
        let mut clear = if version >= 24 { Sha256::digest(host.as_bytes()).to_vec() } else { Vec::new() };
        clear.extend_from_slice(value.as_bytes());
        [b"v10".to_vec(), aes(&clear, key, true).unwrap()].concat()
    }

    #[test]
    fn a_value_opens_only_with_its_key_and_host() {
        let k = key("test-safe-storage");
        assert_eq!(open(&sealed("abc123", "127.0.0.1", &k, 24), &k, "127.0.0.1", 24).as_deref(), Some("abc123"));
        assert_eq!(open(&sealed("abc123", "127.0.0.1", &k, 24), &k, "other.net", 24), None, "the host's digest is checked");
        assert_eq!(open(&sealed("abc123", "127.0.0.1", &k, 24), &key("wrong"), "127.0.0.1", 24), None, "a wrong key opens nothing");
        assert_eq!(open(&sealed("old", "a.b", &k, 23), &k, "a.b", 23).as_deref(), Some("old"), "before version 24 no digest");
        assert_eq!(open(b"v11xxxx", &k, "a.b", 24), None, "only v10");
    }

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-cookies-test-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_chrome_database_reads_back_by_site() {
        let dir = scratch();
        let database = dir.join("Cookies");
        let _ = std::fs::remove_file(&database);
        let k = key("test-safe-storage");
        let now = 1_800_000_000.0;
        let future = ((now + 86_400.0 + WINDOWS_EPOCH) * 1_000_000.0) as i64;
        let past = ((now - 86_400.0 + WINDOWS_EPOCH) * 1_000_000.0) as i64;
        {
            let db = rusqlite::Connection::open(&database).unwrap();
            db.execute_batch(
                "CREATE TABLE meta (key TEXT, value TEXT); INSERT INTO meta VALUES ('version', '24');
                 CREATE TABLE cookies (host_key TEXT, name TEXT, value TEXT, encrypted_value BLOB, path TEXT, expires_utc INTEGER, is_secure INTEGER, is_httponly INTEGER);",
            )
            .unwrap();
            for (host, name, value, expires, secure) in [
                ("127.0.0.1", "session", "abc123", future, false),
                (".example.org", "id", "e1", future, true),
                ("127.0.0.1", "old", "gone", past, false),
                (".other.net", "x", "y", future, false),
                ("www.example.org", "kept", "k", 0, false),
            ] {
                db.execute(
                    "INSERT INTO cookies VALUES (?1, ?2, '', ?3, '', ?4, ?5, 1)",
                    rusqlite::params![host, name, sealed(value, host, &k, 24), expires, secure as i64],
                )
                .unwrap();
            }
            db.execute("INSERT INTO cookies VALUES ('plain.net', 'p', 'clear', x'', '/a', 0, 0, 0)", []).unwrap();
        }
        let all = read(&database, &k, None, now, &dir).unwrap();
        let mut names: Vec<_> = all.iter().map(|c| c.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["id", "kept", "p", "session", "x"], "every live cookie, the expired one left out");
        let session = all.iter().find(|c| c.name == "session").unwrap();
        assert_eq!((session.value.as_str(), session.path.as_str(), session.http_only), ("abc123", "/", true));
        assert!(session.expires.is_some_and(|e| (e - (now + 86_400.0)).abs() < 1.0), "expiry in seconds since 1970");
        assert_eq!(all.iter().find(|c| c.name == "kept").unwrap().expires, None, "a session cookie stays one");
        assert_eq!(all.iter().find(|c| c.name == "p").map(|c| (c.value.as_str(), c.path.as_str())), Some(("clear", "/a")), "a clear value as it is");
        assert!(all.iter().find(|c| c.name == "id").unwrap().secure);

        let site: Vec<_> = read(&database, &k, Some("example.org"), now, &dir).unwrap().into_iter().map(|c| c.name).collect();
        assert_eq!(site, ["id", "kept"], "one site and its subdomains");
        assert_eq!(read(&database, &k, Some(" .Example.ORG "), now, &dir).unwrap().len(), 2, "the site as typed");
        assert_eq!(read(&database, &k, Some("ample.org"), now, &dir).unwrap().len(), 0, "a suffix is not a site");
        let wrong: Vec<_> = read(&database, &key("wrong"), None, now, &dir).unwrap().into_iter().map(|c| c.name).collect();
        assert_eq!(wrong, ["p"], "a wrong key opens nothing sealed");
        assert!(std::fs::read_dir(&dir).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with("earendel-cookies-")), "the copy is removed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sources_and_their_databases() {
        assert_eq!(Source::from_page("chrome"), Some(Source::Chrome));
        assert_eq!(Source::from_page("brave").map(Source::keychain), Some("Brave Safe Storage"));
        assert_eq!(Source::from_page("safari"), None);
        let home = scratch().join("home");
        assert_eq!(Source::Chrome.database(&home), None, "no Chrome on this Mac");
        let network = home.join("Library/Application Support/Google/Chrome/Default/Network");
        std::fs::create_dir_all(&network).unwrap();
        std::fs::write(network.join("Cookies"), b"").unwrap();
        assert_eq!(Source::Chrome.database(&home), Some(network.join("Cookies")));
        assert_eq!(Source::Brave.database(&home), None);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn the_question_names_the_browser_and_the_site() {
        let (title, text, act, keep) = prompt(Source::Chrome, Some("github.com"), false);
        assert_eq!((title.as_str(), act, keep), ("Importa i cookie da Google Chrome", "Importa", "Annulla"));
        assert!(text.contains("solo i cookie di github.com") && text.contains("Portachiavi"), "{text}");
        let (_, text, act, _) = prompt(Source::Brave, Some("  "), true);
        assert!(text.contains("every site") && text.contains("from Brave"), "{text}");
        assert_eq!(act, "Import");
    }
}
