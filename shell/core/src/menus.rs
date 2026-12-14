//! The application menus as data: what each menu holds, in order, and every title in Italian and
//! English, the texts of the Swift app (EarendelWindow.swift `installMenus`, AppShortcuts.swift,
//! SettingsSections.swift `settingsMenuEntries`) with their English from its catalog
//! (packaging/en.lproj/Localizable.strings). The app (shell/app menu.rs) builds the menus from
//! `MENUS` and takes every title from `label`, so the menus follow the host's language whole.
//! Items the Swift app does not have are listed in `NOT_IN_SWIFT`, with texts of their own.

/// One place in a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// An item by id: its title from `label`, its key from the shortcut map (core `shortcuts`).
    Item(&'static str),
    /// A disabled line that explains the items under it (the Swift app's «Cambia cosa vedi…»).
    Note(&'static str),
    /// One of the system's own items (About, Services, Hide Others…), by id; its title from `label`.
    System(&'static str),
    Separator,
    /// A submenu: its id (title from `label`) and what it holds.
    Submenu(&'static str, &'static [Entry]),
}

use Entry::*;

/// The Earendel menu's settings entries (the Swift app's `settingsMenuEntries`, in its order): the
/// item id after `settings:` and the Settings item it opens (chat-ui's `registry.ts`), whose section and
/// inner page are the Swift entry's section and pane. The page scrolls to that row and marks it.
pub const SETTINGS_ENTRIES: &[(&str, &str)] = &[
    ("language", "language"),
    ("backup", "backup"),
    ("arcModels", "localModels"),
    ("runtimeDiagnostics", "export"),
    ("verify", "verify"),
    ("cloudModels", "cloud"),
    ("localProjects", "projects"),
    ("connectedApps", "apps"),
    ("planPerRound", "onePlan"),
    ("notifyDone", "notify"),
    ("keepAwake", "awake"),
];

/// The menu bar, in order. The Mac's standard places: the Swift app's items, plus a File menu, Stop,
/// Attach Files, Reload, Full Screen and Show Logs, which the Tauri shell needs of its own.
pub const MENUS: &[Entry] = &[
    Submenu(
        "menu:app",
        &[
            System("about"),
            Separator,
            Item("settings"),
            Separator,
            Item("settings:language"),
            Item("settings:backup"),
            Item("settings:arcModels"),
            Item("settings:runtimeDiagnostics"),
            Item("settings:verify"),
            Item("settings:cloudModels"),
            Item("settings:localProjects"),
            Item("settings:connectedApps"),
            Item("settings:planPerRound"),
            Item("settings:notifyDone"),
            Item("settings:keepAwake"),
            Separator,
            System("services"),
            Separator,
            Item("hide"),
            System("hideOthers"),
            System("showAll"),
            Separator,
            // Not the system's Quit: this one runs the quit sequence first.
            Item("quit"),
            // Shown in its place while ⌥ is held (`ALTERNATES`).
            Item("quitKeepWindows"),
        ],
    ),
    Submenu(
        "menu:file",
        &[
            Item("newSession"),
            Item("attachFiles"),
            Separator,
            Item("stop"),
            Separator,
            Item("renameSession"),
            Item("deleteSession"),
            Separator,
            Item("closeTab"),
        ],
    ),
    Submenu(
        "menu:edit",
        &[
            Item("undo"),
            Item("redo"),
            Separator,
            Item("cut"),
            Item("copy"),
            Item("paste"),
            Item("selectAll"),
            Separator,
            Item("find"),
            Item("findNext"),
            Item("findPrevious"),
            Item("goToLine"),
        ],
    ),
    Submenu(
        "menu:view",
        &[
            Note("viewModes"),
            Item("simpleView"),
            Item("advancedView"),
            Separator,
            Item("toggleSessions"),
            Item("toggleRightColumn"),
            Item("toggleTerminal"),
            Separator,
            Item("panelChanges"),
            Item("panelBrowser"),
            Item("panelFiles"),
            Item("panelTerminal"),
            Item("panelActivity"),
            Separator,
            Submenu("menu:appearance", &[Item("appearance:system"), Item("appearance:light"), Item("appearance:dark")]),
            Item("zoomIn"),
            Item("zoomOut"),
            Item("zoomReset"),
            Separator,
            // As in the Swift app: after the zoom, no key; it opens Open WebUI's own window.
            Item("openWebUI"),
            Separator,
            Item("toggleWrap"),
            Separator,
            Item("reload"),
            System("fullscreen"),
        ],
    ),
    Submenu(
        "menu:window",
        &[
            Item("minimize"),
            System("zoomWindow"),
            Separator,
            Item("nextTab"),
            Item("previousTab"),
            Separator,
            System("bringAllToFront"),
        ],
    ),
    Submenu("menu:help", &[Item("help"), Item("onboarding"), Item("shortcutsPage"), Separator, Item("showLogs")]),
];

/// A title: (id, Italian, English, context). The Italian is the Swift app's text, the English its
/// catalog's for that text (keyed `Italian #context` when the context is not empty).
pub const LABELS: &[(&str, &str, &str, &str)] = &[
    ("menu:app", "Earendel", "Earendel", ""),
    ("about", "Informazioni su Earendel", "About Earendel", ""),
    ("settings", "Impostazioni…", "Settings…", ""),
    ("settings:language", "Lingua", "Language", ""),
    ("settings:backup", "Copia di sicurezza", "Backup", ""),
    ("settings:arcModels", "Modelli di Arc…", "Arc’s models…", ""),
    ("settings:runtimeDiagnostics", "Esporta diagnostica runtime (24 ore)…", "Export runtime diagnostics (24 hours)…", ""),
    ("settings:verify", "Verifica Earendel…", "Verify Earendel…", ""),
    ("settings:cloudModels", "Modelli cloud…", "Cloud models…", ""),
    ("settings:localProjects", "Progetti locali…", "Local projects…", ""),
    ("settings:connectedApps", "App collegate…", "Connected apps…", ""),
    ("settings:planPerRound", "Sviluppo con un piano per giro…", "One-plan-per-round development…", ""),
    ("settings:notifyDone", "Avvisa quando Arc finisce un lavoro…", "Notify when Arc finishes a job…", ""),
    ("settings:keepAwake", "Tieni sveglio il Mac mentre Arc lavora…", "Keep the Mac awake while Arc works…", ""),
    ("services", "Servizi", "Services", ""),
    ("hide", "Nascondi Earendel", "Hide Earendel", ""),
    ("hideOthers", "Nascondi altre", "Hide Others", ""),
    ("showAll", "Mostra tutte", "Show All", ""),
    ("quit", "Esci da Earendel", "Quit Earendel", ""),
    // AppKit's own title for terminate:'s ⌥ alternate.
    ("quitKeepWindows", "Esci e mantieni le finestre", "Quit and Keep Windows", ""),
    // «File» is the side panel in the catalog («Files»); the menu is «File» in both languages.
    ("menu:file", "File", "File", "menu"),
    ("newSession", "Nuova sessione", "New session", ""),
    ("attachFiles", "Allega file…", "Attach files…", ""),
    ("stop", "Ferma", "Stop", ""),
    ("renameSession", "Rinomina la sessione…", "Rename the session…", ""),
    ("deleteSession", "Elimina la sessione…", "Delete the session…", ""),
    ("closeTab", "Chiudi tab", "Close Tab", ""),
    ("menu:edit", "Modifica", "Edit", ""),
    ("undo", "Annulla", "Undo", "undo"),
    ("redo", "Ripristina", "Redo", "redo"),
    ("cut", "Taglia", "Cut", ""),
    ("copy", "Copia", "Copy", ""),
    ("paste", "Incolla", "Paste", ""),
    ("selectAll", "Seleziona tutto", "Select All", ""),
    ("find", "Trova…", "Find…", ""),
    ("findNext", "Trova successivo", "Find Next", ""),
    ("findPrevious", "Trova precedente", "Find Previous", ""),
    ("goToLine", "Vai alla riga…", "Go to Line…", ""),
    ("menu:view", "Vista", "View", ""),
    ("viewModes", "Cambia cosa vedi, non cosa sa fare Arc", "Changes what you see, not what Arc can do", ""),
    ("simpleView", "Vista semplice", "Simple View", ""),
    ("advancedView", "Vista avanzata", "Advanced View", ""),
    ("toggleSessions", "Mostra o nascondi le sessioni", "Show or Hide Sessions", ""),
    ("toggleRightColumn", "Mostra o nascondi il pannello", "Show or Hide the Panel", ""),
    ("toggleTerminal", "Mostra o nascondi il terminale", "Show or Hide the Terminal", ""),
    ("panelChanges", "Pannello: Modifiche", "Panel: Changes", ""),
    ("panelBrowser", "Pannello: Browser", "Panel: Browser", ""),
    ("panelFiles", "Pannello: File", "Panel: Files", ""),
    ("panelTerminal", "Pannello: Terminale", "Panel: Terminal", ""),
    ("panelActivity", "Pannello: Attività in background", "Panel: Background activity", ""),
    ("menu:appearance", "Aspetto", "Appearance", ""),
    ("appearance:system", "Sistema", "System", ""),
    ("appearance:light", "Chiaro", "Light", ""),
    ("appearance:dark", "Scuro", "Dark", ""),
    ("zoomIn", "Ingrandisci", "Zoom In", ""),
    ("zoomOut", "Rimpicciolisci", "Zoom Out", ""),
    ("zoomReset", "Dimensione reale", "Actual Size", ""),
    ("openWebUI", "Usa la barra laterale di Open WebUI", "Use Open WebUI’s sidebar", ""),
    ("toggleWrap", "A capo automatico", "Wrap lines", ""),
    ("reload", "Ricarica", "Reload", ""),
    ("fullscreen", "Entra in modalità a tutto schermo", "Enter Full Screen", ""),
    ("menu:window", "Finestra", "Window", ""),
    ("minimize", "Riduci a icona", "Minimize", ""),
    ("zoomWindow", "Zoom", "Zoom", ""),
    ("nextTab", "Tab successiva", "Next Tab", ""),
    ("previousTab", "Tab precedente", "Previous Tab", ""),
    ("bringAllToFront", "Porta tutto in primo piano", "Bring All to Front", ""),
    ("menu:help", "Aiuto", "Help", ""),
    ("help", "Aiuto di Earendel", "Earendel Help", ""),
    ("onboarding", "Rivedi la presentazione", "See the introduction again", ""),
    ("shortcutsPage", "Scorciatoie da tastiera", "Keyboard shortcuts", ""),
    ("showLogs", "Mostra i log nel Finder", "Show logs in the Finder", ""),
];

/// Ids whose items the Swift app does not have: their texts are this shell's own, so the catalog
/// does not decide them (an id here whose Italian the catalog has must still match it).
pub const NOT_IN_SWIFT: &[&str] = &[
    "menu:app", "about", "hideOthers", "showAll", "quitKeepWindows", "menu:file", "attachFiles", "reload", "fullscreen", "showLogs",
];

/// An item shown in place of the one before it while ⌥ is held, with ⌥ added to `key` (⌘ alone on
/// `of`): AppKit gives its own Quit this alternate, and the shell's Quit is not AppKit's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alternate {
    pub id: &'static str,
    pub of: &'static str,
    pub key: &'static str,
}

pub const ALTERNATES: &[Alternate] = &[Alternate { id: "quitKeepWindows", of: "quit", key: "q" }];

/// The items that carry a check mark, as in the Swift app (EarendelWindow.swift validateMenuItem):
/// the view mode, the panel shown, Open WebUI's sidebar and the appearance.
pub const CHECKABLE: &[&str] = &[
    "simpleView", "advancedView", "panelChanges", "panelBrowser", "panelFiles", "panelTerminal", "panelActivity",
    "openWebUI", "appearance:system", "appearance:light", "appearance:dark",
];

/// What the marks show, from the host's `/preferences` (the page's view state) and `/settings`
/// (the appearance). Each field starts at the page's own default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marks {
    view_mode: String,
    right_column: bool,
    panel: String,
    web_sidebar: bool,
    appearance: String,
}

