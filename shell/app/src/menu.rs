//! The application menus, built from core `menus` (what each menu holds and every title in Italian
//! and English, the Swift app's texts), every shortcut taken from the stored map (core `shortcuts`,
//! Settings › Shortcuts). The titles follow the app's language: a change of the host's language
//! rebuilds the menus (notices `set_language`). The chat's commands reach the page as
//! `window.earendel.command(id, arg)` when the page defines it, else as `earendel:menu` DOM events
//! (shell/bridge.d.ts), so the UI decides what each does. Edit and window items are custom items that
//! send the system's own action, so their keys are remappable too.

use earendel_shell_core::menus::{self, Entry, Marks};
use earendel_shell_core::{shortcuts, webui};
use std::collections::BTreeMap;
use tauri::menu::{AboutMetadataBuilder, CheckMenuItemBuilder, IsMenuItem, Menu, MenuItemBuilder, MenuItemKind, PredefinedMenuItem, Submenu, SubmenuBuilder};
use tauri::{AppHandle, Runtime};

/// What a menu item does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// A command for the page (shell/bridge.d.ts `MenuCommand`) with its argument.
    Page(&'static str, Option<String>),
    /// The system's responder action sent to the focused view (`copy:`, `undo:`…).
    Responder(&'static str),
    /// View › Zoom In (1), Zoom Out (-1), Actual Size (0).
    Zoom(i8),
    Reload,
    /// View › «Use Open WebUI’s sidebar»: Open WebUI in a window of its own (shell `webui`).
    OpenWebUI,
    AttachFiles,
    ShowLogs,
    Quit,
}

/// The action of a menu item id (None: a predefined item the system handles).
pub fn action(id: &str) -> Option<Action> {
    use Action::*;
    let page = |c: &'static str| Some(Page(c, None));
    let with = |c: &'static str, a: &str| Some(Page(c, Some(a.to_string())));
    if let Some(entry) = id.strip_prefix("settings:") {
        return menus::settings_target(entry).map(|target| Page("settings", Some(target.to_string())));
    }
    if let Some(mode) = id.strip_prefix("appearance:") {
        return ["system", "light", "dark"].contains(&mode).then(|| Page("appearance", Some(mode.to_string())));
    }
    match id {
        "settings" => page("settings"),
        "shortcutsPage" => with("settings", "shortcuts"),
        "hide" => Some(Responder("hide:")),
        "quit" => Some(Quit),
        "quitKeepWindows" => Some(Quit),
        "undo" => Some(Responder("undo:")),
        "redo" => Some(Responder("redo:")),
        "cut" => Some(Responder("cut:")),
        "copy" => Some(Responder("copy:")),
        "paste" => Some(Responder("paste:")),
        "selectAll" => Some(Responder("selectAll:")),
        "minimize" => Some(Responder("performMiniaturize:")),
        "find" => page("find"),
        "findNext" => page("editor-find-next"),
        "findPrevious" => page("editor-find-previous"),
        "goToLine" => page("editor-go-to-line"),
        "toggleWrap" => page("editor-wrap"),
        "newSession" => page("new-chat"),
        "attachFiles" => Some(AttachFiles),
        "stop" => page("stop"),
        "closeTab" => page("close-tab"),
        "renameSession" => page("rename-session"),
        "deleteSession" => page("delete-session"),
        "nextTab" => page("next-tab"),
        "previousTab" => page("previous-tab"),
        "simpleView" => page("simple-view"),
        "advancedView" => page("advanced-view"),
        "toggleSessions" => page("toggle-sidebar"),
        "toggleRightColumn" => page("toggle-panel"),
        "toggleTerminal" => page("toggle-terminal"),
        "panelChanges" => with("panel", "changes"),
        "panelBrowser" => with("panel", "browser"),
        "panelFiles" => with("panel", "files"),
        "panelTerminal" => with("panel", "terminal"),
        "panelActivity" => with("panel", "background"),
        "zoomIn" => Some(Zoom(1)),
        "zoomOut" => Some(Zoom(-1)),
        "zoomReset" => Some(Zoom(0)),
        "reload" => Some(Reload),
        "help" => page("help"),
        "onboarding" => page("onboarding"),
        "showLogs" => Some(ShowLogs),
        webui::MENU_ID => Some(OpenWebUI),
        _ => None,
    }
}

/// The system's own items `menus::MENUS` places (Entry::System), by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum System {
    About,
    Services,
    HideOthers,
    ShowAll,
    Fullscreen,
    Zoom,
    BringAllToFront,
}

