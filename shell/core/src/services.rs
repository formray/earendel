//! The services behind the chat while it is open (N3.6, the Swift app's `ServiceWatch`, `EngineWatch`
//! and `ServiceRecovery` in ArcActivity.swift, with ArcActivityCheck's cases as the tests below).
//! Audit 2026-11-29: a host or chat that died mid-session went unseen. The app polls the host's health
//! line (`GET /earendel/task-loop`) and the engine (`GET /api/version`) every 5 s, feeds the replies,
//! the page's loads and the restarts' ends here, and performs what comes back: a banner over the chat,
//! a restart (the whole setup, or the engine alone) or a reload of the chat.

use serde::Serialize;

/// Polls that may miss in a row before it counts (about 15 s at 5 s each: a sleep, a busy Mac).
pub const DOWN_AFTER: u32 = 3;
/// Restarts tried by themselves in one outage; then the banner keeps the reason and «Try again».
pub const AUTOMATIC_RESTARTS: u32 = 3;

/// What a run of health polls says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceEvent {
    /// 503 three times: the host lives, the chat behind it does not.
    ChatDown,
    /// Nothing listens on the host's port three times.
    HostDown,
    /// No answer (timeouts, other codes) three times: maybe only busy.
    HostSilent,
    /// Both answer again after one of the above.
    Back,
}

/// Turns health replies (status code, 0 for none; `refused` when the connection was refused) into
/// what the window shows.
#[derive(Clone, Debug, Default)]
pub struct ServiceWatch {
    refusals: u32,
    silences: u32,
    chat_misses: u32,
    alarm: Option<ServiceEvent>,
    repeat_due: bool,
}

impl ServiceWatch {
    /// The state last reported; None while everything answers.
    pub fn alarm(&self) -> Option<ServiceEvent> {
        self.alarm
    }

    /// After a restart that failed: count again from zero and report the same state again when due.
    pub fn rearm(&mut self) {
        (self.refusals, self.silences, self.chat_misses) = (0, 0, 0);
        self.repeat_due = true;
    }

    /// The event when the state changes, None otherwise.
    pub fn observe(&mut self, code: u16, refused: bool) -> Option<ServiceEvent> {
        match code {
            200 => {
                (self.refusals, self.silences, self.chat_misses) = (0, 0, 0);
                self.repeat_due = false;
                self.alarm.take().map(|_| ServiceEvent::Back)
            }
            503 => {
                (self.refusals, self.silences) = (0, 0);
                self.chat_misses += 1;
                self.raise(ServiceEvent::ChatDown, self.chat_misses >= DOWN_AFTER)
            }
            _ => {
                self.chat_misses = 0;
                // Down only when every miss of the streak was a refusal: nothing listens at all. A host
                // already called silent that now refuses starts a fresh count of refusals.
                if refused && self.alarm == Some(ServiceEvent::HostSilent) && self.silences > 0 {
                    (self.refusals, self.silences) = (0, 0);
                }
                if refused && self.silences == 0 {
                    self.refusals += 1;
                    return self.raise(ServiceEvent::HostDown, self.refusals >= DOWN_AFTER);
                }
                self.silences += 1;
                self.raise(ServiceEvent::HostSilent, self.refusals + self.silences >= DOWN_AFTER)
            }
        }
    }

    fn raise(&mut self, event: ServiceEvent, due: bool) -> Option<ServiceEvent> {
        if !due || (self.alarm == Some(event) && !self.repeat_due) {
            return None;
        }
        self.alarm = Some(event);
        self.repeat_due = false;
        Some(event)
    }
}

/// The model engine at each poll. Only a refused connection counts: an engine loading a model may
/// answer late, and a late engine is never a dead one.
#[derive(Clone, Debug, Default)]
pub struct EngineWatch {
    refusals: u32,
    repeat_due: bool,
    down: bool,
}

impl EngineWatch {
    pub fn down(&self) -> bool {
        self.down
    }

    /// Some(true) when the engine went down (or is due again after `rearm`), Some(false) when it
    /// answers again after that, None otherwise.
    pub fn observe(&mut self, answered: bool, refused: bool) -> Option<bool> {
        if answered {
            self.refusals = 0;
            self.repeat_due = false;
            if !self.down {
                return None;
            }
            self.down = false;
            return Some(false);
        }
        if !refused {
            return None;
        }
        self.refusals += 1;
        if self.refusals < DOWN_AFTER || (self.down && !self.repeat_due) {
            return None;
        }
        self.down = true;
        self.repeat_due = false;
        Some(true)
    }

