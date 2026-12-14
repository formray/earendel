//! The Browser panel's native view (N6.3, N6.4, N6.6; the Swift app's `ChatBrowserView`): a second
//! web view laid over the rectangle the page leaves for it (6c draws the panel and its toolbar), because
//! most sites refuse to be shown in a frame. Its cookies and storage are its own, kept between launches
//! apart from the chat's (the Swift app's store identifier); a preview opened with `console: true` is an
//! isolated view whose console lines go to the page. State changes reach the page as
//! `earendel:browser`; a close as `earendel:browser-closed` (shell/bridge.d.ts `ShellBrowser`).

use earendel_shell_core::cookies;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use serde::Deserialize;
use std::sync::Mutex;
use tauri::ipc::CapabilityBuilder;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, State, Url, Webview, WebviewBuilder, WebviewUrl};

pub const LABEL: &str = "browser";
/// The Swift app's `chatBrowserStore()` (6B1C4E52-2F2A-4D5E-9B57-1E3A0C7D8F21): the same data store.
const STORE: [u8; 16] = [0x6B, 0x1C, 0x4E, 0x52, 0x2F, 0x2A, 0x4D, 0x5E, 0x9B, 0x57, 0x1E, 0x3A, 0x0C, 0x7D, 0x8F, 0x21];

/// Console lines of an isolated preview, to the shell (`browser_console`); every other page gets nothing.
const CONSOLE_SCRIPT: &str = r#"(function () {
  if (window.__earendelConsole || !window.__TAURI_INTERNALS__) return;
  window.__earendelConsole = true;
  function send(level, args) {
    try {
      var text = Array.prototype.map.call(args, function (a) {
        if (typeof a === "string") return a;
        try { return JSON.stringify(a); } catch (e) { return String(a); }
      }).join(" ");
      window.__TAURI_INTERNALS__.invoke("browser_console", { level: level, text: text.slice(0, 4000) });
    } catch (e) {}
  }
  ["log", "info", "warn", "error", "debug"].forEach(function (level) {
    var original = console[level];
    console[level] = function () { send(level, arguments); return original.apply(console, arguments); };
  });
  window.addEventListener("error", function (e) { send("error", [e.message + (e.filename ? " (" + e.filename + ":" + e.lineno + ")" : "")]); });
  window.addEventListener("unhandledrejection", function (e) { send("error", ["Unhandled rejection: " + (e.reason && e.reason.message || e.reason)]); });
})();"#;

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Default)]
pub struct Browser {
    state: Mutex<ViewState>,
}

#[derive(Default)]
struct ViewState {
    /// The view that exists now is the isolated preview.
    console: bool,
    /// Where the page wants it (CSS pixels of the page); None: hidden.
    bounds: Option<Rect>,
    /// The delivered HTML on show (reload plays it again).
    html: Option<String>,
    /// The last address reported, for `earendel:browser-closed`.
    url: String,
    /// Origins whose preview may send console lines (a capability each).
    granted: Vec<String>,
}

/// Only web addresses open here; anything else is refused.
fn web_url(url: &str) -> Result<Url, String> {
    let parsed: Url = url.parse().map_err(|_| format!("not an address: {url}"))?;
    match parsed.scheme() {
        "http" | "https" => Ok(parsed),
        other => Err(format!("{other}: addresses are not opened in the browser view")),
    }
}

fn view(app: &AppHandle) -> Option<Webview> {
    app.get_webview(LABEL)
}

