//! `earendel-setup session-token`; the session itself is made in [`earendel_host::open_webui_session`].

pub use earendel_host::open_webui_session::{base64url, mint, mint_now, sign, LIFETIME_S};

/// `earendel-setup session-token`: the token on stdout, from `$EARENDEL_ROOT` (else Application
/// Support/Earendel) `.env` and `open-webui/webui.db`; exit 1 with the reason when it cannot.
pub fn cli() -> i32 {
    let root = std::env::var_os("EARENDEL_ROOT")
        .filter(|r| !r.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/Earendel"));
    match mint_now(&root.join(".env"), &root.join("open-webui/webui.db")) {
        Ok(token) => {
            println!("{token}");
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// The HS256 example every JWT library checks against (jwt.io).
    #[test]
    fn signs_the_reference_token() {
        let token = sign(br#"{"alg":"HS256","typ":"JWT"}"#, br#"{"sub":"1234567890","name":"John Doe","iat":1516239022}"#, b"your-256-bit-secret");
        assert_eq!(token, "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4gRG9lIiwiaWF0IjoxNTE2MjM5MDIyfQ.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c");
        assert_eq!(base64url(b"a"), "YQ");
        assert_eq!(base64url(b"ab"), "YWI");
        assert_eq!(base64url(b"\xfb\xff"), "-_8");
    }

    fn chat(temp: &Path, env: &str, users: &[(&str, &str, &str, i64)]) -> (std::path::PathBuf, std::path::PathBuf) {
        std::fs::create_dir_all(temp.join("open-webui")).unwrap();
        std::fs::write(temp.join(".env"), env).unwrap();
        let db_path = temp.join("open-webui/webui.db");
        let db = rusqlite::Connection::open(&db_path).unwrap();
        db.execute_batch("CREATE TABLE user (id TEXT PRIMARY KEY, email TEXT, role TEXT, name TEXT, created_at INTEGER);").unwrap();
        for (id, email, role, at) in users {
            db.execute("INSERT INTO user VALUES (?1, ?2, ?3, 'x', ?4)", rusqlite::params![id, email, role, at]).unwrap();
        }
        (temp.join(".env"), db_path)
    }

    fn payload(token: &str) -> serde_json::Value {
        let middle = token.split('.').nth(1).unwrap();
        let mut bits = 0u32;
        let mut count = 0;
        let mut bytes = Vec::new();
        for c in middle.bytes() {
            let v = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_".iter().position(|x| *x == c).unwrap() as u32;
            bits = (bits << 6) | v;
            count += 6;
            if count >= 8 {
                count -= 8;
                bytes.push((bits >> count) as u8);
                bits &= (1 << count) - 1;
            }
        }
        serde_json::from_slice(&bytes).unwrap()
    }

    /// The session of the account .env names, signed with .env's key, as Open WebUI's own sign-in
    /// would make it; another key's signature differs.
    #[test]
    fn mints_the_session_of_the_account_env_names() {
        let temp = crate::testing::TempDir::new("session");
        let (env, db) = chat(temp.path(), "WEBUI_SECRET_KEY=k3y=x\nWEBUI_ADMIN_EMAIL=Alias@earendel.local\nWEBUI_ADMIN_PASSWORD=changed-in-the-chat\n",
                             &[("u-admin", "first@earendel.local", "admin", 1), ("u-alias", "alias@earendel.local", "admin", 2)]);
        let token = mint(&env, &db, 1_700_000_000, "j1").unwrap();
        assert_eq!(payload(&token), serde_json::json!({"id": "u-alias", "exp": 1_700_000_000 + LIFETIME_S, "jti": "j1", "iat": 1_700_000_000}));
        let unsigned = token.rsplit_once('.').unwrap().0;
        let expected = sign(br#"{"alg":"HS256","typ":"JWT"}"#, payload(&token).to_string().as_bytes(), b"k3y=x");
        assert_eq!(token, expected);
        assert!(token.starts_with(unsigned));
        assert_ne!(token, sign(br#"{"alg":"HS256","typ":"JWT"}"#, payload(&token).to_string().as_bytes(), b"other"));
    }

    #[test]
    fn an_email_the_chat_does_not_know_takes_its_first_admin_and_no_account_is_said() {
        let temp = crate::testing::TempDir::new("session-admin");
        let (env, db) = chat(temp.path(), "WEBUI_SECRET_KEY=k\nWEBUI_ADMIN_EMAIL=renamed@earendel.local\n",
                             &[("u-user", "a@x", "user", 0), ("u-old", "b@x", "admin", 1), ("u-new", "c@x", "admin", 5)]);
        assert_eq!(payload(&mint(&env, &db, 10, "j").unwrap())["id"], "u-old");
        let empty = crate::testing::TempDir::new("session-empty");
        let (env, db) = chat(empty.path(), "WEBUI_SECRET_KEY=k\nWEBUI_ADMIN_EMAIL=a@x\n", &[]);
        assert_eq!(mint(&env, &db, 10, "j").unwrap_err(), "la chat non ha ancora un account");
        let no_key = crate::testing::TempDir::new("session-no-key");
        let (env, db) = chat(no_key.path(), "WEBUI_ADMIN_EMAIL=a@x\n", &[]);
        assert!(mint(&env, &db, 10, "j").unwrap_err().contains("WEBUI_SECRET_KEY missing"));
    }
}