    pub fn rearm(&mut self) {
        self.refusals = 0;
        self.repeat_due = true;
    }
}

/// What is restarted: the whole setup (only when nothing listens on the host's port) or the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceRestart {
    Services,
    Engine,
}

/// The banner's button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceButton {
    /// «Reload the chat»: the page again, nothing restarted (the host is alive).
    ReloadChat,
    /// «Restart services»: shown only while nothing listens on the host's port.
    RestartServices,
    /// «Try again» after a restart that failed.
    Retry(ServiceRestart),
}

impl ServiceButton {
    /// The page's name for it (bridge `earendel:services`).
    pub fn key(self) -> &'static str {
        match self {
            ServiceButton::ReloadChat => "reloadChat",
            ServiceButton::RestartServices => "restartServices",
            ServiceButton::Retry(_) => "retry",
        }
    }

    pub fn title(self, english: bool) -> &'static str {
        match (self, english) {
            (ServiceButton::ReloadChat, true) => "Reload the chat",
            (ServiceButton::ReloadChat, false) => "Ricarica la chat",
            (ServiceButton::RestartServices, true) => "Restart services",
            (ServiceButton::RestartServices, false) => "Riavvia i servizi",
            (ServiceButton::Retry(_), true) => "Try again",
            (ServiceButton::Retry(_), false) => "Riprova",
        }
    }
}

/// What the app does.
#[derive(Clone, Debug, PartialEq)]
pub enum ServiceAction {
    Show { text: String, button: Option<ServiceButton>, busy: bool },
    Hide,
    Restart(ServiceRestart),
    /// Load the chat again after this many seconds.
    ReloadChat { after: u64 },
}

/// The banner's sentences, Swift's Italian with its English (en.lproj/Localizable.strings).
mod text {
    pub fn chat_restarting(en: bool) -> &'static str {
        if en { "The chat is not answering. Earendel is restarting it." } else { "La chat non risponde. Earendel la sta riavviando." }
    }
    pub fn host_silent(en: bool) -> &'static str {
        if en {
            "Earendel's service is not answering: it may only be busy. Waiting for it to answer; meanwhile you can reload the chat."
        } else {
            "Il servizio di Earendel non risponde: può essere solo occupato. Aspetto che risponda; intanto puoi ricaricare la chat."
        }
    }
    pub fn chat_gave_up(en: bool) -> &'static str {
        if en { "The chat is not answering. Reload it, or quit and reopen Earendel." } else { "La chat non risponde. Ricaricala, o esci e riapri Earendel." }
    }
    pub fn chat_retrying(en: bool) -> &'static str {
        if en { "The chat is not answering. Trying again." } else { "La chat non risponde. Riprovo." }
    }
    pub fn services_failed(en: bool, reason: Option<&str>) -> String {
        match (reason, en) {
            (Some(r), true) => format!("Earendel's services could not be restarted: {r}"),
            (Some(r), false) => format!("Non riesco a riavviare i servizi di Earendel: {r}"),
            (None, true) => "Earendel's services could not be restarted.".into(),
            (None, false) => "Non riesco a riavviare i servizi di Earendel.".into(),
        }
    }
    pub fn engine_failed(en: bool, reason: Option<&str>) -> String {
        match (reason, en) {
            (Some(r), true) => format!("The model engine could not be restarted: {r}"),
            (Some(r), false) => format!("Non riesco a riavviare il motore dei modelli: {r}"),
            (None, true) => "The model engine could not be restarted.".into(),
            (None, false) => "Non riesco a riavviare il motore dei modelli.".into(),
        }
    }
    pub fn tries_again(en: bool) -> &'static str {
        if en { "Earendel tries again by itself in a moment." } else { "Riprovo da solo tra poco." }
    }
    pub fn press_retry(en: bool) -> &'static str {
        if en { "Press Try again, or quit and reopen Earendel." } else { "Premi Riprova, o esci e riapri Earendel." }
    }
    pub fn restarting_services(en: bool) -> &'static str {
        if en { "Restarting Earendel's services…" } else { "Riavvio i servizi di Earendel…" }
    }
    pub fn restarting_engine(en: bool) -> &'static str {
        if en { "The model engine stopped. Restarting it…" } else { "Il motore dei modelli si è fermato. Lo riavvio…" }
    }
}

