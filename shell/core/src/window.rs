//! The window's place and its title bar (WindowChrome.swift): a saved frame brought back inside the
//! screen (`fitWindowFrame`, N1.29) and the title bar's double-click as System Settings › Desktop & Dock
//! says (`AppleActionOnDoubleClick`, N1.28). Logical points; the arithmetic is the same whether y grows
//! up (AppKit) or down (Tauri).

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect { x, y, width, height }
    }

    /// The area shared with `other` (0 when apart).
    pub fn overlap(&self, other: &Rect) -> f64 {
        let w = (self.x + self.width).min(other.x + other.width) - self.x.max(other.x);
        let h = (self.y + self.height).min(other.y + other.height) - self.y.max(other.y);
        if w > 0.0 && h > 0.0 {
            w * h
        } else {
            0.0
        }
    }
}

/// The frame brought back inside the screen's visible area: a frame larger than the screen (or on a
/// screen no longer there) shrinks and moves in, never below `minimum` (unless the screen is smaller).
pub fn fit(frame: Rect, visible: Option<Rect>, minimum: (f64, f64)) -> Rect {
    let Some(v) = visible.filter(|v| v.width > 0.0 && v.height > 0.0) else { return frame };
    let width = frame.width.min(v.width).max(minimum.0.min(v.width));
    let height = frame.height.min(v.height).max(minimum.1.min(v.height));
    Rect {
        x: frame.x.max(v.x).min(v.x + v.width - width),
        y: frame.y.max(v.y).min(v.y + v.height - height),
        width,
        height,
    }
}

/// The screen a frame is mostly on, else the first (the main one).
pub fn screen_for(frame: &Rect, screens: &[Rect]) -> Option<Rect> {
    screens.iter().copied().filter(|s| s.overlap(frame) > 0.0).max_by(|a, b| a.overlap(frame).total_cmp(&b.overlap(frame))).or_else(|| screens.first().copied())
}

/// What a double-click on the title bar does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleAction {
    Zoom,
    Minimize,
    None,
}

/// `AppleActionOnDoubleClick` as the Swift app reads it: "Minimize", "None", anything else (or unset,
/// the system default «Zoom»/«Fill») zooms.
pub fn title_double_click(setting: Option<&str>) -> TitleAction {
    match setting {
        Some("Minimize") => TitleAction::Minimize,
        Some("None") => TitleAction::None,
        _ => TitleAction::Zoom,
    }
}

/// The setup window (founder, 2026-12-07): a fixed size, centred, that moves but does not resize, zoom or go
/// full screen (it may be minimised) while setup runs.
pub const SETUP_SIZE: (f64, f64) = (900.0, 680.0);

/// Centre setup before showing it. On a display change only adjust a size that needs to change,
/// keeping the dragged position as far as the new work area permits.
pub fn setup_frame(visible: Rect, current: Option<Rect>) -> Option<Rect> {
    if !(visible.width > 0.0 && visible.height > 0.0) {
        return None;
    }
    let centred = handover_frame(SETUP_SIZE, visible);
    let Some(frame) = current else { return Some(centred) };
    if (frame.width - centred.width).abs() < 0.5 && (frame.height - centred.height).abs() < 0.5 {
        return None;
    }
    Some(fit(Rect::new(frame.x, frame.y, centred.width, centred.height), Some(visible), SETUP_SIZE))
}

/// The work window's size when none was saved, and the least it may be resized to.
pub const WORK_SIZE: (f64, f64) = (1280.0, 820.0);
pub const MIN_SIZE: (f64, f64) = (800.0, 560.0);

/// A display may have less room than the normal chat minimum on just one axis.
pub fn work_minimum(visible: Option<Rect>) -> (f64, f64) {
    work_size_on(MIN_SIZE, visible.map(|v| (v.width, v.height)))
}

/// Apply the same limits on read and write. A temporary fit below the normal minimum is
/// never a replacement for the user's preferred size, even on a later move or resize event.
pub fn valid_work_size((width, height): (f64, f64)) -> bool {
    (MIN_SIZE.0..=10_000.0).contains(&width) && (MIN_SIZE.1..=10_000.0).contains(&height)
}

/// The size the window takes when the chat opens: the last one saved, else `WORK_SIZE`.
pub fn work_size(saved: Option<(f64, f64)>) -> (f64, f64) {
    saved.unwrap_or(WORK_SIZE)
}

/// Setup may move to another display before chat opens. Discard a temporary below-minimum
/// fit from the screen used at launch, retaining the usual fitted size on ordinary screens.
pub fn handover_size(fitted: (f64, f64), saved: Option<(f64, f64)>) -> (f64, f64) {
    if valid_work_size(fitted) { fitted } else { work_size(saved) }
}

