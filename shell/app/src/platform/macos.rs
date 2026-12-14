//! macOS: the bundle's Resources, `earendel-setup setup-runner mac-setup.sh` (as
//! `EarendelWindow.swift` `runPreparation()` runs it), the host's pid file, `open`, and
//! `applicationShouldTerminate:` so ⌘Q, Dock → Quit and logout all go through the quit sequence.

use super::{HostStop, NoticeRequest, NoticeSettings, Platform};

pub mod hotkey;
pub mod keychain;
mod notices;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub struct Mac;

static QUIT_ALLOWED: AtomicBool = AtomicBool::new(false);
static ON_QUIT: OnceLock<fn()> = OnceLock::new();

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// The executable of `pid` (`proc_pidpath`), None when it is gone.
fn executable(pid: i32) -> Option<PathBuf> {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is writable for the size passed.
    let n = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    (n > 0).then(|| PathBuf::from(OsStr::from_bytes(&buffer[..n as usize])))
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

impl Platform for Mac {
    fn name(&self) -> &'static str {
        "macos"
    }

    fn support_dir(&self) -> PathBuf {
        match std::env::var("EARENDEL_SUPPORT_DIR") {
            Ok(d) if !d.is_empty() => PathBuf::from(d),
            _ => home().join("Library/Application Support/Earendel"),
        }
    }

    fn resources_dir(&self) -> Option<PathBuf> {
        // <bundle>/Contents/MacOS/Earendel → <bundle>/Contents/Resources, when it holds the setup.
        let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
        let resources = exe.parent()?.parent()?.join("Resources");
        resources.join("mac-setup.sh").is_file().then_some(resources)
    }

    fn setup_tool(&self) -> Option<Command> {
        let tool = self.resources_dir()?.join("earendel-setup");
        tool.is_file().then(|| {
            let mut cmd = Command::new(tool);
            // One support folder for every part: setup works in the shell's own.
            cmd.env("EARENDEL_SUPPORT_DIR", self.support_dir());
            if std::env::var_os("EARENDEL_ROOT").is_none() {
                cmd.env("EARENDEL_ROOT", self.support_dir());
            }
            cmd
        })
    }

    fn setup_command(&self, app_version: &str) -> Option<Command> {
        let resources = self.resources_dir()?;
        let mut cmd = Command::new(resources.join("earendel-setup"));
        cmd.arg("setup-runner").arg(resources.join("mac-setup.sh"));
        cmd.env("EARENDEL_WINDOW", "1")
            .env("EARENDEL_APP_VERSION", app_version)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("PATH", format!("{}:{}", resources.join("python/bin").display(), std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into())));
        cmd.env("EARENDEL_SUPPORT_DIR", self.support_dir());
        if std::env::var_os("EARENDEL_ROOT").is_none() {
            cmd.env("EARENDEL_ROOT", self.support_dir());
        }
        // Setup checks the host on the shell's port (mac-setup.sh's TASK_PORT).
        if let Some(port) = std::env::var("EARENDEL_SHELL_PORT").ok().and_then(|p| p.parse::<u16>().ok()).filter(|p| *p != earendel_shell_core::host::PORT) {
            cmd.env("EARENDEL_TEST_TASK_LOOP_PORT", port.to_string());
        }
        Some(cmd)
    }

    fn stop_host(&self, limit_ms: u64) -> HostStop {
        let pid_file = self.support_dir().join("task-loop.pid");
        let Some(pid) = std::fs::read_to_string(&pid_file).ok().and_then(|t| t.trim().parse::<i32>().ok()) else {
            return HostStop::NotRunning;
        };
        let Some(exe) = executable(pid) else { return HostStop::NotRunning };
        // Only this bundle's host: another build's or another app's process is never signalled.
        let ours = self.resources_dir().map(|r| r.join("earendel-host")).and_then(|p| p.canonicalize().ok());
        if ours.is_none() || exe.canonicalize().ok() != ours {
            return HostStop::NotOurs { pid };
        }
        // SAFETY: plain syscall on a pid checked above to be this app's host.
        unsafe { libc::kill(pid, libc::SIGTERM) };
        let start = Instant::now();
        while alive(pid) && executable(pid).is_some() {
            if start.elapsed() >= Duration::from_millis(limit_ms) {
                return HostStop::StillRunning { pid };
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        HostStop::Stopped { pid, after_ms: start.elapsed().as_millis() as u64 }
    }

    fn listener(&self, port: u16) -> Option<(u32, PathBuf)> {
        let out = Command::new("/usr/sbin/lsof").args(["-nP", "-t", &format!("-iTCP:{port}"), "-sTCP:LISTEN"]).output().ok()?;
        let pid = String::from_utf8_lossy(&out.stdout).lines().find_map(|l| l.trim().parse::<u32>().ok())?;
        Some((pid, executable(pid as i32).unwrap_or_default()))
    }

    fn executable(&self, pid: u32) -> Option<PathBuf> {
        executable(pid as i32)
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Err(format!("{} does not exist", path.display()));
        }
        let status = Command::new("/usr/bin/open").arg("-R").arg(path).status().map_err(|e| e.to_string())?;
        status.success().then_some(()).ok_or_else(|| format!("open -R exited {status}"))
    }

    fn open_external(&self, url: &str) -> Result<(), String> {
        if !super::external_url_allowed(url) {
            return Err("only http, https and mailto links open outside".into());
        }
        let status = Command::new("/usr/bin/open").arg(url).status().map_err(|e| e.to_string())?;
        status.success().then_some(()).ok_or_else(|| format!("open exited {status}"))
    }

    fn install_quit_hook(&self, on_quit: fn()) {
        let _ = ON_QUIT.set(on_quit);
        quit_hook::install();
    }

    fn allow_quit(&self) {
        QUIT_ALLOWED.store(true, Ordering::SeqCst);
    }

    fn type_as_written(&self) {
        appearance::register_typing_defaults();
    }

    fn prefers_dark(&self) -> bool {
        appearance::dark()
    }

    fn title_double_click(&self) -> Option<String> {
        appearance::default_string("AppleActionOnDoubleClick")
    }

    fn app_defaults(&self, domain: &str, keys: &[&str]) -> serde_json::Map<String, serde_json::Value> {
        appearance::domain_values(domain, keys)
    }

    fn send_action(&self, selector: &str) {
        appearance::send_action(selector);
    }

    fn open_path(&self, path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Err(format!("{} does not exist", path.display()));
        }
        let status = Command::new("/usr/bin/open").arg(path).status().map_err(|e| e.to_string())?;
        status.success().then_some(()).ok_or_else(|| format!("open exited {status}"))
    }

    fn quick_look(&self, path: &Path) -> Result<(), String> {
        if !path.is_file() {
            return Err(format!("{} is not a file", path.display()));
        }
        // qlmanage -p shows the system's Quick Look panel and ends when it closes.
        Command::new("/usr/bin/qlmanage").arg("-p").arg(path).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map(|_| ()).map_err(|e| e.to_string())
    }

    fn keep_awake(&self, on: bool) -> Result<(), String> {
        // caffeinate -i holds an idle-sleep assertion and -w ends it with this app, even after a crash.
        let mut held = AWAKE.lock().unwrap();
        match (on, held.as_mut()) {
            (true, Some(_)) => Ok(()),
            (true, None) => {
                let child = Command::new("/usr/bin/caffeinate").arg("-i").arg("-w").arg(std::process::id().to_string()).spawn().map_err(|e| e.to_string())?;
                *held = Some(child);
                Ok(())
            }
            (false, Some(child)) => {
                let _ = child.kill();
                let _ = child.wait();
                *held = None;
                Ok(())
            }
            (false, None) => Ok(()),
        }
    }

    fn font_families(&self, monospaced: bool) -> Vec<String> {
        super::order_fonts(appearance::font_families(monospaced))
    }

    fn notices_available(&self) -> bool {
        notices::available()
    }

    fn install_notices(&self, on_open: Box<dyn Fn(Option<String>) + Send + Sync>, open_title: &str) {
        notices::install(on_open, open_title);
    }

    fn notices_language(&self, open_title: &str) {
        notices::set_open_title(open_title);
    }

    fn set_apple_languages(&self, language: Option<&str>) {
        appearance::set_apple_languages(language);
    }

    fn literal_menu_keys(&self, keys: &[(String, earendel_shell_core::shortcuts::Literal)]) {
        menu_keys::apply(keys);
    }

    fn alternate_menu_items(&self, items: &[(String, &'static str)]) {
        menu_keys::alternates(items);
    }

    fn app_hidden(&self) -> bool {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        // SAFETY: NSApp, on the main thread (the caller's contract).
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            msg_send![app, isHidden]
        }
    }

    fn hide_app_keeping(&self, window: *mut std::ffi::c_void) {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        // SAFETY: a live NSWindow of this app and NSApp, on the main thread. Ordered in at the back (behind
        // the other apps' windows, so nothing flashes), then hidden with the app: ⌘H's unhide brings it back.
        unsafe {
            let window = window as *mut AnyObject;
            if !window.is_null() {
                let none: *mut AnyObject = std::ptr::null_mut();
                let _: () = msg_send![window, orderBack: none];
            }
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let none: *mut AnyObject = std::ptr::null_mut();
            let _: () = msg_send![app, hide: none];
        }
    }

    fn no_backspace_back(&self, webview: *mut std::ffi::c_void) -> bool {
        use objc2::msg_send;
        use objc2::runtime::AnyObject;
        let web = webview as *mut AnyObject;
        if web.is_null() {
            return false;
        }
        // SAFETY: a live WKWebView of this app, on the main thread. `configuration` is a copy that shares
        // the view's own WKPreferences, so the change reaches the page that is showing.
        unsafe {
            let configuration: *mut AnyObject = msg_send![web, configuration];
            let preferences: *mut AnyObject = msg_send![configuration, preferences];
            backspace_back_off(preferences)
        }
    }

    fn authorize_notices(&self) -> Result<bool, String> {
        notices::authorize()
    }

    fn notice_settings(&self) -> Option<NoticeSettings> {
        notices::settings()
    }

    fn post_notice(&self, notice: &NoticeRequest) -> Result<(), String> {
        notices::post(notice)
    }

    fn delivered_notices(&self) -> Vec<String> {
        notices::delivered()
    }

    fn open_notification_settings(&self) -> Result<(), String> {
        let id = objc2_foundation::NSBundle::mainBundle().bundleIdentifier().map(|s| s.to_string()).unwrap_or_else(|| "com.formray.earendel".into());
        let url = format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={id}");
        Command::new("/usr/bin/open").arg(url).status().map_err(|e| e.to_string()).and_then(|s| if s.success() { Ok(()) } else { Err(format!("open ended with {s}")) })
    }
}

