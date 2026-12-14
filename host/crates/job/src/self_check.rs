//! The self-check instruction (founder 2026-12-10, «Hermes's whole self-verification loop», a Capacità
//! switch on by default): before finish the job uses what it built as the person will (runs it, opens
//! its page or window with the tool offered), compares it with the request, fixes what differs and
//! uses it again after each fix, also once on an input the request implies. It replaces the opening's
//! «Passing runs are enough» (live test 2026-11-30: 34 minutes on cases nobody asked for); off, the
//! opening is that text byte for byte. Its time cost is measured with Qwen4 afterwards (founder).
//! Generic on purpose: no request's own content, never a verdict of the host.

/// The variable that decides for a job outside the app (the bench, an A/B), else the app's setting.
pub const SWITCH: &str = "EARENDEL_SELF_CHECK";
/// The key in developer-settings.json and the Capacità row's id: absent means on, `false` off.
pub const KEY: &str = "self_check";

/// The sentence of the opening it replaces ([`crate::harness_rules::OPENING_CASES`]).
pub const PASSING: &str = "Passing runs are enough: once the program has run on the request's examples (or on\none realistic sample when the request gives none) and its checks passed, call finish\nin that turn. Do not run again what already passed on unchanged files, and do not\nbuild tests for cases the request does not name: the person asks for them in the chat.\n";
/// What the job reads in its place: never longer.
pub const CHECKED: &str = "Before finish, use it as the person will: run it, or open its page or window with the\ntool offered, and compare what it does with what was asked. Fix what differs and use\nit again after each fix, also once on an input the request implies but does not show\n(empty, wrong, at a limit). Your summary says what you ran and what it showed.\n";

/// The job's default: on unless `EARENDEL_SELF_CHECK` says off (the app passes its setting).
pub fn from_env() -> bool {
    crate::app_use::switch_on(std::env::var(SWITCH).ok().as_deref())
}

/// The opening with the self-check sentence in place of «Passing runs are enough».
pub fn opening(system: &str) -> String {
    system.replacen(PASSING, CHECKED, 1)
}
