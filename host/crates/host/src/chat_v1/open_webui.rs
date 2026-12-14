//! Open WebUI's Workspace for the composer (contract 1.37.0): its own REST API on loopback, asked
//! with the session of the account `.env` names, made here as `earendel-setup session-token` makes
//! it (`open_webui_session::mint_now`). GETs, and the Earendel bridge's action (`bridge`): the host
//! reads, Open WebUI stays the source and runs its own code.

use crate::resident_model::io::{urlopen, HttpRequest, Overrides};
use earendel_chat::service::{bridge_answer, BridgeCall, BridgeError, OpenWebUi};
use serde_json::Value;
use std::path::PathBuf;

/// How long one read may take: Open WebUI answers its lists from SQLite in milliseconds.
const TIMEOUT_S: f64 = 5.0;
/// A page read by Open WebUI (`process/url`): its loader waits for the site.
const POST_TIMEOUT_S: f64 = 60.0;
/// The most one answer may hold.
const READ_LIMIT: usize = 16 << 20;
/// The action setup pins (`earendel_setup::pin_chat_models::BRIDGE_ID`; that crate depends on this one).
const BRIDGE_ID: &str = "earendel_bridge";

/// This host's Open WebUI: where it listens and the files its session is made from.
#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    pub port: u16,
    pub env_file: PathBuf,
    pub chat_db: PathBuf,
}

impl Workspace {
    /// The Open WebUI this host runs (`EARENDEL_OPENWEBUI_DIR`), None when it runs none. Under test
    /// isolation never the person's own (their support folder).
    pub fn from_env() -> Option<Workspace> {
        std::env::var_os("EARENDEL_OPENWEBUI_DIR").filter(|v| !v.is_empty())?;
        let (data, env_file) = crate::chat_server::files_from_env();
        if crate::resident_model::io::test_isolation() && crate::resident_model::io::in_real_support(&env_file) {
            return None;
        }
        let (_, port) = crate::task_loop::http::upstream().ok()?;
        Some(Workspace { port, env_file, chat_db: data.join("webui.db") })
    }
}

impl OpenWebUi for Workspace {
    fn get(&self, path: &str) -> Result<Value, String> {
        let token = crate::open_webui_session::mint_now(&self.env_file, &self.chat_db)?;
        let request = HttpRequest {
            url: format!("http://127.0.0.1:{}{path}", self.port),
            method: Some("GET".into()),
            data: None,
            headers: vec![("Authorization".into(), format!("Bearer {token}")), ("Accept".into(), "application/json".into())],
            timeout: Some(TIMEOUT_S),
            as_request: false,
            read_limit: Some(READ_LIMIT),
        };
        let raw = urlopen(&Overrides::none(), &request).map_err(|e| e.message.clone())?;
        serde_json::from_slice(&raw).map_err(|e| format!("not JSON: {e}"))
    }