/// WebKit on macOS goes back in history on Backspace (forward on ⇧Backspace) when no text field has the
/// focus: the private WKPreferences switch `_backspaceKeyNavigationEnabled`, YES by default (macOS 27
/// too). It has no public counterpart. False when this WebKit does not have it. Not unit-tested: WebKit
/// kills a test that makes a WKPreferences off the main thread; proved live (rc.12 walk, 2026-12-08).
///
/// # Safety
/// `preferences` is a live WKPreferences or null.
unsafe fn backspace_back_off(preferences: *mut objc2::runtime::AnyObject) -> bool {
    use objc2::{msg_send, sel};
    if preferences.is_null() {
        return false;
    }
    let known: bool = msg_send![preferences, respondsToSelector: sel!(_setBackspaceKeyNavigationEnabled:)];
    if !known {
        return false;
    }
    let _: () = msg_send![preferences, _setBackspaceKeyNavigationEnabled: false];
    let on: bool = msg_send![preferences, _backspaceKeyNavigationEnabled];
    !on
}

static AWAKE: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

/// tao's application delegate has no `applicationShouldTerminate:` (tao 0.35), so the system's
/// Quit (the menu item's `terminate:`, Dock → Quit, logout) would end the app at once, without
/// stopping the work in progress. The method is added to that delegate's class: it answers
/// "cancel" and starts the quit sequence, which lets the next `terminate:` through.
mod quit_hook {
    use super::{ON_QUIT, QUIT_ALLOWED};
    use objc2::ffi;
    use objc2::runtime::{AnyClass, AnyObject, Sel};
    use objc2::{class, msg_send, sel};
    use std::sync::atomic::Ordering;

