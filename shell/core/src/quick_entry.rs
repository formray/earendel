//! Quick Entry (native inventory N9.1–N9.4; the Swift app's `QuickEntry.swift`): a small panel over
//! any app, opened by a global shortcut (⌃⌥Space unless the person chose another), with a field and
//! the session to write to (a new one or a recent one). This module is the logic without Tauri: the
//! shortcut as the host keeps it ("control+option+49", "" for the standard one), why a combination is
//! refused (macOS, the shell's own menus, another app), the one registration kept or restored, the
//! sessions offered, and the panel's state from open to sent. The app registers the key with Carbon
//! (`platform::macos`), draws the panel (`ui/quick-entry.html`) and sends through the host's v1 chat.

use crate::{menus, shortcuts};
use serde::Serialize;
use std::collections::BTreeMap;

const SPACE: u32 = 49;
const ESCAPE: u32 = 53;
/// Carbon's `eventHotKeyExistsErr`: another app registered the combination first.
pub const HOT_KEY_EXISTS: i32 = -9878;
const CMD_KEY: u32 = 1 << 8;
const SHIFT_KEY: u32 = 1 << 9;
const OPTION_KEY: u32 = 1 << 11;
const CONTROL_KEY: u32 = 1 << 12;

/// A combination as macOS registers it: a virtual key code and the four modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub code: u32,
    pub control: bool,
    pub option: bool,
    pub shift: bool,
    pub command: bool,
}

fn tr(english: bool, it: &str, en: &str) -> String {
    if english { en } else { it }.to_string()
}

/// The system items with a key of their own (Tauri's predefined items): ⌥⌘H, ⌃⌘F.
const SYSTEM_KEYS: &[(&str, &str)] = &[("hideOthers", "CmdOrCtrl+Alt+H"), ("fullscreen", "CmdOrCtrl+Ctrl+F")];

fn is_function_key(code: u32) -> bool {
    shortcuts::key_name(code).is_some_and(|k| k.len() > 1 && k.starts_with('F') && k[1..].bytes().all(|b| b.is_ascii_digit()))
}

/// A key's name as the Swift app wrote it (`QuickEntryShortcut.keyName`).
fn key_title(code: u32, english: bool) -> String {
    let Some(key) = shortcuts::key_name(code) else { return tr(english, &format!("Tasto {code}"), &format!("Key {code}")) };
    match key {
        "Space" => tr(english, "Spazio", "Space"),
        "Enter" => tr(english, "Invio", "Return"),
        "Home" => tr(english, "Inizio", "Home"),
        "End" => tr(english, "Fine", "End"),
        "PageUp" => tr(english, "Pagina su", "Page Up"),
        "PageDown" => tr(english, "Pagina giù", "Page Down"),
        "Backspace" => "⌫".into(),
        "Delete" => "⌦".into(),
        "Escape" => "Esc".into(),
        "Left" => "←".into(),
        "Right" => "→".into(),
        "Up" => "↑".into(),
        "Down" => "↓".into(),
        other => other.to_string(),
    }
}

impl Shortcut {
    pub const STANDARD: Shortcut = Shortcut { code: SPACE, control: true, option: true, shift: false, command: false };

    /// The host's form (`QuickEntryShortcut(stored:)`): modifier names, then a key code below 128.
    pub fn parse(stored: &str) -> Option<Shortcut> {
        let mut parts: Vec<&str> = stored.split('+').filter(|p| !p.is_empty()).collect();
        let code: u32 = parts.pop()?.parse().ok()?;
        if code >= 128 {
            return None;
        }
        let mut s = Shortcut { code, control: false, option: false, shift: false, command: false };
        for part in parts {
            match part {
                "control" => s.control = true,
                "option" => s.option = true,
                "shift" => s.shift = true,
                "command" => s.command = true,
                _ => return None,
            }
        }
        Some(s)
    }

    /// The host's `EarendelQuickEntryShortcut`: "" and an unreadable value mean ⌃⌥Space.
    pub fn from_pref(stored: &str) -> Shortcut {
        Shortcut::parse(stored).unwrap_or(Shortcut::STANDARD)
    }

    /// "control+option+49": the modifiers by name in this order, then the key code.
    pub fn stored(&self) -> String {
        let names = [(self.control, "control"), (self.option, "option"), (self.shift, "shift"), (self.command, "command")];
        let mut out: Vec<String> = names.iter().filter(|(on, _)| *on).map(|(_, n)| n.to_string()).collect();
        out.push(self.code.to_string());
        out.join("+")
    }

    /// The symbols in the order macOS writes them, then the key: "⌃⌥Space" / "⌃⌥Spazio".
    pub fn title(&self, english: bool) -> String {
        let symbols = [(self.control, "⌃"), (self.option, "⌥"), (self.shift, "⇧"), (self.command, "⌘")];
        let mut out: String = symbols.iter().filter(|(on, _)| *on).map(|(_, s)| *s).collect();
        out.push_str(&key_title(self.code, english));
        out
    }

    pub fn carbon_modifiers(&self) -> u32 {
        [(self.command, CMD_KEY), (self.option, OPTION_KEY), (self.control, CONTROL_KEY), (self.shift, SHIFT_KEY)]
            .iter()
            .filter(|(on, _)| *on)
            .fold(0, |all, (_, bit)| all | bit)
    }

    pub fn from_carbon(code: u32, modifiers: u32) -> Shortcut {
        Shortcut {
            code,
            control: modifiers & CONTROL_KEY != 0,
            option: modifiers & OPTION_KEY != 0,
            shift: modifiers & SHIFT_KEY != 0,
            command: modifiers & CMD_KEY != 0,
        }
    }

    /// The menus' form ("Ctrl+Alt+Space"), None when the menus have no key for the code.
    pub fn accelerator(&self) -> Option<String> {
        shortcuts::from_stored(&self.stored()).filter(|a| !a.is_empty())
    }

    /// Why this combination cannot be a global shortcut, or None. Without ⌘, ⌃ or ⌥ it would take a
    /// key people type in every app (function keys alone are allowed); Esc closes the panel.
    pub fn problem(&self, english: bool) -> Option<String> {
        if self.code == ESCAPE {
            return Some(tr(english, "Esc chiude Quick Entry: scegli un altro tasto.", "Esc closes Quick Entry: choose another key."));
        }
        let typing = !(self.command || self.control || self.option);
        if typing && !is_function_key(self.code) {
            return Some(tr(
                english,
                "Usa almeno ⌘, ⌃ o ⌥: senza, la combinazione si scriverebbe in ogni campo di testo.",
                "Use at least ⌘, ⌃ or ⌥: without them, the combination would be typed into every text field.",
            ));
        }
        None
    }
}

