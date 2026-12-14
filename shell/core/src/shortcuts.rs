//! The menus' keyboard shortcuts, each remappable (native inventory N1.25; the Swift app's
//! `AppShortcuts.swift`). Ids and defaults are the Swift app's, so its Settings › Shortcuts page ports
//! as it is. A choice is stored in `<support>/shell/shortcuts.json` as `{id: accelerator}`, `""` for
//! none; an id that is missing keeps its default, so nothing changes until the person picks.
//! Accelerators are Tauri's ("CmdOrCtrl+Shift+Z"), always written in one canonical form.

use std::collections::BTreeMap;
use std::path::Path;

/// Every remappable shortcut in the order of the menus, with its default (the Swift app's keys).
pub const DEFAULTS: &[(&str, &str)] = &[
    ("settings", "CmdOrCtrl+,"),
    ("hide", "CmdOrCtrl+H"),
    ("quit", "CmdOrCtrl+Q"),
    ("undo", "CmdOrCtrl+Z"),
    ("redo", "CmdOrCtrl+Shift+Z"),
    ("cut", "CmdOrCtrl+X"),
    ("copy", "CmdOrCtrl+C"),
    ("paste", "CmdOrCtrl+V"),
    ("selectAll", "CmdOrCtrl+A"),
    ("find", "CmdOrCtrl+F"),
    ("findNext", "CmdOrCtrl+G"),
    ("findPrevious", "CmdOrCtrl+Shift+G"),
    ("goToLine", "CmdOrCtrl+L"),
    ("newSession", "CmdOrCtrl+N"),
    // The shell's File menu (not in the Swift app, whose View menu held these): ⌘O and ⌘. as in
    // Claude, ChatGPT and Codex; Reload ⌘R in View.
    ("attachFiles", "CmdOrCtrl+O"),
    ("stop", "CmdOrCtrl+."),
    ("closeTab", "CmdOrCtrl+W"),
    ("nextTab", "Ctrl+Tab"),
    ("previousTab", "Ctrl+Shift+Tab"),
    ("simpleView", "CmdOrCtrl+1"),
    ("advancedView", "CmdOrCtrl+2"),
    ("toggleSessions", "CmdOrCtrl+Ctrl+S"),
    ("toggleRightColumn", "CmdOrCtrl+Alt+B"),
    ("toggleTerminal", "CmdOrCtrl+Ctrl+T"),
    ("panelChanges", "CmdOrCtrl+Alt+1"),
    ("panelBrowser", "CmdOrCtrl+Alt+2"),
    ("panelFiles", "CmdOrCtrl+Alt+3"),
    ("panelTerminal", "CmdOrCtrl+Alt+4"),
    ("panelActivity", "CmdOrCtrl+Alt+5"),
    ("zoomIn", "CmdOrCtrl+="),
    ("zoomOut", "CmdOrCtrl+-"),
    ("zoomReset", "CmdOrCtrl+0"),
    ("toggleWrap", "CmdOrCtrl+Alt+Z"),
    ("reload", "CmdOrCtrl+R"),
    ("minimize", "CmdOrCtrl+M"),
    ("help", "CmdOrCtrl+Shift+/"),
    ("dictation", "CmdOrCtrl+D"),
];

const NAMED_KEYS: &[&str] = &[
    "Tab", "Space", "Enter", "Backspace", "Delete", "Escape", "Up", "Down", "Left", "Right", "Home", "End", "PageUp", "PageDown",
];
const SYMBOL_KEYS: &str = ",./-=;'[]\\`";

/// Why a shortcut cannot be given to an id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conflict {
    UnknownId,
    /// Not an accelerator the menus understand.
    Invalid,
    /// Without ⌘, ⌃ or ⌥ the key would be typed into the text, not obeyed.
    NoModifier,
    /// Another of the app's shortcuts has it (its id).
    Taken(String),
    /// The global Quick Entry shortcut.
    QuickEntry,
    /// One of the system's own shortcuts.
    System,
    /// The file could not be written.
    Unwritable,
}