    const NS_TERMINATE_CANCEL: usize = 0;
    const NS_TERMINATE_NOW: usize = 1;

    extern "C-unwind" fn should_terminate(_this: *mut AnyObject, _cmd: Sel, _sender: *mut AnyObject) -> usize {
        if QUIT_ALLOWED.load(Ordering::SeqCst) {
            return NS_TERMINATE_NOW;
        }
        if let Some(on_quit) = ON_QUIT.get() {
            on_quit();
        }
        NS_TERMINATE_CANCEL
    }

    pub fn install() {
        // SAFETY: called on the main thread once the event loop runs (RunEvent::Ready); the
        // method's signature matches `applicationShouldTerminate:` (NSUInteger, id self, SEL, id).
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let delegate: *mut AnyObject = msg_send![app, delegate];
            if delegate.is_null() {
                eprintln!("[earendel-shell] no application delegate: Quit is not intercepted");
                return;
            }
            let cls = ffi::object_getClass(delegate) as *mut AnyClass;
            let imp: objc2::runtime::Imp = std::mem::transmute::<extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize, objc2::runtime::Imp>(should_terminate);
            let types = c"Q@:@";
            if !ffi::class_addMethod(cls, sel!(applicationShouldTerminate:), imp, types.as_ptr()).as_bool() {
                ffi::class_replaceMethod(cls, sel!(applicationShouldTerminate:), imp, types.as_ptr());
            }
        }
    }
}

