//! What the shell needs from the operating system, behind one small interface so a Windows shell
//! (0.6.0) adds a module beside `macos` and changes nothing else.

use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::Mac as Current;
#[cfg(target_os = "macos")]
pub use macos::hotkey;
#[cfg(target_os = "macos")]
pub use macos::keychain::password as keychain_password;

/// How stopping the host ended.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HostStop {
    /// No host of this app was running.
    NotRunning,
    /// It ended after SIGTERM within the limit.
    Stopped { pid: i32, after_ms: u64 },
    /// It did not end in time (it still follows the app and ends on its own soon after).
    StillRunning { pid: i32 },
    /// The pid file names a process that is not this app's host: left alone.
    NotOurs { pid: i32 },
}

/// One system notification (N10).
#[derive(Debug, Clone, Default)]
pub struct NoticeRequest {
    pub id: String,
    pub title: String,
    pub body: String,
    /// The conversation a click opens.
    pub chat: Option<String>,
    /// A confirmation's id: the notification gets the «Open» button.
    pub confirmation: Option<String>,
}

/// macOS's notification settings for Earendel, as raw values (UNAuthorizationStatus, UNAlertStyle,
/// UNNotificationSetting): `earendel_shell_core::notices::test_blocker` reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoticeSettings {
    pub status: i64,
    pub alert_style: i64,
    pub alerts: i64,
}