/// A key of the shell's own menus: a global shortcut would take it over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuKey {
    pub title: String,
    pub accelerator: String,
}

/// The menus' keys now (`stored`: Settings › Shortcuts' choices), with their titles in the app's language.
pub fn menu_keys(stored: &BTreeMap<String, String>, english: bool) -> Vec<MenuKey> {
    let mut keys: Vec<MenuKey> = shortcuts::DEFAULTS
        .iter()
        .filter(|(id, _)| *id != "dictation")
        .filter_map(|(id, _)| Some(MenuKey { title: menus::label(id, english).to_string(), accelerator: shortcuts::current(stored, id)? }))
        .collect();
    // The system items with keys of their own (Tauri's predefined items, not remappable).
    for (id, accelerator) in SYSTEM_KEYS {
        keys.push(MenuKey { title: menus::label(id, english).to_string(), accelerator: accelerator.to_string() });
    }
    keys
    }

/// The sentence for the first owner found (macOS, then the menus), or None when the combination is
/// free as far as this Mac says. Another app's registration shows only when registering (`registration`).
pub fn find(shortcut: &Shortcut, system: &[Shortcut], menu: &[MenuKey], english: bool) -> Option<String> {
    let title = shortcut.title(english);
    if system.contains(shortcut) {
        return Some(if english {
            format!("{title} is already a macOS shortcut (System Settings › Keyboard › Shortcuts). Choose another one.")
        } else {
            format!("{title} è già una scorciatoia di macOS (Impostazioni di Sistema › Tastiera › Abbreviazioni). Scegline un’altra.")
        });
    }
    let wanted = shortcut.accelerator()?;
    let item = menu.iter().find(|m| shortcuts::canonical(&m.accelerator).as_deref() == Some(wanted.as_str()))?;
    Some(if english {
        format!("{title} is already Earendel’s “{}” command. Choose another one.", item.title)
    } else {
        format!("{title} è già il comando «{}» di Earendel. Scegline un’altra.", item.title)
    })
    }

/// RegisterEventHotKey's answer as a sentence: None when the shortcut is now active.
pub fn registration(status: i32, shortcut: &Shortcut, english: bool) -> Option<String> {
    let title = shortcut.title(english);
    match status {
        0 => None,
        HOT_KEY_EXISTS => Some(if english {
            format!("Another app already uses {title}. Choose another one.")
        } else {
            format!("Un’altra app usa già {title}. Scegline un’altra.")
        }),
        _ => Some(if english {
            format!("macOS did not accept {title} (error {status}). Choose another one.")
        } else {
            format!("macOS non ha accettato {title} (errore {status}). Scegline un’altra.")
        }),
    }
    }

/// Where the global key is registered: Carbon in the app, a fake in the tests.
pub trait Registrar {
    /// Carbon's status: 0 when registered.
    fn register(&mut self, shortcut: &Shortcut) -> i32;
    fn unregister(&mut self);
}

/// The choice in use and the app's one registration (`QuickEntryHotKeyCenter`). The page stores the
/// choice in the host's `/preferences` once the shell accepted it; the shell only registers.
#[derive(Debug)]
pub struct Center {
    pub enabled: bool,
    pub shortcut: Shortcut,
    /// Settings › Voice › Dictation shortcut, the key that dictates in the panel.
    pub dictation: Option<Shortcut>,
    active: bool,
    problem: Option<String>,
    pauses: u32,
    resume_active: bool,
    english: bool,
    log: Vec<String>,
}

impl Default for Center {
    fn default() -> Self {
        Center { enabled: true, shortcut: Shortcut::STANDARD, dictation: None, active: false, problem: None, pauses: 0, resume_active: false, english: false, log: Vec::new() }
    }
}

impl Center {
    /// Registered now, or to be registered again when the recorders stop.
    pub fn active(&self) -> bool {
        self.active
    }

    /// The last refusal; None when the shortcut works or is off.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Each registration's outcome since the last call, for the log.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// The saved choice at launch; a refusal is kept as `problem`.
    pub fn start(&mut self, enabled: bool, shortcut: Shortcut, r: &mut dyn Registrar, system: &[Shortcut], menu: &[MenuKey], english: bool) -> Option<String> {
        self.enabled = enabled;
        self.shortcut = shortcut;
        self.apply(shortcut, enabled, r, system, menu, english).err()
    }

    /// A new choice from Settings. A refused combination changes nothing and the previous one stays
    /// active; turning Quick Entry off always works.
    pub fn apply(&mut self, next: Shortcut, on: bool, r: &mut dyn Registrar, system: &[Shortcut], menu: &[MenuKey], english: bool) -> Result<(), String> {
        self.english = english;
        if !on {
            r.unregister();
            self.active = false;
            self.resume_active = false;
            self.problem = None;
            self.enabled = false;
            return Ok(());
        }
        if let Some(refusal) = next.problem(english).or_else(|| find(&next, system, menu, english)) {
            self.log.push(format!("{} refused: {refusal}", next.stored()));
            self.problem = Some(refusal.clone());
            return Err(refusal);
        }
        let previous = self.active.then_some(self.shortcut);
        let status = r.register(&next);
        self.log.push(format!("{} {} (status {status})", next.stored(), if status == 0 { "registered" } else { "not registered" }));
        if let Some(refusal) = registration(status, &next, english) {
            self.problem = Some(refusal.clone());
            self.active = false;
            if let Some(previous) = previous.filter(|p| *p != next) {
                self.active = self.pauses > 0 || r.register(&previous) == 0;
                if self.pauses > 0 {
                    r.unregister();
                }
            }
            return Err(refusal);
        }
        self.active = true;
        self.problem = None;
        self.shortcut = next;
        self.enabled = true;
        if self.pauses > 0 {
            // Checked and accepted; off until the last recorder stops.
            r.unregister();
            self.resume_active = true;
        }
        Ok(())
    }

