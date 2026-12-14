//! The web for Arc in Earendel's own chat (contract §7): `search_web` and `fetch_url`, offered when
//! the person's send turned web search on (`tools.web_search`, else the settings' default). Their
//! descriptions are the job's (`developer_tools::web_tools`) and the work is earendel-web's, as for a
//! project job; only the names are the contract's.

use earendel_chat::TurnInput;
use serde_json::{json, Value};

pub const SEARCH: &str = "search_web";
pub const FETCH: &str = "fetch_url";
/// Results per search without Open WebUI, as a job gets.
pub const RESULTS: usize = 6;
/// Open WebUI's setting that today's `search_web` takes its default and its most from.
pub const RESULT_COUNT: &str = "web.search.result_count";
/// The most of a page one fetch_url call gives, as today's (b17 `web.fetch.max_content_length`,
/// 40,000 characters): a page up to that comes back whole on the first call; past it, in parts
/// (`from`/`next_from`) where today's was cut.
pub const PAGE_CHARS: usize = 40_000;

/// The results a search gives at most, from Open WebUI's saved [`RESULT_COUNT`] as today's
/// `search_web` reads it (b17 tools/builtin.py 315-317): never saved, Open WebUI's default (3); saved
/// empty, 5; never fewer than one.
pub fn limit(saved: Option<Value>) -> usize {
    match saved {
        None => 3,
        Some(Value::Null) => 5,
        Some(v) => v.as_i64().unwrap_or(5).max(1) as usize,
    }
}

/// Web search is on for this turn.
pub fn on(input: &TurnInput) -> bool {
    input.options.web_search.unwrap_or(input.settings.web_search_default)
}

pub fn is_tool(name: &str) -> bool {
    name == SEARCH || name == FETCH
}

/// The two tools, with the job's descriptions under the contract's names; `search_web` also takes
/// today's `count`, with `max` its default and its most.
pub fn tools(max: usize) -> Vec<Value> {
    earendel_job::developer_tools::web_tools()
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            let mut t = t.clone();
            let name = match t["function"]["name"].as_str() {
                Some("web_search") => SEARCH,
                _ => FETCH,
            };
            t["function"]["name"] = json!(name);
            if name == SEARCH {
                t["function"]["parameters"]["properties"]["count"] =
                    json!({"type": "integer", "description": format!("Number of results to return (default and at most: {max})")});
            }
            t
        })
        .collect()
}

