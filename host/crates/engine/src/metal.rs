//! What macOS declares the GPU may hold: Metal's `recommendedMaxWorkingSetSize` for the default device.
//! llama-server reads the same figure (its router's measure reports it as MTL0 `total`: 55,662,788,608
//! bytes on the 64 GiB M2 Max with macOS 27, 2026-12-11), but the engine needs it before the router
//! starts: the memory plan, the model each level takes and the downloads are decided first.

use std::ffi::{c_char, c_void};

#[link(name = "Metal", kind = "framework")]
extern "C" {
    fn MTLCreateSystemDefaultDevice() -> *mut c_void;
}

// CoreGraphics is linked so that a command-line process gets the default device (Metal returns none
// to a process that never linked a framework that opens a display connection on some macOS versions).
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {}

#[link(name = "objc")]
extern "C" {
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
    fn objc_release(obj: *mut c_void);
}

/// Bytes Metal recommends the GPU's working set stay within on this Mac; `None` without a Metal device.
pub fn recommended_max_working_set_bytes() -> Option<u64> {
    unsafe {
        let device = MTLCreateSystemDefaultDevice();
        if device.is_null() {
            return None;
        }
        let sel = sel_registerName(c"recommendedMaxWorkingSetSize".as_ptr());
        // objc_msgSend called with the method's own signature: (id, SEL) -> uint64_t.
        let send: unsafe extern "C" fn(*mut c_void, *mut c_void) -> u64 = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let bytes = send(device, sel);
        objc_release(device);
        (bytes > 0).then_some(bytes)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_mac_declares_a_working_set_below_its_memory() {
        let bytes = super::recommended_max_working_set_bytes().expect("a Mac with Apple silicon has a Metal device");
        let ram: u64 = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "hw.memsize"]).output().ok()
            .and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.trim().parse().ok()).unwrap();
        assert!(bytes > ram / 2 && bytes < ram, "{bytes} of {ram}");
    }
}
