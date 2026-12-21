//! Visible browser, owned for one local chat turn. The model sees only the
//! rendered text and a numbered list. It cannot supply scripts or CDP methods.
use super::{chrome_pipe::Chrome, pointer::Pointer, *};
use std::thread::sleep;
use url::Url;

type R<T> = Result<T, String>;
const PAGE: &str = include_str!("page.js");

pub struct Browser {
    chrome: Chrome,
    pointer: Option<Pointer>,
    origin: String,
    context: i64,
    pub indicators: usize,
    pub scrolls: usize,
    actions: bool,
    state: Value,
    retry_before_input: bool,
    after_login: bool,
}

fn local_page(url: &Url) -> bool {
    local_page_with_engine(url, earendel_address::port())
}

fn local_page_with_engine(url: &Url, engine: u16) -> bool {
    let Some(port) = url.port() else { return false };
    let host = std::env::var("EARENDEL_TEST_TASK_LOOP_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok());
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
        && port >= 1024
        && port != earendel_address::DEFAULT_PORT
        && port != engine
        && !matches!(port, 47321..=47324)
        && !host.is_some_and(|p| port == p || port == p.saturating_add(1))
}

fn rect(v: &Value) -> R<[f64; 4]> {
    let a: [f64; 4] =
        serde_json::from_value(v["rect"].clone()).map_err(|_| "Control is not visible.")?;
    if a.iter().any(|f| !f.is_finite()) || a[2] <= 0. || a[3] <= 0. {
        return Err("Invalid frame.".into());
    }
    Ok(a)
}

// Do not treat an intermediate loading screen as a completed read. Only an
// explicit busy region or a standalone status warrants another observation.
fn pending_result(view: &Value) -> bool {
    if view["controls"][0].is_object() || view["posts"][0].is_object() {
        return false;
    }
    let text = view["text"].as_str().unwrap_or("").trim();
    // A heading often stays visible above a short, transient status line.
    let last = text.lines().next_back().unwrap_or("").trim().to_lowercase();
    let loading_line = text.len() <= 512
        && last.len() <= 120
        && (last.ends_with("...") || last.ends_with('…'))
        && (last.starts_with("loading ") || last.starts_with("caricamento "));
    view["busy"] == true
        || loading_line
        || matches!(
            last.trim_end_matches(['.', '…']).trim_end(),
            "loading"
                | "loading results"
                | "please wait"
                | "caricamento"
                | "caricamento in corso"
                | "caricamento risultati"
                | "attendere"
                | "attendere prego"
                | "elaborazione in corso"
        )
}

// A marker from the isolated reader is meaningful only in the two calls
// before input. In particular "check" runs *after* mouseMoved.
fn preflight_retry(op: &str, url: &str, proof: &Value) -> bool {
    !url.is_empty()
        && proof["url"].as_str() == Some(url)
        && matches!(
            (op, proof["retry"].as_str()),
            ("reveal" | "preflight", Some("replaced")) | ("preflight", Some("moved"))
        )
}

impl Browser {
    /// Only a literal address supplied directly by the user. Local development
    /// pages and ordinary public pages stay on the original origin.
    pub fn open(url: &Url, home: &Path, web: bool, actions: bool) -> R<Self> {
        Self::start(url, home, web, actions, None)
    }

    /// The callback owns the person’s decision. No page reader or model runs
    /// until it confirms that sign-in is over. This window stays read-only.
    pub fn after_login(url: &Url, home: &Path, web: bool, ready: &dyn Fn() -> bool) -> R<Self> {
        if url.scheme() != "https"
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || local_page(url)
        {
            return Err(
                "For sign-in use a public HTTPS address without credentials, query or fragment."
                    .into(),
            );
        }
        Self::start(url, home, web, false, Some(ready))
    }

    fn start(
        url: &Url,
        home: &Path,
        web: bool,
        actions: bool,
        handoff: Option<&dyn Fn() -> bool>,
    ) -> R<Self> {
        let local = local_page(url);
        if !local && !web {
            return Err("Web search is off. Enable it to open the requested page.".into());
        }
        earendel_web::http::check_public(url, local)?;
        let chrome = Chrome::open(url.as_str(), home, handoff)?;
        let pointer = Pointer::start(home);
        let mut b = Self {
            chrome,
            pointer,
            origin: url.origin().ascii_serialization(),
            context: 0,
            indicators: 0,
            scrolls: 0,
            actions,
            state: Value::Null,
            retry_before_input: false,
            after_login: handoff.is_some(),
        };
        b.chrome.call("Page.enable", json!({}))?;
        b.chrome.call("Page.bringToFront", json!({}))?;
        Ok(b)
    }

    fn attach(&mut self) -> R<()> {
        let f = self.chrome.call("Page.getFrameTree", json!({}))?;
        let root = &f["frameTree"]["frame"];
        let url = root["url"].as_str().ok_or("Missing page address")?;
        if url == "about:blank" || url.is_empty() {
            return Err("Page is loading.".into());
        }
        if Url::parse(url)
            .ok()
            .is_none_or(|u| u.origin().ascii_serialization() != self.origin)
        {
            return Err("The browser left the requested site or could not load it.".into());
        }
        let world = self.chrome.call(
            "Page.createIsolatedWorld",
            json!({"frameId":root["id"],"worldName":"EarendelReader"}),
        )?;
        self.context = world["executionContextId"]
            .as_i64()
            .ok_or("No reading context")?;
        Ok(())
    }

    fn run(&mut self, mut opts: Value) -> R<Value> {
        opts["origin"] = json!(self.origin);
        opts["afterLogin"] = json!(self.after_login);
        let code = format!("{PAGE}({opts})");
        let v = self.chrome.call(
            "Runtime.evaluate",
            json!({"expression":code,"contextId":self.context,"returnByValue":true,"silent":true}),
        )?;
        let obj = &v["result"]["value"];
        if let Some(message) = obj["error"].as_str() {
            if let (Some(op), Some(url)) = (opts["op"].as_str(), self.state["url"].as_str()) {
                if preflight_retry(op, url, obj) {
                    self.retry_before_input = true;
                }
            }
            return Err(message.into());
        }
        if !obj.is_object() {
            return Err("Browser observation unavailable.".into());
        }
        Ok(obj.clone())
    }

    fn indicate(&mut self, view: &Value, action: &str) -> R<()> {
        let pos = rect(view)?;
        let size =
            serde_json::from_value(view["viewport"].clone()).map_err(|_| "Missing viewport")?;
        if let (Some(p), Ok(outer)) = (
            self.pointer.as_mut(),
            serde_json::from_value(view["outer"].clone()),
        ) {
            if p.browser(self.chrome.pid(), size, outer, pos, action) == Some(true) {
                self.indicators += 1;
            }
        }
        Ok(())
    }

    fn snapshot(&mut self, until: Instant, stopped: &dyn Fn() -> bool) -> R<Value> {
        loop {
            if stopped() {
                return Err("Stopped".into());
            }
            let current = self
                .attach()
                .and_then(|_| self.run(json!({"op":"snapshot"})));
            match current {
                Ok(v) if pending_result(&v) => {
                    if Instant::now() >= until {
                        return Err("The page is still loading.".into());
                    }
                    sleep(Duration::from_millis(210));
                }
                Ok(v)
                    if !v["text"].as_str().unwrap_or("").trim().is_empty()
                        || v["controls"][0].is_object()
                        || v["posts"][0].is_object() =>
                {
                    return Ok(v)
                }
                Err(e) if Instant::now() >= until || e.contains("too long") => return Err(e),
                _ if Instant::now() >= until => {
                    return Err("The browser showed an empty page.".into())
                }
                _ => sleep(Duration::from_millis(210)),
            }
        }
    }

    /// Take a fresh observation, without replaying any input across navigation.
    pub fn observe(&mut self, full: bool, stopped: &dyn Fn() -> bool) -> R<Value> {
        self.state = Value::Null;
        let until = Instant::now() + LAUNCH_WAIT;
        let mut page = self.snapshot(until, stopped)?;
        // Scroll for real, with overlapping viewports. Take the complete
        // rendered snapshot after lazy-loading, including nested replies.
        let mut top = if full {
            0.0
        } else {
            page["y"].as_f64().unwrap_or(0.)
        };
        let mut last = -1.;
        let mut count = 0;
        loop {
            if stopped() {
                return Err("Stopped".into());
            }
            let v = self.run(json!({"op":"read","top":top}))?;
            if v["url"] != page["url"] {
                return Err("The page changed while reading.".into());
            }
            self.indicate(&v, "read")?;
            self.scrolls += 1;
            sleep(Duration::from_millis(if full { 160 } else { 90 }));
            if !full {
                // The cue can outlive a redirect or a DOM update. Rebind the
                // isolated world, recheck the origin and use its current
                // controls for the next action. Do not replay the click.
                page = self.snapshot(until, stopped)?;
                break;
            }
            let y = v["y"].as_f64().ok_or("No page position")?;
            let height = v["viewport"][1].as_f64().ok_or("No viewport height")?;
            let length = v["height"].as_f64().ok_or("No page height")?;
            count += 1;
            if y + height >= length - 1. {
                sleep(Duration::from_millis(230));
                let fresh = self.run(json!({"op":"snapshot"}))?;
                if fresh["url"] != page["url"] {
                    return Err("The page changed while reading.".into());
                }
                let new_height = fresh["height"].as_f64().unwrap_or(length);
                page = fresh;
                if new_height <= length + 1. {
                    break;
                }
            }
            if count >= 160 || y <= last {
                return Err("Could not reach the end of the page. Reading incomplete.".into());
            }
            last = y;
            top = y + height * 0.86;
        }
        self.state = page.clone();
        Ok(page)
    }

    /// The last interaction failed before dispatch and the control must be
    /// resolved again in a fresh observation. Never replay the old input.
    pub fn safe_to_retry(&self) -> bool {
        self.retry_before_input
    }

    pub fn interact(
        &mut self,
        action: &str,
        id: usize,
        value: &str,
        stopped: &dyn Fn() -> bool,
    ) -> R<()> {
        self.retry_before_input = false;
        if !self.actions || id == 0 || stopped() {
            return Err("No input is permitted.".into());
        }
        let field = &self.state["controls"][id - 1];
        let kind = field["kind"]
            .as_str()
            .ok_or("Choose a visible numbered control.")?;
        let public = !local_page(&Url::parse(&self.origin).map_err(|_| "No origin")?);
        if public && kind != "link" {
            return Err("On public pages only a link on this site can be followed.".into());
        }
        if !matches!(
            (action, kind),
            ("type", "field")
                | ("select", "select")
                | ("click", "button" | "link" | "radio" | "checkbox")
        ) {
            return Err(
                "Use type for a field, select for a list, click for a button or link.".into(),
            );
        }
        if action != "click"
            && (value.is_empty()
                || value.chars().count() > 600
                || value.chars().any(|c| c.is_control()))
        {
            return Err("Invalid field value.".into());
        }
        let v = self.run(json!({"op":"reveal","item":id}))?;
        sleep(Duration::from_millis(110));
        self.indicate(&v, if action == "type" { "type" } else { "click" })?;
        let check = self.run(json!({"op":"preflight","item":id,"rect":v["rect"]}))?;
        if check["url"] != self.state["url"] || check["rect"] != v["rect"] || stopped() {
            return Err("The control moved. Refresh before retrying.".into());
        }
        if action == "select" {
            self.run(json!({"op":"select","item":id,"value":value}))?;
        } else {
            let [x, y, w, h] = rect(&check)?;
            for event in ["mouseMoved", "mousePressed", "mouseReleased"] {
                let moving = event == "mouseMoved";
                if event == "mousePressed" {
                    let hover = self.run(json!({"op":"check","item":id}))?;
                    if stopped() || hover["url"] != check["url"] || hover["rect"] != check["rect"] {
                        return Err("The control moved on hover. Input stopped.".into());
                    }
                }
                self.chrome.call(
                    "Input.dispatchMouseEvent",
                    json!({"type":event,"x":x+w/2.,"y":y+h/2.,
                  "button":if moving{"none"}else{"left"},"clickCount":if moving{0}else{1}}),
                )?;
            }
            if action == "type" {
                self.run(json!({"op":"focus","item":id}))?;
                let batch = if value.chars().count() > 65 { 12 } else { 1 };
                let chars = value.chars().collect::<Vec<_>>();
                for group in chars.chunks(batch) {
                    self.run(json!({"op":"typing","item":id}))?;
                    if stopped() {
                        return Err("Stopped".into());
                    }
                    self.chrome.call(
                        "Input.insertText",
                        json!({"text":group.iter().collect::<String>()}),
                    )?;
                    sleep(Duration::from_millis(44));
                }
            }
        }
        sleep(SETTLE);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loading_after_interaction_is_not_the_final_result() {
        for text in [
            "Caricamento…",
            "  LOADING... ",
            "Please wait…",
            "Attendere prego",
            "Product page\nLoading details…",
            "Inventario\nCaricamento dei dati…",
        ] {
            assert!(
                pending_result(&json!({"text": text, "controls": []})),
                "{text}"
            );
        }
        assert!(pending_result(
            &json!({"text":"Archive", "busy":true, "controls":[]})
        ));
        for ready in [
            json!({"text":"Loading times have improved.", "controls":[]}),
            json!({"text":"A description of loading files…", "controls":[]}),
            json!({"text":"Caricamento completato.", "controls":[]}),
            json!({"text":"Disponibili 27", "controls":[]}),
            json!({"text":"Loading...", "controls":[{"kind":"button"}]}),
            json!({"text":"Loading...", "posts":[{"text":"Finished"}], "controls":[]}),
        ] {
            assert!(!pending_result(&ready), "{ready}");
        }
    }

    #[test]
    fn retry_only_for_proven_pre_input_changes() {
        let url = "https://example.net/items";
        let replaced = json!({"url":url,"retry":"replaced"});
        let moved = json!({"url":url,"retry":"moved"});
        assert!(preflight_retry("reveal", url, &replaced));
        assert!(preflight_retry("preflight", url, &replaced));
        assert!(preflight_retry("preflight", url, &moved));
        assert!(!preflight_retry("reveal", url, &moved));
        for op in ["check", "focus", "select", "typing", "mouseMoved"] {
            assert!(!preflight_retry(op, url, &replaced));
            assert!(!preflight_retry(op, url, &moved));
        }
        assert!(!preflight_retry(
            "preflight",
            "https://example.net/other",
            &moved
        ));
        for failure in [
            json!({"url":url,"error":"Control changed."}),
            json!({"url":url,"retry":"ambiguous"}),
            json!({"retry":"moved"}),
            Value::Null,
        ] {
            assert!(!preflight_retry("preflight", url, &failure));
        }
    }

    #[test]
    fn only_explicit_local_pages_and_valid_geometry() {
        for u in ["http://localhost:9001/x", "http://127.0.0.1:8080/a"] {
            assert!(local_page(&Url::parse(u).unwrap()))
        }
        for u in [
            "https://example.net:4000/",
            "http://127.0.0.1:47321/",
            "http://10.0.0.3:8044/",
            "http://localhost/",
        ] {
            assert!(!local_page(&Url::parse(u).unwrap()))
        }
        assert!(rect(&json!({"rect":[500,499,0,10]})).is_err());
    }

    #[test]
    fn local_pages_exclude_both_current_and_default_engine_ports() {
        for p in [
            earendel_address::DEFAULT_PORT,
            39123,
            47321,
            47322,
            47323,
            47324,
        ] {
            let url = Url::parse(&format!("http://127.0.0.1:{p}/")).unwrap();
            assert!(!local_page_with_engine(&url, 39123));
        }
    }
}