/// The view, made when missing or when the kind asked differs (an isolated preview is never the
/// person's browser, and the reverse): the one it replaces is reported closed.
fn ensure(app: &AppHandle, console: bool) -> Result<Webview, String> {
    let state = app.state::<Browser>();
    if let Some(existing) = view(app) {
        if state.state.lock().unwrap().console == console {
            return Ok(existing);
        }
        close_view(app);
    }
    let main = crate::main_window(app).ok_or("no window")?;
    let mut builder = WebviewBuilder::new(LABEL, WebviewUrl::External("about:blank".parse().unwrap()))
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Finished || payload.event() == PageLoadEvent::Started {
                report(webview.app_handle());
            }
        })
        .on_document_title_changed(|webview, _| report(webview.app_handle()))
        .on_navigation(|url| {
            if matches!(url.scheme(), "http" | "https" | "about" | "data" | "blob") {
                return true;
            }
            // mailto:, tel:, an app's own scheme: the Mac's handler, never this view.
            let _ = crate::platform::Platform::open_external(&crate::platform::Current, url.as_str());
            false
        });
    // A link that asks for a new window opens here, as in one tab (the Swift view's createWebViewWith).
    let handle = app.clone();
    builder = builder.on_new_window(move |url, _| {
        if let Some(v) = view(&handle) {
            let _ = v.navigate(url);
        }
        NewWindowResponse::Deny
    });
    builder = if console { builder.incognito(true).initialization_script(CONSOLE_SCRIPT) } else { builder.data_store_identifier(STORE) };
    let bounds = state.state.lock().unwrap().bounds;
    let rect = bounds.unwrap_or(Rect { x: 0.0, y: 0.0, width: 1.0, height: 1.0 });
    let webview = main
        .add_child(builder, LogicalPosition::new(rect.x, rect.y), LogicalSize::new(rect.width.max(1.0), rect.height.max(1.0)))
        .map_err(|e| e.to_string())?;
    if bounds.is_none() {
        let _ = webview.hide();
    }
    state.state.lock().unwrap().console = console;
    Ok(webview)
}

/// Reads the view's state on the main thread and sends it to the page (after every navigation).
fn report(app: &AppHandle) {
    let Some(v) = view(app) else { return };
    let handle = app.clone();
    let _ = v.with_webview(move |platform| {
        let web = platform.inner() as *mut AnyObject;
        // SAFETY: the WKWebView of a live child view, read on the main thread (with_webview's).
        let (url, title, back, forward, loading) = unsafe {
            let url: *mut AnyObject = msg_send![web, URL];
            let url = if url.is_null() { String::new() } else { ns_string(msg_send![url, absoluteString]) };
            let title = ns_string(msg_send![web, title]);
            let back: bool = msg_send![web, canGoBack];
            let forward: bool = msg_send![web, canGoForward];
            let loading: bool = msg_send![web, isLoading];
            (url, title, back, forward, loading)
        };
        handle.state::<Browser>().state.lock().unwrap().url = url.clone();
        crate::dispatch(&handle, "earendel:browser", serde_json::json!({ "url": url, "title": title, "canGoBack": back, "canGoForward": forward, "loading": loading }));
    });
}

/// An NSString as Rust text ("" for nil).
unsafe fn ns_string(s: *mut AnyObject) -> String {
    if s.is_null() {
        return String::new();
    }
    let utf8: *const std::ffi::c_char = msg_send![s, UTF8String];
    if utf8.is_null() {
        return String::new();
    }
    std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned()
}

fn place(app: &AppHandle) {
    let Some(v) = view(app) else { return };
    match app.state::<Browser>().state.lock().unwrap().bounds {
        Some(r) => {
            let _ = v.set_position(LogicalPosition::new(r.x, r.y));
            let _ = v.set_size(LogicalSize::new(r.width.max(1.0), r.height.max(1.0)));
            let _ = v.show();
        }
        None => {
            let _ = v.hide();
        }
    }
}

/// The view goes; the page hears its last address (a live preview's server stops).
fn close_view(app: &AppHandle) {
    let url = {
        let state = app.state::<Browser>();
        let mut s = state.state.lock().unwrap();
        s.html = None;
        std::mem::take(&mut s.url)
    };
    if let Some(v) = view(app) {
        let _ = v.close();
    }
    crate::dispatch(app, "earendel:browser-closed", serde_json::json!({ "url": url }));
}

/// Lets the preview at `url` send its console lines (only the browser view, only that command).
fn grant_console(app: &AppHandle, url: &Url) -> Result<(), String> {
    let origin = url.origin().ascii_serialization();
    let state = app.state::<Browser>();
    let mut s = state.state.lock().unwrap();
    if s.granted.contains(&origin) {
        return Ok(());
    }
    let capability = CapabilityBuilder::new(format!("browser-console-{}", s.granted.len())).webview(LABEL).remote(format!("{origin}/*")).permission("allow-browser-console");
    app.add_capability(capability).map_err(|e| e.to_string())?;
    s.granted.push(origin);
    Ok(())
}

/// Runs `f` on the main thread (the view is AppKit's) and waits for its answer.
async fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce(&AppHandle) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let (tx, rx) = tauri::async_runtime::channel(1);
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.blocking_send(f(&handle));
    })
    .map_err(|e| e.to_string())?;
    let mut rx = rx;
    rx.recv().await.unwrap_or_else(|| Err("the app is closing".into()))
}