    /// A recorder starts listening: the global key is off until every recorder stops (D-063).
    pub fn pause(&mut self, r: &mut dyn Registrar) {
        self.pauses += 1;
        if self.pauses != 1 {
            return;
        }
        self.resume_active = self.active;
        if self.active {
            r.unregister();
        }
    }

    /// A recorder stops; the last one brings the key back.
    pub fn resume(&mut self, r: &mut dyn Registrar) {
        if self.pauses == 0 {
            return;
        }
        self.pauses -= 1;
        if self.pauses > 0 || !self.resume_active {
            return;
        }
        let status = r.register(&self.shortcut);
        self.log.push(format!("{} {} after recording (status {status})", self.shortcut.stored(), if status == 0 { "registered" } else { "not registered" }));
        self.active = status == 0;
        self.problem = registration(status, &self.shortcut, self.english);
    }

    /// The page loaded again: no recorder listens any more, so the key comes back if it was on.
    pub fn reset(&mut self, r: &mut dyn Registrar) {
        if self.pauses > 0 {
            self.pauses = 1;
            self.resume(r);
        }
    }
}

/// A conversation the panel can write to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recent {
    pub id: String,
    pub title: String,
    pub updated_at: i64,
}

/// A row of the panel's session menu: `id` None is a new session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Target {
    pub id: Option<String>,
    pub title: String,
}

/// How many recent sessions the panel offers.
pub const RECENT_LIMIT: usize = 8;

/// The host's `GET /conversations` answer as the panel's list (archived ones left out).
pub fn recent_from_list(list: &serde_json::Value) -> Vec<Recent> {
    let Some(rows) = list["conversations"].as_array() else { return Vec::new() };
    rows.iter()
        .filter(|c| !c["archived"].as_bool().unwrap_or(false))
        .filter_map(|c| {
            Some(Recent { id: c["id"].as_str()?.to_string(), title: c["title"].as_str().unwrap_or_default().to_string(), updated_at: c["updated_at"].as_i64().unwrap_or(0) })
        })
        .collect()
    }

/// «New session» first, then the most recently active sessions; an id that is not a chat id is never offered.
pub fn options(recent: &[Recent], english: bool) -> Vec<Target> {
    let mut rows: Vec<&Recent> = recent.iter().filter(|r| crate::notices::valid_chat_id(&r.id)).collect();
    rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    let mut out = vec![Target { id: None, title: tr(english, "Nuova sessione", "New session") }];
    out.extend(rows.into_iter().take(RECENT_LIMIT).map(|r| Target { id: Some(r.id.clone()), title: r.title.clone() }));
    out
    }

/// Why a send did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendFailure {
    /// The services are down or being restarted (the window's banner says which).
    ServicesDown,
    /// The host did not answer.
    NoAnswer,
    /// No chat to send to yet (the host is still starting, or this run did not start it).
    NotReady,
    /// The host refused, with its words.
    Refused(String),
}

/// What the panel says; every failure says the text is still there.
pub fn failure_text(failure: &SendFailure, english: bool) -> String {
    match failure {
        SendFailure::ServicesDown => tr(
            english,
            "I servizi di Earendel non rispondono adesso: la finestra dice cosa sta facendo. Il testo è ancora qui: riprova quando la chat risponde.",
            "Earendel's services are not answering right now: the window says what it is doing. The text is still here: try again when the chat answers.",
        ),
        SendFailure::NoAnswer => tr(english, "La chat non ha risposto. Il testo è ancora qui: riprova.", "The chat did not answer. Your text is still here: try again."),
        SendFailure::NotReady => tr(
            english,
            "La chat non è ancora pronta. Il testo è ancora qui: riprova tra poco.",
            "The chat is not ready yet. Your text is still here: try again shortly.",
        ),
        SendFailure::Refused(why) => {
            if english {
                format!("The chat refused the text: {why}. Your text is still here.")
            } else {
                format!("La chat ha rifiutato il testo: {why}. Il testo è ancora qui.")
            }
        }
    }
    }

/// One send asked of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub attempt: u64,
    pub text: String,
    pub target: Option<String>,
}

/// The panel from open to sent (`QuickEntryPanel`): the page draws it from `view`.
#[derive(Debug, Default)]
pub struct Panel {
    open: bool,
    sending: bool,
    attempt: u64,
    last: Option<String>,
    options: Vec<Target>,
    selected: usize,
    text: String,
    status: Option<String>,
    sending_to: Option<String>,
    dictation: Option<Dictation>,
}

/// What the panel page shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PanelView {
    pub open: bool,
    pub sending: bool,
    pub options: Vec<Target>,
    pub selected: usize,
    /// The text to show in the field: the failed one after a late failure, "" after a send.
    pub text: String,
    pub status: Option<String>,
    pub english: bool,
    /// The microphone and its key; None when dictation is off.
    pub dictation: Option<DictationView>,
}

impl Panel {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn sending(&self) -> bool {
        self.sending
    }