fn system(id: &str) -> Option<System> {
    use System::*;
    Some(match id {
        "about" => About,
        "services" => Services,
        "hideOthers" => HideOthers,
        "showAll" => ShowAll,
        "fullscreen" => Fullscreen,
        "zoomWindow" => Zoom,
        "bringAllToFront" => BringAllToFront,
        _ => return None,
    })
}

/// The menu bar of `menus::MENUS`, every title in the app's language (`english`).
pub fn build<R: Runtime>(app: &AppHandle<R>, stored: &BTreeMap<String, String>, english: bool, marks: &Marks) -> tauri::Result<Menu<R>> {
    let mut bar = Vec::new();
    for entry in menus::MENUS {
        if let Entry::Submenu(id, entries) = entry {
            bar.push((*id, submenu(app, stored, english, marks, id, entries)?));
        }
    }
    let items: Vec<&dyn IsMenuItem<R>> = bar.iter().map(|(_, m)| m as &dyn IsMenuItem<R>).collect();
    Menu::with_items(app, &items)
}

fn submenu<R: Runtime>(app: &AppHandle<R>, stored: &BTreeMap<String, String>, english: bool, marks: &Marks, id: &'static str, entries: &[Entry]) -> tauri::Result<Submenu<R>> {
    let title = |id: &'static str| menus::label(id, english);
    let mut menu = SubmenuBuilder::with_id(app, id, title(id));
    for entry in entries {
        menu = match *entry {
            Entry::Separator => menu.separator(),
            // A key from the map (None when the person turned it off). A stored key Tauri still
            // refuses falls back to no key rather than failing the whole menu.
            // The Swift app's marked items (view mode, panel, Open WebUI's sidebar, appearance).
            Entry::Item(id) if marks.checked(id).is_some() => {
                let checked = marks.checked(id) == Some(true);
                let item = match shortcuts::current(stored, id) {
                    Some(key) => CheckMenuItemBuilder::with_id(id, title(id)).checked(checked).accelerator(key).build(app).or_else(|_| CheckMenuItemBuilder::with_id(id, title(id)).checked(checked).build(app))?,
                    None => CheckMenuItemBuilder::with_id(id, title(id)).checked(checked).build(app)?,
                };
                menu.item(&item)
            }
            Entry::Item(id) => menu.item(&match shortcuts::current(stored, id) {
                Some(key) => MenuItemBuilder::with_id(id, title(id)).accelerator(key).build(app).or_else(|_| MenuItemBuilder::with_id(id, title(id)).build(app))?,
                None => MenuItemBuilder::with_id(id, title(id)).build(app)?,
            }),
            Entry::Note(id) => menu.item(&MenuItemBuilder::with_id(id, title(id)).enabled(false).build(app)?),
            Entry::Submenu(id, inner) => menu.item(&submenu(app, stored, english, marks, id, inner)?),
            Entry::System(id) => {
                let text = Some(title(id));
                let item = match system(id) {
                    Some(System::About) => {
                        let about = AboutMetadataBuilder::new().name(Some("Earendel")).version(Some(env!("CARGO_PKG_VERSION"))).build();
                        PredefinedMenuItem::about(app, text, Some(about))?
                    }
                    Some(System::Services) => PredefinedMenuItem::services(app, text)?,
                    Some(System::HideOthers) => PredefinedMenuItem::hide_others(app, text)?,
                    Some(System::ShowAll) => PredefinedMenuItem::show_all(app, text)?,
                    Some(System::Fullscreen) => PredefinedMenuItem::fullscreen(app, text)?,
                    Some(System::Zoom) => PredefinedMenuItem::maximize(app, text)?,
                    Some(System::BringAllToFront) => PredefinedMenuItem::bring_all_to_front(app, text)?,
                    // A test keeps every system id of MENUS known.
                    None => continue,
                };
                menu.item(&item)
            }
        };
    }
    menu.build()
}