impl Default for Marks {
    fn default() -> Self {
        Marks { view_mode: "simple".into(), right_column: false, panel: String::new(), web_sidebar: false, appearance: "system".into() }
    }
}

impl Marks {
    /// Takes the keys a `Preferences` (whole or partial) carries; true when a mark changed.
    pub fn with_preferences(&mut self, p: &serde_json::Value) -> bool {
        let before = self.clone();
        if let Some(v) = p.get("EarendelViewMode").and_then(|v| v.as_str()) {
            self.view_mode = v.to_string();
        }
        if let Some(v) = p.get("EarendelRightColumn").and_then(|v| v.as_bool()) {
            self.right_column = v;
        }
        if let Some(v) = p.get("EarendelPanelSelected").and_then(|v| v.as_str()) {
            self.panel = v.to_string();
        }
        if let Some(v) = p.get("EarendelWebSidebar").and_then(|v| v.as_bool()) {
            self.web_sidebar = v;
        }
        *self != before
    }

    /// Takes the appearance of the host's settings (whole or a `settings.updated`); true when it changed.
    pub fn with_settings(&mut self, s: &serde_json::Value) -> bool {
        match s.get("appearance").and_then(|v| v.as_str()) {
            Some(a) if a != self.appearance => {
                self.appearance = a.to_string();
                true
            }
            _ => false,
        }
    }