/// The services behind the chat, decided outside the window so every case is tested. The app feeds
/// it the polls, the page's loads and the restarts' ends, and performs what it returns.
#[derive(Clone, Debug, Default)]
pub struct ServiceRecovery {
    /// The banner's language (the host's settings).
    pub english: bool,
    watch: ServiceWatch,
    engine_watch: EngineWatch,
    restarting: Option<ServiceRestart>,
    button: Option<ServiceButton>,
    page_failures: u32,
    quitting: bool,
    services_tried: u32,
    engine_tried: u32,
    /// The engine's last line (its failure and Try again), shown again when a host alarm clears.
    engine_note: Option<ServiceAction>,
}

impl ServiceRecovery {
    pub fn new(english: bool) -> ServiceRecovery {
        ServiceRecovery { english, ..Default::default() }
    }

    pub fn restarting(&self) -> Option<ServiceRestart> {
        self.restarting
    }

    /// False while a service is reported down, silent or being restarted (Quick Entry waits for it).
    pub fn answering(&self) -> bool {
        self.watch.alarm().is_none() && !self.engine_watch.down() && self.restarting.is_none()
    }

    /// The quit goes ahead: the host and the engine stop on purpose, nothing restarts them.
    pub fn quit(&mut self) {
        self.quitting = true;
    }

    /// A restore stops the host and the chat on purpose: nothing restarts them until it ends.
    pub fn hold(&mut self) {
        self.quitting = true;
    }

    /// The restore ended with nothing changed; `stopped`: it had stopped the host and the chat.
    pub fn release(&mut self, stopped: bool) -> Vec<ServiceAction> {
        self.quitting = false;
        if !stopped || self.restarting.is_some() {
            return vec![];
        }
        self.begin(ServiceRestart::Services)
    }

    /// A poll of the host's health line: its status code (0 for none) and whether it was refused.
    pub fn health(&mut self, code: u16, refused: bool) -> Vec<ServiceAction> {
        if self.quitting || self.restarting.is_some() {
            return vec![];
        }
        let en = self.english;
        let before = self.watch.alarm();
        match self.watch.observe(code, refused) {
            Some(ServiceEvent::ChatDown) => vec![self.show(text::chat_restarting(en), Some(ServiceButton::ReloadChat), false)],
            Some(ServiceEvent::HostSilent) => vec![self.show(text::host_silent(en), Some(ServiceButton::ReloadChat), false)],
            Some(ServiceEvent::HostDown) => {
                if self.services_tried >= AUTOMATIC_RESTARTS {
                    return vec![];
                }
                self.services_tried += 1;
                self.begin(ServiceRestart::Services)
            }
            Some(ServiceEvent::Back) => {
                self.services_tried = 0;
                let mut actions = vec![self.hide()];
                if self.engine_watch.down() {
                    if let Some(ServiceAction::Show { text, button, busy }) = self.engine_note.clone() {
                        actions = vec![self.show(&text, button, busy)];
                    }
                }
                // A host that was only slow left the page working: no reload under the person's work.
                if matches!(before, Some(ServiceEvent::ChatDown | ServiceEvent::HostDown)) || self.page_failures > 0 {
                    actions.push(ServiceAction::ReloadChat { after: 0 });
                }
                actions
            }
            None => vec![],
        }
    }

    /// A poll of the engine's port. While the host is down the setup starts the engine as well.
    pub fn engine(&mut self, answered: bool, refused: bool) -> Vec<ServiceAction> {
        if self.quitting || self.restarting.is_some() || self.watch.alarm() == Some(ServiceEvent::HostDown) {
            return vec![];
        }
        match self.engine_watch.observe(answered, refused) {
            Some(true) => {
                if self.engine_tried >= AUTOMATIC_RESTARTS {
                    return vec![];
                }
                self.engine_tried += 1;
                self.begin(ServiceRestart::Engine)
            }
            Some(false) => {
                self.engine_tried = 0;
                self.engine_note = None;
                if self.watch.alarm().is_none() && self.page_failures == 0 {
                    vec![self.hide()]
                } else {
                    vec![]
                }
            }
            None => vec![],
        }
    }