    /// POST `body` to `path` as the person, as [`OpenWebUi::get`] asks; a page read by Open WebUI's
    /// loader waits for the site, so a longer wait than a read.
    fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        let token = crate::open_webui_session::mint_now(&self.env_file, &self.chat_db)?;
        let request = HttpRequest {
            url: format!("http://127.0.0.1:{}{path}", self.port),
            method: Some("POST".into()),
            data: Some(serde_json::to_vec(body).unwrap_or_default()),
            headers: vec![
                ("Authorization".into(), format!("Bearer {token}")),
                ("Content-Type".into(), "application/json".into()),
                ("Accept".into(), "application/json".into()),
            ],
            timeout: Some(POST_TIMEOUT_S),
            as_request: false,
            read_limit: Some(READ_LIMIT),
        };
        let raw = urlopen(&Overrides::none(), &request).map_err(|e| e.message.clone())?;
        serde_json::from_slice(&raw).map_err(|e| format!("not JSON: {e}"))
    }

    /// Read from Open WebUI's own database (read only, as the session is made): how many rows, the
    /// latest `updated_at`, how many are on, and the length of their texts, so an edit within the
    /// same second still moves it. Only the tables named here.
    fn stamp(&self, table: &str) -> Option<String> {
        let sql = match table {
            "skill" => "SELECT count(*) || ':' || coalesce(max(updated_at), 0) || ':' || coalesce(sum(is_active), 0) || ':' || \
                        coalesce(sum(length(name) + length(coalesce(description, '')) + length(content)), 0) FROM skill",
            _ => return None,
        };
        let db = rusqlite::Connection::open_with_flags(&self.chat_db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        db.busy_timeout(std::time::Duration::from_millis(500)).ok()?;
        db.query_row(sql, [], |r| r.get::<_, String>(0)).ok()
    }

    /// A saved setting from Open WebUI's `config` table (key, JSON value), read only as [`stamp`].
    fn setting(&self, key: &str) -> Option<serde_json::Value> {
        let db = rusqlite::Connection::open_with_flags(&self.chat_db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        db.busy_timeout(std::time::Duration::from_millis(500)).ok()?;
        let raw: String = db.query_row("SELECT CAST(value AS TEXT) FROM config WHERE key = ?1", [key], |r| r.get(0)).ok()?;
        serde_json::from_str(&raw).ok()
    }

    /// A model's row from Open WebUI's `model` table, read only as [`stamp`]: it answers while Open
    /// WebUI is down or starting, as the turn needs it. `params` and `meta` as the JSON they hold.
    fn model_row(&self, id: &str) -> Result<Option<Value>, String> {
        let db = rusqlite::Connection::open_with_flags(&self.chat_db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())?;
        db.busy_timeout(std::time::Duration::from_millis(500)).map_err(|e| e.to_string())?;
        let row = db.query_row(
            "SELECT id, base_model_id, name, CAST(params AS TEXT), CAST(meta AS TEXT), is_active FROM model WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<bool>>(5)?,
                ))
            },
        );
        let (id, base, name, params, meta, active) = match row {
            Ok(row) => row,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let json = |text: Option<String>| text.and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or(Value::Null);
        Ok(Some(serde_json::json!({
            "id": id, "base_model_id": base, "name": name, "params": json(params), "meta": json(meta), "is_active": active.unwrap_or(true)
        })))
    }

    /// `POST /api/chat/actions/earendel_bridge` with the call's body, as the signed-in admin. Open
    /// WebUI says a missing action with a 400 «Action not found»; any other refusal is the call's.
    fn bridge(&self, call: &BridgeCall) -> Result<Value, BridgeError> {
        let token = crate::open_webui_session::mint_now(&self.env_file, &self.chat_db).map_err(BridgeError::Unreachable)?;
        let request = HttpRequest {
            url: format!("http://127.0.0.1:{}/api/chat/actions/{BRIDGE_ID}", self.port),
            method: Some("POST".into()),
            data: Some(serde_json::to_vec(&call.body()).unwrap_or_default()),
            headers: vec![
                ("Authorization".into(), format!("Bearer {token}")),
                ("Content-Type".into(), "application/json".into()),
                ("Accept".into(), "application/json".into()),
            ],
            timeout: Some(call.timeout.as_secs_f64()),
            as_request: false,
            read_limit: Some(READ_LIMIT),
        };
        match urlopen(&Overrides::none(), &request) {
            Ok(raw) => bridge_answer(serde_json::from_slice(&raw).map_err(|e| BridgeError::Missing(format!("the bridge answered no JSON: {e}")))?),
            Err(e) => match &e.http {
                Some((_, code, _, body)) => {
                    let said: Value = serde_json::from_slice(body).unwrap_or_default();
                    let detail = said["detail"].as_str().unwrap_or(&e.message).to_string();
                    if *code == 400 && detail.starts_with("Action not found") {
                        Err(BridgeError::Missing(detail))
                    } else if *code == 401 || *code == 403 {
                        Err(BridgeError::Unreachable(detail))
                    } else {
                        Err(BridgeError::Failed(detail))
                    }
                }
                None => Err(BridgeError::Unreachable(e.message.clone())),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-owui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn chat_files(dir: &std::path::Path) -> (PathBuf, PathBuf) {
        std::fs::write(dir.join(".env"), "WEBUI_SECRET_KEY=s3cret\nWEBUI_ADMIN_EMAIL=giulia@earendel.local\n").unwrap();
        let db = dir.join("webui.db");
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute_batch("CREATE TABLE user (id TEXT PRIMARY KEY, email TEXT, role TEXT, created_at INTEGER);
                         INSERT INTO user VALUES ('u-admin', 'giulia@earendel.local', 'admin', 1);").unwrap();
        (dir.join(".env"), db)
    }

    /// One answer on a loopback port; the request it read comes back through the join handle.
    fn serve_once(status: &'static str, body: &'static str) -> (u16, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                seen.extend_from_slice(&buf[..n]);
            }
            let answer = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&seen).into_owned()
        });
        (port, handle)
    }

    fn decode(segment: &str) -> Vec<u8> {
        const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let (mut bits, mut count, mut out) = (0u32, 0, Vec::new());
        for c in segment.bytes() {
            bits = (bits << 6) | TABLE.iter().position(|x| *x == c).unwrap() as u32;
            count += 6;
            if count >= 8 {
                count -= 8;
                out.push((bits >> count) as u8);
                bits &= (1 << count) - 1;
            }
        }
        out
    }

    #[test]
    fn reads_with_the_session_of_the_account_env_names() {
        let dir = temp("read");
        let (env_file, chat_db) = chat_files(&dir);
        let (port, server) = serve_once("200 OK", r#"[{"command":"riassumi"}]"#);
        let webui = Workspace { port, env_file, chat_db };
        assert_eq!(webui.get("/api/v1/prompts/").unwrap(), serde_json::json!([{"command": "riassumi"}]));
        let request = server.join().unwrap();
        assert!(request.starts_with("GET /api/v1/prompts/ HTTP/1.1\r\n"), "{request}");
        let token = request.lines().find_map(|l| l.strip_prefix("Authorization: Bearer ")).expect("a Bearer session").trim();
        let (unsigned, _) = token.rsplit_once('.').unwrap();
        let payload: Value = serde_json::from_slice(&decode(unsigned.split('.').nth(1).unwrap())).unwrap();
        assert_eq!(payload["id"], "u-admin");
        let header = decode(unsigned.split('.').next().unwrap());
        assert_eq!(token, crate::open_webui_session::sign(&header, &decode(unsigned.split('.').nth(1).unwrap()), b"s3cret"), "signed with .env's key");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn bridge_call() -> BridgeCall {
        BridgeCall {
            model: "reviewer".into(),
            conversation: "c-1".into(),
            message: "m-1".into(),
            op: "version".into(),
            fields: serde_json::Map::new(),
            timeout: std::time::Duration::from_secs(2),
        }
    }

    #[test]
    fn the_bridge_is_posted_to_open_webuis_action_route_with_the_session() {
        let dir = temp("bridge");
        let (env_file, chat_db) = chat_files(&dir);
        let answer = format!(r#"{{"ok":true,"version":{}}}"#, earendel_chat::service::BRIDGE_VERSION);
        let (port, server) = serve_once("200 OK", Box::leak(answer.into_boxed_str()));
        let webui = Workspace { port, env_file: env_file.clone(), chat_db: chat_db.clone() };
        assert_eq!(webui.bridge(&bridge_call()), Ok(serde_json::json!({})));
        let request = server.join().unwrap();
        assert_eq!(BRIDGE_ID, earendel_setup::pin_chat_models::BRIDGE_ID);
        assert!(request.starts_with("POST /api/chat/actions/earendel_bridge HTTP/1.1\r\n"), "{request}");
        assert!(request.lines().any(|l| l.starts_with("Authorization: Bearer ")), "{request}");

        // Open WebUI without the bridge, or refusing the call's model: told apart.
        let (port, server) = serve_once("400 Bad Request", r#"{"detail":"Action not found: earendel_bridge"}"#);
        let missing = Workspace { port, env_file: env_file.clone(), chat_db: chat_db.clone() }.bridge(&bridge_call());
        assert_eq!(missing, Err(BridgeError::Missing("Action not found: earendel_bridge".into())));
        server.join().unwrap();
        let (port, server) = serve_once("400 Bad Request", r#"{"detail":"Model not found"}"#);
        let refused = Workspace { port, env_file: env_file.clone(), chat_db: chat_db.clone() }.bridge(&bridge_call());
        assert_eq!(refused, Err(BridgeError::Failed("Model not found".into())));
        server.join().unwrap();

        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert!(matches!(Workspace { port: closed, env_file, chat_db }.bridge(&bridge_call()), Err(BridgeError::Unreachable(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refusal_a_closed_port_and_missing_files_are_reasons_not_answers() {
        let dir = temp("refused");
        let (env_file, chat_db) = chat_files(&dir);
        let (port, server) = serve_once("401 Unauthorized", r#"{"detail":"Not authenticated"}"#);
        let webui = Workspace { port, env_file: env_file.clone(), chat_db: chat_db.clone() };
        assert!(webui.get("/api/v1/prompts/").is_err());
        server.join().unwrap();

        // A missing skill or prompt: the refusal names its code, as `view_skill` reads it.
        let (port, server) = serve_once("404 Not Found", r#"{"detail":"We could not find what you are looking for."}"#);
        let gone = Workspace { port, env_file: env_file.clone(), chat_db: chat_db.clone() }.get("/api/v1/skills/id/gone").unwrap_err();
        assert!(gone.starts_with("HTTP Error 404"), "{gone}");
        server.join().unwrap();

        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let started = std::time::Instant::now();
        assert!(Workspace { port: closed, env_file: env_file.clone(), chat_db: chat_db.clone() }.get("/api/v1/prompts/").is_err());
        assert!(started.elapsed() < std::time::Duration::from_secs(3), "a chat that is not listening is said at once");

        let (port, _) = serve_once("200 OK", "[]");
        let missing = Workspace { port, env_file: dir.join("none.env"), chat_db };
        assert!(missing.get("/api/v1/prompts/").unwrap_err().contains("none.env"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_skills_mark_moves_with_every_change_open_webui_keeps() {
        let dir = temp("stamp");
        let (env_file, chat_db) = chat_files(&dir);
        let webui = Workspace { port: 1, env_file, chat_db: chat_db.clone() };
        assert_eq!(webui.stamp("skill"), None, "no skill table yet: cannot tell");
        let c = rusqlite::Connection::open(&chat_db).unwrap();
        c.execute_batch("CREATE TABLE skill (id VARCHAR NOT NULL PRIMARY KEY, user_id VARCHAR NOT NULL, name TEXT NOT NULL, description TEXT,
                         content TEXT NOT NULL, meta JSON, is_active BOOLEAN NOT NULL, updated_at BIGINT NOT NULL, created_at BIGINT NOT NULL);").unwrap();
        let mut seen = vec![webui.stamp("skill").expect("a mark")];
        for change in [
            "INSERT INTO skill VALUES ('brevity', 'u', 'Brevity', 'Short', 'One line.', NULL, 1, 10, 10)",
            // Edited within the same second: the text's length still moves the mark.
            "UPDATE skill SET content = 'One short line.' WHERE id = 'brevity'",
            "UPDATE skill SET updated_at = 11, content = 'One short line!' WHERE id = 'brevity'",
            "UPDATE skill SET is_active = 0 WHERE id = 'brevity'",
            "INSERT INTO skill VALUES ('review', 'u', 'Review', NULL, 'Check.', NULL, 1, 5, 5)",
            // (Deleting `review` again would give back the table, and the mark, of before.)
            "DELETE FROM skill WHERE id = 'brevity'",
        ] {
            c.execute_batch(change).unwrap();
            let mark = webui.stamp("skill").unwrap();
            assert!(!seen.contains(&mark), "{change}: {mark}");
            seen.push(mark);
        }
        assert_eq!(webui.stamp("skill"), seen.last().cloned(), "nothing changed, the same mark");
        assert_eq!(webui.stamp("user; DROP TABLE skill"), None, "only the tables it knows");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_setting_is_read_as_open_webui_keeps_it() {
        let dir = temp("setting");
        let (env_file, chat_db) = chat_files(&dir);
        let webui = Workspace { port: 1, env_file, chat_db: chat_db.clone() };
        assert_eq!(webui.setting("web.search.result_count"), None, "no config table yet");
        let c = rusqlite::Connection::open(&chat_db).unwrap();
        c.execute_batch("CREATE TABLE config (key VARCHAR PRIMARY KEY, value JSON, updated_at BIGINT);").unwrap();
        assert_eq!(webui.setting("web.search.result_count"), None, "never saved");
        // Open WebUI keeps a number as an integer, a text as JSON text, an empty value as null.
        c.execute_batch("INSERT INTO config VALUES ('web.search.result_count', 3, 1), ('web.search.engine', '\"external\"', 1), ('web.loader.timeout', 'null', 1);").unwrap();
        assert_eq!(webui.setting("web.search.result_count"), Some(serde_json::json!(3)));
        assert_eq!(webui.setting("web.search.engine"), Some(serde_json::json!("external")));
        assert_eq!(webui.setting("web.loader.timeout"), Some(serde_json::Value::Null));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A model's row comes from Open WebUI's own `model` table (its schema in b17), with no server
    /// running (port 1 refuses): the turn reads it while Open WebUI is down.
    #[test]
    fn a_models_row_is_read_from_open_webuis_database() {
        let dir = temp("model-row");
        let (env_file, chat_db) = chat_files(&dir);
        let webui = Workspace { port: 1, env_file, chat_db: chat_db.clone() };
        assert!(webui.model_row("reviewer").is_err(), "no model table: cannot tell");
        let c = rusqlite::Connection::open(&chat_db).unwrap();
        c.execute_batch(
            "CREATE TABLE model (id TEXT NOT NULL, user_id TEXT, base_model_id TEXT, name TEXT, params TEXT, meta TEXT, \
             updated_at BIGINT, created_at BIGINT, is_active BOOLEAN DEFAULT 1 NOT NULL, PRIMARY KEY (id));
             INSERT INTO model VALUES ('reviewer', 'u-admin', 'qwen3.5:9b', 'Reviewer', \
               '{\"system\": \"You review code.\", \"temperature\": 0.3}', '{\"description\": \"Reviews code\"}', 1, 1, 1);
             INSERT INTO model VALUES ('asleep', 'u-admin', 'qwen3.5:9b', 'Asleep', '{}', '{}', 1, 1, 0);
             INSERT INTO model VALUES ('qwen3.5:9b', 'u-admin', NULL, 'Arc', '{\"num_ctx\": 32768}', '{}', 1, 1, 1);",
        )
        .unwrap();
        assert_eq!(
            webui.model_row("reviewer").unwrap(),
            Some(serde_json::json!({"id": "reviewer", "base_model_id": "qwen3.5:9b", "name": "Reviewer",
                "params": {"system": "You review code.", "temperature": 0.3}, "meta": {"description": "Reviews code"}, "is_active": true}))
        );
        assert_eq!(webui.model_row("asleep").unwrap().unwrap()["is_active"], false);
        assert_eq!(webui.model_row("qwen3.5:9b").unwrap().unwrap()["base_model_id"], serde_json::Value::Null);
        assert_eq!(webui.model_row("nobody").unwrap(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
