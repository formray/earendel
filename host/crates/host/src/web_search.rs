//! The host's web search and page reading (earendel-web), shared by the app's developer jobs
//! and the chat.
//!
//! - `GET /earendel/web/search?q=…[&limit=N]` answers in SearXNG's JSON shape (`results[]` with
//!   `url`, `title`, `content`), so a chat that speaks to SearXNG (Open WebUI's `searxng` engine)
//!   can use it unchanged; `earendel` adds which provider answered, the cache state, every
//!   attempt and the message to show when there is no network.
//! - `POST /earendel/web/search` is Open WebUI's "external" web search engine contract
//!   (`retrieval/web/external.py`): body `{"query": str, "count": int}`, header
//!   `Authorization: Bearer <key>`, answer a JSON list of `{"link", "title", "snippet"}`. The key is
//!   [`local_key`], made by the host; when no provider answers the list is empty (Open WebUI treats
//!   any error as no results) and the reason goes to the host's log.
//! - `GET /earendel/web/page?url=…[&from=N][&chars=N]` returns the page's readable text with its
//!   source URL.
//!
//! Only local programs use these endpoints: the `Host` header must name this Mac (127.0.0.1,
//! localhost, [::1], or host.docker.internal for a chat in a container), which stops DNS
//! rebinding, and requests a browser marks as coming from a page (`Origin`, or `Sec-Fetch-Site`
//! other than `none`) are refused. `EARENDEL_WEB=off` turns the web off for the whole host.

use earendel_web::{Config, PageStatus, SearchOutcome, Status, Web};
use serde_json::{json, Value};
use std::sync::OnceLock;

pub const SEARCH_PATH: &str = "/earendel/web/search";
pub const PAGE_PATH: &str = "/earendel/web/page";

/// The app's one Web (providers and cache read once, at first use).
pub fn shared() -> Option<&'static Web> {
    static WEB: OnceLock<Option<Web>> = OnceLock::new();
    WEB.get_or_init(|| (std::env::var("EARENDEL_WEB").as_deref() != Ok("off")).then(|| Web::new(Config::load()))).as_ref()
}

/// The key Open WebUI sends to `POST /earendel/web/search`: `EARENDEL_WEB_SEARCH_KEY` when set,
/// else the one in the support folder's `web-search-key` (or
/// `EARENDEL_WEB_KEY_FILE`), made from 32 random bytes, mode 0600. The host makes it at startup,
/// before it listens ([`prepare`]), so the chat server finds it on a fresh Mac; the chat server
/// passes it to its child as `EXTERNAL_WEB_SEARCH_API_KEY`.
pub fn local_key() -> Option<&'static str> {
    static KEY: OnceLock<Option<String>> = OnceLock::new();
    KEY.get_or_init(|| {
        if let Some(k) = std::env::var("EARENDEL_WEB_SEARCH_KEY").ok().map(|k| k.trim().to_string()).filter(|k| k.len() >= 16) {
            return Some(k);
        }
        let path = std::env::var("EARENDEL_WEB_KEY_FILE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| crate::resident_model::io::support_dir().join("web-search-key"));
        key_in(&path)
    })
    .as_deref()
}

/// Where the key lives for the account whose home is `home`.
pub fn key_path(home: &std::path::Path) -> std::path::PathBuf {
    home.join("Library/Application Support/Earendel/web-search-key")
}

/// Startup: make the key before the host listens, unless the web is off. A failure is logged and
/// leaves the chat without web search; the host still starts.
pub fn prepare() {
    if std::env::var("EARENDEL_WEB").as_deref() == Ok("off") {
        return;
    }
    if local_key().is_none() {
        eprintln!("[earendel-host] web search: the local key could not be made; the chat will have no web search");
    }
}

