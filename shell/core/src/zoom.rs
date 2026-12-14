//! The interface scale: one scale, the page's (coordinator and founder, 2026-12-04). View › Zoom In, Zoom
//! Out and Actual Size (⌘+ ⌘− ⌘0) step the host's `/preferences` EarendelInterfaceScale through the Swift
//! app's scales (`AppearanceSettings.interfaceScales`), as Settings › Appearance does; the page draws it
//! (body zoom) on `preferences.updated`. The webview's own zoom stays at 1: two scales multiplied (⌘+ to
//! 125 with the page at 110 drew 137.5 %). 110 % unless the person chose one (founder, 2026-12-04).

use serde_json::{json, Value};

pub const STEPS: [u32; 6] = [90, 100, 110, 125, 150, 175];
pub const ACTUAL: u32 = 110;
pub const KEY: &str = "EarendelInterfaceScale";

/// The step a menu item leads to from `percent` (any value, e.g. an old file's).
pub fn step(percent: u32, direction: i8) -> u32 {
    match direction {
        d if d > 0 => STEPS.iter().copied().find(|s| *s > percent).unwrap_or(STEPS[STEPS.len() - 1]),
        d if d < 0 => STEPS.iter().rev().copied().find(|s| *s < percent).unwrap_or(STEPS[0]),
        _ => ACTUAL,
    }
}

/// One of the steps, or None.
pub fn valid(percent: u32) -> Option<u32> {
    STEPS.contains(&percent).then_some(percent)
}

/// The scale in the host's whole `Preferences`: missing or not a step is [`ACTUAL`].
pub fn from_preferences(p: &Value) -> u32 {
    p.get(KEY).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).and_then(valid).unwrap_or(ACTUAL)
}

/// The PATCH body that sets it, None for a value that is not a step.
pub fn patch(percent: u32) -> Option<Value> {
    valid(percent).map(|p| json!({ (KEY): p }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_size_is_110_and_the_scale_is_the_pages_preference() {
        // Founder, 2026-12-04: 110 % unless chosen; ⌘0 goes back to it.
        assert_eq!(ACTUAL, 110);
        assert_eq!(step(150, 0), 110);
        // The one scale is /preferences EarendelInterfaceScale: missing or not a step is 110.
        assert_eq!(from_preferences(&serde_json::json!({"EarendelInterfaceScale": 125})), 125);
        assert_eq!(from_preferences(&serde_json::json!({"EarendelInterfaceScale": 120})), 110);
        assert_eq!(from_preferences(&serde_json::json!({})), 110);
        assert_eq!(patch(150), Some(serde_json::json!({"EarendelInterfaceScale": 150})));
        assert_eq!(patch(120), None);
    }

    #[test]
    fn the_menu_steps_through_the_scales() {
        assert_eq!(step(100, 1), 110);
        assert_eq!(step(110, 1), 125);
        assert_eq!(step(175, 1), 175);
        assert_eq!(step(100, -1), 90);
        assert_eq!(step(90, -1), 90);
        assert_eq!(step(150, 0), 110);
        // A value between steps goes to the next one in that direction.
        assert_eq!(step(120, 1), 125);
        assert_eq!(step(120, -1), 110);
    }
}