    pub fn page_loaded(&mut self) -> Vec<ServiceAction> {
        self.page_failures = 0;
        if self.watch.alarm().is_none() && self.restarting.is_none() && !self.engine_watch.down() {
            vec![self.hide()]
        } else {
            vec![]
        }
    }

    pub fn page_failed(&mut self, cancelled: bool) -> Vec<ServiceAction> {
        if cancelled || self.quitting {
            return vec![];
        }
        let en = self.english;
        self.page_failures += 1;
        if self.page_failures > 3 {
            let button = if self.watch.alarm() == Some(ServiceEvent::HostDown) { ServiceButton::RestartServices } else { ServiceButton::ReloadChat };
            return vec![self.show(text::chat_gave_up(en), Some(button), false)];
        }
        let wait = ServiceAction::ReloadChat { after: chat_reload_delay(self.page_failures) };
        if self.restarting.is_none() {
            vec![self.show(text::chat_retrying(en), None, true), wait]
        } else {
            vec![wait]
        }
    }

    /// The restart ended: `reason` is the setup's own failure sentence when it gave one.
    pub fn restart_ended(&mut self, ok: bool, reason: Option<&str>) -> Vec<ServiceAction> {
        let Some(kind) = self.restarting.take() else { return vec![] };
        if self.quitting {
            return vec![];
        }
        let en = self.english;
        if ok {
            self.engine_watch = EngineWatch::default();
            self.engine_tried = 0;
            self.engine_note = None;
            if kind != ServiceRestart::Services {
                return if self.watch.alarm().is_none() && self.page_failures == 0 { vec![self.hide()] } else { vec![] };
            }
            self.watch = ServiceWatch::default();
            self.services_tried = 0;
            self.page_failures = 0;
            return vec![self.hide(), ServiceAction::ReloadChat { after: 0 }];
        }
        let tried = if kind == ServiceRestart::Services { self.services_tried } else { self.engine_tried };
        let failed = if kind == ServiceRestart::Services { text::services_failed(en, reason) } else { text::engine_failed(en, reason) };
        let next = if tried < AUTOMATIC_RESTARTS {
            // Counted again from zero: still down at the next three polls, it is tried again.
            if kind == ServiceRestart::Services {
                self.watch.rearm();
            } else {
                self.engine_watch.rearm();
            }
            text::tries_again(en)
        } else {
            text::press_retry(en)
        };
        let note = self.show(&format!("{failed} {next}"), Some(ServiceButton::Retry(kind)), false);
        if kind == ServiceRestart::Engine {
            self.engine_note = Some(note.clone());
        }
        vec![note]
    }

    /// The banner's button.
    pub fn pressed(&mut self) -> Vec<ServiceAction> {
        if self.quitting || self.restarting.is_some() {
            return vec![];
        }
        let Some(button) = self.button else { return vec![] };
        let host_down = self.watch.alarm() == Some(ServiceEvent::HostDown);
        match button {
            ServiceButton::Retry(ServiceRestart::Services) if host_down => self.begin(ServiceRestart::Services),
            ServiceButton::Retry(ServiceRestart::Engine) if self.engine_watch.down() => self.begin(ServiceRestart::Engine),
            ServiceButton::RestartServices if host_down => self.begin(ServiceRestart::Services),
            _ => {
                // The host is alive (maybe with a job): only the page loads again.
                self.page_failures = 0;
                vec![self.show(text::chat_retrying(self.english), None, true), ServiceAction::ReloadChat { after: 0 }]
            }
        }
    }

    fn begin(&mut self, kind: ServiceRestart) -> Vec<ServiceAction> {
        self.restarting = Some(kind);
        let text = if kind == ServiceRestart::Services { text::restarting_services(self.english) } else { text::restarting_engine(self.english) };
        vec![self.show(text, None, true), ServiceAction::Restart(kind)]
    }

    fn show(&mut self, text: &str, button: Option<ServiceButton>, busy: bool) -> ServiceAction {
        self.button = button;
        ServiceAction::Show { text: text.to_string(), button, busy }
    }

    fn hide(&mut self) -> ServiceAction {
        self.button = None;
        ServiceAction::Hide
    }
}

/// One check of the chat after a setup that succeeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatProbeStep {
    Up,
    Down,
    Again,
}