    /// Whether `id` is checked; None for an item without a mark.
    pub fn checked(&self, id: &str) -> Option<bool> {
        let panel = |name: &str| self.right_column && self.panel == name;
        Some(match id {
            "simpleView" => self.view_mode != "advanced",
            "advancedView" => self.view_mode == "advanced",
            "panelChanges" => panel("changes"),
            "panelBrowser" => panel("browser"),
            "panelFiles" => panel("files"),
            "panelTerminal" => panel("terminal"),
            "panelActivity" => panel("activity"),
            "openWebUI" => self.web_sidebar,
            _ => return id.strip_prefix("appearance:").map(|a| a == self.appearance),
        })
    }
}

/// The title of `id` in the app's language; the id itself when the table lacks it (a test keeps
/// every id of `MENUS` in the table).
pub fn label(id: &'static str, english: bool) -> &'static str {
    match LABELS.iter().find(|(i, ..)| *i == id) {
        Some((_, it, en, _)) => {
            if english {
                en
            } else {
                it
            }
        }
        None => id,
    }
}

/// The Settings item an Earendel menu entry (`settings:<entry>`) opens: the page goes to its section and inner page.
pub fn settings_target(entry: &str) -> Option<&'static str> {
    SETTINGS_ENTRIES.iter().find(|(e, _)| *e == entry).map(|(_, s)| *s)
}