/// One call: (ok, the result the model reads), in the job's shape; a search gives `count` results,
/// kept between 1 and `max` (`max` when not asked for, as today).
pub fn call(web: Option<&earendel_web::Web>, name: &str, args: &Value, max: usize) -> (bool, String) {
    let Some(web) = web else {
        let off = json!({"ok": false, "reason": "web_off", "detail": "The web is off on this Mac."});
        return (false, off.to_string());
    };
    let arg = |k: &str| match &args[k] {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let result = if name == SEARCH {
        let query = arg("query");
        if query.is_empty() {
            return (false, json!({"ok": false, "reason": "invalid", "detail": "query is required"}).to_string());
        }
        let max = max.max(1);
        let count = arg("count").parse::<i64>().map(|c| c.clamp(1, max as i64) as usize).unwrap_or(max);
        let out = web.search(&query, count);
        let ok = matches!(out.status, earendel_web::Status::Ok | earendel_web::Status::NoResults);
        let mut r = json!({"ok": ok, "status": out.status, "provider": out.provider});
        if ok {
            r["results"] = json!(out.results);
            if out.cached {
                r["cached"] = json!(out.fetched_at.map(earendel_web::utc));
            }
        }
        if !ok || out.stale || out.status == earendel_web::Status::NoResults {
            r[if ok { "note" } else { "detail" }] = json!(out.message);
        }
        if !ok {
            r["reason"] = json!(if out.status == earendel_web::Status::Offline { "offline" } else { "search_failed" });
        }
        r
    } else {
        let url = arg("url");
        if url.is_empty() {
            return (false, json!({"ok": false, "reason": "invalid", "detail": "url is required"}).to_string());
        }
        let from = arg("from").parse::<usize>().unwrap_or(0);
        let page = web.page(&url, from, PAGE_CHARS);
        if page.status == earendel_web::PageStatus::Ok {
            let mut r = json!({"ok": true, "source": page.final_url, "title": page.title, "text": page.text});
            if page.truncated || page.from > 0 {
                r["part"] = json!({"from": page.from, "next_from": page.next_from, "total_chars": page.total_chars});
            }
            if page.stale {
                r["note"] = json!(page.message);
            }
            r
        } else {
            json!({"ok": false, "reason": page.status, "detail": page.message})
        }
    };
    (result["ok"] == true, result.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// A SearXNG and a page on loopback: `/search` answers JSON, anything else a small page.
    fn fake_site() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let (kind, body) = if first.contains("/search") && first.contains("many") {
                    let rows: Vec<Value> = (1..=8).map(|i| json!({"url": format!("https://docs.example.org/page{i}"), "title": format!("Page {i}"), "content": "x"})).collect();
                    ("application/json", json!({"results": rows}).to_string())
                } else if first.contains("/search") {
                    ("application/json", json!({"results": [{"url": "https://docs.example.org/rust", "title": "Rust docs", "content": "The Rust book"}]}).to_string())
                } else if first.contains("/example") {
                    ("text/html", std::fs::read_to_string(oracle().join("files/example.com.html")).unwrap())
                } else if first.contains("/thirty") {
                    ("text/html; charset=utf-8", format!("<html><head><title>Thirty</title></head><body><p>{}</p></body></html>", "word ".repeat(6_000).trim_end()))
                } else if first.contains("/fifty") {
                    ("text/html; charset=utf-8", format!("<html><head><title>Fifty</title></head><body><p>{}</p></body></html>", "word ".repeat(10_000).trim_end()))
                } else if first.contains("/long") {
                    ("text/html; charset=utf-8", format!("<html><head><title>Long</title></head><body><p>{}</p></body></html>", "word ".repeat(1580).trim_end()))
                } else {
                    ("text/html; charset=utf-8", "<html><head><title>Release notes</title></head><body><p>Version 2.4 adds streaming.</p></body></html>".to_string())
                };
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            }
        });
        base
    }

    fn oracle() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17")
    }

    fn web(base: &str) -> earendel_web::Web {
        let mut cfg = earendel_web::Config::new(vec![earendel_web::providers::Provider::searxng(base)]);
        cfg.allow_private = true;
        cfg.cache_path = None;
        earendel_web::Web::new(cfg)
    }

    #[test]
    fn the_tools_carry_the_jobs_descriptions_under_the_contracts_names() {
        let tools = tools(3);
        let names: Vec<&str> = tools.iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
        assert_eq!(names, vec![SEARCH, FETCH]);
        let job = earendel_job::developer_tools::web_tools();
        assert_eq!(tools[0]["function"]["description"], job[0]["function"]["description"]);
        assert_eq!(tools[1]["function"]["parameters"], job[1]["function"]["parameters"]);
        // `count` as today's search_web has it (b17 tools/builtin.py 294), its default said.
        assert_eq!(tools[0]["function"]["parameters"]["properties"]["count"], json!({"type": "integer", "description": "Number of results to return (default and at most: 3)"}));
        assert_eq!(tools[0]["function"]["parameters"]["required"], json!(["query"]));
    }

    /// Today's meaning (b17 tools/builtin.py 315-322): Open WebUI's result count is the default and
    /// the most; a count asked for is kept between 1 and it.
    #[test]
    fn a_search_returns_the_count_asked_for_within_todays_limit() {
        let web = web(&fake_site());
        let urls = |args: Value, max: usize| -> usize {
            let (ok, out) = call(Some(&web), SEARCH, &args, max);
            assert!(ok, "{out}");
            serde_json::from_str::<Value>(&out).unwrap()["results"].as_array().unwrap().len()
        };
        assert_eq!(urls(json!({"query": "many pages"}), 3), 3, "the default is the limit");
        assert_eq!(urls(json!({"query": "many pages", "count": 2}), 3), 2);
        assert_eq!(urls(json!({"query": "many pages", "count": 10}), 3), 3, "never above the limit");
        assert_eq!(urls(json!({"query": "many pages", "count": 0}), 3), 1, "at least one");
        assert_eq!(urls(json!({"query": "many pages", "count": "2"}), 5), 2, "a number written as text");
        assert_eq!(urls(json!({"query": "many pages", "count": "a few"}), 5), 5, "not a number: the default");
    }

    #[test]
    fn the_limit_is_open_webuis_result_count() {
        assert_eq!(limit(Some(json!(3))), 3);
        assert_eq!(limit(Some(json!(8))), 8);
        assert_eq!(limit(Some(json!(0))), 1, "never no results");
        assert_eq!(limit(Some(Value::Null)), 5, "saved empty: search_web's own default");
        assert_eq!(limit(None), 3, "never saved: Open WebUI's default (config.py WEB_SEARCH_RESULT_COUNT)");
    }

    /// A page under the size of one part comes back whole on the first call, as today's fetch_url
    /// gives it (oracle-b17 engine-9: example.com read by b17, its HTML kept in files/).
    #[test]
    fn a_short_page_comes_back_whole_on_the_first_call_as_today() {
        let line = std::fs::read_to_string(oracle().join("engine-9.jsonl")).unwrap().lines().nth(1).unwrap().to_string();
        let body: Value = serde_json::from_str::<Value>(&line).unwrap()["body"].clone();
        let today = body["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap()["content"].as_str().unwrap().to_string();
        let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let base = fake_site();
        let web = web(&base);
        let (ok, out) = call(Some(&web), FETCH, &json!({"url": format!("{base}/example")}), 3);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(ok, "{out}");
        assert!(v.get("part").is_none(), "whole on the first call: {out}");
        // Today's text is the title run into the body (BeautifulSoup's get_text); here the title has its field.
        assert_eq!(v["title"], "Example Domain");
        assert_eq!(format!("{}{}", v["title"].as_str().unwrap(), words(v["text"].as_str().unwrap())), words(&today));

        let (ok, out) = call(Some(&web), FETCH, &json!({"url": format!("{base}/long")}), 3);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(ok && v.get("part").is_none(), "a page just under one part: {out}");
        assert_eq!(words(v["text"].as_str().unwrap()), "word ".repeat(1580).trim_end());

        // A page of about 30,000 characters: whole on the first call, as today's 40,000 give it.
        let (ok, out) = call(Some(&web), FETCH, &json!({"url": format!("{base}/thirty")}), 3);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(ok && v.get("part").is_none(), "{}", &out[..300.min(out.len())]);
        assert_eq!(words(v["text"].as_str().unwrap()), "word ".repeat(6_000).trim_end());
        // Past 40,000 (today's cut): the first 40,000 and where the rest starts.
        let (ok, out) = call(Some(&web), FETCH, &json!({"url": format!("{base}/fifty")}), 3);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(ok, "{}", &out[..300.min(out.len())]);
        let next = v["part"]["next_from"].as_u64().expect("in parts past 40,000");
        assert!(next > 30_000 && next <= 40_000, "{}", v["part"]);
        let (_, out) = call(Some(&web), FETCH, &json!({"url": format!("{base}/fifty"), "from": next}), 3);
        let rest: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(rest["part"]["next_from"], Value::Null, "the rest in one more call: {}", rest["part"]);
    }

    #[test]
    fn a_search_returns_its_results_and_a_page_its_text() {
        let base = fake_site();
        let web = web(&base);
        let (ok, out) = call(Some(&web), SEARCH, &json!({"query": "rust book"}), 3);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(ok, "{out}");
        assert_eq!(v["results"][0]["url"], "https://docs.example.org/rust");
        assert_eq!(v["provider"], "searxng");

        let (ok, out) = call(Some(&web), FETCH, &json!({"url": format!("{base}/notes")}), 3);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(ok, "{out}");
        assert!(v["text"].as_str().unwrap().contains("Version 2.4 adds streaming."), "{out}");
        assert_eq!(v["source"], format!("{base}/notes"));
    }

    #[test]
    fn without_the_web_or_an_argument_the_model_reads_why() {
        let (ok, out) = call(None, SEARCH, &json!({"query": "x"}), 3);
        assert!(!ok && out.contains("web_off"), "{out}");
        let base = fake_site();
        let (ok, out) = call(Some(&web(&base)), SEARCH, &json!({"query": "  "}), 3);
        assert!(!ok && out.contains("query is required"), "{out}");
        let (ok, out) = call(Some(&web(&base)), FETCH, &json!({}), 3);
        assert!(!ok && out.contains("url is required"), "{out}");
    }
}