impl Conflict {
    /// The stable code the pages receive (shell/bridge.d.ts `ShortcutRefusal`).
    pub fn code(&self) -> &'static str {
        match self {
            Conflict::UnknownId => "unknown-id",
            Conflict::Invalid => "invalid",
            Conflict::NoModifier => "no-modifier",
            Conflict::Taken(_) => "taken",
            Conflict::QuickEntry => "quick-entry",
            Conflict::System => "system",
            Conflict::Unwritable => "unwritable",
        }
    }

    /// The other shortcut's id when the key is taken.
    pub fn other(&self) -> Option<&str> {
        match self {
            Conflict::Taken(other) => Some(other),
            _ => None,
        }
    }
}

/// The canonical form of an accelerator, or None when it is not one: modifiers in the order
/// CmdOrCtrl, Ctrl, Alt, Shift, then one key ("cmd+shift+n" → "CmdOrCtrl+Shift+N").
pub fn canonical(accelerator: &str) -> Option<String> {
    let parts: Vec<&str> = accelerator.split('+').collect();
    // A "+" key itself is written "Plus" by nobody here: ⌘+ answers beside ⌘= (zoomIn), not remappable.
    let (key, mods) = parts.split_last()?;
    let (mut cmd, mut ctrl, mut alt, mut shift) = (false, false, false, false);
    for m in mods {
        match m.trim().to_ascii_lowercase().as_str() {
            "cmdorctrl" | "commandorcontrol" | "cmd" | "command" | "super" => cmd = true,
            "ctrl" | "control" => ctrl = true,
            "alt" | "option" => alt = true,
            "shift" => shift = true,
            _ => return None,
        }
    }
    let key = canonical_key(key.trim())?;
    let mut out: Vec<&str> = Vec::new();
    if cmd {
        out.push("CmdOrCtrl");
    }
    if ctrl {
        out.push("Ctrl");
    }
    if alt {
        out.push("Alt");
    }
    if shift {
        out.push("Shift");
    }
    Some(format!("{}{}{}", out.join("+"), if out.is_empty() { "" } else { "+" }, key))
}

fn canonical_key(key: &str) -> Option<String> {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => return Some(c.to_ascii_uppercase().to_string()),
        (Some(c), None) if SYMBOL_KEYS.contains(c) => return Some(c.to_string()),
        _ => {}
    }
    if let Some(n) = key.strip_prefix(['F', 'f']).and_then(|n| n.parse::<u8>().ok()) {
        return (1..=20).contains(&n).then(|| format!("F{n}"));
    }
    NAMED_KEYS.iter().find(|k| k.eq_ignore_ascii_case(key)).map(|k| k.to_string())
}

fn has_command_modifier(canonical: &str) -> bool {
    canonical.split('+').any(|m| matches!(m, "CmdOrCtrl" | "Ctrl" | "Alt")) && canonical.contains('+')
}

/// The shortcut in use for `id`: the stored choice ("" turns it off), else the default.
pub fn current(stored: &BTreeMap<String, String>, id: &str) -> Option<String> {
    match stored.get(id) {
        Some(choice) if choice.is_empty() => None,
        Some(choice) => canonical(choice),
        None => DEFAULTS.iter().find(|(i, _)| *i == id).map(|(_, d)| d.to_string()),
    }
}

/// Every id with the shortcut in use (None: turned off).
pub fn resolved(stored: &BTreeMap<String, String>) -> Vec<(&'static str, Option<String>)> {
    DEFAULTS.iter().map(|(id, _)| (*id, current(stored, id))).collect()
}

/// Why `accelerator` cannot go to `id`, or None. `quick_entry` is the global Quick Entry shortcut,
/// `system` the system's own shortcuts (both canonical).
pub fn conflict(stored: &BTreeMap<String, String>, id: &str, accelerator: &str, quick_entry: Option<&str>, system: &[String]) -> Option<Conflict> {
    if !DEFAULTS.iter().any(|(i, _)| *i == id) {
        return Some(Conflict::UnknownId);
    }
    let Some(wanted) = canonical(accelerator) else { return Some(Conflict::Invalid) };
    if !has_command_modifier(&wanted) {
        return Some(Conflict::NoModifier);
    }
    if let Some((other, _)) = resolved(stored).into_iter().find(|(other, key)| *other != id && key.as_deref() == Some(wanted.as_str())) {
        return Some(Conflict::Taken(other.to_string()));
    }
    if quick_entry.and_then(canonical).as_deref() == Some(wanted.as_str()) {
        return Some(Conflict::QuickEntry);
    }
    if system.iter().any(|s| canonical(s).as_deref() == Some(wanted.as_str())) {
        return Some(Conflict::System);
    }
    None
}

