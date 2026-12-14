//! macOS's Accessibility and Screen Recording permissions for `use_app`, asked by the app itself.
//!
//! The host (a helper with no window, detached from the app) cannot raise macOS's dialogs: on
//! 2026-12-10 tccd answered its requests «Service kTCCServiceScreenCapture does not allow prompting;
//! returning denied» and only checked Accessibility, so no dialog showed and Earendel was not added to
//! either list. The app, whose window the person sees, asks instead: when a job needs the tool and a
//! permission is missing, the host writes [`REQUEST_FILE`] in the driver's folder, and the app takes it
//! and asks (founder 2026-12-10: Earendel is added to the lists by macOS's own dialog, never by hand).
//! Settings › Capacità asks again with a button that also opens the right pane.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::AppHandle;

/// The host's request, in `<support>/cua-driver/` (the host's `earendel_job::app_use::REQUEST_FILE`).
pub const REQUEST_FILE: &str = "ask-permissions";

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Grants {
    pub accessibility: bool,
    pub screen_recording: bool,
}

pub fn request_path(support: &Path) -> PathBuf {
    support.join("cua-driver").join(REQUEST_FILE)
}

/// Takes the host's request: true when there was one, which is then gone.
pub fn take_request(support: &Path) -> bool {
    std::fs::remove_file(request_path(support)).is_ok()
}

/// The pane of System Settings for the first permission missing; None when both are allowed.
pub fn pane(grants: Grants) -> Option<&'static str> {
    if !grants.accessibility {
        Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
    } else if !grants.screen_recording {
        Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
    } else {
        None
    }
}

/// Watches for the host's request every second and asks on the main thread.
pub fn watch(app: AppHandle, support: PathBuf) {
    std::thread::spawn(move || loop {
        if take_request(&support) {
            eprintln!("[earendel-shell] use_app: the host asked for macOS's permissions; asking");
            let _ = app.run_on_main_thread(|| {
                let after = system::ask();
                eprintln!("[earendel-shell] use_app: permissions now {after:?}");
            });
        }
        std::thread::sleep(Duration::from_secs(1));
    });
}

/// What Earendel is allowed now, asking nothing (Settings › Capacità).
#[tauri::command]
pub fn app_permissions() -> Grants {
    system::granted()
}

/// Asks macOS for what is missing (its dialogs put Earendel in both lists), then opens the pane of the
/// first one still missing (Settings › Capacità's button).
#[tauri::command]
pub fn ask_app_permissions(app: AppHandle) -> Result<Grants, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(system::ask());
    })
    .map_err(|e| e.to_string())?;
    let after = rx.recv_timeout(Duration::from_secs(10)).map_err(|e| e.to_string())?;
    if let Some(url) = pane(after) {
        std::process::Command::new("/usr/bin/open").arg(url).status().map_err(|e| e.to_string())?;
    }
    Ok(after)
}

#[cfg(target_os = "macos")]
mod system {
    use super::Grants;
    use std::ffi::c_void;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
        static kAXTrustedCheckOptionPrompt: *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFBooleanTrue: *const c_void;
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
        fn CFDictionaryCreate(allocator: *const c_void, keys: *const *const c_void, values: *const *const c_void, count: isize, key_callbacks: *const c_void, value_callbacks: *const c_void) -> *const c_void;
        fn CFRelease(value: *const c_void);
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGRequestScreenCaptureAccess() -> bool;
        fn CGPreflightScreenCaptureAccess() -> bool;
    }

    pub fn granted() -> Grants {
        // SAFETY: two read-only queries of macOS's permission database.
        unsafe { Grants { accessibility: AXIsProcessTrusted(), screen_recording: CGPreflightScreenCaptureAccess() } }
    }

    /// macOS's dialogs for what is missing, from the app's own process; what is allowed after.
    pub fn ask() -> Grants {
        let before = granted();
        // SAFETY: Apple's C functions with their documented constants; the dictionary is released.
        unsafe {
            if !before.accessibility {
                let keys = [kAXTrustedCheckOptionPrompt];
                let values = [kCFBooleanTrue];
                let options = CFDictionaryCreate(std::ptr::null(), keys.as_ptr(), values.as_ptr(), 1, &kCFTypeDictionaryKeyCallBacks as *const c_void, &kCFTypeDictionaryValueCallBacks as *const c_void);
                AXIsProcessTrustedWithOptions(options);
                if !options.is_null() {
                    CFRelease(options);
                }
            }
            if !before.screen_recording {
                CGRequestScreenCaptureAccess();
            }
        }
        granted()
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::Grants;
    pub fn granted() -> Grants {
        Grants { accessibility: false, screen_recording: false }
    }
    pub fn ask() -> Grants {
        granted()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hosts_request_is_taken_once_from_the_drivers_folder() {
        let dir = std::env::temp_dir().join(format!("earendel-perm-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("cua-driver")).unwrap();
        assert!(!take_request(&dir), "no request, nothing taken");
        std::fs::write(dir.join("cua-driver").join(REQUEST_FILE), "accessibility screen_recording\n").unwrap();
        assert!(take_request(&dir));
        assert!(!take_request(&dir), "taken once");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_pane_opened_is_the_first_permission_missing() {
        let g = |a, s| Grants { accessibility: a, screen_recording: s };
        assert!(pane(g(false, false)).unwrap().ends_with("Privacy_Accessibility"));
        assert!(pane(g(true, false)).unwrap().ends_with("Privacy_ScreenCapture"));
        assert_eq!(pane(g(true, true)), None);
    }
}
