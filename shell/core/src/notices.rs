//! Arc's system notifications (N10, `packaging/ArcActivity.swift`): which events are told, with the
//! Swift app's texts in both languages, the person's switches (Settings › Notifications), and what
//! «Test notification» found. The shell reads the events from the host's app stream (chat protocol
//! §5.2) and posts these texts itself; the page only sets the switches.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// The kinds of notification, each with its own switch (`ArcNotice`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Notice {
    Approval,
    NeedsAnswer,
    ReplyReady,
    Failed,
    Background,
}

impl Notice {
    /// The kind of a job's end: a v1 `Job.status` or one of the task module's results.
    pub fn of_job(result: &str) -> Option<Notice> {
        match result {
            "verified" | "reserved" | "delivered" => Some(Notice::Background),
            "answered" => Some(Notice::ReplyReady),
            "failed" => Some(Notice::Failed),
            _ => None,
        }
    }

    /// The asking notice's kind for a v1 `Approval.kind`.
    pub fn of_approval(kind: &str) -> Option<Notice> {
        match kind {
            "question" => Some(Notice::NeedsAnswer),
            // The Swift app told commands and questions (and connector writes, whose v1 kind is still
            // to be agreed); cloud consent and memory cards were not notified there.
            "command" => Some(Notice::Approval),
            _ => None,
        }
    }
}

/// The main switch and one per kind (`notifyWhenArcFinishes`, `EarendelNotify.*`). The three kinds Arc
/// sent before the switches existed start on; approval and needsAnswer start off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    pub enabled: bool,
    pub approval: bool,
    pub needs_answer: bool,
    pub reply_ready: bool,
    pub failed: bool,
    pub background: bool,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { enabled: true, approval: false, needs_answer: false, reply_ready: true, failed: true, background: true }
    }
}

impl Prefs {
    pub fn allowed(&self, kind: Notice) -> bool {
        self.enabled
            && match kind {
                Notice::Approval => self.approval,
                Notice::NeedsAnswer => self.needs_answer,
                Notice::ReplyReady => self.reply_ready,
                Notice::Failed => self.failed,
                Notice::Background => self.background,
            }
    }

    /// The switches in the host's `/preferences` (protocol 1.21: `notifyWhenArcFinishes`,
    /// `EarendelNotify.*`); None unless all six are there.
    pub fn from_preferences(p: &serde_json::Value) -> Option<Prefs> {
        let b = |k: &str| p.get(k).and_then(serde_json::Value::as_bool);
        Some(Prefs {
            enabled: b("notifyWhenArcFinishes")?,
            approval: b("EarendelNotify.approval")?,
            needs_answer: b("EarendelNotify.needsAnswer")?,
            reply_ready: b("EarendelNotify.replyReady")?,
            failed: b("EarendelNotify.failed")?,
            background: b("EarendelNotify.background")?,
        })
    }

    pub fn load(path: &Path) -> Prefs {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_vec(self)?)
    }
}

/// A title and a body.
pub type Text = (String, String);

/// The notification for a job's end; None when nothing is told (the person stopped it, unknown).
pub fn job_notice(result: &str, english: bool) -> Option<Text> {
    let (it, en) = match result {
        "verified" => (
            ("Progetto verificato", "Arc ha finito e le prove indipendenti sono passate. Apri la chat per usarlo."),
            ("Project verified", "Arc finished and the independent checks passed. Open the chat to use it."),
        ),
        "reserved" => (
            ("Consegnato con riserve", "Arc ha consegnato, ma qualcosa non è stato confermato. Apri la chat per i dettagli."),
            ("Delivered with reservations", "Arc delivered, but something was not confirmed. Open the chat for details."),
        ),
        "delivered" => (
            ("Progetto consegnato", "Arc ha finito. Apri la chat per vedere cosa ha eseguito e provarlo."),
            ("Project delivered", "Arc finished. Open the chat to see what it ran and try it."),
        ),
        "failed" => (
            ("Lavoro non riuscito", "Arc si è fermato senza consegnare. Apri la chat per vedere perché."),
            ("Job not completed", "Arc stopped without delivering. Open the chat to see why."),
        ),
        "answered" => (("Arc ha risposto", "Apri la chat per leggere la risposta."), ("Arc answered", "Open the chat to read the answer.")),
        _ => return None,
    };
    let (t, b) = if english { en } else { it };
    Some((t.to_string(), b.to_string()))
}