/// A whole map from the page (`setShortcuts`): only known ids, valid accelerators with ⌘, ⌃ or ⌥,
/// no shortcut used twice. Returns what to store: canonical, defaults left out.
pub fn checked(map: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, (String, Conflict)> {
    let mut stored = BTreeMap::new();
    for (id, choice) in map {
        let Some((_, default)) = DEFAULTS.iter().find(|(i, _)| i == id) else {
            return Err((id.clone(), Conflict::UnknownId));
        };
        if choice.is_empty() {
            stored.insert(id.clone(), String::new());
            continue;
        }
        let Some(key) = canonical(choice) else { return Err((id.clone(), Conflict::Invalid)) };
        if !has_command_modifier(&key) {
            return Err((id.clone(), Conflict::NoModifier));
        }
        if key != *default {
            stored.insert(id.clone(), key);
        }
    }
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    for (id, key) in resolved(&stored) {
        if let Some(key) = key {
            if let Some(first) = seen.insert(key, id) {
                return Err((id.to_string(), Conflict::Taken(first.to_string())));
            }
        }
    }
    Ok(stored)
}

/// The stored choices; an unreadable or invalid file counts as none (every default).
pub fn load(path: &Path) -> BTreeMap<String, String> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<BTreeMap<String, String>>(&bytes).ok())
        .and_then(|map| checked(&map).ok())
        .unwrap_or_default()
}

pub fn save(path: &Path, map: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, (String, Conflict)> {
    let stored = checked(map)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|_| (String::new(), Conflict::Unwritable))?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(&stored).unwrap()).map_err(|_| (String::new(), Conflict::Unwritable))?;
    Ok(stored)
}

/// Mac key codes (Carbon `kVK_*`, US positions) for the keys an accelerator names: the host keeps
/// shortcuts as the Swift app stored them (`QuickEntryShortcut.stored`, a key code below 128).
const KEY_CODES: &[(u32, &str)] = &[
    (0, "A"), (1, "S"), (2, "D"), (3, "F"), (4, "H"), (5, "G"), (6, "Z"), (7, "X"), (8, "C"), (9, "V"), (11, "B"),
    (12, "Q"), (13, "W"), (14, "E"), (15, "R"), (16, "Y"), (17, "T"), (18, "1"), (19, "2"), (20, "3"), (21, "4"),
    (22, "6"), (23, "5"), (24, "="), (25, "9"), (26, "7"), (27, "-"), (28, "8"), (29, "0"), (30, "]"), (31, "O"),
    (32, "U"), (33, "["), (34, "I"), (35, "P"), (36, "Enter"), (37, "L"), (38, "J"), (39, "'"), (40, "K"), (41, ";"),
    (42, "\\"), (43, ","), (44, "/"), (45, "N"), (46, "M"), (47, "."), (48, "Tab"), (49, "Space"), (50, "`"),
    (51, "Backspace"), (53, "Escape"), (64, "F17"), (79, "F18"), (80, "F19"), (90, "F20"), (96, "F5"), (97, "F6"),
    (98, "F7"), (99, "F3"), (100, "F8"), (101, "F9"), (103, "F11"), (105, "F13"), (106, "F16"), (107, "F14"),
    (109, "F10"), (111, "F12"), (113, "F15"), (115, "Home"), (116, "PageUp"), (117, "Delete"), (118, "F4"),
    (119, "End"), (120, "F2"), (121, "PageDown"), (122, "F1"), (123, "Left"), (124, "Right"), (125, "Down"), (126, "Up"),
];

/// The accelerator key of a Mac key code ("Space" for 49), None when the menus have no key for it.
pub fn key_name(code: u32) -> Option<&'static str> {
    KEY_CODES.iter().find(|(c, _)| *c == code).map(|(_, k)| *k)
}