    /// Opens with these sessions, the one picked last time selected while it is still among them.
    pub fn open(&mut self, options: Vec<Target>) {
        self.selected = options.iter().position(|t| t.id == self.last).unwrap_or(0);
        self.options = options;
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Settings › Voice and the dictation key, from `/preferences`: true when they changed (only then is
    /// the page drawn again, so an unrelated preference never resets the panel's session or text).
    pub fn set_dictation(&mut self, dictation: Option<Dictation>) -> bool {
        let changed = self.dictation != dictation;
        self.dictation = dictation;
        changed
    }

    /// Text typed in the field, kept for a reopening.
    pub fn typed(&mut self, text: &str) {
        if !self.sending {
            self.text = text.to_string();
        }
    }

    /// Return in the field: a send to the chosen session, or None (nothing but spaces, or a send is pending).
    pub fn submit(&mut self, text: &str, selected: usize) -> Option<Outgoing> {
        let trimmed = text.trim();
        if trimmed.is_empty() || self.sending {
            return None;
        }
        let target = self.options.get(selected).and_then(|t| t.id.clone());
        self.selected = if self.options.get(selected).is_some() { selected } else { 0 };
        self.last = target.clone();
        self.sending_to = target.clone();
        self.attempt += 1;
        self.sending = true;
        self.text = text.to_string();
        self.status = None;
        Some(Outgoing { attempt: self.attempt, text: trimmed.to_string(), target })
    }

    /// The app's answer, also after the panel was closed: a failure opens it again with the text and
    /// its session, so nothing typed is lost. An earlier attempt's answer is ignored (false).
    pub fn finished(&mut self, attempt: u64, result: Result<(), String>) -> bool {
        if attempt != self.attempt || !self.sending {
            return false;
        }
        self.sending = false;
        match result {
            Ok(()) => {
                self.text.clear();
                self.status = None;
                self.open = false;
            }
            Err(message) => {
                self.open = true;
                if let Some(index) = self.options.iter().position(|t| t.id == self.sending_to) {
                    self.selected = index;
                }
                self.status = Some(message);
            }
        }
        true
    }

    pub fn view(&self, english: bool) -> PanelView {
        PanelView {
            open: self.open,
            sending: self.sending,
            options: self.options.clone(),
            selected: self.selected,
            text: self.text.clone(),
            status: self.status.clone(),
            english,
            dictation: self.dictation.as_ref().map(|d| d.view(english)),
        }
    }
}

/// What a `/preferences` read asks of the key.
#[derive(Debug, PartialEq, Eq)]
pub enum FromPreferences {
    /// Values already acted on, or the key is already so.
    Nothing,
    /// The launch's registration.
    Start,
    /// A change made elsewhere (another window, an import).
    Change,
}

/// The last `/preferences` values acted on. At launch a GET and the carry-over's `preferences.updated`
/// bring the same values: only the first registers.
#[derive(Default)]
pub struct Seen(Option<(bool, Shortcut)>);

impl Seen {
    /// `current` is the key's state now (`Center`'s enabled and shortcut): a value Settings already
    /// registered (it stores after `ok`) needs nothing.
    pub fn next(&mut self, enabled: bool, shortcut: Shortcut, current: (bool, Shortcut)) -> FromPreferences {
        let value = Some((enabled, shortcut));
        if self.0 == value {
            return FromPreferences::Nothing;
        }
        let first = self.0.is_none();
        self.0 = value;
        if first {
            FromPreferences::Start
        } else if current == (enabled, shortcut) {
            FromPreferences::Nothing
        } else {
            FromPreferences::Change
        }
    }
}

/// The main window when the panel goes. The Swift panel is non-activating, so ⌃⌥Space over a hidden
/// Earendel (⌘H) showed the panel alone; here showing the panel activates the app, which unhides it,
/// so the main window is put away while the panel is up and the app hidden again after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainWindow {
    Untouched,
    HideAgain,
    /// A send opened its conversation: the person sees it.
    Show,
}

pub fn main_window_after(hidden_at_open: bool, sent: bool) -> MainWindow {
    match (hidden_at_open, sent) {
        (false, _) => MainWindow::Untouched,
        (true, false) => MainWindow::HideAgain,
        (true, true) => MainWindow::Show,
    }
}


/// The dictation key's standard in the host's form: ⌘D (the Swift app's `AppShortcuts` "dictation").
const DICTATION_STANDARD: &str = "command+2";

/// A key as the panel page matches a `keydown`: `KeyboardEvent.code` (the key's place, as a Mac key
/// code is, so any keyboard layout) and the four modifiers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PageKey {
    pub code: String,
    pub meta: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Shortcut {
    /// The key as the page sees it; None for a key code the shell has no name for.
    pub fn page_key(&self) -> Option<PageKey> {
        let name = shortcuts::key_name(self.code)?;
        let code = match name {
            "=" => "Equal".to_string(),
            "-" => "Minus".to_string(),
            "[" => "BracketLeft".to_string(),
            "]" => "BracketRight".to_string(),
            "'" => "Quote".to_string(),
            ";" => "Semicolon".to_string(),
            "\\" => "Backslash".to_string(),
            "," => "Comma".to_string(),
            "/" => "Slash".to_string(),
            "." => "Period".to_string(),
            "`" => "Backquote".to_string(),
            "Left" | "Right" | "Up" | "Down" => format!("Arrow{name}"),
            n if n.len() == 1 && n.as_bytes()[0].is_ascii_uppercase() => format!("Key{n}"),
            n if n.len() == 1 && n.as_bytes()[0].is_ascii_digit() => format!("Digit{n}"),
            n => n.to_string(),
        };
        Some(PageKey { code, meta: self.command, ctrl: self.control, alt: self.option, shift: self.shift })
    }
}

/// A key in the host's form as the page sees it ("" or unreadable: None).
pub fn page_key(stored: &str) -> Option<PageKey> {
    Shortcut::parse(stored)?.page_key()
}

/// The panel's microphone (the Swift app's `QuickEntryDictation`): its key (None when turned off in
/// Settings › Shortcuts; the button stays) and the longest recording in seconds (0: no limit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dictation {
    pub shortcut: Option<Shortcut>,
    pub max_seconds: u32,
}

/// The dictation from `/preferences`: None when Settings › Voice › Dictation is off (no microphone,
/// no key), as in the Swift app.
pub fn dictation_from(p: &serde_json::Value) -> Option<Dictation> {
    if p["EarendelVoiceDictation"].as_bool() == Some(false) {
        return None;
    }
    let stored = p["EarendelShortcuts"]["dictation"].as_str().unwrap_or(DICTATION_STANDARD);
    let max_seconds = p["EarendelVoiceMaxSeconds"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32;
    Some(Dictation { shortcut: Shortcut::parse(stored), max_seconds })
}

/// What the page needs to dictate: the key, the limit and the button's words in the app's language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationView {
    pub key: Option<PageKey>,
    pub max_seconds: u32,
    /// The button at rest, with its key.
    pub idle: String,
    pub listening: String,
    pub transcribing: String,
    /// The microphone was refused (System Settings › Privacy & Security › Microphone).
    pub microphone: String,
    /// A recording that could not be made.
    pub failed: String,
}