#[derive(Deserialize, Default)]
pub struct OpenOptions {
    #[serde(default)]
    console: bool,
}

#[tauri::command]
pub async fn browser_open(app: AppHandle, url: String, options: Option<OpenOptions>) -> Result<(), String> {
    let url = web_url(&url)?;
    let console = options.unwrap_or_default().console;
    on_main(&app, move |app| {
        if console {
            grant_console(app, &url)?;
        }
        let v = ensure(app, console)?;
        app.state::<Browser>().state.lock().unwrap().html = None;
        v.navigate(url).map_err(|e| e.to_string())?;
        place(app);
        Ok(())
    })
    .await
}

/// A delivered HTML attachment played as a page, with no address of its own (`loadHTMLString`).
#[tauri::command]
pub async fn browser_open_html(app: AppHandle, html: String, name: String) -> Result<(), String> {
    on_main(&app, move |app| {
        let v = ensure(app, false)?;
        app.state::<Browser>().state.lock().unwrap().html = Some(html.clone());
        load_html(&v, html);
        place(app);
        eprintln!("[earendel-shell] browser: playing {name}");
        Ok(())
    })
    .await
}

fn load_html(v: &Webview, html: String) {
    let _ = v.with_webview(move |platform| {
        let web = platform.inner() as *mut AnyObject;
        let text = std::ffi::CString::new(html.replace('\0', "")).unwrap_or_default();
        // SAFETY: a live WKWebView on the main thread; the NSString is made from a NUL-terminated copy.
        unsafe {
            let s: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()];
            let none: *mut AnyObject = std::ptr::null_mut();
            let _: *mut AnyObject = msg_send![web, loadHTMLString: s, baseURL: none];
        }
    });
}

fn webkit(app: &AppHandle, selector: &'static str) -> Result<(), String> {
    let v = view(app).ok_or("no page is open")?;
    v.with_webview(move |platform| {
        let web = platform.inner() as *mut AnyObject;
        // SAFETY: goBack / goForward / reload of a live WKWebView, on the main thread.
        unsafe {
            let _: *mut AnyObject = match selector {
                "goBack" => msg_send![web, goBack],
                "goForward" => msg_send![web, goForward],
                _ => msg_send![web, reload],
            };
        }
    })
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn browser_back(app: AppHandle) -> Result<(), String> {
    on_main(&app, |app| webkit(app, "goBack")).await
}

#[tauri::command]
pub async fn browser_forward(app: AppHandle) -> Result<(), String> {
    on_main(&app, |app| webkit(app, "goForward")).await
}

/// Reload; a delivered HTML page is played again (it has no address to reload).
#[tauri::command]
pub async fn browser_reload(app: AppHandle) -> Result<(), String> {
    on_main(&app, |app| {
        let html = app.state::<Browser>().state.lock().unwrap().html.clone();
        match (html, view(app)) {
            (Some(html), Some(v)) => {
                load_html(&v, html);
                Ok(())
            }
            _ => webkit(app, "reload"),
        }
    })
    .await
}

#[tauri::command]
pub async fn browser_close(app: AppHandle) -> Result<(), String> {
    on_main(&app, |app| {
        close_view(app);
        Ok(())
    })
    .await
}

/// Where the view sits, in the page's CSS pixels; None hides it (the Browser section went away).
#[tauri::command]
pub async fn browser_set_bounds(app: AppHandle, rect: Option<Rect>) -> Result<(), String> {
    on_main(&app, move |app| {
        app.state::<Browser>().state.lock().unwrap().bounds = rect.filter(|r| r.width > 0.0 && r.height > 0.0);
        place(app);
        Ok(())
    })
    .await
}

/// N6.5, as the Swift app's «Import cookies from Chrome / Brave»: the shell asks the person (a sheet: which
/// browser, one site or all), macOS asks for the Keychain item, the cookies go into the browser's own store
/// (the Swift app's), and an open page reloads. Resolves with the count; a refusal or a missing browser rejects.
/// Cookie values are never logged.
#[tauri::command]
pub async fn browser_import_cookies(app: AppHandle, browser: String, domain: Option<String>) -> Result<usize, String> {
    let source = cookies::Source::from_page(&browser).ok_or_else(|| format!("{browser} is not a browser Earendel imports from"))?;
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).ok_or("no home folder")?;
    let database = source.database(&home).ok_or_else(|| format!("{} is not on this Mac", source.name()))?;
    let english = app.state::<crate::shell::Shared>().notices.english();
    let asking = app.clone();
    let site = domain.clone();
    let found = tauri::async_runtime::spawn_blocking(move || -> Result<Vec<cookies::Cookie>, String> {
        let (title, text, act, keep) = cookies::prompt(source, site.as_deref(), english);
        if !crate::clients::sheet(&asking, &title, &text, act, keep) {
            return Err("the person did not import".into());
        }
        let password = crate::platform::keychain_password(source.keychain()).ok_or("the Keychain item could not be read")?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        cookies::read(&database, &cookies::key(&password), site.as_deref(), now, &std::env::temp_dir())
    })
    .await
    .map_err(|e| e.to_string())?;
    let found = match found {
        Ok(found) => found,
        Err(why) => {
            eprintln!("[earendel-shell] browser: cookies from {} not imported: {why}", source.name());
            return Err(why);
        }
    };
    let count = found.len();
    if count > 0 {
        let mut done = on_main(&app, move |_| set_cookies(found)).await?;
        for _ in 0..count {
            if done.recv().await.is_none() {
                break;
            }
        }
        let _ = browser_reload(app.clone()).await;
    }
    eprintln!("[earendel-shell] browser: {count} cookies imported from {} ({})", source.name(), domain.as_deref().filter(|d| !d.trim().is_empty()).unwrap_or("every site"));
    Ok(count)
}

