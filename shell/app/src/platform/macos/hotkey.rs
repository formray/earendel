//! Quick Entry's global key with Carbon, as the Swift app registered it (`CarbonHotKeyRegistrar`):
//! RegisterEventHotKey gives the raw status, so another app's key (`eventHotKeyExistsErr`) is told
//! apart from other errors and logged. Also macOS's own shortcuts (`CopySymbolicHotKeys`, System
//! Settings › Keyboard › Shortcuts) and the app the person was in, to give the keyboard back to it.
//! Everything here runs on the main thread (Carbon's event target is the application's).

use earendel_shell_core::quick_entry::{Registrar, Shortcut};
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

type CFTypeRef = *const c_void;

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(target: *mut c_void, handler: Handler, count: u32, list: *const EventTypeSpec, user_data: *mut c_void, out: *mut *mut c_void) -> i32;
    fn RegisterEventHotKey(code: u32, modifiers: u32, id: EventHotKeyID, target: *mut c_void, options: u32, out: *mut *mut c_void) -> i32;
    fn UnregisterEventHotKey(hot_key: *mut c_void) -> i32;
    fn CopySymbolicHotKeys(out: *mut CFTypeRef) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayGetCount(array: CFTypeRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
    fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFNumberGetValue(number: CFTypeRef, kind: isize, out: *mut c_void) -> bool;
    fn CFBooleanGetValue(boolean: CFTypeRef) -> bool;
    fn CFGetTypeID(value: CFTypeRef) -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFStringCreateWithCString(alloc: CFTypeRef, text: *const std::ffi::c_char, encoding: u32) -> CFTypeRef;
    fn CFRelease(value: CFTypeRef);
}

const KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const HOT_KEY_PRESSED: u32 = 5;
const SIGNATURE: u32 = u32::from_be_bytes(*b"EAQE");
const UTF8: u32 = 0x0800_0100;
const SINT64: isize = 4;

/// What the key does (open or close the panel), set once at start-up.
static ACTION: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
/// The one registration (an `EventHotKeyRef`), and whether the handler is installed.
static HOT_KEY: Mutex<Option<usize>> = Mutex::new(None);
static HANDLER: OnceLock<i32> = OnceLock::new();

extern "C" fn pressed(_call: *mut c_void, _event: *mut c_void, _data: *mut c_void) -> i32 {
    eprintln!("[earendel-shell] quick entry: shortcut pressed");
    if let Some(action) = ACTION.get() {
        action();
    }
    0
}

/// Sets what the key does; the first call wins.
pub fn set_action(action: Box<dyn Fn() + Send + Sync>) {
    let _ = ACTION.set(action);
}

/// The app's registrar; on the main thread only.
pub struct Carbon;

impl Registrar for Carbon {
    fn register(&mut self, shortcut: &Shortcut) -> i32 {
        self.unregister();
        let installed = *HANDLER.get_or_init(|| {
            let spec = EventTypeSpec { event_class: KEYBOARD, event_kind: HOT_KEY_PRESSED };
            let mut handler = std::ptr::null_mut();
            // SAFETY: the target is the application's, the spec lives through the call, the handler is a plain fn.
            unsafe { InstallEventHandler(GetApplicationEventTarget(), pressed, 1, &spec, std::ptr::null_mut(), &mut handler) }
        });
        if installed != 0 {
            return installed;
        }
        let mut hot_key = std::ptr::null_mut();
        let id = EventHotKeyID { signature: SIGNATURE, id: 1 };
        // SAFETY: plain values and an out pointer to a local.
        let status = unsafe { RegisterEventHotKey(shortcut.code, shortcut.carbon_modifiers(), id, GetApplicationEventTarget(), 0, &mut hot_key) };
        if status == 0 {
            *HOT_KEY.lock().unwrap() = Some(hot_key as usize);
        }
        status
    }

    fn unregister(&mut self) {
        if let Some(hot_key) = HOT_KEY.lock().unwrap().take() {
            // SAFETY: a ref RegisterEventHotKey returned and nobody unregistered yet.
            unsafe { UnregisterEventHotKey(hot_key as *mut c_void) };
        }
    }
}

fn cf_string(text: &str) -> CFTypeRef {
    let c = std::ffi::CString::new(text).unwrap();
    // SAFETY: a NUL-terminated UTF-8 string; the caller releases the result.
    unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) }
}

fn number(dict: CFTypeRef, key: CFTypeRef) -> Option<i64> {
    // SAFETY: `dict` is a CFDictionary from CopySymbolicHotKeys; the value is checked before reading.
    unsafe {
        let value = CFDictionaryGetValue(dict, key);
        let mut out: i64 = 0;
        (!value.is_null() && CFNumberGetValue(value, SINT64, (&mut out as *mut i64).cast())).then_some(out)
    }
}

/// The enabled shortcuts of macOS (Spotlight, input sources, Mission Control…).
pub fn system_shortcuts() -> Vec<Shortcut> {
    let mut array: CFTypeRef = std::ptr::null();
    // SAFETY: CopySymbolicHotKeys hands back a CFArray of CFDictionaries we own and release below.
    unsafe {
        if CopySymbolicHotKeys(&mut array) != 0 || array.is_null() {
            return Vec::new();
        }
        let (code_key, modifiers_key, enabled_key) = (cf_string("kHISymbolicHotKeyCode"), cf_string("kHISymbolicHotKeyModifiers"), cf_string("kHISymbolicHotKeyEnabled"));
        let mut out = Vec::new();
        for i in 0..CFArrayGetCount(array) {
            let entry = CFArrayGetValueAtIndex(array, i);
            let enabled = CFDictionaryGetValue(entry, enabled_key);
            let on = if enabled.is_null() {
                true
            } else if CFGetTypeID(enabled) == CFBooleanGetTypeID() {
                CFBooleanGetValue(enabled)
            } else {
                number(entry, enabled_key).is_none_or(|n| n != 0)
            };
            if let (true, Some(code), Some(modifiers)) = (on, number(entry, code_key), number(entry, modifiers_key)) {
                if (0..128).contains(&code) {
                    out.push(Shortcut::from_carbon(code as u32, modifiers as u32));
                }
            }
        }
        for key in [code_key, modifiers_key, enabled_key, array] {
            CFRelease(key);
        }
        out
    }
}

/// The app in front now, when it is not this one: the panel gives it the keyboard back on closing.
pub fn frontmost_other_app() -> Option<i32> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    // SAFETY: NSWorkspace's shared instance and its frontmost application, both valid while used here.
    unsafe {
        let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: *mut AnyObject = msg_send![workspace, frontmostApplication];
        if app.is_null() {
            return None;
        }
        let pid: i32 = msg_send![app, processIdentifier];
        (pid != std::process::id() as i32).then_some(pid)
    }
}

/// Makes `pid` the active app again (it was in front when the panel opened).
pub fn activate(pid: i32) {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    // SAFETY: a running application looked up by pid; nil when it quit meanwhile.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid];
        if !app.is_null() {
            let _: bool = msg_send![app, activateWithOptions: 0usize];
        }
    }
}