/// Every id `MENUS` uses, in order: submenus, items, notes and system items.
pub fn ids() -> Vec<&'static str> {
    fn walk(entries: &[Entry], out: &mut Vec<&'static str>) {
        for entry in entries {
            match entry {
                Item(id) | Note(id) | System(id) => out.push(id),
                Submenu(id, inner) => {
                    out.push(id);
                    walk(inner, out);
                }
                Separator => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(MENUS, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::{BTreeMap, BTreeSet};

    /// The Swift app's English catalog: `"Italian" = "English";` lines.
    fn catalog() -> BTreeMap<String, String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/en.lproj/Localizable.strings");
        let text = std::fs::read_to_string(&path).expect("the Swift app's English catalog");
        let mut map = BTreeMap::new();
        for line in text.lines() {
            let Some(rest) = line.strip_prefix('"') else { continue };
            let Some((key, value)) = rest.split_once("\" = \"") else { continue };
            let Some(value) = value.strip_suffix("\";") else { continue };
            map.insert(key.replace("\\\"", "\""), value.replace("\\\"", "\""));
        }
        map
    }

    #[test]
    fn quit_has_the_macs_keep_windows_alternate() {
        // 0.5's Quit was AppKit's, which shows «Quit and Keep Windows» (⌥⌘Q) while ⌥ is held.
        let ids = ids();
        let quit = ids.iter().position(|i| *i == "quit").unwrap();
        assert_eq!(ids.get(quit + 1), Some(&"quitKeepWindows"));
        assert_eq!(ALTERNATES, &[Alternate { id: "quitKeepWindows", of: "quit", key: "q" }]);
        assert_eq!(label("quitKeepWindows", true), "Quit and Keep Windows");
        assert_eq!(label("quitKeepWindows", false), "Esci e mantieni le finestre");
    }

    #[test]
    fn every_menu_title_has_both_languages() {
        let mut missing = Vec::new();
        for id in ids() {
            match LABELS.iter().find(|(i, ..)| *i == id) {
                Some((_, it, en, _)) if !it.trim().is_empty() && !en.trim().is_empty() => {}
                _ => missing.push(id),
            }
        }
        assert!(missing.is_empty(), "menu titles without Italian and English: {missing:?}");
    }

    #[test]
    fn every_id_is_used_once_and_every_title_by_the_menus() {
        let ids = ids();
        let unique: BTreeSet<_> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len(), "an id used twice");
        for (id, ..) in LABELS {
            assert!(unique.contains(id), "a title no menu uses: {id}");
        }
        for id in NOT_IN_SWIFT {
            assert!(unique.contains(id), "listed as not in Swift but not in the menus: {id}");
        }
    }

    #[test]
    fn the_titles_are_the_swift_apps_with_its_english() {
        let catalog = catalog();
        let mut wrong = Vec::new();
        for (id, it, en, context) in LABELS {
            let key = if context.is_empty() { it.to_string() } else { format!("{it} #{context}") };
            match catalog.get(&key) {
                Some(english) if english == en => {}
                Some(english) => wrong.push(format!("{id}: «{key}» is «{english}» in the catalog, not «{en}»")),
                // The app's name and the Swift app's untranslated words have no catalog row.
                None if NOT_IN_SWIFT.contains(id) || it == en => {}
                None => wrong.push(format!("{id}: «{key}» is not in the Swift app's catalog")),
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn titles_follow_the_language_and_settings_entries_open_their_item() {
        assert_eq!(label("undo", true), "Undo");
        assert_eq!(label("undo", false), "Annulla");
        assert_eq!(label("menu:edit", false), "Modifica");
        assert_eq!(settings_target("backup"), Some("backup"));
        assert_eq!(settings_target("nope"), None);
        for (entry, _) in SETTINGS_ENTRIES {
            assert!(ids().contains(&format!("settings:{entry}").as_str()), "{entry}");
        }
    }

    /// Each Earendel menu entry opens Settings where the Swift app's did: the same section and the same
    /// inner page (`settingsMenuEntries` in SettingsSections.swift: section and pane, in menu order). The
    /// page opens at a Settings item (chat-ui/src/settings/registry.ts `item(id, section, sub, …)`).
    #[test]
    fn settings_entries_open_the_swift_apps_section_and_inner_page() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let swift = std::fs::read_to_string(root.join("packaging/SettingsSections.swift")).expect("SettingsSections.swift");
        let mut wanted = Vec::new();
        for line in swift.lines().map(str::trim).filter(|l| l.starts_with("SettingsMenuEntry(title:")) {
            let section = line.split("section: .").nth(1).expect(line).split(|c: char| !c.is_alphanumeric()).next().unwrap().to_string();
            let pane = line.split("pane: ").nth(1).map_or(0, |p| p.split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap());
            wanted.push((section, pane));
        }
        assert_eq!(wanted.len(), SETTINGS_ENTRIES.len(), "one entry per Swift entry");
        let registry = std::fs::read_to_string(root.join("chat-ui/src/settings/registry.ts")).expect("registry.ts");
        let mut items = BTreeMap::new();
        for rest in registry.split("item(\"").skip(1) {
            let mut parts = rest.splitn(3, ", ");
            let id = parts.next().unwrap().trim_end_matches('"').to_string();
            let section = parts.next().unwrap().trim_matches('"').to_string();
            let sub: usize = parts.next().unwrap().split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap_or(usize::MAX);
            items.insert(id, (section, sub));
        }
        for ((entry, target), want) in SETTINGS_ENTRIES.iter().zip(&wanted) {
            assert_eq!(items.get(*target), Some(want), "settings:{entry} opens {target}");
        }
    }

    #[test]
    fn the_swift_apps_marked_items_follow_preferences_and_settings() {
        // EarendelWindow.swift validateMenuItem (0.5.0): the view mode, the open panel, Open WebUI's
        // sidebar and the appearance carry a check mark.
        let mut marks = Marks::default();
        assert_eq!(marks.checked("simpleView"), Some(true), "simple is the page's default");
        assert_eq!(marks.checked("advancedView"), Some(false));
        assert_eq!(marks.checked("appearance:system"), Some(true));
        assert_eq!(marks.checked("panelFiles"), Some(false));
        assert_eq!(marks.checked("zoomIn"), None, "not a marked item");

        assert!(marks.with_preferences(&json!({"EarendelViewMode": "advanced", "EarendelRightColumn": true,
            "EarendelPanelSelected": "activity", "EarendelWebSidebar": true})));
        assert_eq!(marks.checked("simpleView"), Some(false));
        assert_eq!(marks.checked("advancedView"), Some(true));
        assert_eq!(marks.checked("panelActivity"), Some(true));
        assert_eq!(marks.checked("panelFiles"), Some(false));
        assert_eq!(marks.checked("openWebUI"), Some(true));
        assert!(!marks.with_preferences(&json!({"EarendelViewMode": "advanced"})), "nothing changed");

        // A panel is marked only while the panel is open, as in the Swift app.
        assert!(marks.with_preferences(&json!({"EarendelRightColumn": false})));
        assert_eq!(marks.checked("panelActivity"), Some(false));

        assert!(marks.with_settings(&json!({"appearance": "dark", "language": "it"})));
        assert_eq!(marks.checked("appearance:dark"), Some(true));
        assert_eq!(marks.checked("appearance:system"), Some(false));
        assert!(!marks.with_settings(&json!({"language": "en"})), "a settings change without the appearance");

        for id in CHECKABLE {
            assert!(ids().contains(id), "{id} is a menu item");
            assert!(marks.checked(id).is_some(), "{id}");
        }
    }
}
