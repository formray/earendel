//! The git repositories under the person's folders (`GET /workspace/repositories`, gap B.5), found
//! as today's Settings › Spazio di lavoro finds them (packaging/ArcSettings.swift
//! `WorkspaceSettings.repositories`): each folder searched at most [`DEPTH`] folders down, hidden
//! folders, links and the excluded names (in any case) skipped, a folder with `.git` listed and not
//! searched further, children by name, at most [`LIMIT`].

use crate::model::Repository;
use std::path::Path;

pub const DEPTH: usize = 3;
pub const LIMIT: usize = 200;

/// The repositories under `roots`, and whether more were there than [`LIMIT`].
pub fn find(roots: &[String], excludes: &[String]) -> (Vec<Repository>, bool) {
    let skip: Vec<String> = excludes.iter().map(|e| e.to_lowercase()).collect();
    let mut found = Vec::new();
    // One more than the limit is looked for, so the answer knows there are more.
    for root in roots {
        walk(Path::new(root), 0, &skip, &mut found);
    }
    let truncated = found.len() > LIMIT;
    found.truncate(LIMIT);
    (found, truncated)
}

fn walk(folder: &Path, level: usize, skip: &[String], found: &mut Vec<Repository>) {
    if found.len() > LIMIT {
        return;
    }
    if folder.join(".git").exists() {
        let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        found.push(Repository { name, path: folder.to_string_lossy().into_owned() });
        return;
    }
    if level >= DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut children: Vec<_> = entries.flatten().collect();
    children.sort_by_key(|e| e.file_name());
    for child in children {
        let name = child.file_name().to_string_lossy().into_owned();
        // file_type does not follow a link, so a link is never searched (isSymbolicLink in Swift).
        let is_folder = child.file_type().is_ok_and(|t| t.is_dir());
        if name.starts_with('.') || skip.contains(&name.to_lowercase()) || !is_folder {
            continue;
        }
        walk(&child.path(), level + 1, skip, found);
    }
}
