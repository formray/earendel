//! N11.5: the apps and developer tools on this Mac, read only after the person said yes (Introduction ›
//! Connected apps, «Yes, have a look»), so the page can suggest connectors for them. The Swift app's
//! `MacInventory` (packaging/OnboardingApps.swift): app names from the Applications folders, and which of
//! a few tools are installed. Names only: nothing is opened or run, nothing leaves the Mac.

use serde::Serialize;
use std::path::{Path, PathBuf};

/// The tools the page knows connectors for.
pub const TOOL_NAMES: &[&str] = &["git", "gh", "docker"];

/// Where those tools are installed (Homebrew on Apple silicon and Intel, the Command Line Tools, Xcode, Docker Desktop).
pub const TOOL_FOLDERS: &[&str] = &[
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/Library/Developer/CommandLineTools/usr/bin",
    "/Applications/Xcode.app/Contents/Developer/usr/bin",
    "/Applications/Docker.app/Contents/Resources/bin",
];

/// What the page gets (bridge `scanMac`): app names without `.app`, sorted and once each; the tools found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Inventory {
    pub apps: Vec<String>,
    pub tools: Vec<String>,
}

/// The Applications folders: the Mac's, its Utilities and the person's own.
pub fn app_folders(home: &Path) -> Vec<PathBuf> {
    vec![PathBuf::from("/Applications"), PathBuf::from("/Applications/Utilities"), home.join("Applications")]
}

/// This Mac's inventory, the person's own Applications folder under `home`.
pub fn read(home: &Path) -> Inventory {
    let tools: Vec<PathBuf> = TOOL_FOLDERS.iter().map(PathBuf::from).collect();
    read_in(&app_folders(home), &tools)
}

/// The inventory of these folders: a missing or unreadable folder adds nothing.
pub fn read_in(app_folders: &[PathBuf], tool_folders: &[PathBuf]) -> Inventory {
    let mut apps: Vec<String> = app_folders
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten())
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".app")).filter(|n| !n.is_empty()).map(str::to_string))
        .collect();
    apps.sort();
    apps.dedup();
    let tools = TOOL_NAMES
        .iter()
        .filter(|name| tool_folders.iter().any(|dir| executable(&dir.join(name))))
        .map(|name| name.to_string())
        .collect();
    Inventory { apps, tools }
}

/// A file (a link is followed) that may be run.
fn executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-inventory-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn tool(dir: &Path, name: &str, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        fs::write(&path, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn apps_are_the_app_bundles_of_every_folder_sorted_once_each() {
        let root = scratch("apps");
        let (mac, utilities, own) = (root.join("Applications"), root.join("Utilities"), root.join("home/Applications"));
        for (dir, names) in [(&mac, vec!["Notion.app", "Blender.app", "notes.txt", ".app"]), (&utilities, vec!["Terminal.app"]), (&own, vec!["Notion.app", "Unity Hub.app"])] {
            fs::create_dir_all(dir).unwrap();
            for n in names {
                fs::create_dir_all(dir.join(n)).unwrap();
            }
        }
        let found = read_in(&[mac, utilities, own, root.join("missing")], &[]);
        assert_eq!(found.apps, ["Blender", "Notion", "Terminal", "Unity Hub"]);
        assert!(found.tools.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_counts_only_when_it_is_an_executable_file_in_a_known_folder() {
        let root = scratch("tools");
        let (brew, clt) = (root.join("brew"), root.join("clt"));
        fs::create_dir_all(&brew).unwrap();
        fs::create_dir_all(clt.join("docker")).unwrap(); // a folder named like a tool is not one
        tool(&brew, "gh", 0o755);
        tool(&clt, "git", 0o755);
        tool(&brew, "git", 0o644); // not executable here, but executable in clt
        tool(&brew, "node", 0o755); // not a tool the page knows
        let found = read_in(&[], &[brew, clt]);
        assert_eq!(found.tools, ["git", "gh"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_page_gets_apps_and_tools() {
        let json = serde_json::to_value(Inventory { apps: vec!["Notion".into()], tools: vec!["git".into()] }).unwrap();
        assert_eq!(json, serde_json::json!({ "apps": ["Notion"], "tools": ["git"] }));
    }

    #[test]
    fn the_folders_are_the_swift_apps() {
        let home = Path::new("/Users/someone");
        assert_eq!(app_folders(home), [PathBuf::from("/Applications"), PathBuf::from("/Applications/Utilities"), home.join("Applications")]);
        assert_eq!(TOOL_NAMES, ["git", "gh", "docker"]);
    }
}
