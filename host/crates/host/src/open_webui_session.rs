//! The chat's session made on this Mac, without the password (`earendel-setup session-token`, and the
//! host's own reads of Open WebUI's Workspace for the composer, 1.37.0).
//!
//! Open WebUI (0.11.4, `utils/auth.py` `create_token`/`decode_token`) signs its sessions with
//! HS256 and `WEBUI_SECRET_KEY`, the payload `{"id": <user id>, "exp", "jti", "iat"}`; with no
//! Redis (the chat Earendel runs) every such token is valid until `exp`. The native chat reads that
//! key from Application Support/Earendel/.env and keeps its accounts in `open-webui/webui.db`,
//! both this Mac's own files: the app and setup make the session of the account `.env` names
//! from them. A password changed in the chat no longer locks the app out of its own chat (the
//! sign-in with `.env`'s first-run password is still tried first).

use ring::hmac;
use std::path::Path;

/// Open WebUI's own default (`JWT_EXPIRES_IN`, 4 weeks).
pub const LIFETIME_S: i64 = 28 * 86_400;

pub fn base64url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..=chunk.len() {
            out.push(TABLE[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// An HS256 JWT of `header` and `payload` (their JSON bytes as given).
pub fn sign(header: &[u8], payload: &[u8], secret: &[u8]) -> String {
    let unsigned = format!("{}.{}", base64url(header), base64url(payload));
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    format!("{unsigned}.{}", base64url(hmac::sign(&key, unsigned.as_bytes()).as_ref()))
}

fn dotenv(path: &Path) -> Result<Vec<(String, String)>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once('=').map(|(k, v)| (k.trim().to_string(), v.to_string())))
        .collect())
}

/// The id of the account `email` names in the chat's database, else its first admin.
fn account(chat_db: &Path, email: &str) -> Result<String, String> {
    let db = rusqlite::Connection::open_with_flags(chat_db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| format!("{}: {e}", chat_db.display()))?;
    db.busy_timeout(std::time::Duration::from_secs(10)).map_err(|e| e.to_string())?;
    let by_email = db.query_row("SELECT id FROM user WHERE lower(email) = lower(?1)", [email], |r| r.get::<_, String>(0));
    match by_email {
        Ok(id) => Ok(id),
        Err(rusqlite::Error::QueryReturnedNoRows) => db
            .query_row("SELECT id FROM user WHERE role = 'admin' ORDER BY created_at LIMIT 1", [], |r| r.get::<_, String>(0))
            .map_err(|_| earendel_i18n::tr("la chat non ha ancora un account").to_string()),
        Err(e) => Err(format!("{}: {e}", chat_db.display())),
    }
}

/// The session token of the account `.env` (`env_file`) names in `chat_db`, valid from `now` for
/// [`LIFETIME_S`]; `jti` is its own id.
pub fn mint(env_file: &Path, chat_db: &Path, now: i64, jti: &str) -> Result<String, String> {
    let values = dotenv(env_file)?;
    let get = |k: &str| values.iter().rev().find(|(key, _)| key == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let secret = get("WEBUI_SECRET_KEY");
    if secret.is_empty() {
        return Err(format!("{}: WEBUI_SECRET_KEY missing", env_file.display()));
    }
    let id = account(chat_db, &get("WEBUI_ADMIN_EMAIL"))?;
    let payload = serde_json::json!({"id": id, "exp": now + LIFETIME_S, "jti": jti, "iat": now});
    Ok(sign(br#"{"alg":"HS256","typ":"JWT"}"#, payload.to_string().as_bytes(), secret.as_bytes()))
}

/// [`mint`] now, with a fresh id.
pub fn mint_now(env_file: &Path, chat_db: &Path) -> Result<String, String> {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    mint(env_file, chat_db, now, &crate::resident_model::io::uuid4_hex())
}