impl Dictation {
    fn view(&self, english: bool) -> DictationView {
        let dictate = tr(english, "Detta", "Dictate");
        DictationView {
            key: self.shortcut.and_then(|s| s.page_key()),
            max_seconds: self.max_seconds,
            idle: match self.shortcut.filter(|s| s.page_key().is_some()) {
                Some(s) => format!("{dictate} ({})", s.title(english)),
                None => dictate,
            },
            listening: tr(english, "Sto ascoltando: premi di nuovo per scrivere il testo", "Listening: press again to write the text"),
            transcribing: tr(english, "Trascrivo…", "Transcribing…"),
            microphone: tr(
                english,
                "Earendel non può usare il microfono: consentilo in Impostazioni di Sistema → Privacy e sicurezza → Microfono.",
                "Earendel cannot use the microphone: allow it in System Settings → Privacy & Security → Microphone.",
            ),
            failed: tr(english, "Dettatura non riuscita.", "Dictation failed."),
        }
    }
}

fn dictation_failed(english: bool, why: &str) -> String {
    let why = why.trim().trim_end_matches('.');
    if english {
        format!("Dictation failed: {why}.")
    } else {
        format!("Dettatura non riuscita: {why}.")
    }
}

/// The host's `POST /voice/transcribe` answer: the text (empty when nothing was heard: nothing is
/// added), or why it failed in the app's language.
pub fn transcript(status: u16, body: &serde_json::Value, english: bool) -> Result<String, String> {
    if status == 200 {
        return body["text"].as_str().map(|t| t.trim().to_string()).ok_or_else(|| tr(english, "Dettatura non riuscita.", "Dictation failed."));
    }
    let why = body["error"]["message"].as_str().map(str::to_string).unwrap_or_else(|| format!("HTTP {status}"));
    Err(dictation_failed(english, &why))
}

/// The recording to the host's voice (`POST /earendel/chat/v1/voice/transcribe`, as the chat's
/// composer sends it): the text, or why not in the app's language. Blocking: whisper on this Mac can
/// take a while for a long recording.
pub fn transcribe(endpoint: crate::http::Endpoint, token: &str, audio: &[u8], media: &str, english: bool) -> Result<String, String> {
    let mut request = crate::http::Request::post("/earendel/chat/v1/voice/transcribe", Some(token), audio);
    request.timeout = std::time::Duration::from_secs(300);
    request.headers.push(("Content-Type", media.to_string()));
    let reply = crate::http::send(endpoint, &request).map_err(|_| dictation_unanswered(english))?;
    transcript(reply.status, &reply.json().unwrap_or_default(), english)
}

/// The recording's type as the page says it (`MediaRecorder.mimeType`), sent as the request's
/// `Content-Type`: only an audio type of printable characters, else WebKit's usual one.
pub fn recording_type(said: Option<&str>) -> String {
    match said {
        Some(t) if t.starts_with("audio/") && t.len() <= 100 && t.bytes().all(|b| b.is_ascii_graphic() || b == b' ') => t.to_string(),
        _ => "audio/webm".to_string(),
    }
}