/// The app's own defaults, read through NSUserDefaults (registered, never written to the person's
/// preferences), as the Swift app does in `ChatTyping.swift`.
mod appearance {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use std::ffi::CString;

    /// WebKit takes its smart dashes and quotes from these keys, read when the first web view is made.
    const TYPING_KEYS: [&str; 2] = ["WebAutomaticDashSubstitutionEnabled", "WebAutomaticQuoteSubstitutionEnabled"];

    unsafe fn ns_string(text: &str) -> *mut AnyObject {
        let c = CString::new(text).unwrap();
        // SAFETY: a NUL-terminated UTF-8 string; the result is autoreleased.
        unsafe { msg_send![class!(NSString), stringWithUTF8String: c.as_ptr()] }
    }

    /// The app's own `AppleLanguages` (L10n.swift `applyToSystem`); None removes it.
    pub fn set_apple_languages(language: Option<&str>) {
        // SAFETY: plain Foundation calls with valid objects; the array copies its element.
        unsafe {
            let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
            let key = ns_string("AppleLanguages");
            match language {
                Some(lang) => {
                    let one = ns_string(lang);
                    let list: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: one];
                    let _: () = msg_send![defaults, setObject: list, forKey: key];
                }
                None => {
                    let _: () = msg_send![defaults, removeObjectForKey: key];
                }
            }
        }
    }

    pub fn register_typing_defaults() {
        // SAFETY: plain Foundation calls with valid objects; the dictionary copies what it gets.
        unsafe {
            let no: *mut AnyObject = msg_send![class!(NSNumber), numberWithBool: false];
            let keys: Vec<*mut AnyObject> = TYPING_KEYS.iter().map(|k| ns_string(k)).collect();
            let values = vec![no; keys.len()];
            let dict: *mut AnyObject = msg_send![class!(NSDictionary), dictionaryWithObjects: values.as_ptr(), forKeys: keys.as_ptr(), count: keys.len()];
            let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
            let _: () = msg_send![defaults, registerDefaults: dict];
        }
    }

    #[cfg(test)]
    pub fn typing_substitutions_off() -> bool {
        // SAFETY: as above.
        unsafe {
            let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
            TYPING_KEYS.iter().all(|k| {
                let on: bool = msg_send![defaults, boolForKey: ns_string(k)];
                !on
            })
        }
    }

    /// `AppleInterfaceStyle` is "Dark" in dark mode (and in Auto while it is dark), absent in light.
    pub fn dark() -> bool {
        // SAFETY: as above; a nil answer is checked.
        unsafe {
            let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
            let style: *mut AnyObject = msg_send![defaults, stringForKey: ns_string("AppleInterfaceStyle")];
            if style.is_null() {
                return false;
            }
            let dark: bool = msg_send![style, isEqualToString: ns_string("Dark")];
            dark
        }
    }

    /// A string of the person's defaults (global domain included), as `UserDefaults.standard` reads it.
    pub fn default_string(key: &str) -> Option<String> {
        // SAFETY: as above; nil answers are checked, the UTF-8 pointer is copied at once.
        unsafe {
            let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
            let value: *mut AnyObject = msg_send![defaults, stringForKey: ns_string(key)];
            if value.is_null() {
                return None;
            }
            let utf8: *const std::ffi::c_char = msg_send![value, UTF8String];
            (!utf8.is_null()).then(|| std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned())
        }
    }

    /// Values of another app's preferences domain (`persistentDomainForName:`, readable outside a
    /// sandbox).
    pub fn domain_values(domain: &str, keys: &[&str]) -> serde_json::Map<String, serde_json::Value> {
        // SAFETY: Foundation calls on valid objects; a nil domain is checked.
        unsafe {
            let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
            let dict: *mut AnyObject = msg_send![defaults, persistentDomainForName: ns_string(domain)];
            dictionary_values(dict, keys)
        }
    }

    /// `keys` of a property-list dictionary as JSON: strings, numbers, switches, lists and dictionaries
    /// of plain values (a date or data is left out).
    unsafe fn dictionary_values(dict: *mut AnyObject, keys: &[&str]) -> serde_json::Map<String, serde_json::Value> {
        let mut out = serde_json::Map::new();
        if dict.is_null() {
            return out;
        }
        // SAFETY: `dict` is an NSDictionary; nil answers are checked; the bytes are copied before the
        // autoreleased data goes.
        unsafe {
            for key in keys {
                let value: *mut AnyObject = msg_send![dict, objectForKey: ns_string(key)];
                if value.is_null() {
                    continue;
                }
                // NSJSONSerialization takes only a list or a dictionary at the top: the value goes in a
                // list of one.
                let list: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: value];
                let valid: bool = msg_send![class!(NSJSONSerialization), isValidJSONObject: list];
                if !valid {
                    continue;
                }
                let data: *mut AnyObject = msg_send![class!(NSJSONSerialization), dataWithJSONObject: list, options: 0usize, error: std::ptr::null_mut::<*mut AnyObject>()];
                if data.is_null() {
                    continue;
                }
                let len: usize = msg_send![data, length];
                let bytes: *const u8 = msg_send![data, bytes];
                if let Ok(serde_json::Value::Array(mut one)) = serde_json::from_slice(std::slice::from_raw_parts(bytes, len)) {
                    if let Some(v) = one.pop() {
                        out.insert(key.to_string(), v);
                    }
                }
            }
        }
        out
    }

    /// `[NSApp sendAction:to:nil from:nil]`: the first responder (the web view's text, the page) gets
    /// it, as from a predefined menu item.
    pub fn send_action(selector: &str) {
        let Ok(name) = CString::new(selector) else { return };
        // SAFETY: sel_registerName takes a NUL-terminated name; NSApp exists once the loop runs.
        unsafe {
            let sel = objc2::ffi::sel_registerName(name.as_ptr());
            let Some(sel) = sel else { return };
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let nil: *mut AnyObject = std::ptr::null_mut();
            let _: bool = msg_send![app, sendAction: sel, to: nil, from: nil];
        }
    }

    /// NSFontManager's families; fixed pitch from each family's members' traits (NSFixedPitchFontMask).
    pub fn font_families(monospaced: bool) -> Vec<String> {
        const FIXED_PITCH: usize = 0x0000_0400;
        let mut out = Vec::new();
        // SAFETY: Foundation and AppKit calls on objects they return; nil and counts are checked.
        unsafe {
            let manager: *mut AnyObject = msg_send![class!(NSFontManager), sharedFontManager];
            let families: *mut AnyObject = msg_send![manager, availableFontFamilies];
            if families.is_null() {
                return out;
            }
            let count: usize = msg_send![families, count];
            for i in 0..count {
                let family: *mut AnyObject = msg_send![families, objectAtIndex: i];
                if monospaced {
                    let members: *mut AnyObject = msg_send![manager, availableMembersOfFontFamily: family];
                    if members.is_null() {
                        continue;
                    }
                    let first: *mut AnyObject = msg_send![members, firstObject];
                    if first.is_null() {
                        continue;
                    }
                    // Each member is [name, style, weight, traits].
                    let traits: *mut AnyObject = msg_send![first, objectAtIndex: 3usize];
                    let traits: usize = msg_send![traits, unsignedIntegerValue];
                    if traits & FIXED_PITCH == 0 {
                        continue;
                    }
                }
                let utf8: *const std::ffi::c_char = msg_send![family, UTF8String];
                if !utf8.is_null() {
                    out.push(std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned());
                }
            }
        }
        out
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn installed_fonts_are_listed_and_monospaced_ones_are_fixed_pitch() {
            let all = super::font_families(false);
            let mono = super::font_families(true);
            assert!(all.iter().any(|f| f == "Helvetica"), "{all:?}");
            assert!(mono.iter().any(|f| f == "Menlo"), "{mono:?}");
            assert!(!mono.iter().any(|f| f == "Helvetica"));
            assert!(mono.len() < all.len());
        }

        #[test]
        fn every_kind_of_value_in_a_swift_domain_is_read() {
            use objc2::runtime::AnyObject;
            use objc2::{class, msg_send};
            let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>on</key><true/><key>off</key><false/><key>days</key><integer>45</integer>
<key>name</key><string>fr</string><key>roots</key><array><string>/a</string><string>b</string></array>
<key>keys</key><dict><key>find</key><string>command+3</string></dict>
<key>when</key><date>2026-12-04T10:00:00Z</date>
</dict></plist>"#;
            // SAFETY: an in-memory property list; the dictionary is checked before use.
            let got = unsafe {
                let data: *mut AnyObject = msg_send![class!(NSData), dataWithBytes: xml.as_ptr(), length: xml.len()];
                let dict: *mut AnyObject = msg_send![class!(NSPropertyListSerialization), propertyListWithData: data, options: 0usize, format: std::ptr::null_mut::<usize>(), error: std::ptr::null_mut::<*mut AnyObject>()];
                assert!(!dict.is_null());
                super::dictionary_values(dict, &["on", "off", "days", "name", "roots", "keys", "when", "missing"])
            };
            assert_eq!(
                serde_json::Value::Object(got),
                serde_json::json!({"on": true, "off": false, "days": 45, "name": "fr", "roots": ["/a", "b"], "keys": {"find": "command+3"}})
            );
        }

        #[test]
        fn typing_reaches_the_page_as_written() {
            super::register_typing_defaults();
            assert!(super::typing_substitutions_off());
        }
    }
}