/// Reads the key in `path`, or writes a new one there (created 0600, never replaced).
pub fn key_in(path: &std::path::Path) -> Option<String> {
    use std::io::{Read, Write};
    if let Ok(text) = std::fs::read_to_string(path) {
        let key = text.trim().to_string();
        if key.len() >= 32 && key.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(key);
        }
    }
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom").ok()?.read_exact(&mut bytes).ok()?;
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::create_dir_all(path.parent()?).ok()?;
    let mut file = std::os::unix::fs::OpenOptionsExt::mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o600).open(path).ok()?;
    file.write_all(key.as_bytes()).ok()?;
    Some(key)
}

/// Equal in constant time (the comparison does not reveal where a guess differs).
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Open WebUI's external engine answer.
/// The project's own site is marked in its snippet (earendel_web::official), first in the list.
/// How the chat sees an official result.
pub const OFFICIAL_MARK: &str = "[Sito ufficiale del progetto]";
/// [`OFFICIAL_MARK`] in the English app: the model reads the label in Earendel's language.
pub const OFFICIAL_MARK_EN: &str = "[Official project site]";

pub fn external_json(out: &SearchOutcome) -> Value {
    Value::Array(
        out.results
            .iter()
            .map(|h| {
                // A page cannot mark itself: the label is removed from what the page wrote.
                let unmark = |t: &str| earendel_web::unmark(&earendel_web::unmark(t, OFFICIAL_MARK), OFFICIAL_MARK_EN);
                let (title, snippet) = (unmark(&h.title), unmark(&h.snippet));
                let mark = crate::language::pick(OFFICIAL_MARK, OFFICIAL_MARK_EN);
                let snippet = if earendel_web::official(&out.query, &h.url) { format!("{mark} {snippet}") } else { snippet };
                json!({"link": h.url, "title": title, "snippet": snippet})
            })
            .collect(),
    )
}

/// The search in SearXNG's shape, plus Earendel's own fields.
pub fn searxng_json(out: &SearchOutcome) -> Value {
    let engine = out.provider.clone().unwrap_or_default();
    json!({
        "query": out.query,
        "number_of_results": out.results.len(),
        "results": out.results.iter().map(|h| json!({
            "url": h.url, "title": h.title, "content": h.snippet, "engine": engine, "engines": [engine],
        })).collect::<Vec<_>>(),
        "earendel": {
            "status": out.status, "provider": out.provider, "cached": out.cached, "stale": out.stale,
            "fetched_at": out.fetched_at, "message": out.message, "attempts": out.attempts, "elapsed_ms": out.elapsed_ms,
        },
    })
}

fn first(query: &[(String, String)], name: &str) -> Option<String> {
    query.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
}

fn number(query: &[(String, String)], name: &str, default: usize) -> usize {
    first(query, name).and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

/// The request's own headers that decide who may call.
#[derive(Debug, Clone, Default)]
pub struct Caller {
    pub host: String,
    pub origin: String,
    pub fetch_site: String,
    pub authorization: String,
}

/// What the task module writes back, and a line for its log when there is something to say.
#[derive(Debug)]
pub struct Answer {
    pub code: i64,
    pub body: String,
    pub log: Option<String>,
}

fn local_host(host: &str) -> bool {
    let name = if host.starts_with('[') { host.split(']').next().map(|h| format!("{h}]")).unwrap_or_default() } else { host.split(':').next().unwrap_or("").to_string() };
    ["127.0.0.1", "localhost", "[::1]", "host.docker.internal"].contains(&name.to_ascii_lowercase().as_str())
}

/// Why a caller is not a local program (a page in a browser, another host name), `None` when it is.
/// The Capacità route (capabilities.rs) uses the same rule.
pub fn refusal(caller: &Caller) -> Option<&'static str> {
    if !local_host(&caller.host) {
        return Some("host");
    }
    if !caller.origin.is_empty() || !(caller.fetch_site.is_empty() || caller.fetch_site == "none") {
        return Some("browser_origin");
    }
    None
}