pub trait Platform: Send + Sync + 'static {
    /// Earendel's support folder (the host's `support_dir()`; `EARENDEL_SUPPORT_DIR` overrides).
    fn support_dir(&self) -> PathBuf;
    /// The app's bundled helpers (host, setup, engine, mac-setup.sh); None outside a bundle.
    fn resources_dir(&self) -> Option<PathBuf>;
    /// The setup run that also starts the host, as the Swift app runs it; None outside a bundle.
    fn setup_command(&self, app_version: &str) -> Option<Command>;
    /// The bundle's `earendel-setup` for one of its own commands (`backup native`, `backup restore`),
    /// with the environment setup runs in; None outside a bundle.
    fn setup_tool(&self) -> Option<Command>;
    /// Ends the host this app started (its pid file), waiting up to `limit_ms`.
    fn stop_host(&self, limit_ms: u64) -> HostStop;
    /// What listens on a loopback TCP port: its pid and program.
    fn listener(&self, port: u16) -> Option<(u32, PathBuf)>;
    /// A running process's program.
    fn executable(&self, pid: u32) -> Option<PathBuf>;
    fn reveal(&self, path: &Path) -> Result<(), String>;
    fn open_external(&self, url: &str) -> Result<(), String>;
    /// Every way of quitting (menu, Dock, logout) asks `on_quit` first instead of ending at once.
    fn install_quit_hook(&self, on_quit: fn());
    /// Lets the next quit through (after the quit sequence ran).
    fn allow_quit(&self);
    fn name(&self) -> &'static str;
    /// Before the first web view: what the person types reaches the page as typed (no smart dashes
    /// or quotes: `--help` must not become `—help`).
    fn type_as_written(&self);
    /// The system's appearance is dark: the window's colour before the page paints (no white flash).
    fn prefers_dark(&self) -> bool;
    /// System Settings › Desktop & Dock › double-click a window's title bar (`AppleActionOnDoubleClick`).
    fn title_double_click(&self) -> Option<String>;
    /// Another app's saved preferences (its domain, e.g. the Swift app's): strings and dictionaries
    /// of plain values for `keys`, as JSON; nothing for a domain that is not there.
    fn app_defaults(&self, domain: &str, keys: &[&str]) -> serde_json::Map<String, serde_json::Value>;
    /// Sends a standard action (`copy:`, `undo:`, `hide:`…) to the focused view, as a predefined menu
    /// item would; main thread only.
    fn send_action(&self, selector: &str);
    /// Opens a file or folder with its default app.
    fn open_path(&self, path: &Path) -> Result<(), String>;
    /// The system's quick preview of a file.
    fn quick_look(&self, path: &Path) -> Result<(), String>;
    /// Keeps the Mac from sleeping while `on` (idle sleep; the display may still dim).
    fn keep_awake(&self, on: bool) -> Result<(), String>;
    /// Installed font families (`monospaced`: fixed-pitch only).
    fn font_families(&self, monospaced: bool) -> Vec<String>;
    /// System notifications can be posted (an app bundle).
    fn notices_available(&self) -> bool;
    /// The click handler (the conversation id, when the notification has one) and the confirmation
    /// button's title; main thread, once.
    fn install_notices(&self, on_open: Box<dyn Fn(Option<String>) + Send + Sync>, open_title: &str);
    /// The confirmation button's title after a language change.
    fn notices_language(&self, open_title: &str);
    /// The app's own `AppleLanguages` (None removes it): AppKit's texts from the next start.
    fn set_apple_languages(&self, language: Option<&str>);
    /// Main thread, after the menu is installed: the keys that keep their character on every layout
    /// (core `shortcuts::literal_ids`), each with its item's title.
    fn literal_menu_keys(&self, keys: &[(String, earendel_shell_core::shortcuts::Literal)]);
    /// Main thread, after the menu is installed: the item titled `.0` becomes the ⌥ alternate of the
    /// one before it, with ⌥⌘ and the key `.1`.
    fn alternate_menu_items(&self, items: &[(String, &'static str)]);
    /// Main thread: whether the app is hidden (⌘H).
    fn app_hidden(&self) -> bool;
    /// Main thread: hides the app again with `window` (an NSWindow pointer) among the windows ⌘H brings back.
    fn hide_app_keeping(&self, window: *mut std::ffi::c_void);
    /// Main thread: Backspace (and ⇧Backspace) outside a text field no longer moves `webview` (a WKWebView
    /// pointer) back or forward in its history. False when this WebKit has no such switch.
    fn no_backspace_back(&self, webview: *mut std::ffi::c_void) -> bool;
    /// The following calls block: never on the main thread.
    /// Asks for the permission (a system prompt the first time only).
    fn authorize_notices(&self) -> Result<bool, String>;
    fn notice_settings(&self) -> Option<NoticeSettings>;
    fn post_notice(&self, notice: &NoticeRequest) -> Result<(), String>;
    /// Ids now in the Notification Centre.
    fn delivered_notices(&self) -> Vec<String>;
    /// The system's notification settings for this app.
    fn open_notification_settings(&self) -> Result<(), String>;
}

/// Fonts as the pages list them: Nerd Fonts first (the terminal's icons need one), then by name.
pub fn order_fonts(mut families: Vec<String>) -> Vec<String> {
    families.sort_by_key(|f| (!f.contains("Nerd Font"), f.to_lowercase()));
    families.dedup();
    families
}

/// Only links a person can open in a browser or mail app; never `file:` or custom schemes.
pub fn external_url_allowed(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
}

#[cfg(test)]
mod tests {
    use super::{external_url_allowed, order_fonts};

    #[test]
    fn nerd_fonts_come_first() {
        let fonts = vec!["Menlo".to_string(), "JetBrainsMono Nerd Font".into(), "courier".into(), "Hack Nerd Font".into(), "Menlo".into()];
        assert_eq!(order_fonts(fonts), ["Hack Nerd Font", "JetBrainsMono Nerd Font", "courier", "Menlo"]);
    }

    #[test]
    fn only_web_and_mail_links_open_outside() {
        assert!(external_url_allowed("https://earendel.app"));
        assert!(external_url_allowed("mailto:a@b.c"));
        assert!(!external_url_allowed("file:///etc/passwd"));
        assert!(!external_url_allowed("javascript:alert(1)"));
        assert!(!external_url_allowed("x-apple.systempreferences:"));
    }
}