/// The work window's frame at the handover: the size fitted to the visible area of the screen the window
/// is on, centred in it. Worked out here, not read back from the window: a resize is applied later on the
/// main thread, so the window still answers 900 × 680 at that moment (live rc, 2026-12-07).
pub fn handover_frame(size: (f64, f64), visible: Rect) -> Rect {
    let (width, height) = work_size_on(size, Some((visible.width, visible.height)));
    Rect::new(visible.x + (visible.width - width) / 2.0, visible.y + (visible.height - height) / 2.0, width, height)
}

/// The work size on the screen the window is on at the handover: a size saved on a larger screen comes
/// down to this one's visible area, never below `MIN_SIZE` (unless the screen is smaller).
pub fn work_size_on(size: (f64, f64), visible: Option<(f64, f64)>) -> (f64, f64) {
    let r = fit(Rect::new(0.0, 0.0, size.0, size.1), visible.map(|(w, h)| Rect::new(0.0, 0.0, w, h)), MIN_SIZE);
    (r.width, r.height)
}

/// Whether the window is still the setup window. It starts so when it opens on the setup page and stops
/// once, at the handover to the chat; it never goes back. While it is, its frame is not saved: the next
/// work window opens at the last work size, never at 900 × 680.
#[derive(Debug)]
pub struct Stage(std::sync::atomic::AtomicBool);

impl Stage {
    pub fn new(setup: bool) -> Stage {
        Stage(std::sync::atomic::AtomicBool::new(setup))
    }