#[link(name = "Foundation", kind = "framework")]
extern "C" {
    static NSHTTPCookieDomain: &'static AnyObject;
    static NSHTTPCookieName: &'static AnyObject;
    static NSHTTPCookieValue: &'static AnyObject;
    static NSHTTPCookiePath: &'static AnyObject;
    static NSHTTPCookieExpires: &'static AnyObject;
    static NSHTTPCookieSecure: &'static AnyObject;
}

/// An `NSHTTPCookie` (autoreleased) with the cookie's properties; None when Foundation refuses it or a text
/// holds a NUL.
///
/// # Safety
/// Foundation calls: inside an autorelease pool, on any thread.
unsafe fn ns_cookie(c: &cookies::Cookie) -> Option<*mut AnyObject> {
    let string = |text: &str| -> Option<*mut AnyObject> {
        let c = std::ffi::CString::new(text).ok()?;
        let s: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: c.as_ptr()];
        (!s.is_null()).then_some(s)
    };
    let (domain, name, value, path) = (string(&c.domain)?, string(&c.name)?, string(&c.value)?, string(&c.path)?);
    let props: *mut AnyObject = msg_send![class!(NSMutableDictionary), dictionary];
    let _: () = msg_send![props, setObject: domain, forKey: NSHTTPCookieDomain];
    let _: () = msg_send![props, setObject: name, forKey: NSHTTPCookieName];
    let _: () = msg_send![props, setObject: value, forKey: NSHTTPCookieValue];
    let _: () = msg_send![props, setObject: path, forKey: NSHTTPCookiePath];
    if let Some(expires) = c.expires {
        let date: *mut AnyObject = msg_send![class!(NSDate), dateWithTimeIntervalSince1970: expires];
        let _: () = msg_send![props, setObject: date, forKey: NSHTTPCookieExpires];
    }
    if c.secure {
        let _: () = msg_send![props, setObject: string("TRUE")?, forKey: NSHTTPCookieSecure];
    }
    if c.http_only {
        let _: () = msg_send![props, setObject: string("TRUE")?, forKey: string("HttpOnly")?];
    }
    let cookie: *mut AnyObject = msg_send![class!(NSHTTPCookie), cookieWithProperties: props];
    (!cookie.is_null()).then_some(cookie)
}