/// A shortcut as the host keeps it ("shift+command+45", "" for none) as an accelerator: "" when the
/// Swift app could not read it or the menus have no key for its code (no shortcut, as there).
pub fn from_stored(stored: &str) -> Option<String> {
    let mut parts: Vec<&str> = stored.split('+').filter(|p| !p.is_empty()).collect();
    let Some(code) = parts.pop().and_then(|c| c.parse::<u32>().ok()) else { return Some(String::new()) };
    let Some((_, key)) = KEY_CODES.iter().find(|(c, _)| *c == code) else { return Some(String::new()) };
    let mut accelerator = Vec::new();
    for m in parts {
        accelerator.push(match m {
            "command" => "Cmd",
            "control" => "Ctrl",
            "option" => "Alt",
            "shift" => "Shift",
            _ => return Some(String::new()),
        });
    }
    accelerator.push(key);
    Some(canonical(&accelerator.join("+")).unwrap_or_default())
}

/// An accelerator in the host's form ("" stays ""); None when it is not one the menus take.
pub fn to_stored(accelerator: &str) -> Option<String> {
    if accelerator.is_empty() {
        return Some(String::new());
    }
    let canonical = canonical(accelerator)?;
    let parts: Vec<&str> = canonical.split('+').collect();
    let (key, mods) = parts.split_last()?;
    let (code, _) = KEY_CODES.iter().find(|(_, k)| k == key)?;
    let mut out: Vec<String> = [("Ctrl", "control"), ("Alt", "option"), ("Shift", "shift"), ("CmdOrCtrl", "command")]
        .iter()
        .filter(|(m, _)| mods.contains(m))
        .map(|(_, name)| name.to_string())
        .collect();
    out.push(code.to_string());
    Some(out.join("+"))
}

/// The host's `EarendelShortcuts` as the menus' map: only the menus' ids; a choice the menus refuse
/// (a key two ids share, which the Swift app allowed with a warning, or no ⌘, ⌃ or ⌥) keeps that
/// id's default.
pub fn from_host(host: &serde_json::Value) -> BTreeMap<String, String> {
    let Some(entries) = host.as_object() else { return BTreeMap::new() };
    let mut map: BTreeMap<String, String> = entries
        .iter()
        .filter(|(id, _)| DEFAULTS.iter().any(|(i, _)| i == id))
        .filter_map(|(id, v)| Some((id.clone(), from_stored(v.as_str()?)?)))
        .collect();
    loop {
        match checked(&map) {
            Ok(stored) => return stored,
            // The id reported, or the one whose key it found taken: whichever came from the host.
            Err((id, conflict)) => {
                if map.remove(&id).is_none() && conflict.other().and_then(|other| map.remove(other)).is_none() {
                    return BTreeMap::new();
                }
            }
        }
    }
}

/// The menus' map in the host's form (a key without a Mac key code is left out: its default there).
pub fn to_host(map: &BTreeMap<String, String>) -> serde_json::Value {
    serde_json::Value::Object(map.iter().filter_map(|(id, a)| Some((id.clone(), serde_json::Value::String(to_stored(a)?)))).collect())
}

/// Recorders listening now (Settings › Shortcuts, Quick Entry's key, the dictation key; bridge
/// `recordingShortcut`). While any listens the menus carry no keys and the global Quick Entry key is
/// off, so every combination reaches the recorder (the Swift app's `QuickEntryHotKeyCenter.pause`,
/// D-063). A page that loads again listens to nothing.
#[derive(Debug, Default)]
pub struct Recorders {
    count: u32,
}

impl Recorders {
    /// One more recorder; true when this one turned the keys off.
    pub fn start(&mut self) -> bool {
        self.count += 1;
        self.count == 1
    }

    /// One recorder fewer (never below none); true when the keys come back.
    pub fn stop(&mut self) -> bool {
        if self.count == 0 {
            return false;
        }
        self.count -= 1;
        self.count == 0
    }

    /// The page loaded again: none listens; true when the keys come back.
    pub fn reset(&mut self) -> bool {
        std::mem::take(&mut self.count) > 0
    }

    pub fn listening(&self) -> bool {
        self.count > 0
    }
}