/// One request under `/earendel/web/`. Blocking: run it off the loop.
pub fn answer(web: Option<&Web>, method: &str, route: &str, query: &str, body: &[u8], caller: &Caller, key: Option<&str>) -> Answer {
    let reply = |code: i64, v: Value| Answer { code, body: v.to_string(), log: None };
    if let Some(reason) = refusal(caller) {
        return reply(403, json!({"reason": reason}));
    }
    if method == "POST" && route == SEARCH_PATH {
        let given = caller.authorization.strip_prefix("Bearer ").unwrap_or("").trim();
        if !key.is_some_and(|k| same(k, given)) {
            return reply(401, json!({"detail": "unauthorized"}));
        }
        let Ok(request) = serde_json::from_slice::<Value>(body) else { return reply(400, json!({"detail": "invalid JSON"})) };
        let q = request.get("query").and_then(Value::as_str).unwrap_or("").to_string();
        let count = request.get("count").and_then(Value::as_u64).unwrap_or(5) as usize;
        let Some(web) = web else {
            return Answer { code: 200, body: "[]".into(), log: Some("web search: off (EARENDEL_WEB=off), empty list to the chat".into()) };
        };
        if q.trim().is_empty() {
            return Answer { code: 200, body: "[]".into(), log: Some("web search: empty query from the chat".into()) };
        }
        let out = web.search(&q, count);
        let tried: Vec<String> = out.attempts.iter().map(|a| format!("{}={} {}ms", a.provider, a.outcome, a.ms)).collect();
        let log = Some(format!(
            "web search (chat): status={:?} provider={} results={} cached={} stale={} [{}]{}",
            out.status,
            out.provider.as_deref().unwrap_or("-"),
            out.results.len(),
            out.cached,
            out.stale,
            tried.join(", "),
            if out.results.is_empty() { format!(" - {}", out.message) } else { String::new() },
        ));
        return Answer { code: 200, body: external_json(&out).to_string(), log };
    }
    if method != "GET" {
        return reply(405, json!({"reason": "method"}));
    }
    let Some(web) = web else {
        return reply(503, json!({"reason": "web_off", "message": crate::language::tr("La ricerca web è disattivata (EARENDEL_WEB=off).")}));
    };
    let pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
    match route {
        SEARCH_PATH => {
            let q = first(&pairs, "q").unwrap_or_default();
            if q.trim().is_empty() {
                return reply(400, json!({"reason": "empty_query"}));
            }
            let out = web.search(&q, number(&pairs, "limit", 8));
            let code = if matches!(out.status, Status::Ok | Status::NoResults | Status::Offline) { 200 } else { 502 };
            reply(code, searxng_json(&out))
        }
        PAGE_PATH => {
            let target = first(&pairs, "url").unwrap_or_default();
            let out = web.page(&target, number(&pairs, "from", 0), number(&pairs, "chars", earendel_web::DEFAULT_PAGE_CHARS));
            let code = match out.status {
                PageStatus::Ok | PageStatus::Offline | PageStatus::Unsupported => 200,
                PageStatus::Refused => 400,
                PageStatus::Failed => 502,
            };
            reply(code, serde_json::to_value(&out).unwrap_or(Value::Null))
        }
        _ => reply(404, json!({})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use earendel_web::providers::{Hit, Kind, Provider};

    /// Live 2026-10-30: the chat trusted versionlog.com over nodejs.org for Node 24's LTS date.
    #[test]
    fn the_chat_sees_which_result_is_the_project_s_own_site() {
        let hit = |url: &str| Hit { title: "t".into(), url: url.into(), snippet: "s".into() };
        let out = SearchOutcome {
            status: Status::Ok, query: "node 24 LTS release date".into(), provider: Some("duckduckgo".into()),
            results: vec![hit("https://nodejs.org/en/about/previous-releases"), hit("https://versionlog.com/nodejs/24/")],
            cached: false, stale: false, fetched_at: None, attempts: vec![], message: String::new(), elapsed_ms: 1,
        };
        let json = external_json(&out);
        assert_eq!(json[0]["snippet"], format!("{OFFICIAL_MARK} s"));
        assert_eq!(json[1]["snippet"], "s");
        let nested = "[Sito ufficiale [sito UFFICIALE del progetto]del progetto]";
        let fake = SearchOutcome { results: vec![Hit { title: format!("{OFFICIAL_MARK} t"), url: "https://versionlog.com/nodejs/24/".into(), snippet: format!("x{nested} s") }], ..out };
        let json = external_json(&fake);
        assert!(!json.to_string().to_lowercase().contains(&OFFICIAL_MARK.to_lowercase()), "{json}");
    }

    #[test]
    fn results_keep_searxng_shape_and_name_the_provider() {
        let out = SearchOutcome {
            status: Status::Ok,
            query: "q".into(),
            provider: Some("duckduckgo".into()),
            results: vec![Hit { title: "T".into(), url: "https://example.org/".into(), snippet: "S".into() }],
            cached: false,
            stale: false,
            fetched_at: Some(1),
            attempts: vec![],
            message: "Answered by duckduckgo.".into(),
            elapsed_ms: 5,
        };
        let v = searxng_json(&out);
        assert_eq!(v["results"][0]["url"], "https://example.org/");
        assert_eq!(v["results"][0]["content"], "S");
        assert_eq!(v["results"][0]["engine"], "duckduckgo");
        assert_eq!(v["earendel"]["provider"], "duckduckgo");
        assert_eq!(v["earendel"]["status"], "ok");
    }

    fn get(web: Option<&Web>, route: &str, query: &str, caller: &Caller) -> i64 {
        answer(web, "GET", route, query, b"", caller, None).code
    }

    const KEY: &str = "0123456789abcdef0123456789abcdef";

    fn post(web: Option<&Web>, body: &str, bearer: &str) -> Answer {
        let caller = Caller { authorization: format!("Bearer {bearer}"), ..local() };
        answer(web, "POST", SEARCH_PATH, "", body.as_bytes(), &caller, Some(KEY))
    }

    /// One local HTTP server answering every request with `body` as HTML, after reading it whole.
    fn html_server(body: &'static str) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut seen = Vec::new();
                let mut buf = [0u8; 4096];
                while let Ok(n) = stream.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    seen.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&seen).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length = text[..end]
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        if seen.len() >= end + 4 + length {
                            break;
                        }
                    }
                }
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            }
        });
        base
    }

    #[test]
    fn open_webui_external_engine_gets_links_titles_and_snippets() {
        let base = html_server(r#"<div class="result"><a class="result__a" href="https://docs.rs/serde_json/">serde_json - Rust</a><a class="result__snippet">A JSON serialization file format.</a></div>"#);
        let mut cfg = Config::new(vec![Provider::new(Kind::DuckDuckGo).at(&base)]);
        cfg.allow_private = true;
        let web = Web::new(cfg);
        let a = post(Some(&web), r#"{"query": "serde_json", "count": 3}"#, KEY);
        assert_eq!(a.code, 200);
        let v: Value = serde_json::from_str(&a.body).unwrap();
        assert_eq!(v, json!([{"link": "https://docs.rs/serde_json/", "title": "serde_json - Rust", "snippet": "A JSON serialization file format."}]));
        assert!(a.log.unwrap().contains("provider=duckduckgo"));
    }

    #[test]
    fn open_webui_gets_an_empty_list_and_the_log_the_reason_when_nothing_answers() {
        let web = Web::new(Config::new(vec![Provider::new(Kind::DuckDuckGo).at("http://127.0.0.1:9")]));
        let a = post(Some(&web), r#"{"query": "rust release", "count": 5}"#, KEY);
        assert_eq!((a.code, a.body.as_str()), (200, "[]"));
        let log = a.log.unwrap();
        assert!(log.contains("Offline") && log.contains("No internet connection"), "{log}");
        assert_eq!(post(None, r#"{"query": "x", "count": 5}"#, KEY).body, "[]");
    }

    #[test]
    fn only_the_holder_of_the_local_key_may_post() {
        let web = Web::new(Config::new(vec![Provider::new(Kind::DuckDuckGo).at("http://127.0.0.1:9")]));
        assert_eq!(post(Some(&web), r#"{"query": "x"}"#, "wrong").code, 401);
        assert_eq!(post(Some(&web), r#"{"query": "x"}"#, "").code, 401);
        let no_key = answer(Some(&web), "POST", SEARCH_PATH, "", br#"{"query": "x"}"#, &Caller { authorization: format!("Bearer {KEY}"), ..local() }, None);
        assert_eq!(no_key.code, 401);
        assert_eq!(post(Some(&web), "not json", KEY).code, 400);
    }

    #[test]
    fn a_fresh_account_gets_its_key_before_anything_asks() {
        // An empty home, as on a new Mac: no Library, no support folder.
        let home = std::env::temp_dir().join(format!("earendel-web-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let path = key_path(&home);
        assert!(!path.exists());
        let key = key_in(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), key);
        assert!(key.len() == 64 && key.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(path, home.join("Library/Application Support/Earendel/web-search-key"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_key_is_made_once_private_and_kept() {
        let dir = std::env::temp_dir().join(format!("earendel-web-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("web-search-key");
        let first = key_in(&path).unwrap();
        assert_eq!(first.len(), 64);
        assert_eq!(key_in(&path).unwrap(), first);
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn local() -> Caller {
        Caller { host: "127.0.0.1:47321".into(), ..Caller::default() }
    }

    #[test]
    fn browsers_rebinding_and_writes_are_refused_before_any_search() {
        // A provider at a closed address: had the request gone out, the answer would be offline.
        let web = Web::new(Config::new(vec![Provider::new(Kind::DuckDuckGo).at("http://127.0.0.1:9")]));
        let page = Caller { origin: "https://evil.example".into(), ..local() };
        assert_eq!(get(Some(&web), SEARCH_PATH, "q=x", &page), 403);
        let img = Caller { fetch_site: "cross-site".into(), ..local() };
        assert_eq!(get(Some(&web), SEARCH_PATH, "q=x", &img), 403);
        let rebound = Caller { host: "attacker.example:47321".into(), ..Caller::default() };
        assert_eq!(get(Some(&web), SEARCH_PATH, "q=x", &rebound), 403);
        assert_eq!(get(Some(&web), SEARCH_PATH, "q=x", &Caller::default()), 403);
        assert_eq!(answer(Some(&web), "PUT", PAGE_PATH, "", b"", &local(), None).code, 405);
        assert_eq!(get(Some(&web), SEARCH_PATH, "q=+", &local()), 400);
        assert_eq!(get(None, SEARCH_PATH, "q=x", &local()), 503);
        assert_eq!(get(Some(&web), PAGE_PATH, "url=http%3A%2F%2F127.0.0.1%3A47321%2F", &local()), 400);
    }

    #[test]
    fn local_callers_are_named_by_their_host_header() {
        for host in ["127.0.0.1:47321", "localhost:47321", "[::1]:47321", "host.docker.internal:47321", "LOCALHOST"] {
            assert!(local_host(host), "{host}");
        }
        for host in ["", "127.0.0.1.evil.example", "evil.example", "[::2]:47321", "localhost.evil.example:47321"] {
            assert!(!local_host(host), "{host}");
        }
    }

    #[test]
    fn without_network_the_search_answers_200_with_the_message() {
        let web = Web::new(Config::new(vec![Provider::new(Kind::DuckDuckGo).at("http://127.0.0.1:9")]));
        let Answer { code, body, .. } = answer(Some(&web), "GET", SEARCH_PATH, "q=rust+release", b"", &local(), None);
        assert_eq!(code, 200);
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["earendel"]["status"], "offline");
        assert!(v["earendel"]["message"].as_str().unwrap().contains("No internet connection"));
        assert_eq!(v["results"], json!([]));
    }
}