/// Puts the cookies into the browser's store (the Swift app's identifier); each one done sends `()`.
/// On the main thread: WebKit's cookie store is AppKit's side.
fn set_cookies(found: Vec<cookies::Cookie>) -> Result<tauri::async_runtime::Receiver<()>, String> {
    let (tx, rx) = tauri::async_runtime::channel(found.len().max(1));
    // SAFETY: Foundation and WebKit objects made and used here on the main thread; the strings are NUL-free
    // (checked), the dictionary keys are Foundation's own constants, the block is copied by WebKit.
    unsafe {
        let uuid: *mut AnyObject = msg_send![class!(NSUUID), alloc];
        let uuid: *mut AnyObject = msg_send![uuid, initWithUUIDBytes: STORE.as_ptr()];
        let store: *mut AnyObject = msg_send![class!(WKWebsiteDataStore), dataStoreForIdentifier: uuid];
        let _: () = msg_send![uuid, release];
        if store.is_null() {
            return Err("the browser's store is not available".into());
        }
        let jar: *mut AnyObject = msg_send![store, httpCookieStore];
        for c in found {
            let Some(cookie) = ns_cookie(&c) else {
                let _ = tx.try_send(());
                continue;
            };
            let sent = tx.clone();
            let block = block2::RcBlock::new(move || {
                let _ = sent.try_send(());
            });
            let _: () = msg_send![jar, setCookie: cookie, completionHandler: &*block];
        }
    }
    Ok(rx)
}

/// A console line from the isolated preview, to the page.
#[tauri::command]
pub fn browser_console(app: AppHandle, state: State<'_, Browser>, level: String, text: String) {
    if !state.state.lock().unwrap().console {
        return;
    }
    let level = if matches!(level.as_str(), "log" | "info" | "warn" | "error" | "debug") { level } else { "log".into() };
    crate::dispatch(&app, "earendel:browser-console", serde_json::json!({ "level": level, "text": text }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_open_in_the_view() {
        assert!(web_url("https://example.org/a?b=1").is_ok());
        assert!(web_url("http://127.0.0.1:52011/secret/").is_ok());
        for refused in ["file:///etc/passwd", "javascript:alert(1)", "earendel://localhost/x", "tauri://localhost/", "not a url"] {
            assert!(web_url(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn an_imported_cookie_is_foundations() {
        // Tomorrow: Foundation caps an expiry at 400 days (RFC 6265bis), as for the Swift app.
        let tomorrow = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 86_400) as f64;
        objc2::rc::autoreleasepool(|_| {
            let c = cookies::Cookie {
                domain: ".example.org".into(),
                name: "session".into(),
                value: "abc123".into(),
                path: "/app".into(),
                expires: Some(tomorrow),
                secure: true,
                http_only: true,
            };
            // SAFETY: Foundation objects read back in this pool.
            unsafe {
                let cookie = ns_cookie(&c).expect("a cookie");
                let text = |sel: &str| -> String {
                    let s: *mut AnyObject = match sel {
                        "name" => msg_send![cookie, name],
                        "value" => msg_send![cookie, value],
                        "domain" => msg_send![cookie, domain],
                        _ => msg_send![cookie, path],
                    };
                    ns_string(s)
                };
                assert_eq!((text("name"), text("value"), text("domain"), text("path")), ("session".into(), "abc123".into(), ".example.org".into(), "/app".into()));
                let secure: bool = msg_send![cookie, isSecure];
                let http_only: bool = msg_send![cookie, isHTTPOnly];
                assert!(secure && http_only, "secure and HttpOnly kept");
                let date: *mut AnyObject = msg_send![cookie, expiresDate];
                assert!(!date.is_null());
                let at: f64 = msg_send![date, timeIntervalSince1970];
                assert_eq!(at, tomorrow);

                let session = ns_cookie(&cookies::Cookie { expires: None, secure: false, http_only: false, ..c.clone() }).expect("a session cookie");
                let date: *mut AnyObject = msg_send![session, expiresDate];
                let secure: bool = msg_send![session, isSecure];
                let http_only: bool = msg_send![session, isHTTPOnly];
                assert!(date.is_null() && !secure && !http_only, "a session cookie, neither secure nor HttpOnly");
                assert!(ns_cookie(&cookies::Cookie { name: "bad\0name".into(), ..c }).is_none(), "a NUL never reaches Foundation");
            }
        });
    }

    #[test]
    fn the_store_is_the_swift_apps() {
        let hex: String = STORE.iter().map(|b| format!("{b:02X}")).collect();
        assert_eq!(hex, "6B1C4E522F2A4D5E9B571E3A0C7D8F21");
        assert!(CONSOLE_SCRIPT.contains("\"browser_console\""), "the script calls the command the capability grants");
    }
}