/// The map the menus are built from: the stored one, or every shortcut off while a recorder listens.
pub fn menu_keys(stored: &BTreeMap<String, String>, recorders: &Recorders) -> BTreeMap<String, String> {
    if !recorders.listening() {
        return stored.clone();
    }
    DEFAULTS.iter().map(|(id, _)| (id.to_string(), String::new())).collect()
}

/// A menu key matched by the character it types on every keyboard layout, as the Swift app's
/// AppShortcuts `literalDefaults` and `characterDefaults` do. Without it AppKit's automatic
/// key-equivalent localization remaps ⌘= to ⌘* on «Italian - Pro», and neither ⌘= nor ⌘+ zooms.
/// The platform finds the item by its title (AppKit has already rewritten muda's key `find`, with ⇧
/// when `find_shift`, by the time the menu is installed: ⌘= reads ⌘*), sets `key` with ⌘ alone and no
/// localization, and adds a hidden item for `alias` that runs the same command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Literal {
    pub find: &'static str,
    pub find_shift: bool,
    pub key: &'static str,
    pub alias: Option<&'static str>,
}

const LITERALS: &[(&str, Literal)] = &[
    ("zoomIn", Literal { find: "=", find_shift: false, key: "=", alias: Some("+") }),
    ("zoomOut", Literal { find: "-", find_shift: false, key: "-", alias: None }),
    ("zoomReset", Literal { find: "0", find_shift: false, key: "0", alias: None }),
    // Aiuto is ⌘?: ⇧⌘/ on a US keyboard, ⇧⌘' on an Italian one (G-009).
    ("help", Literal { find: "/", find_shift: true, key: "?", alias: None }),
];

/// The literal keys of the commands that keep their default; a key the person chose is a key position.
pub fn literal_keys(stored: &BTreeMap<String, String>) -> Vec<Literal> {
    literal_ids(stored).into_iter().map(|(_, l)| l).collect()
}