/// Puts the marks on the installed menu bar's items (main thread). A check item toggles its own mark
/// when chosen; this sets it back to what the page then stores.
pub fn show_marks<R: Runtime>(app: &AppHandle<R>, marks: &Marks) {
    fn walk<R: Runtime>(items: Vec<MenuItemKind<R>>, marks: &Marks) {
        for item in items {
            match item {
                MenuItemKind::Check(c) => {
                    if let Some(on) = marks.checked(c.id().as_ref()) {
                        let _ = c.set_checked(on);
                    }
                }
                MenuItemKind::Submenu(s) => walk(s.items().unwrap_or_default(), marks),
                _ => {}
            }
        }
    }
    if let Some(bar) = app.menu() {
        walk(bar.items().unwrap_or_default(), marks);
    }
}

/// The Window menu lists the open windows (with the system's own window items) and the Help menu gets
/// the system's search field. Only once the menu bar is the app's: muda finds the NSMenu of the
/// submenu that hangs in NSApp's current main menu, so before `set_menu` it finds none and nothing is
/// registered (rc.1, checklist 8.4: no window list, no Minimize All, Fill or Move & Resize).
pub fn register_system_menus<R: Runtime>(app: &AppHandle<R>) {
    let Some(bar) = app.menu() else { return };
    let submenu = |id: &str| bar.get(id).and_then(|item| item.as_submenu().cloned());
    #[cfg(target_os = "macos")]
    {
        if let Some(window) = submenu("menu:window") {
            if let Err(e) = window.set_as_windows_menu_for_nsapp() {
                eprintln!("[earendel-shell] menu: Window menu not registered ({e})");
            }
        }
        if let Some(help) = submenu("menu:help") {
            if let Err(e) = help.set_as_help_menu_for_nsapp() {
                eprintln!("[earendel-shell] menu: Help menu not registered ({e})");
            }
        }
    }
    let _ = submenu;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_remappable_shortcut_has_an_action() {
        for (id, _) in shortcuts::DEFAULTS {
            if *id == "dictation" {
                continue; // Quick Entry's own key, not a menu item.
            }
            assert!(action(id).is_some(), "{id}");
        }
    }

    #[test]
    fn menu_items_reach_the_page_with_their_argument() {
        assert_eq!(action("panelFiles"), Some(Action::Page("panel", Some("files".into()))));
        assert_eq!(action("settings:backup"), Some(Action::Page("settings", Some("backup".into()))));
        assert_eq!(action("settings:keepAwake"), Some(Action::Page("settings", Some("awake".into()))));
        assert_eq!(action("settings:nope"), None);
        assert_eq!(action("appearance:dark"), Some(Action::Page("appearance", Some("dark".into()))));
        assert_eq!(action("shortcutsPage"), Some(Action::Page("settings", Some("shortcuts".into()))));
        assert_eq!(action("copy"), Some(Action::Responder("copy:")));
        assert_eq!(action("zoomOut"), Some(Action::Zoom(-1)));
        assert_eq!(action("openWebUI"), Some(Action::OpenWebUI));
    }

    /// Every item of the menus does something, and every system item is one the shell builds.
    #[test]
    fn every_menu_entry_is_built() {
        fn walk(entries: &[Entry]) {
            for entry in entries {
                match entry {
                    Entry::Item(id) => assert!(action(id).is_some(), "item without an action: {id}"),
                    Entry::System(id) => assert!(system(id).is_some(), "system item the shell does not build: {id}"),
                    Entry::Submenu(_, inner) => walk(inner),
                    Entry::Note(_) | Entry::Separator => {}
                }
            }
        }
        walk(menus::MENUS);
    }
}