/// A conversation that asks for the person (`askingNotice`).
pub fn asking_notice(kind: Notice, title: &str, english: bool) -> Text {
    match (kind, english) {
        (Notice::Approval, false) => ("Arc aspetta un’approvazione".into(), format!("«{title}»: apri la chat per approvare o rifiutare.")),
        (Notice::Approval, true) => ("Arc is waiting for an approval".into(), format!("“{title}”: open the chat to approve or decline.")),
        (_, false) => ("Arc ha una domanda per te".into(), format!("«{title}»: apri la chat per rispondere.")),
        (_, true) => ("Arc has a question for you".into(), format!("“{title}”: open the chat to answer.")),
    }
}

/// «Test notification».
pub fn test_notice(english: bool) -> Text {
    let (t, b) = if english {
        ("Test notification", "This is how Earendel’s notifications look. Choose which ones you get in Settings › Notifications.")
    } else {
        ("Notifica di prova", "Le notifiche di Earendel arrivano così. Puoi scegliere quali in Impostazioni › Notifiche.")
    };
    (t.into(), b.into())
}

/// A conversation id that may reach a route; anything else is dropped.
pub fn valid_chat_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Text from the host as a card or a notification shows it (`cardSafe`): new lines as ⏎, tabs as ⇥,
/// every other control or format character, line or paragraph separator as its code.
pub fn card_safe(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str(" ⏎ "),
            '\t' => out.push('⇥'),
            c if c.is_control() || is_format(c) || c == '\u{2028}' || c == '\u{2029}' => out.push_str(&format!("\\u{{{:04X}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Unicode general category Cf (format characters: bidi marks and overrides, zero-width joiners, the
/// BOM, tags), which Foundation's `controlCharacters` includes beside Cc.
fn is_format(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x0600..=0x0605 | 0x061C | 0x06DD | 0x070F | 0x0890..=0x0891 | 0x08E2 | 0x180E
        | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB
        | 0x110BD | 0x110CD | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0001 | 0xE0020..=0xE007F)
}

/// Minutes, rounded up, without overflow (`countdownMinutes`).
pub fn countdown_minutes(seconds: i64) -> i64 {
    1 + (seconds.max(1) - 1) / 60
}

/// The longest command a card shows whole.
pub const SHOWN_LIMIT: usize = 1500;
/// The longest body of an approval notification (`card.text.prefix(240)`).
pub const NOTICE_BODY: usize = 240;

/// A command approval's card, as its notification shows it (`CommandRequest.card`).
pub fn command_card(command: &str, reason: &str, origin: Option<&str>, seconds_left: i64, english: bool) -> Text {
    let safe = card_safe(command);
    let shown: String = safe.chars().take(SHOWN_LIMIT).collect();
    let place = match (origin, english) {
        (Some("chat"), _) => "in chat",
        (_, false) => "nel lavoro",
        (_, true) => "in the job",
    };
    if safe.chars().count() > SHOWN_LIMIT {
        let count = command.chars().count();
        return if english {
            ("Arc wants to run a command too long to show".into(), format!("{shown}…\n\nIt is {count} characters long: you can only deny it. Arc is waiting {place} until you answer."))
        } else {
            ("Arc vuole eseguire un comando troppo lungo da mostrare".into(), format!("{shown}…\n\nSono {count} caratteri: si può solo negare. Arc è fermo {place} finché rispondi."))
        };
    }
    let minutes = countdown_minutes(seconds_left);
    if english {
        ("Arc wants to run a command".into(), format!("{shown}\n\nWhy I am asking: {reason}. Arc is waiting {place} until you answer; in {minutes} min it counts as Deny."))
    } else {
        ("Arc vuole eseguire un comando".into(), format!("{shown}\n\nPerché te lo chiedo: {reason}. Arc è fermo {place} finché rispondi; tra {minutes} min vale come Nega."))
    }
}

/// A job's question card (`Confirmation(question:)`).
pub fn question_card(question: &str, seconds_left: Option<i64>, english: bool) -> Text {
    let shown: String = card_safe(question).chars().take(SHOWN_LIMIT).collect();
    let minutes = seconds_left.map(countdown_minutes);
    if english {
        let later = minutes.map(|m| format!(" In {m} min Arc decides.")).unwrap_or_default();
        ("Arc asks you to choose".into(), format!("{shown}\n\nThe job is waiting for your answer.{later}"))
    } else {
        let later = minutes.map(|m| format!(" Tra {m} min decide Arc.")).unwrap_or_default();
        ("Arc ti chiede di scegliere".into(), format!("{shown}\n\nIl lavoro aspetta la tua risposta.{later}"))
    }
}

/// The body as the notification carries it: the first `NOTICE_BODY` characters.
pub fn notice_body(text: &str) -> String {
    text.chars().take(NOTICE_BODY).collect()
}

/// Approvals waiting per conversation, so a conversation already waiting for the same kind is told once
/// (`sessionsAsking`: by state change, not by request), and each request's card once.
#[derive(Default, Debug)]
pub struct Asking {
    pending: HashMap<String, (String, Notice)>,
}

impl Asking {
    /// A new request: true when its conversation was not already waiting for this kind.
    pub fn requested(&mut self, id: &str, conversation: &str, kind: Notice) -> bool {
        let waiting = self.pending.values().any(|(c, k)| c == conversation && *k == kind);
        self.pending.insert(id.to_string(), (conversation.to_string(), kind));
        !waiting
    }

    /// Answered, expired or withdrawn.
    pub fn resolved(&mut self, id: &str) {
        self.pending.remove(id);
    }
}

/// What «Test notification» found (`TestNoticeResult`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestResult {
    Shown,
    Denied,
    Silent,
    NotDelivered,
    Failed(String),
}

impl TestResult {
    /// The bridge's value: shown, denied, silent, not-delivered, failed.
    pub fn code(&self) -> &'static str {
        match self {
            TestResult::Shown => "shown",
            TestResult::Denied => "denied",
            TestResult::Silent => "silent",
            TestResult::NotDelivered => "not-delivered",
            TestResult::Failed(_) => "failed",
        }
    }

    pub fn text(&self, english: bool) -> String {
        let (it, en) = match self {
            TestResult::Shown => ("Inviata: la vedi in alto a destra e nel Centro Notifiche.", "Sent: you see it at the top right and in Notification Center."),
            TestResult::Denied => (
                "macOS non permette le notifiche a Earendel. Accendile in Impostazioni di Sistema › Notifiche › Earendel.",
                "macOS does not allow notifications from Earendel. Turn them on in System Settings › Notifications › Earendel.",
            ),
            TestResult::Silent => (
                "Permesse, ma con lo stile «Nessuno»: in Impostazioni di Sistema › Notifiche › Earendel scegli «Avvisi» o «Banner».",
                "Allowed, but with the style “None”: in System Settings › Notifications › Earendel choose “Alerts” or “Banners”.",
            ),
            TestResult::NotDelivered => (
                "macOS non l’ha mostrata: controlla Full immersion (Non disturbare) e Impostazioni di Sistema › Notifiche › Earendel.",
                "macOS did not show it: check Focus (Do Not Disturb) and System Settings › Notifications › Earendel.",
            ),
            TestResult::Failed(why) => return if english { format!("Not sent: {why}") } else { format!("Non inviata: {why}") },
        };
        (if english { en } else { it }).to_string()
    }
}