/// The host did not answer the transcription.
pub fn dictation_unanswered(english: bool) -> String {
    dictation_failed(english, tr(english, "la chat non ha risposto", "the chat did not answer").as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: &str, meta: bool, ctrl: bool, alt: bool, shift: bool) -> PageKey {
        PageKey { code: code.into(), meta, ctrl, alt, shift }
    }

    #[test]
    fn the_dictation_key_as_the_panel_page_matches_it() {
        // The host keeps "command+2" (⌘D, the Swift app's default); the page sees KeyboardEvent.code.
        assert_eq!(page_key("command+2"), Some(key("KeyD", true, false, false, false)));
        assert_eq!(page_key("control+option+49"), Some(key("Space", false, true, true, false)));
        assert_eq!(page_key("shift+command+18"), Some(key("Digit1", true, false, false, true)));
        assert_eq!(page_key("option+96"), Some(key("F5", false, false, true, false)));
        assert_eq!(page_key("command+43"), Some(key("Comma", true, false, false, false)));
        assert_eq!(page_key("command+126"), Some(key("ArrowUp", true, false, false, false)));
        assert_eq!(page_key(""), None, "turned off: no key, the microphone stays");
        assert_eq!(page_key("command+200"), None);
        assert_eq!(page_key("nonsense"), None);
    }

    #[test]
    fn dictation_follows_the_voice_settings() {
        use serde_json::json;
        // Nothing stored: on, ⌘D, no limit.
        let cmd_d = Shortcut::parse("command+2");
        assert_eq!(dictation_from(&json!({})), Some(Dictation { shortcut: cmd_d, max_seconds: 0 }));
        // Settings › Voice › Dictation off hides the microphone and its key.
        assert_eq!(dictation_from(&json!({ "EarendelVoiceDictation": false })), None);
        let p = json!({ "EarendelShortcuts": { "dictation": "control+option+2" }, "EarendelVoiceMaxSeconds": 60 });
        assert_eq!(dictation_from(&p), Some(Dictation { shortcut: Shortcut::parse("control+option+2"), max_seconds: 60 }));
        // The key turned off in Settings › Shortcuts: the microphone is still there.
        let p = json!({ "EarendelShortcuts": { "dictation": "" } });
        assert_eq!(dictation_from(&p), Some(Dictation { shortcut: None, max_seconds: 0 }));
    }

    #[test]
    fn the_panel_view_carries_dictation_in_the_apps_language() {
        let mut p = Panel::default();
        assert!(p.view(false).dictation.is_none(), "no microphone until the preferences are read");
        assert!(p.set_dictation(Some(Dictation { shortcut: Shortcut::parse("command+2"), max_seconds: 30 })));
        assert!(!p.set_dictation(Some(Dictation { shortcut: Shortcut::parse("command+2"), max_seconds: 30 })), "the same values: nothing to draw");
        let it = p.view(false).dictation.unwrap();
        assert_eq!(it.key, Some(key("KeyD", true, false, false, false)));
        assert_eq!(it.max_seconds, 30);
        assert_eq!(it.idle, "Detta (⌘D)");
        assert_eq!(it.listening, "Sto ascoltando: premi di nuovo per scrivere il testo");
        assert_eq!(it.transcribing, "Trascrivo…");
        assert!(it.microphone.contains("Privacy e sicurezza → Microfono"));
        let en = p.view(true).dictation.unwrap();
        assert_eq!(en.idle, "Dictate (⌘D)");
        assert_eq!(en.listening, "Listening: press again to write the text");
        assert_eq!(en.failed, "Dictation failed.");
        assert!(p.set_dictation(Some(Dictation { shortcut: None, max_seconds: 0 })));
        assert_eq!(p.view(true).dictation.unwrap().idle, "Dictate", "no key, no key in the tooltip");
        assert!(p.set_dictation(None));
        assert!(p.view(true).dictation.is_none());
    }

    #[test]
    fn the_recordings_type_goes_to_the_host_only_when_it_is_one() {
        assert_eq!(recording_type(Some("audio/webm;codecs=opus")), "audio/webm;codecs=opus");
        assert_eq!(recording_type(Some("audio/mp4")), "audio/mp4");
        // Never a header of the page's own making, never anything but audio.
        assert_eq!(recording_type(Some("audio/webm\r\nX-Evil: 1")), "audio/webm");
        assert_eq!(recording_type(Some("text/html")), "audio/webm");
        assert_eq!(recording_type(None), "audio/webm");
    }

    #[test]
    fn a_recording_goes_to_the_hosts_voice_as_it_was_made() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let host = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            while !String::from_utf8_lossy(&seen).ends_with("RIFFwav") {
                let n = s.read(&mut buf).unwrap();
                assert!(n > 0, "the request ended early");
                seen.extend_from_slice(&buf[..n]);
            }
            let body = br#"{"text":" ciao Arc "}"#;
            s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes()).unwrap();
            s.write_all(body).unwrap();
            String::from_utf8_lossy(&seen).to_string()
        });
        let text = transcribe(crate::http::Endpoint { port }, "tok", b"RIFFwav", "audio/wav", true);
        let request = host.join().unwrap();
        assert_eq!(text, Ok("ciao Arc".into()));
        assert!(request.starts_with("POST /earendel/chat/v1/voice/transcribe HTTP/1.1\r\n"), "{request}");
        assert!(request.contains("Authorization: Bearer tok\r\n"));
        assert!(request.contains("Content-Type: audio/wav\r\n") && !request.contains("application/json\r\nContent-Length"));
        // Nothing listening: the reason, not a hang.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(transcribe(crate::http::Endpoint { port: free }, "tok", b"x", "audio/wav", false), Err("Dettatura non riuscita: la chat non ha risposto.".into()));
    }

    #[test]
    fn the_hosts_transcription_or_why_it_failed() {
        use serde_json::json;
        assert_eq!(transcript(200, &json!({ "text": "ciao Arc" }), false), Ok("ciao Arc".into()));
        // Nothing heard is not a failure: nothing is added to the field.
        assert_eq!(transcript(200, &json!({ "text": "" }), true), Ok(String::new()));
        let off = json!({ "error": { "code": "voice_unavailable", "message": "Dictation is not available on this Mac" } });
        assert_eq!(transcript(503, &off, true), Err("Dictation failed: Dictation is not available on this Mac.".into()));
        assert_eq!(transcript(503, &off, false), Err("Dettatura non riuscita: Dictation is not available on this Mac.".into()));
        assert_eq!(transcript(500, &json!(null), true), Err("Dictation failed: HTTP 500.".into()));
        assert_eq!(transcript(200, &json!({}), false), Err("Dettatura non riuscita.".into()));
        assert_eq!(dictation_unanswered(true), "Dictation failed: the chat did not answer.");
    }

    #[test]
    fn a_hidden_app_stays_hidden_behind_the_panel() {
        // The Swift panel is non-activating: ⌃⌥Space over a hidden Earendel shows the panel only.
        assert_eq!(main_window_after(true, false), MainWindow::HideAgain);
        // A send opens its conversation in the main window (§1.7).
        assert_eq!(main_window_after(true, true), MainWindow::Show);
        assert_eq!(main_window_after(false, false), MainWindow::Untouched);
        assert_eq!(main_window_after(false, true), MainWindow::Untouched);
    }

    const K: u32 = 40;
    const N: u32 = 45;
    const J: u32 = 38;
    const F13: u32 = 105;

    fn s(code: u32, control: bool, option: bool, shift: bool, command: bool) -> Shortcut {
        Shortcut { code, control, option, shift, command }
    }

    #[derive(Default)]
    struct FakeRegistrar {
        taken: Vec<String>,
        registered: Option<Shortcut>,
    }

    impl Registrar for FakeRegistrar {
        fn register(&mut self, shortcut: &Shortcut) -> i32 {
            self.unregister();
            if self.taken.contains(&shortcut.stored()) {
                return HOT_KEY_EXISTS;
            }
            self.registered = Some(*shortcut);
            0
        }
        fn unregister(&mut self) {
            self.registered = None;
        }
    }

    #[test]
    fn the_shortcut_is_written_stored_and_checked_as_the_swift_app_did() {
        let standard = Shortcut::STANDARD;
        assert_eq!(standard.title(false), "⌃⌥Spazio");
        assert_eq!(standard.title(true), "⌃⌥Space");
        assert_eq!(standard.stored(), "control+option+49");
        assert_eq!(Shortcut::parse(&standard.stored()), Some(standard));
        let k = s(K, false, false, true, true);
        assert_eq!(k.title(true), "⇧⌘K", "macOS order");
        assert_eq!(Shortcut::from_carbon(k.code, k.carbon_modifiers()), k, "Carbon modifiers round trip");
        assert_eq!(Shortcut::from_carbon(SPACE, CMD_KEY), s(SPACE, false, false, false, true));
        assert_eq!(Shortcut::parse("hyper+49"), None);
        assert_eq!(Shortcut::parse("control+"), None);
        assert_eq!(Shortcut::parse("control+999"), None);
        assert_eq!(Shortcut::from_pref(""), standard, "the host keeps the standard key as \"\"");
        assert_eq!(Shortcut::from_pref("rubbish"), standard, "a damaged value falls back to ⌃⌥Space");
        assert_eq!(Shortcut::from_pref("command+option+40"), s(K, false, true, false, true));
        assert_eq!(standard.accelerator().as_deref(), Some("Ctrl+Alt+Space"));
        assert_eq!(s(K, false, true, false, true).accelerator().as_deref(), Some("CmdOrCtrl+Alt+K"));
        assert_eq!(s(10, true, false, false, false).title(true), "⌃Key 10");
        assert_eq!(s(10, true, false, false, false).title(false), "⌃Tasto 10");
    }

    #[test]
    fn a_plain_key_and_esc_are_refused_a_function_key_alone_is_not() {
        assert_eq!(Shortcut::STANDARD.problem(false), None);
        assert_eq!(s(K, false, false, true, true).problem(false), None);
        assert!(s(K, false, false, false, false).problem(false).is_some(), "a plain key");
        assert!(s(K, false, false, true, false).problem(false).unwrap().contains("⌘, ⌃ o ⌥"), "shift alone, with the reason");
        assert!(s(K, false, false, true, false).problem(true).unwrap().contains("⌘, ⌃ or ⌥"));
        assert_eq!(s(F13, false, false, false, false).problem(false), None, "a function key alone");
        assert!(s(ESCAPE, false, false, false, true).problem(false).unwrap().contains("Esc"), "Esc closes the panel");
    }

    #[test]
    fn macos_and_the_menus_own_their_keys() {
        let spotlight = s(SPACE, false, false, false, true);
        let system = [spotlight, s(SPACE, true, false, false, false)];
        let menu = menu_keys(&BTreeMap::new(), false);
        assert!(menu.contains(&MenuKey { title: "Nuova sessione".into(), accelerator: "CmdOrCtrl+N".into() }), "{menu:?}");
        assert!(menu.iter().any(|m| m.accelerator == "CmdOrCtrl+Shift+Z"), "⇧⌘Z (Redo)");
        assert!(menu.iter().all(|m| m.title != "dictation"), "the dictation key is the panel's own, not a menu item");
        assert!(find(&spotlight, &system, &menu, false).unwrap().contains("macOS"));
        assert!(find(&spotlight, &system, &menu, true).unwrap().starts_with("⌘Space is already a macOS shortcut"));
        let new = find(&s(N, false, false, false, true), &system, &menu, false).unwrap();
        assert!(new.contains("«Nuova sessione»"), "{new}");
        let new = find(&s(N, false, false, false, true), &system, &menu_keys(&BTreeMap::new(), true), true).unwrap();
        assert_eq!(new, "⌘N is already Earendel’s “New session” command. Choose another one.");
        assert_eq!(find(&Shortcut::STANDARD, &system, &menu, false), None, "⌃⌥Space is free here");
        // A key the person moved in Settings › Shortcuts is the menu's where it is now.
        let moved: BTreeMap<String, String> = [("newSession".to_string(), "CmdOrCtrl+Alt+K".to_string())].into();
        let menu = menu_keys(&moved, false);
        assert!(find(&s(K, false, true, false, true), &[], &menu, false).unwrap().contains("«Nuova sessione»"));
        assert_eq!(find(&s(N, false, false, false, true), &[], &menu, false), None);
        assert_eq!(registration(0, &Shortcut::STANDARD, false), None);
        assert!(registration(HOT_KEY_EXISTS, &Shortcut::STANDARD, false).unwrap().starts_with("Un’altra app usa già ⌃⌥Spazio"));
        assert!(registration(HOT_KEY_EXISTS, &Shortcut::STANDARD, true).unwrap().starts_with("Another app already uses ⌃⌥Space"));
        assert!(registration(-50, &Shortcut::STANDARD, false).unwrap().contains("-50"), "other errors carry their code");
    }

    #[test]
    fn a_refused_choice_keeps_the_previous_key_and_off_always_works() {
        let mut r = FakeRegistrar::default();
        let mut c = Center::default();
        let spotlight = s(SPACE, false, false, false, true);
        let system = [spotlight];
        assert!(c.enabled && c.shortcut == Shortcut::STANDARD);
        assert_eq!(c.start(true, Shortcut::STANDARD, &mut r, &system, &[], false), None);
        assert!(r.registered == Some(Shortcut::STANDARD) && c.active(), "registered at launch");
        assert_eq!(c.take_log(), vec!["control+option+49 registered (status 0)"]);

        let k = s(K, false, true, false, true);
        assert_eq!(c.apply(k, true, &mut r, &system, &[], false), Ok(()));
        assert!(r.registered == Some(k) && c.shortcut == k, "a free combination replaces the old one");

        assert!(c.apply(spotlight, true, &mut r, &system, &[], false).unwrap_err().contains("macOS"));
        assert!(c.take_log().last().unwrap().starts_with("command+49 refused: "));
        assert!(r.registered == Some(k) && c.shortcut == k && c.problem().is_some(), "the previous one stays");

        let taken = s(J, true, true, false, false);
        r.taken = vec![taken.stored()];
        assert!(c.apply(taken, true, &mut r, &system, &[], false).unwrap_err().contains("Un’altra app"));
        assert!(c.take_log().contains(&format!("control+option+38 not registered (status {HOT_KEY_EXISTS})")));
        assert!(r.registered == Some(k) && c.active() && c.shortcut == k, "the previous one is registered again");

        assert_eq!(c.apply(k, false, &mut r, &system, &[], false), Ok(()));
        assert!(r.registered.is_none() && !c.active() && !c.enabled && c.problem().is_none(), "off: nothing registered");
        let mut again = Center::default();
        let mut r2 = FakeRegistrar::default();
        assert_eq!(again.start(false, k, &mut r2, &system, &[], false), None);
        assert!(!again.active() && again.shortcut == k && r2.registered.is_none(), "launched off, the combination remembered");

        // A saved key that became macOS's own at launch: nothing registered, the reason kept.
        let mut c = Center::default();
        assert!(c.start(true, spotlight, &mut r2, &system, &[], true).unwrap().contains("macOS"));
        assert!(!c.active() && r2.registered.is_none() && c.shortcut == spotlight);
    }

    #[test]
    fn while_a_recorder_listens_the_key_is_off() {
        let mut r = FakeRegistrar::default();
        let mut c = Center::default();
        c.start(true, Shortcut::STANDARD, &mut r, &[], &[], false);
        c.pause(&mut r);
        c.pause(&mut r);
        assert!(r.registered.is_none(), "off while recording");
        c.resume(&mut r);
        assert!(r.registered.is_none(), "two starts need two stops");
        c.resume(&mut r);
        assert_eq!(r.registered, Some(Shortcut::STANDARD), "back after the last");
        c.resume(&mut r);
        assert_eq!(r.registered, Some(Shortcut::STANDARD), "a stop too many changes nothing");

        // A choice made while recording is checked (another app's key is reported) but stays off.
        let k = s(K, false, true, false, true);
        c.pause(&mut r);
        r.taken = vec![s(J, true, true, false, false).stored()];
        assert!(c.apply(s(J, true, true, false, false), true, &mut r, &[], &[], false).is_err());
        assert!(r.registered.is_none(), "still off");
        assert_eq!(c.apply(k, true, &mut r, &[], &[], false), Ok(()));
        assert!(r.registered.is_none() && c.shortcut == k, "accepted, still off");
        c.resume(&mut r);
        assert_eq!(r.registered, Some(k), "the new key comes on");

        // Off while recording stays off afterwards.
        c.pause(&mut r);
        assert_eq!(c.apply(k, false, &mut r, &[], &[], false), Ok(()));
        c.resume(&mut r);
        assert!(r.registered.is_none());

        // A page that loads again while two recorders listened: the key comes back at once.
        assert_eq!(c.apply(k, true, &mut r, &[], &[], false), Ok(()));
        c.pause(&mut r);
        c.pause(&mut r);
        c.reset(&mut r);
        assert_eq!(r.registered, Some(k));
        c.reset(&mut r);
        assert_eq!(r.registered, Some(k), "a reset with nothing paused changes nothing");
    }

    #[test]
    fn the_panel_offers_a_new_session_then_the_recent_ones() {
        let mut rows: Vec<Recent> = (0..12).map(|i| Recent { id: format!("chat-{i}"), title: format!("Sessione {i}"), updated_at: i }).collect();
        rows.push(Recent { id: "bad id/../x".into(), title: "Rotta".into(), updated_at: 99 });
        let o = options(&rows, false);
        assert_eq!(o[0], Target { id: None, title: "Nuova sessione".into() });
        assert_eq!(options(&rows, true)[0].title, "New session");
        assert_eq!(o.len(), 1 + RECENT_LIMIT);
        assert_eq!(o[1], Target { id: Some("chat-11".into()), title: "Sessione 11".into() }, "most recent first");
        assert!(!o.iter().any(|t| t.title == "Rotta"), "never an id that is not a chat id");
        assert_eq!(options(&[], false).len(), 1);

        let list = serde_json::json!({"conversations": [
            {"id": "a", "title": "Analisi del log", "updated_at": 2, "archived": false},
            {"id": "b", "title": "Driver I2C", "updated_at": 5, "archived": false},
            {"id": "c", "title": "Vecchia", "updated_at": 9, "archived": true},
            {"title": "senza id"}
        ]});
        assert_eq!(
            recent_from_list(&list),
            vec![Recent { id: "a".into(), title: "Analisi del log".into(), updated_at: 2 }, Recent { id: "b".into(), title: "Driver I2C".into(), updated_at: 5 }]
        );
        assert!(recent_from_list(&serde_json::json!({"error": "x"})).is_empty());
    }

    #[test]
    fn every_failure_says_the_text_is_kept() {
        for f in [SendFailure::ServicesDown, SendFailure::NoAnswer, SendFailure::NotReady, SendFailure::Refused("text is empty".into())] {
            assert!(failure_text(&f, false).contains("Il testo è ancora qui"), "{f:?}");
            assert!(failure_text(&f, true).contains("text is still here"), "{f:?}");
        }
        assert!(failure_text(&SendFailure::ServicesDown, false).contains("non rispondono"));
        assert!(failure_text(&SendFailure::Refused("text is empty".into()), true).contains("text is empty"));
    }

    #[test]
    fn the_panel_sends_once_keeps_a_failed_text_and_remembers_the_session() {
        let mut p = Panel::default();
        let rows = vec![Recent { id: "chat-a".into(), title: "Analisi del log".into(), updated_at: 2 }, Recent { id: "chat-b".into(), title: "Driver I2C".into(), updated_at: 5 }];
        p.open(options(&rows, false));
        let v = p.view(false);
        assert!(v.open && v.selected == 0);
        assert_eq!(v.options.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Nuova sessione", "Driver I2C", "Analisi del log"]);

        assert_eq!(p.submit("   ", 0), None, "nothing to send");
        let out = p.submit("  controlla i test del driver \n", 1).unwrap();
        assert_eq!((out.text.as_str(), out.target.as_deref()), ("controlla i test del driver", Some("chat-b")), "trimmed, to the chosen session");
        assert!(p.sending() && p.view(false).sending);
        assert_eq!(p.submit("ancora", 1), None, "no second send while the first waits");

        // Esc while it waits; the send then fails: the panel comes back with the text and the session.
        p.close();
        assert!(!p.is_open());
        assert!(p.finished(out.attempt, Err("La chat non era pronta. Il testo è ancora qui: riprova.".into())));
        let v = p.view(false);
        assert!(v.open && !v.sending && v.selected == 1 && v.text == "  controlla i test del driver \n", "{v:?}");
        assert!(v.status.unwrap().contains("non era pronta"));

        // An earlier attempt's answer is ignored.
        let second = p.submit(&v.text, 1).unwrap();
        assert!(!p.finished(out.attempt, Ok(())), "stale");
        assert!(p.sending());
        assert!(p.finished(second.attempt, Ok(())));
        let v = p.view(false);
        assert!(!v.open && v.text.is_empty() && v.status.is_none(), "sent: empty and closed");

        p.open(options(&rows, false));
        assert_eq!(p.view(false).selected, 1, "the session picked last time is offered again");
        p.typed("bozza");
        p.close();
        p.open(options(&rows[..1], false));
        let v = p.view(true);
        assert_eq!((v.selected, v.text.as_str(), v.english), (0, "bozza", true), "a session gone falls back to a new one; the draft stays");
    }

    #[test]
    fn preferences_act_once_per_value() {
        let refused = s(49, false, true, false, true);
        let free = s(K, true, true, false, false);
        let mut seen = Seen::default();
        assert_eq!(seen.next(true, refused, (true, Shortcut::STANDARD)), FromPreferences::Start, "the launch's first read registers");
        assert_eq!(seen.next(true, refused, (true, Shortcut::STANDARD)), FromPreferences::Nothing, "the same values again (GET, then preferences.updated) do nothing");
        assert_eq!(seen.next(true, free, (true, free)), FromPreferences::Nothing, "Settings already registered what it stored");
        assert_eq!(seen.next(false, free, (true, free)), FromPreferences::Change, "a change made elsewhere is applied");
        assert_eq!(seen.next(false, free, (false, free)), FromPreferences::Nothing);
    }
}