/// 200 is up, a refused connection is down, anything else (503 while the host's chat supervisor
/// restarts the chat, a slow answer) is asked again for as long as two of its 30 s waits.
pub fn chat_probe_step(code: u16, refused: bool, elapsed_secs: f64) -> ChatProbeStep {
    if code == 200 {
        ChatProbeStep::Up
    } else if refused || elapsed_secs > 60.0 {
        ChatProbeStep::Down
    } else {
        ChatProbeStep::Again
    }
}

/// The reason a setup failed, from setup-runner's `EARENDEL_SETUP` line with phase `error`: its detail
/// when it has one, else its message; None for every other line.
pub fn preparation_failure(line: &str) -> Option<String> {
    match crate::setup::parse(line) {
        crate::setup::SetupLine::Step { phase, message, detail, .. } if phase == "error" => {
            let text = if detail.is_empty() { message } else { detail };
            (!text.is_empty()).then_some(text)
        }
        _ => None,
    }
}

/// Seconds before the chat page is loaded again after its `failures`-th failed load: doubling, up to
/// the 30 s the host's chat supervisor may take to bring the chat back.
pub fn chat_reload_delay(failures: u32) -> u64 {
    2u64.saturating_pow(failures.clamp(1, 16)).min(30)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ServiceAction as A;

    fn restarts(actions: &[ServiceAction]) -> Vec<ServiceRestart> {
        actions.iter().filter_map(|a| if let A::Restart(k) = a { Some(*k) } else { None }).collect()
    }

    fn shown(actions: &[ServiceAction]) -> Option<(String, Option<ServiceButton>, bool)> {
        actions.iter().find_map(|a| if let A::Show { text, button, busy } = a { Some((text.clone(), *button, *busy)) } else { None })
    }

    fn refused(r: &mut ServiceRecovery) -> Vec<ServiceAction> {
        r.health(0, true);
        r.health(0, true);
        r.health(0, true)
    }

    #[test]
    fn service_watch() {
        use ServiceEvent::*;
        let mut link = ServiceWatch::default();
        assert_eq!(link.observe(200, false), None, "healthy stays quiet");
        assert!(link.observe(0, true).is_none() && link.observe(0, true).is_none(), "two missed polls are tolerated");
        assert_eq!(link.observe(200, false), None, "an answer resets the count");
        link.observe(0, true);
        link.observe(0, true);
        assert!(link.observe(0, true) == Some(HostDown) && link.alarm() == Some(HostDown), "nothing listening three times: down");
        assert_eq!(link.observe(0, true), None, "said once, not at every poll");
        assert!(link.observe(200, false) == Some(Back) && link.alarm().is_none(), "back");
        assert!(link.observe(0, false).is_none() && link.observe(0, false).is_none(), "timeouts tolerated twice");
        assert_eq!(link.observe(0, false), Some(HostSilent), "timeouts: silent, not down");
        assert!(link.observe(0, true).is_none() && link.observe(0, true).is_none(), "a refusal starts its own count");
        assert_eq!(link.observe(0, true), Some(HostDown), "then it is down");
        assert_eq!(link.observe(200, false), Some(Back));
        link.observe(0, true);
        link.observe(0, false);
        assert_eq!(link.observe(0, true), Some(HostSilent), "a mixed streak is only silent");
        assert_eq!(link.observe(200, false), Some(Back));
        assert!(link.observe(503, false).is_none() && link.observe(503, false).is_none(), "chat down: two polls tolerated");
        assert_eq!(link.observe(503, false), Some(ChatDown), "503 three times");
        assert_eq!(link.observe(200, false), Some(Back));
        assert!(link.observe(404, false).is_none() && link.observe(500, false).is_none(), "other answers count as silence");
        assert_eq!(link.observe(0, false), Some(HostSilent));
    }

    #[test]
    fn reload_delay_and_quit_and_failure_line() {
        assert_eq!([1, 2, 3, 9].map(chat_reload_delay), [2, 4, 8, 30], "reloads back off, up to 30 s");
        assert_eq!(chat_reload_delay(0), 2);
        assert_eq!(chat_reload_delay(u32::MAX), 30);
        assert_eq!(chat_probe_step(200, false, 0.0), ChatProbeStep::Up);
        assert_eq!(chat_probe_step(0, true, 0.0), ChatProbeStep::Down, "nothing listens: down at once");
        assert_eq!(chat_probe_step(503, false, 20.0), ChatProbeStep::Again);
        assert_eq!(chat_probe_step(0, false, 50.0), ChatProbeStep::Again);
        assert_eq!(chat_probe_step(503, false, 61.0), ChatProbeStep::Down);
        assert_eq!(
            preparation_failure(r#"EARENDEL_SETUP {"stage": "chat", "phase": "error", "message": "La chat non si è aperta: premi Riprova.", "detail": ""}"#).as_deref(),
            Some("La chat non si è aperta: premi Riprova.")
        );
        assert_eq!(
            preparation_failure(r#"EARENDEL_SETUP {"stage": "models", "phase": "error", "message": "Preparazione interrotta.", "detail": "Spazio esaurito."}"#).as_deref(),
            Some("Spazio esaurito."),
            "the detail when there is one"
        );
        assert_eq!(preparation_failure(r#"EARENDEL_SETUP {"stage": "chat", "phase": "active", "message": "Avvio la chat."}"#), None);
        assert_eq!(preparation_failure("EARENDEL_HEARTBEAT {}"), None);
        assert_eq!(preparation_failure("not json"), None);
    }

    #[test]
    fn host_restarts_by_itself_up_to_its_limit() {
        let mut r = ServiceRecovery::new(false);
        assert!(r.health(200, false).is_empty(), "healthy: nothing to do");
        let acts = refused(&mut r);
        assert_eq!(restarts(&acts), [ServiceRestart::Services], "the services restart by themselves");
        let (_, button, busy) = shown(&acts).unwrap();
        assert!(busy && button.is_none(), "restarting, with a spinner, no button");
        assert!(r.health(0, true).is_empty() && r.health(200, false).is_empty(), "polls during the restart change nothing");
        assert!(r.pressed().is_empty(), "no button while it restarts");
        let acts = r.restart_ended(true, None);
        assert!(acts.contains(&A::Hide) && acts.contains(&A::ReloadChat { after: 0 }), "restarted: banner goes, chat reloads");
        assert!(r.health(200, false).is_empty());

        assert_eq!(restarts(&refused(&mut r)), [ServiceRestart::Services], "a second death restarts too");
        let acts = r.restart_ended(false, Some("La porta 47321 è usata da un altro processo."));
        let (text, button, busy) = shown(&acts).unwrap();
        assert!(text.contains("La porta 47321 è usata da un altro processo."), "the failure says why: {text}");
        assert!(button == Some(ServiceButton::Retry(ServiceRestart::Services)) && !busy, "with Riprova");
        assert_eq!(restarts(&refused(&mut r)), [ServiceRestart::Services], "the second automatic restart");
        r.restart_ended(false, None);
        assert_eq!(restarts(&refused(&mut r)), [ServiceRestart::Services], "the third");
        let acts = r.restart_ended(false, None);
        assert!(shown(&acts).unwrap().0.contains("Premi Riprova, o esci e riapri Earendel."), "after the last it says what to do");
        assert!(refused(&mut r).is_empty() && r.health(0, true).is_empty(), "no endless loop of restarts");
        assert_eq!(restarts(&r.pressed()), [ServiceRestart::Services], "Riprova restarts once more");
        r.restart_ended(false, None);
        let acts = r.health(200, false);
        assert!(acts.contains(&A::Hide) && acts.contains(&A::ReloadChat { after: 0 }), "the host answers again");
    }

    #[test]
    fn a_live_host_is_never_replaced() {
        let mut r = ServiceRecovery::new(false);
        r.health(0, false);
        r.health(0, false);
        let acts = r.health(0, false);
        assert!(restarts(&acts).is_empty() && shown(&acts).unwrap().1 == Some(ServiceButton::ReloadChat), "silent: told, never restarted");
        assert_eq!(
            r.pressed(),
            [A::Show { text: "La chat non risponde. Riprovo.".into(), button: None, busy: true }, A::ReloadChat { after: 0 }],
            "its button only reloads the page"
        );
        assert_eq!(r.health(200, false), [A::Hide], "a host that was only slow does not reload the page");
        r.health(503, false);
        r.health(503, false);
        let acts = r.health(503, false);
        assert!(restarts(&acts).is_empty() && shown(&acts).unwrap().0 == "La chat non risponde. Earendel la sta riavviando.");
        assert!(r.health(200, false).contains(&A::ReloadChat { after: 0 }), "the chat back: reloaded");
    }

    #[test]
    fn the_engine_alone() {
        let mut r = ServiceRecovery::new(false);
        assert!(r.engine(false, true).is_empty() && r.engine(false, true).is_empty(), "two misses tolerated");
        let acts = r.engine(false, true);
        assert_eq!(restarts(&acts), [ServiceRestart::Engine]);
        assert_eq!(shown(&acts).unwrap().0, "Il motore dei modelli si è fermato. Lo riavvio…");
        assert_eq!(r.restart_ended(true, None), [A::Hide], "engine back: no page reload");
        for _ in 0..5 {
            assert!(r.engine(false, false).is_empty(), "a late engine is not dead");
        }

        let mut r = ServiceRecovery::new(false);
        refused(&mut r);
        for _ in 0..3 {
            assert!(r.engine(false, true).is_empty(), "the services' restart covers the engine");
        }
        r.restart_ended(true, None);

        let mut r = ServiceRecovery::new(false);
        for _ in 0..3 {
            r.engine(false, true);
        }
        let acts = r.restart_ended(false, Some("Il motore integrato non risponde."));
        let (text, button, _) = shown(&acts).unwrap();
        assert!(text.contains("Il motore integrato non risponde.") && button == Some(ServiceButton::Retry(ServiceRestart::Engine)));
        assert_eq!(restarts(&r.pressed()), [ServiceRestart::Engine], "Riprova starts the engine again");
        r.restart_ended(true, None);
        assert!(r.engine(true, false).is_empty(), "and it answers");

        // The host was silent while the engine's restart had failed: the engine's line comes back.
        let mut r = ServiceRecovery::new(false);
        for _ in 0..3 {
            r.engine(false, true);
        }
        r.restart_ended(false, Some("Il motore integrato non risponde."));
        for _ in 0..3 {
            r.health(0, false);
        }
        let acts = r.health(200, false);
        let (text, button, _) = shown(&acts).unwrap();
        assert!(text.contains("Il motore integrato non risponde.") && button == Some(ServiceButton::Retry(ServiceRestart::Engine)) && !acts.contains(&A::Hide));
    }

    #[test]
    fn page_loads_quit_and_answering() {
        let mut r = ServiceRecovery::new(false);
        assert!(r.page_failed(true).is_empty(), "a cancelled load is not a failure");
        assert!(r.page_failed(false).contains(&A::ReloadChat { after: 2 }));
        assert!(r.page_failed(false).contains(&A::ReloadChat { after: 4 }));
        assert!(r.page_failed(false).contains(&A::ReloadChat { after: 8 }));
        let acts = r.page_failed(false);
        assert!(shown(&acts).unwrap().1 == Some(ServiceButton::ReloadChat) && !acts.iter().any(|a| matches!(a, A::ReloadChat { .. })), "fourth: the button");
        assert_eq!(r.page_loaded(), [A::Hide]);

        let mut r = ServiceRecovery::new(false);
        r.quit();
        assert!(refused(&mut r).is_empty() && r.engine(false, true).is_empty(), "quitting: no restart");

        let mut q = ServiceRecovery::new(false);
        assert!(q.answering());
        for _ in 0..3 {
            q.health(503, false);
        }
        assert!(!q.answering(), "chat down: Quick Entry waits");
        let mut q = ServiceRecovery::new(false);
        refused(&mut q);
        assert!(!q.answering() && q.restarting() == Some(ServiceRestart::Services));
    }

    #[test]
    fn restore_holds_then_restarts_what_it_stopped() {
        let mut r = ServiceRecovery::new(false);
        r.hold();
        assert!(refused(&mut r).is_empty(), "held: nothing restarts");
        assert_eq!(restarts(&r.release(true)), [ServiceRestart::Services], "stopped by the restore: started again");
        let mut r = ServiceRecovery::new(false);
        r.hold();
        assert!(r.release(false).is_empty());
    }

    #[test]
    fn english_banner() {
        let mut r = ServiceRecovery::new(true);
        let acts = refused(&mut r);
        assert_eq!(shown(&acts).unwrap().0, "Restarting Earendel's services…");
        let acts = r.restart_ended(false, Some("Port 47321 is in use."));
        assert_eq!(shown(&acts).unwrap().0, "Earendel's services could not be restarted: Port 47321 is in use. Earendel tries again by itself in a moment.");
        assert_eq!(ServiceButton::Retry(ServiceRestart::Services).title(true), "Try again");
        assert_eq!(ServiceButton::ReloadChat.title(false), "Ricarica la chat");
    }
}