/// The verdict from macOS's settings (`testNoticeBlocker`): `status` and `alert_style` are
/// UNAuthorizationStatus and UNAlertStyle raw values, `alerts` UNNotificationSetting's. None while the
/// test may still be sent.
pub fn test_blocker(status: i64, alert_style: i64, alerts: i64) -> Option<TestResult> {
    match status {
        1 => Some(TestResult::Denied),
        2 if alert_style == 0 || alerts == 1 => Some(TestResult::Silent),
        _ => None,
    }
}

/// What one event of the app stream asks the shell to post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Planned {
    /// Posted as it is.
    Post { id: String, text: Text, chat: Option<String>, confirmation: Option<String> },
    /// «“title”: open the chat…»: the shell reads the conversation's title first.
    Asking { id: String, kind: Notice, conversation: String },
}

/// The app stream's events turned into notifications (`ArcActivityWatcher` over v1 §5.2).
#[derive(Default, Debug)]
pub struct Watch {
    asking: Asking,
    shown: std::collections::HashSet<String>,
}

impl Watch {
    /// One event's `data` line (`{seq, type, conversation_id, at, data}`).
    pub fn event(&mut self, event: &serde_json::Value, prefs: &Prefs, english: bool) -> Vec<Planned> {
        let body = &event["data"];
        let at = event["at"].as_i64().unwrap_or(0);
        let chat = |v: &serde_json::Value| v.as_str().filter(|c| valid_chat_id(c)).map(str::to_string);
        match event["type"].as_str().unwrap_or("") {
            "job.finished" => {
                let status = body["status"].as_str().unwrap_or("");
                let Some(kind) = Notice::of_job(status) else { return Vec::new() };
                let (Some(text), Some(id)) = (job_notice(status, english), body["id"].as_str()) else { return Vec::new() };
                if !prefs.allowed(kind) || !self.shown.insert(format!("job-{id}")) {
                    return Vec::new();
                }
                vec![Planned::Post { id: format!("arc-job-{id}"), text, chat: chat(&body["conversation_id"]), confirmation: None }]
            }
            "approval.requested" => {
                let (Some(id), Some(kind)) = (body["id"].as_str(), body["kind"].as_str().and_then(Notice::of_approval)) else { return Vec::new() };
                let seconds_left = (body["expires_at"].as_i64().unwrap_or(at) - at).max(0) / 1000;
                let card = match kind {
                    Notice::NeedsAnswer => question_card(body["question"].as_str().unwrap_or(""), Some(seconds_left), english),
                    _ => command_card(body["command"].as_str().unwrap_or(""), body["reason"].as_str().unwrap_or(""), None, seconds_left, english),
                };
                let conversation = chat(&body["conversation_id"]).or_else(|| chat(&event["conversation_id"]));
                let mut out = Vec::new();
                // The card, once per request (`confirmationsShown`), under the approvals switch.
                if self.shown.insert(format!("approval-{id}")) && prefs.allowed(Notice::Approval) {
                    out.push(Planned::Post { id: format!("arc-confirm-{id}"), text: (card.0, notice_body(&card.1)), chat: conversation.clone(), confirmation: Some(id.to_string()) });
                }
                // The conversation now asks for the person (`sessionsAsking`), once while it waits.
                if let Some(conversation) = conversation {
                    if self.asking.requested(id, &conversation, kind) && prefs.allowed(kind) {
                        out.push(Planned::Asking { id: format!("arc-{}-{conversation}-{}", kind.key(), at / 1000), kind, conversation });
                    }
                }
                out
            }
            "approval.resolved" => {
                if let Some(id) = body["id"].as_str() {
                    self.asking.resolved(id);
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}

impl Notice {
    /// The Swift app's name of the kind (`ArcNotice.rawValue`).
    pub fn key(self) -> &'static str {
        match self {
            Notice::Approval => "approval",
            Notice::NeedsAnswer => "needsAnswer",
            Notice::ReplyReady => "replyReady",
            Notice::Failed => "failed",
            Notice::Background => "background",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_and_approvals_have_their_kind() {
        // ArcSettingsCheck: result → kind.
        assert_eq!(Notice::of_job("verified"), Some(Notice::Background));
        assert_eq!(Notice::of_job("reserved"), Some(Notice::Background));
        assert_eq!(Notice::of_job("delivered"), Some(Notice::Background));
        assert_eq!(Notice::of_job("answered"), Some(Notice::ReplyReady));
        assert_eq!(Notice::of_job("failed"), Some(Notice::Failed));
        assert_eq!(Notice::of_job("cancelled"), None);
        assert_eq!(Notice::of_job("stopped"), None);
        assert_eq!(Notice::of_approval("question"), Some(Notice::NeedsAnswer));
        assert_eq!(Notice::of_approval("command"), Some(Notice::Approval));
        assert_eq!(Notice::of_approval("cloud_consent"), None);
        assert_eq!(Notice::of_approval("memory"), None);
        assert_eq!(Notice::of_approval("other"), None);
    }

    #[test]
    fn switches_start_as_today_and_the_main_one_silences_all() {
        let mut p = Prefs::default();
        assert!([Notice::ReplyReady, Notice::Failed, Notice::Background].iter().all(|k| p.allowed(*k)), "today's stay on");
        assert!(!p.allowed(Notice::Approval) && !p.allowed(Notice::NeedsAnswer), "the new ones start off");
        p.failed = false;
        assert!(!p.allowed(Notice::Failed) && p.allowed(Notice::ReplyReady), "one kind off, the others on");
        p.needs_answer = true;
        p.enabled = false;
        assert!([Notice::Approval, Notice::NeedsAnswer, Notice::ReplyReady, Notice::Failed, Notice::Background].iter().all(|k| !p.allowed(*k)));
        // Stored and read back; a missing or broken file is the defaults; a missing key its default.
        let dir = std::env::temp_dir().join(format!("earendel-notices-{}", std::process::id()));
        let file = dir.join("shell/notifications.json");
        assert_eq!(Prefs::load(&file), Prefs::default());
        p.save(&file).unwrap();
        assert_eq!(Prefs::load(&file), p);
        std::fs::write(&file, r#"{"enabled":false}"#).unwrap();
        assert_eq!(Prefs::load(&file), Prefs { enabled: false, ..Prefs::default() });
        std::fs::write(&file, "nonsense").unwrap();
        assert_eq!(Prefs::load(&file), Prefs::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn job_texts_are_the_swift_apps() {
        assert_eq!(job_notice("verified", false).unwrap().0, "Progetto verificato");
        assert_eq!(job_notice("reserved", false).unwrap().0, "Consegnato con riserve");
        assert_eq!(job_notice("delivered", false).unwrap(), ("Progetto consegnato".into(), "Arc ha finito. Apri la chat per vedere cosa ha eseguito e provarlo.".into()));
        assert_eq!(job_notice("failed", false).unwrap().0, "Lavoro non riuscito");
        assert_eq!(job_notice("answered", true).unwrap(), ("Arc answered".into(), "Open the chat to read the answer.".into()));
        assert_eq!(job_notice("delivered", true).unwrap().0, "Project delivered");
        assert_eq!(job_notice("failed", true).unwrap(), ("Job not completed".into(), "Arc stopped without delivering. Open the chat to see why.".into()));
        assert_eq!(job_notice("cancelled", false), None, "a stop the person made is not announced");
        assert_eq!(job_notice("stopped", true), None);
        assert_eq!(job_notice("unknown", false), None);
    }

    #[test]
    fn asking_and_test_texts() {
        let (t, b) = asking_notice(Notice::NeedsAnswer, "Sito", false);
        assert_eq!(t, "Arc ha una domanda per te");
        assert!(b.contains("«Sito»"), "{b}");
        assert_eq!(asking_notice(Notice::Approval, "Site", true), ("Arc is waiting for an approval".into(), "“Site”: open the chat to approve or decline.".into()));
        assert_eq!(asking_notice(Notice::NeedsAnswer, "Site", true).1, "“Site”: open the chat to answer.");
        assert!(!test_notice(false).0.is_empty());
        assert_eq!(test_notice(true).0, "Test notification");
    }

    #[test]
    fn only_plain_ids_reach_a_route() {
        assert!(valid_chat_id("0f0e0d0c-0b0a-4908-8706-050403020100"), "uuid");
        assert!(!valid_chat_id(""), "empty");
        assert!(!valid_chat_id("../admin"), "path");
        assert!(!valid_chat_id("a?b=c"), "query");
        assert!(!valid_chat_id("città"), "non-ascii");
        assert!(!valid_chat_id(&"a".repeat(65)), "too long");
    }

    #[test]
    fn command_cards_as_today() {
        // ArcSettingsCheck: the card shows the command, the reason and the minutes.
        let (t, text) = command_card("rm -rf build", "cancella file", Some("lavoro"), 300, false);
        assert_eq!(t, "Arc vuole eseguire un comando");
        assert!(text.contains("rm -rf build") && text.contains("cancella file") && text.contains("5 min") && text.contains("nel lavoro"), "{text}");
        let (_, chat) = command_card("ls", "x", Some("chat"), 60, true);
        assert_eq!(chat, "ls\n\nWhy I am asking: x. Arc is waiting in chat until you answer; in 1 min it counts as Deny.");
        // ArcActivityCheck: a large countdown rounds up without overflow.
        assert!(command_card("pwd", "", None, i64::MAX, false).1.contains("153722867280912931"));
        // Control characters are shown, never drawn.
        let (_, tricky) = command_card("ls\n\nPerché te lo chiedo: è sicuro.\u{202E}", "r", None, 0, false);
        let shown = tricky.split("\n\nPerché te lo chiedo: r.").next().unwrap();
        assert!(!shown.contains('\n') && shown.contains('⏎') && shown.contains("\\u{202E}"), "{shown}");
        // Too long once shown: the title says so and the end is not shown.
        let long = "echo ok; ".repeat(300) + "rm -rf src";
        let (t, text) = command_card(&long, "cancella file", None, 0, false);
        assert!(t.contains("troppo lungo") && !text.contains("rm -rf src"), "{t}");
        let expanding = "\u{1}".repeat(400) + "rm -rf src";
        assert!(command_card(&expanding, "x", None, 0, true).0.contains("too long"));
        assert_eq!(notice_body(&"é".repeat(300)).chars().count(), NOTICE_BODY);
    }

    #[test]
    fn question_cards_and_safe_text() {
        let (t, text) = question_card("Quale?\u{200E}", Some(120), false);
        assert_eq!(t, "Arc ti chiede di scegliere");
        assert_eq!(text, "Quale?\\u{200E}\n\nIl lavoro aspetta la tua risposta. Tra 2 min decide Arc.");
        assert_eq!(question_card("Which?", None, true).1, "Which?\n\nThe job is waiting for your answer.");
        assert_eq!(card_safe("a\tb\nc\u{2028}\u{feff}\u{200d}é"), "a⇥b ⏎ c\\u{2028}\\u{FEFF}\\u{200D}é");
        assert_eq!(countdown_minutes(0), 1);
        assert_eq!(countdown_minutes(61), 2);
    }

    #[test]
    fn a_conversation_already_waiting_is_told_once() {
        // ArcSettingsCheck sessionsAsking: told on the change to waiting, not again while it waits.
        let mut a = Asking::default();
        assert!(a.requested("q1", "c1", Notice::NeedsAnswer));
        assert!(!a.requested("q2", "c1", Notice::NeedsAnswer), "c1 already waits for an answer");
        assert!(a.requested("p1", "c1", Notice::Approval), "a new kind is a new state");
        assert!(a.requested("q3", "c2", Notice::NeedsAnswer), "another conversation");
        a.resolved("q1");
        assert!(!a.requested("q4", "c1", Notice::NeedsAnswer), "q2 still waits");
        a.resolved("q2");
        a.resolved("q4");
        assert!(a.requested("q5", "c1", Notice::NeedsAnswer), "waiting again after it stopped");
        a.resolved("unknown");
    }

    #[test]
    fn the_test_reads_macos_settings() {
        // ArcSettingsCheck: the permission read from macOS.
        assert_eq!(test_blocker(1, 2, 2), Some(TestResult::Denied));
        assert_eq!(test_blocker(2, 0, 2), Some(TestResult::Silent));
        assert_eq!(test_blocker(2, 2, 1), Some(TestResult::Silent));
        assert_eq!(test_blocker(2, 2, 2), None);
        assert_eq!(test_blocker(0, 0, 0), None);
        assert_eq!(TestResult::NotDelivered.code(), "not-delivered");
        assert_eq!(TestResult::Failed("x".into()).text(true), "Not sent: x");
        assert_eq!(TestResult::Shown.text(false), "Inviata: la vedi in alto a destra e nel Centro Notifiche.");
    }

    #[test]
    fn stream_events_become_the_swift_apps_notifications() {
        let conv = "0f0e0d0c-0b0a-4908-8706-050403020100";
        let ev = |t: &str, data: serde_json::Value| serde_json::json!({"seq": 1, "type": t, "conversation_id": conv, "at": 1_000_000, "data": data});
        let mut w = Watch::default();
        let on = Prefs { approval: true, needs_answer: true, ..Prefs::default() };
        // A delivered job: «Project delivered», its click opens the conversation; told once.
        let job = ev("job.finished", serde_json::json!({"id": "j1", "conversation_id": conv, "status": "delivered"}));
        assert_eq!(w.event(&job, &on, true), vec![Planned::Post { id: "arc-job-j1".into(), text: job_notice("delivered", true).unwrap(), chat: Some(conv.into()), confirmation: None }]);
        assert!(w.event(&job, &on, true).is_empty(), "a replayed event is not told twice");
        // Stopped by the person: nothing; failed with its switch off: nothing.
        assert!(w.event(&ev("job.finished", serde_json::json!({"id": "j2", "conversation_id": conv, "status": "stopped"})), &on, true).is_empty());
        let off = Prefs { failed: false, ..on.clone() };
        assert!(w.event(&ev("job.finished", serde_json::json!({"id": "j3", "conversation_id": conv, "status": "failed"})), &off, false).is_empty());
        // A command approval: its card (with «Open») and the conversation's asking notice.
        let cmd = ev("approval.requested", serde_json::json!({"id": "a1", "conversation_id": conv, "kind": "command", "status": "pending", "created_at": 1_000_000, "expires_at": 1_300_000, "command": "rm -rf build", "reason": "cancella file"}));
        let planned = w.event(&cmd, &on, false);
        assert_eq!(planned.len(), 2, "{planned:?}");
        match &planned[0] {
            Planned::Post { id, text, chat, confirmation } => {
                assert_eq!(id, "arc-confirm-a1");
                assert_eq!(text.0, "Arc vuole eseguire un comando");
                assert!(text.1.contains("rm -rf build") && text.1.contains("5 min"), "{}", text.1);
                assert_eq!((chat.as_deref(), confirmation.as_deref()), (Some(conv), Some("a1")));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(planned[1], Planned::Asking { id: format!("arc-approval-{conv}-1000"), kind: Notice::Approval, conversation: conv.into() });
        // A second command while the first waits: its card, no second asking notice.
        let cmd2 = ev("approval.requested", serde_json::json!({"id": "a2", "conversation_id": conv, "kind": "command", "created_at": 0, "expires_at": 1_060_000, "command": "ls", "reason": "r"}));
        assert!(matches!(w.event(&cmd2, &on, true).as_slice(), [Planned::Post { .. }]));
        // With the default switches (approvals and questions off) a question tells nothing.
        let q = ev("approval.requested", serde_json::json!({"id": "q1", "conversation_id": conv, "kind": "question", "expires_at": 1_120_000, "question": "Quale?", "options": ["a", "b"]}));
        assert!(w.event(&q, &Prefs::default(), false).is_empty());
        // Resolved: the conversation may ask again later.
        w.event(&ev("approval.resolved", serde_json::json!({"id": "a1"})), &on, true);
        w.event(&ev("approval.resolved", serde_json::json!({"id": "a2"})), &on, true);
        let cmd3 = ev("approval.requested", serde_json::json!({"id": "a3", "conversation_id": conv, "kind": "command", "expires_at": 0, "command": "x", "reason": "y"}));
        assert_eq!(w.event(&cmd3, &on, true).len(), 2);
        // Not notified as today: cloud consent, memory; ids that are not plain never reach a click.
        assert!(w.event(&ev("approval.requested", serde_json::json!({"id": "m1", "kind": "memory", "text": "x"})), &on, true).is_empty());
        let odd = ev("job.finished", serde_json::json!({"id": "j9", "conversation_id": "../x", "status": "delivered"}));
        assert!(matches!(w.event(&odd, &on, true).as_slice(), [Planned::Post { chat: None, .. }]));
    }

    #[test]
    fn the_switches_come_from_the_hosts_preferences() {
        let prefs = serde_json::json!({"notifyWhenArcFinishes": true, "EarendelNotify.approval": true, "EarendelNotify.needsAnswer": false,
            "EarendelNotify.replyReady": false, "EarendelNotify.failed": true, "EarendelNotify.background": false, "EarendelShortcuts": {}});
        assert_eq!(
            Prefs::from_preferences(&prefs),
            Some(Prefs { enabled: true, approval: true, needs_answer: false, reply_ready: false, failed: true, background: false })
        );
        assert_eq!(Prefs::from_preferences(&serde_json::json!({"notifyWhenArcFinishes": true})), None, "an older host's partial answer changes nothing");
    }
}