    pub fn is_setup(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// True the one time the setup window becomes the work window.
    pub fn hand_over(&self) -> bool {
        self.0.swap(false, std::sync::atomic::Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_frame_comes_back_inside_the_screen() {
        // WorkspaceCheck.frameChecks: final22, a 1646 pt frame on a 1280 pt screen.
        let screen = Rect::new(0.0, 25.0, 1280.0, 775.0);
        let minimum = (760.0, 650.0);
        assert_eq!(fit(Rect::new(120.0, 40.0, 1646.0, 900.0), Some(screen), minimum), Rect::new(0.0, 25.0, 1280.0, 775.0), "too large: shrinks into the screen");
        assert_eq!(fit(Rect::new(900.0, 500.0, 1000.0, 700.0), Some(screen), minimum), Rect::new(280.0, 100.0, 1000.0, 700.0), "off the edge: moves in, keeps its size");
        let inside = Rect::new(100.0, 60.0, 1100.0, 700.0);
        assert_eq!(fit(inside, Some(screen), minimum), inside, "a frame that fits stays as it is");
        let gone = fit(Rect::new(3000.0, 2000.0, 1646.0, 900.0), Some(screen), minimum);
        assert!(gone.width == 1280.0 && gone.x >= 0.0 && gone.y >= 25.0 && gone.x + gone.width <= 1280.0 && gone.y + gone.height <= 800.0, "a frame on a screen that is gone comes back: {gone:?}");
        let small = fit(Rect::new(0.0, 0.0, 400.0, 300.0), Some(screen), minimum);
        assert!(small.width == 760.0 && small.height == 650.0, "never below the minimum: {small:?}");
        assert_eq!(fit(inside, None, minimum), inside, "no screen known: unchanged");
    }

    #[test]
    fn the_screen_a_frame_is_mostly_on() {
        let laptop = Rect::new(0.0, 0.0, 1512.0, 949.0);
        let display = Rect::new(-200.0, -1440.0, 2560.0, 1415.0);
        assert_eq!(screen_for(&Rect::new(100.0, -900.0, 1200.0, 800.0), &[laptop, display]), Some(display));
        assert_eq!(screen_for(&Rect::new(100.0, 100.0, 1200.0, 800.0), &[laptop, display]), Some(laptop));
        assert_eq!(screen_for(&Rect::new(9000.0, 9000.0, 1200.0, 800.0), &[laptop, display]), Some(laptop), "on no screen: the main one");
        assert_eq!(screen_for(&laptop, &[]), None);
    }

    #[test]
    fn the_title_bar_double_click_follows_the_system_setting() {
        assert_eq!(title_double_click(Some("Minimize")), TitleAction::Minimize);
        assert_eq!(title_double_click(Some("None")), TitleAction::None);
        assert_eq!(title_double_click(Some("Maximize")), TitleAction::Zoom);
        assert_eq!(title_double_click(Some("Fill")), TitleAction::Zoom);
        assert_eq!(title_double_click(None), TitleAction::Zoom, "unset: the system default zooms");
    }

    #[test]
    fn setup_centres_in_the_work_area_even_below_the_chat_minimum() {
        let desktop = Rect::new(72.0, 38.0, 1368.0, 862.0);
        assert_eq!(setup_frame(desktop, None), Some(Rect::new(306.0, 129.0, 900.0, 680.0)));
        let short = Rect::new(-1280.0, 24.0, 1280.0, 628.0);
        assert_eq!(setup_frame(short, None), Some(Rect::new(-1090.0, 24.0, 900.0, 628.0)));
        let small = Rect::new(120.0, -580.0, 736.0, 516.0);
        assert_eq!(setup_frame(small, None), Some(small));
        assert_eq!(setup_frame(Rect::new(0.0, 0.0, 0.0, 0.0), None), None);
    }

    #[test]
    fn moving_setup_preserves_a_drag_and_restores_its_size_on_a_larger_screen() {
        let short = Rect::new(-1280.0, 24.0, 1280.0, 628.0);
        let moved = Rect::new(-1190.0, 36.0, 900.0, 680.0);
        let resized = setup_frame(short, Some(moved)).unwrap();
        assert_eq!(resized, Rect::new(-1190.0, 24.0, 900.0, 628.0));
        assert_eq!(setup_frame(short, Some(resized)), None);
        let large = Rect::new(0.0, 24.0, 1440.0, 820.0);
        let moved_back = Rect::new(150.0, 80.0, 900.0, 628.0);
        assert_eq!(setup_frame(large, Some(moved_back)), Some(Rect::new(150.0, 80.0, 900.0, 680.0)));
        assert_eq!(setup_frame(large, Some(Rect::new(-50.0, 60.0, 900.0, 680.0))), None);
    }

    #[test]
    fn chat_minimum_fits_each_axis_and_small_screens_keep_the_saved_preference() {
        let saved = (1160.0, 742.0);
        for (area, minimum) in [
            (Rect::new(120.0, -580.0, 736.0, 516.0), (736.0, 516.0)),
            (Rect::new(0.0, 24.0, 1280.0, 520.0), (800.0, 520.0)),
            (Rect::new(-720.0, 36.0, 720.0, 940.0), (720.0, 560.0)),
        ] {
            let frame = handover_frame(saved, area);
            assert_eq!(work_minimum(Some(area)), minimum);
            assert!(minimum.0 <= frame.width && minimum.1 <= frame.height);
            assert!(!valid_work_size((frame.width, frame.height)), "temporary fit must not replace window.json");
        }
        let desktop = Rect::new(0.0, 24.0, 1440.0, 860.0);
        let back = handover_frame(saved, desktop);
        assert_eq!(work_minimum(Some(desktop)), MIN_SIZE);
        assert_eq!((back.width, back.height), saved);
        assert!(valid_work_size(saved) && valid_work_size(MIN_SIZE));
        assert_eq!(work_minimum(None), MIN_SIZE);
        assert_eq!(work_minimum(Some(Rect::new(0.0, 0.0, 0.0, 0.0))), MIN_SIZE);
    }

    #[test]
    fn setup_moved_before_handover_keeps_the_preference_from_before_a_temporary_fit() {
        let saved = Some((1160.0, 742.0));
        let tiny = (736.0, 516.0);
        let desktop = Rect::new(0.0, 24.0, 1440.0, 860.0);
        let restored = handover_frame(handover_size(tiny, saved), desktop);
        assert_eq!((restored.width, restored.height), saved.unwrap());
        assert_eq!(handover_size(tiny, None), WORK_SIZE);
        assert_eq!(handover_size((1100.0, 720.0), saved), (1100.0, 720.0), "normal fitting is unchanged");
    }

    #[test]
    fn the_setup_window_hands_over_once_to_the_work_size() {
        assert_eq!(SETUP_SIZE, (900.0, 680.0));
        assert!(SETUP_SIZE.0 >= MIN_SIZE.0 && SETUP_SIZE.1 >= MIN_SIZE.1);
        assert_eq!(work_size(None), (1280.0, 820.0), "nothing saved: 1280 × 820");
        assert_eq!(work_size(Some((1900.0, 1180.0))), (1900.0, 1180.0), "the last saved size");
        let stage = Stage::new(true);
        assert!(stage.is_setup(), "opens as the setup window: its frame is not saved");
        assert!(stage.hand_over(), "the chat's page: the window grows");
        assert!(!stage.is_setup());
        assert!(!stage.hand_over(), "only once: a reload of the chat leaves the person's size alone");
        assert_eq!(work_size_on((1900.0, 1180.0), Some((1512.0, 949.0))), (1512.0, 949.0), "saved on a larger screen: this one's area");
        assert_eq!(work_size_on((1100.0, 700.0), Some((1512.0, 949.0))), (1100.0, 700.0), "fits: unchanged");
        assert_eq!(work_size_on((1280.0, 820.0), None), (1280.0, 820.0), "no screen known: unchanged");
        let laptop = Rect::new(0.0, 39.0, 2056.0, 1290.0);
        assert_eq!(handover_frame((1280.0, 820.0), laptop), Rect::new(388.0, 274.0, 1280.0, 820.0), "centred for the work size, not for 900");
        let display = Rect::new(-232.0, -1440.0, 2560.0, 1440.0);
        assert_eq!(handover_frame((3000.0, 1600.0), display), Rect::new(-232.0, -1440.0, 2560.0, 1440.0), "larger than the screen: fills it");
        let direct = Stage::new(false);
        assert!(!direct.is_setup() && !direct.hand_over(), "no setup page: the work window from the start");
    }
}