/// `literal_keys` with each command's id (the platform finds the item by its title).
pub fn literal_ids(stored: &BTreeMap<String, String>) -> Vec<(&'static str, Literal)> {
    LITERALS
        .iter()
        .filter(|(id, _)| {
            let default = DEFAULTS.iter().find(|(i, _)| i == id).map(|(_, d)| d.to_string());
            default.is_some() && current(stored, id) == default
        })
        .map(|(id, l)| (*id, l.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_and_help_keep_their_characters_on_every_layout() {
        // The Swift app's AppShortcuts literalDefaults and characterDefaults: on «Italian - Pro»
        // AppKit's automatic localization turned ⌘= into ⌘* (final26), and Help shows ⌘?.
        let keys = literal_keys(&BTreeMap::new());
        assert!(keys.contains(&Literal { find: "=", find_shift: false, key: "=", alias: Some("+") }));
        assert!(keys.contains(&Literal { find: "-", find_shift: false, key: "-", alias: None }));
        assert!(keys.contains(&Literal { find: "0", find_shift: false, key: "0", alias: None }));
        assert!(keys.contains(&Literal { find: "/", find_shift: true, key: "?", alias: None }));
        assert_eq!(keys.len(), 4);
        // A key the person chose stays a key position: only the defaults are literal.
        let keys = literal_keys(&map(&[("zoomIn", "CmdOrCtrl+Shift+Z"), ("help", "")]));
        assert!(!keys.iter().any(|k| k.alias.is_some() || k.key == "?"));
        assert_eq!(keys.len(), 2);
    }

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn accelerators_are_written_one_way() {
        assert_eq!(canonical("cmd+shift+n").as_deref(), Some("CmdOrCtrl+Shift+N"));
        assert_eq!(canonical("Shift+Command+z").as_deref(), Some("CmdOrCtrl+Shift+Z"));
        assert_eq!(canonical("option+cmd+1").as_deref(), Some("CmdOrCtrl+Alt+1"));
        assert_eq!(canonical("Control+tab").as_deref(), Some("Ctrl+Tab"));
        assert_eq!(canonical("CmdOrCtrl+f12").as_deref(), Some("CmdOrCtrl+F12"));
        assert_eq!(canonical("CmdOrCtrl+="), Some("CmdOrCtrl+=".into()));
        assert_eq!(canonical("Hyper+K"), None);
        assert_eq!(canonical("CmdOrCtrl+F25"), None);
        // A Mac has F1-F20 (the Swift app's `functionKeys`); F21 has no key code to keep in the host.
        assert_eq!(canonical("CmdOrCtrl+F20").as_deref(), Some("CmdOrCtrl+F20"));
        assert_eq!(canonical("CmdOrCtrl+F21"), None);
        assert_eq!(canonical("CmdOrCtrl+Pippo"), None);
    }

    #[test]
    fn every_default_is_canonical_and_used_once() {
        for (id, key) in DEFAULTS {
            assert_eq!(canonical(key).as_deref(), Some(*key), "{id}");
        }
        assert_eq!(checked(&BTreeMap::new()), Ok(BTreeMap::new()));
    }

    #[test]
    fn a_choice_replaces_the_default_and_empty_turns_it_off() {
        let stored = map(&[("newSession", "CmdOrCtrl+Shift+N"), ("help", "")]);
        assert_eq!(current(&stored, "newSession").as_deref(), Some("CmdOrCtrl+Shift+N"));
        assert_eq!(current(&stored, "help"), None);
        assert_eq!(current(&stored, "quit").as_deref(), Some("CmdOrCtrl+Q"));
        assert_eq!(current(&stored, "nope"), None);
    }

    #[test]
    fn conflicts_are_named() {
        let none = BTreeMap::new();
        assert_eq!(conflict(&none, "newSession", "N", None, &[]), Some(Conflict::NoModifier));
        assert_eq!(conflict(&none, "newSession", "Shift+N", None, &[]), Some(Conflict::NoModifier));
        assert_eq!(conflict(&none, "newSession", "CmdOrCtrl+W", None, &[]), Some(Conflict::Taken("closeTab".into())));
        assert_eq!(conflict(&none, "newSession", "Ctrl+Alt+Space", Some("ctrl+alt+space"), &[]), Some(Conflict::QuickEntry));
        assert_eq!(conflict(&none, "newSession", "CmdOrCtrl+Space", None, &["CmdOrCtrl+Space".into()]), Some(Conflict::System));
        assert_eq!(conflict(&none, "nope", "CmdOrCtrl+K", None, &[]), Some(Conflict::UnknownId));
        assert_eq!(conflict(&none, "newSession", "CmdOrCtrl+K", None, &[]), None);
        // Its own key is no conflict.
        assert_eq!(conflict(&none, "newSession", "CmdOrCtrl+N", None, &[]), None);
    }

    #[test]
    fn refusals_have_stable_codes() {
        assert_eq!(Conflict::Taken("closeTab".into()).code(), "taken");
        assert_eq!(Conflict::Taken("closeTab".into()).other(), Some("closeTab"));
        assert_eq!(Conflict::NoModifier.code(), "no-modifier");
        assert_eq!(Conflict::NoModifier.other(), None);
        let blocked = std::env::temp_dir().join(format!("earendel-blocked-{}", std::process::id()));
        std::fs::write(&blocked, b"a file, not a folder").unwrap();
        let refused = save(&blocked.join("shortcuts.json"), &map(&[("newSession", "CmdOrCtrl+K")]));
        let _ = std::fs::remove_file(&blocked);
        assert_eq!(refused, Err((String::new(), Conflict::Unwritable)));
    }

    #[test]
    fn a_map_with_a_key_used_twice_is_refused() {
        let twice = map(&[("newSession", "CmdOrCtrl+K"), ("closeTab", "cmd+k")]);
        assert!(matches!(checked(&twice), Err((_, Conflict::Taken(_)))));
        // Swapping two keys at once is fine.
        let swap = map(&[("newSession", "CmdOrCtrl+W"), ("closeTab", "CmdOrCtrl+N")]);
        assert_eq!(checked(&swap).unwrap().len(), 2);
        // A choice equal to the default is not stored.
        assert_eq!(checked(&map(&[("quit", "cmd+q")])), Ok(BTreeMap::new()));
    }

    #[test]
    fn the_file_round_trips_and_a_bad_file_means_defaults() {
        let dir = std::env::temp_dir().join(format!("earendel-shortcuts-{}", std::process::id()));
        let file = dir.join("shell/shortcuts.json");
        let stored = save(&file, &map(&[("newSession", "cmd+shift+n"), ("help", "")])).unwrap();
        assert_eq!(load(&file), stored);
        std::fs::write(&file, b"{\"newSession\": \"Hyper+N\"}").unwrap();
        assert!(load(&file).is_empty());
        std::fs::write(&file, b"not json").unwrap();
        assert!(load(&file).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn while_a_shortcut_is_recorded_the_menus_carry_no_keys() {
        let stored = map(&[("newSession", "CmdOrCtrl+Shift+K")]);
        let mut rec = Recorders::default();
        assert_eq!(menu_keys(&stored, &rec), stored, "nobody records: the stored map as it is");
        assert!(rec.start(), "the first recorder turns the keys off");
        let off = menu_keys(&stored, &rec);
        assert!(resolved(&off).iter().all(|(_, key)| key.is_none()), "every menu key off while recording: {off:?}");
        assert!(!rec.start(), "a second recorder changes nothing");
        assert!(!rec.stop(), "one still listens: keys stay off");
        assert!(rec.listening());
        assert!(rec.stop(), "the last one stops: the keys come back");
        assert_eq!(menu_keys(&stored, &rec), stored);
        assert!(!rec.stop(), "a stop with none listening is ignored");
        assert!(!rec.listening());
        rec.start();
        rec.start();
        assert!(rec.reset(), "a page that loads again ends every recording");
        assert!(!rec.listening() && !rec.reset());
    }

    #[test]
    fn the_hosts_stored_keys_become_accelerators_and_back() {
        for (stored, accelerator) in [
            ("shift+command+45", "CmdOrCtrl+Shift+N"),
            ("control+option+49", "Ctrl+Alt+Space"),
            ("command+24", "CmdOrCtrl+="),
            ("control+command+1", "CmdOrCtrl+Ctrl+S"),
            ("shift+command+44", "CmdOrCtrl+Shift+/"),
            ("command+122", "CmdOrCtrl+F1"),
            ("command+51", "CmdOrCtrl+Backspace"),
            ("command+117", "CmdOrCtrl+Delete"),
            ("option+command+36", "CmdOrCtrl+Alt+Enter"),
            ("control+48", "Ctrl+Tab"),
            ("", ""),
        ] {
            assert_eq!(from_stored(stored).as_deref(), Some(accelerator), "{stored}");
            assert_eq!(to_stored(accelerator).as_deref(), Some(stored), "{accelerator}");
        }
        // A key the menus have no name for (ISO §) or one the app cannot read is no shortcut, as there.
        assert_eq!(from_stored("command+10").as_deref(), Some(""));
        assert_eq!(from_stored("hyper+3").as_deref(), Some(""));
        // Not an accelerator the menus take: nothing for the host.
        assert_eq!(to_stored("CmdOrCtrl+F24"), None);
        for (id, accelerator) in DEFAULTS {
            assert_eq!(to_stored(accelerator).and_then(|s| from_stored(&s)).as_deref(), Some(*accelerator), "{id}");
        }
    }

    #[test]
    fn the_hosts_map_becomes_the_menus_map() {
        let host = serde_json::json!({"newSession": "shift+command+45", "quit": "", "notAShellId": "command+3", "find": "command+3", "goToLine": "command+3"});
        // Unknown ids are left out; a key two ids share (the Swift app allowed it with a warning) stays
        // with the first in the menus' order, the other keeps its default.
        // (find's ⌘F is its default, so it is not stored.)
        assert_eq!(from_host(&host), map(&[("newSession", "CmdOrCtrl+Shift+N"), ("quit", "")]));
        assert_eq!(from_host(&serde_json::json!("nonsense")), BTreeMap::new());
        // A choice that takes a later id's default key: that choice goes, the rest stays.
        let early = serde_json::json!({"settings": "command+3", "newSession": "shift+command+45"});
        assert_eq!(from_host(&early), map(&[("newSession", "CmdOrCtrl+Shift+N")]));
        let back = to_host(&map(&[("newSession", "CmdOrCtrl+Shift+N"), ("quit", ""), ("help", "CmdOrCtrl+F24")]));
        assert_eq!(back, serde_json::json!({"newSession": "shift+command+45", "quit": ""}));
    }
}