/// The Swift app's AppShortcuts: ⌘= ⌘− ⌘0 and ⌘? keep their character on every keyboard layout, and
/// ⌘+ answers beside ⌘= from a hidden item (EarendelWindow.swift `zoomInPlusItem`).
mod menu_keys {
    use earendel_shell_core::shortcuts::Literal;
    use objc2::runtime::{AnyObject, Sel};
    use objc2::{class, msg_send};
    use std::ffi::{CStr, CString};

    const OPTION: usize = 1 << 19;
    const COMMAND: usize = 1 << 20;
    /// Marks the hidden alias items, so a second pass on the same menu adds none.
    const ALIAS_TAG: isize = 0x4552_4e2b;

    pub fn apply(keys: &[(String, Literal)]) {
        if keys.is_empty() {
            return;
        }
        // SAFETY: AppKit calls on the main thread (the caller's contract) with objects AppKit owns.
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let main: *mut AnyObject = msg_send![app, mainMenu];
            let mut done = 0;
            if !main.is_null() {
                walk(main, keys, &mut done);
            }
            eprintln!("[earendel-shell] menu keys: {done} of {} kept literal", keys.len());
        }
    }

    pub fn alternates(items: &[(String, &'static str)]) {
        if items.is_empty() {
            return;
        }
        // SAFETY: see `apply`.
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let main: *mut AnyObject = msg_send![app, mainMenu];
            if !main.is_null() {
                walk_alternates(main, items);
            }
        }
    }

    unsafe fn walk_alternates(menu: *mut AnyObject, items: &[(String, &'static str)]) {
        // SAFETY: see `apply`.
        unsafe {
            let count: isize = msg_send![menu, numberOfItems];
            for i in 0..count {
                let item: *mut AnyObject = msg_send![menu, itemAtIndex: i];
                let sub: *mut AnyObject = msg_send![item, submenu];
                if !sub.is_null() {
                    walk_alternates(sub, items);
                    continue;
                }
                let title = text(msg_send![item, title]);
                if let Some((_, key)) = items.iter().find(|(t, _)| *t == title) {
                    let _: () = msg_send![item, setKeyEquivalent: ns_string(key)];
                    let _: () = msg_send![item, setKeyEquivalentModifierMask: COMMAND | OPTION];
                    let _: () = msg_send![item, setAlternate: true];
                }
            }
        }
    }

    unsafe fn text(s: *mut AnyObject) -> String {
        if s.is_null() {
            return String::new();
        }
        // SAFETY: an NSString; UTF8String lives as long as the string.
        let p: *const std::os::raw::c_char = unsafe { msg_send![s, UTF8String] };
        if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    }

    unsafe fn ns_string(text: &str) -> *mut AnyObject {
        let c = CString::new(text).unwrap_or_default();
        // SAFETY: a NUL-terminated UTF-8 string; the result is autoreleased.
        unsafe { msg_send![class!(NSString), stringWithUTF8String: c.as_ptr()] }
    }

    unsafe fn walk(menu: *mut AnyObject, keys: &[(String, Literal)], done: &mut usize) {
        // SAFETY: see `apply`.
        unsafe {
            let mut count: isize = msg_send![menu, numberOfItems];
            let mut i = 0;
            while i < count {
                let item: *mut AnyObject = msg_send![menu, itemAtIndex: i];
                let sub: *mut AnyObject = msg_send![item, submenu];
                if !sub.is_null() {
                    walk(sub, keys, done);
                    i += 1;
                    continue;
                }
                let tag: isize = msg_send![item, tag];
                let title = text(msg_send![item, title]);
                // By title: AppKit has already rewritten the key muda gave (⌘= reads ⌘* on «Italian - Pro»).
                let found = (tag != ALIAS_TAG).then(|| keys.iter().find(|(t, _)| *t == title).map(|(_, l)| l)).flatten();
                if let Some(literal) = found {
                    *done += 1;
                    let _: () = msg_send![item, setAllowsAutomaticKeyEquivalentLocalization: false];
                    let _: () = msg_send![item, setKeyEquivalent: ns_string(literal.key)];
                    let _: () = msg_send![item, setKeyEquivalentModifierMask: COMMAND];
                    if let Some(alias) = literal.alias {
                        let next_tag: isize = if i + 1 < count {
                            let next: *mut AnyObject = msg_send![menu, itemAtIndex: i + 1];
                            msg_send![next, tag]
                        } else {
                            0
                        };
                        if next_tag != ALIAS_TAG {
                            let title: *mut AnyObject = msg_send![item, title];
                            let action: Option<Sel> = msg_send![item, action];
                            let target: *mut AnyObject = msg_send![item, target];
                            let hidden: *mut AnyObject = msg_send![class!(NSMenuItem), alloc];
                            let hidden: *mut AnyObject = msg_send![hidden, initWithTitle: title, action: action, keyEquivalent: ns_string(alias)];
                            let _: () = msg_send![hidden, setKeyEquivalentModifierMask: COMMAND];
                            let _: () = msg_send![hidden, setTarget: target];
                            let _: () = msg_send![hidden, setTag: ALIAS_TAG];
                            let _: () = msg_send![hidden, setHidden: true];
                            let _: () = msg_send![hidden, setAllowsKeyEquivalentWhenHidden: true];
                            let _: () = msg_send![hidden, setAllowsAutomaticKeyEquivalentLocalization: false];
                            let _: () = msg_send![menu, insertItem: hidden, atIndex: i + 1];
                            // The menu retains it.
                            let _: () = msg_send![hidden, release];
                            count += 1;
                        }
                        i += 1;
                    }
                }
                i += 1;
            }
        }
    }
}
