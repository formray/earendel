//! The bundled web chat (`Resources/chat-ui`, session 6's build) served by the shell itself before the
//! host runs, so the first-start setup page (`#/setup`, 6d) can show while setup works. The build's
//! asset paths are absolute under `/earendel/chat/` (chat-ui/vite.config.ts `base`, as the host serves
//! it), so the shell serves the same prefix: `earendel://localhost/earendel/chat/index.html#/setup`.

use std::path::{Component, Path, PathBuf};

pub const SCHEME: &str = "earendel";
pub const ORIGIN: &str = "earendel://localhost";
pub const PREFIX: &str = "/earendel/chat/";

/// The setup page's address.
pub fn setup_url() -> String {
    format!("{ORIGIN}{PREFIX}index.html#/setup")
}

/// A build is there: its `index.html`.
pub fn is_build(dir: &Path) -> bool {
    dir.join("index.html").is_file()
}

/// The file a request path names inside `root`, or None (outside the prefix, `..`, not a file).
/// The prefix itself and paths without an extension that name no file are the page (`index.html`).
pub fn resolve(root: &Path, path: &str) -> Option<PathBuf> {
    let path = path.split(['?', '#']).next().unwrap_or("");
    let rest = path.strip_prefix(PREFIX).or_else(|| (path == PREFIX.trim_end_matches('/')).then_some(""))?;
    let rest = percent_decode(rest)?;
    let relative = Path::new(&rest);
    if relative.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    let file = root.join(relative);
    if file.is_file() {
        return Some(file);
    }
    // A route of the page (no extension): the page itself.
    (relative.extension().is_none()).then(|| root.join("index.html")).filter(|f| f.is_file())
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The Content-Type of a served file.
pub fn content_type(file: &Path) -> &'static str {
    match file.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// The app's own `AppleLanguages` for a language choice (/preferences `EarendelLanguage`), as the
/// Swift app's L10n.swift `applyToSystem`: AppKit's texts (the About panel, the open and save panels,
/// the Edit menu's Dictation and Emoji items) follow it from the next start. `Some(None)`: remove it
/// («Like the Mac»); None: an unknown choice, nothing to change.
pub fn apple_languages(choice: &str) -> Option<Option<&'static str>> {
    match choice {
        "it" => Some(Some("it")),
        "en" => Some(Some("en")),
        "system" => Some(None),
        _ => None,
    }
}

/// The folder a save panel opens in (bridge `saveFile`): `EARENDEL_SHELL_SAVE_DIR` when a test names one
/// (never the person's own folders), else the Downloads folder for `start: "downloads"` (a chat's export, as
/// 0.5's downloads: EarendelWindow.swift `decideDestinationUsing`), else None, the Mac's last folder.
pub fn save_panel_folder(start: Option<&str>, test_dir: Option<PathBuf>, downloads: Option<PathBuf>) -> Option<PathBuf> {
    test_dir.or(match start {
        Some("downloads") => downloads,
        _ => None,
    })
}

/// A download goes to ~/Downloads under its own name, numbered when the name is taken.
pub fn download_path(home: &Path, destination: &Path) -> std::io::Result<PathBuf> {
    if !home.is_absolute() || !home.is_dir() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "Missing home folder"));
    }
    let downloads = home.join("Downloads");
    if !downloads.is_dir() {
        std::fs::create_dir_all(&downloads)?;
    }
    let name = destination.file_name().map(|n| n.to_owned()).unwrap_or_else(|| "download".into());
    let mut target = downloads.join(&name);
    let mut n = 1;
    while target.try_exists()? || target.is_symlink() {
        let stem = std::path::Path::new(&name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let ext = std::path::Path::new(&name).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        target = downloads.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_from_a_fresh_home_can_be_written_without_replacing_an_older_copy() {
        let home = std::env::temp_dir().join(format!("earendel-save-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&home).unwrap();
        let name = Path::new("ignored/Analisi 2026.pdf");
        let file = download_path(&home, name).unwrap();
        assert_eq!(file, home.join("Downloads/Analisi 2026.pdf"));
        std::fs::write(&file, b"one").unwrap();
        let next = download_path(&home, name).unwrap();
        assert_eq!(next, home.join("Downloads/Analisi 2026 (1).pdf"));
        std::fs::write(&next, b"two").unwrap();
        assert_eq!(std::fs::read(file).unwrap(), b"one");
        assert!(download_path(Path::new(""), name).is_err());
        let blocked = home.join("blocked");
        std::fs::create_dir(&blocked).unwrap();
        std::fs::write(blocked.join("Downloads"), b"keep").unwrap();
        assert!(download_path(&blocked, name).is_err());
        assert_eq!(std::fs::read(blocked.join("Downloads")).unwrap(), b"keep");
        std::fs::remove_dir_all(home).unwrap();
    }


    #[test]
    fn a_chat_export_opens_the_save_panel_in_downloads() {
        // B10: Export › Markdown proposed «attachments», the last folder the Mac's panels had shown.
        let downloads = Some(PathBuf::from("/Users/me/Downloads"));
        assert_eq!(save_panel_folder(Some("downloads"), None, downloads.clone()), downloads);
        assert_eq!(save_panel_folder(None, None, downloads.clone()), None, "no start: the Mac's last folder, as 0.5's settings export");
        let test = Some(PathBuf::from("/tmp/test-saves"));
        assert_eq!(save_panel_folder(Some("downloads"), test.clone(), downloads.clone()), test, "a test's folder wins");
        assert_eq!(save_panel_folder(None, test.clone(), downloads), test);
    }

    #[test]
    fn appkit_speaks_the_apps_language_from_the_next_start() {
        // L10n.swift applyToSystem: the person's choice of language (/preferences EarendelLanguage)
        // becomes the app's own AppleLanguages; «Like the Mac» removes it.
        assert_eq!(apple_languages("it"), Some(Some("it")));
        assert_eq!(apple_languages("en"), Some(Some("en")));
        assert_eq!(apple_languages("system"), Some(None));
        assert_eq!(apple_languages("fr"), None, "an unknown choice changes nothing");
    }

    fn build() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-ui-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), "<!doctype html>").unwrap();
        std::fs::write(dir.join("assets/app 1.js"), "x").unwrap();
        dir
    }

    #[test]
    fn files_are_served_under_the_build_prefix_only() {
        let root = build();
        assert!(is_build(&root));
        assert_eq!(resolve(&root, "/earendel/chat/"), Some(root.join("index.html")));
        assert_eq!(resolve(&root, "/earendel/chat"), Some(root.join("index.html")));
        assert_eq!(resolve(&root, "/earendel/chat/index.html?x=1#/setup"), Some(root.join("index.html")));
        assert_eq!(resolve(&root, "/earendel/chat/assets/app%201.js"), Some(root.join("assets/app 1.js")));
        // A page route is the page; a missing asset is not.
        assert_eq!(resolve(&root, "/earendel/chat/c/abc"), Some(root.join("index.html")));
        assert_eq!(resolve(&root, "/earendel/chat/assets/gone.js"), None);
        // Nothing outside the build.
        assert_eq!(resolve(&root, "/index.html"), None);
        assert_eq!(resolve(&root, "/earendel/chat/../index.html"), None);
        assert_eq!(resolve(&root, "/earendel/chat/%2e%2e/secret"), None);
        assert_eq!(resolve(&root, "/earendel/chat//etc/passwd"), None);
        assert_eq!(content_type(Path::new("a/b.JS")), "text/javascript; charset=utf-8");
        let _ = std::fs::remove_dir_all(&root);
    }
}
