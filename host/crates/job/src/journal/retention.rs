//! Retention limits and garbage collection of journal blobs.

use super::{fs_error, read, valid_job_id, BLOBS, DIR, SNAPSHOTS};
use earendel_sandbox::fsops::Root;
use serde_json::Value;
use std::{collections::BTreeSet, io, path::Path};

/// Journals kept per project, and their total size: older jobs (and blobs nothing names any more)
/// go, the newest job never does.
pub const KEEP_JOBS: usize = 50;
pub const KEEP_BYTES: u64 = 200 * 1024 * 1024;

fn folder_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.metadata().map(|m| if m.is_dir() { folder_bytes(&e.path()) } else { m.len() }).unwrap_or(0)).sum())
        .unwrap_or(0)
}

/// Remove the oldest job journals until at most `keep` remain and the journal folder is within
/// `max_bytes`; never the newest. Then the blobs no remaining journal or undo names. Returns the
/// job ids removed.
pub fn prune(root: &Path, keep: usize, max_bytes: u64) -> io::Result<Vec<String>> {
    let fs = Root::create(root).map_err(fs_error)?;
    let dir = fs.path().join(DIR);
    let mut ids: Vec<String> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries.filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".jsonl").map(str::to_string)).filter(|id| valid_job_id(id)).collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    ids.sort();
    let mut removed = Vec::new();
    while ids.len() > 1 && (ids.len() > keep.max(1) || folder_bytes(&dir) > max_bytes) {
        let id = ids.remove(0);
        for name in [format!("{id}.jsonl"), format!("{id}.restored.json")] {
            match std::fs::remove_file(dir.join(&name)) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        removed.push(id);
        if folder_bytes(&dir) > max_bytes {
            collect_blobs(&fs)?;
        }
    }
    if !removed.is_empty() {
        collect_blobs(&fs)?;
    }
    prune_snapshots(&fs)?;
    Ok(removed)
}

/// A job's starting snapshot is removed when its job ends with every earlier version saved. Remove
/// those such a removal left (the host stopped first) and those whose journal is gone; keep those
/// of a job still running or that never ended (crashed), or whose end kept it (a Stop, an unsaved
/// version): its undo reads it as long as the journal is kept.
fn prune_snapshots(fs: &Root) -> io::Result<()> {
    let dir = fs.path().join(SNAPSHOTS);
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let id = entry.file_name().to_string_lossy().into_owned();
        if !valid_job_id(&id) {
            continue;
        }
        let journal = fs.path().join(DIR).join(format!("{id}.jsonl"));
        let gone = match journal.is_file() {
            false => true,
            true => read(&journal)?.records.iter().rev().find(|r| r["kind"] == "end").is_some_and(|end| end.get("unsaved").is_none() && end.get("snapshot_kept").is_none()),
        };
        // Best effort: the job's own removal may be running in the background at the same time.
        if gone {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    Ok(())
}

/// Remove the blobs that no job journal (baseline, end manifest, file records) or undo snapshot names.
fn collect_blobs(fs: &Root) -> io::Result<()> {
    let dir = fs.path().join(DIR);
    let mut named: BTreeSet<String> = BTreeSet::new();
    let add_manifest = |value: &Value, named: &mut BTreeSet<String>| {
        if let Some(map) = value.as_object() {
            named.extend(map.values().filter_map(Value::as_str).map(str::to_string));
        }
    };
    for entry in std::fs::read_dir(&dir)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(_id) = name.strip_suffix(".jsonl") {
            for record in read(&entry.path())?.records {
                match record["kind"].as_str() {
                    Some("baseline") => add_manifest(&record["files"], &mut named),
                    Some("end") => add_manifest(&record["manifest"], &mut named),
                    Some("file") => named.extend(["before_sha256", "after_sha256"].iter().filter_map(|k| record[*k].as_str().map(str::to_string))),
                    Some("memory") => named.extend(record["before"].as_str().map(str::to_string)),
                    _ => {}
                }
            }
        } else if name.ends_with(".restored.json") {
            let marker: Value = std::fs::read_to_string(entry.path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
            for row in marker["redo"].as_array().into_iter().flatten() {
                named.extend(["after", "before"].iter().filter_map(|k| row[*k].as_str().map(str::to_string)));
            }
            named.extend(marker["memory"]["now"].as_str().map(str::to_string));
        }
    }
    let blobs = fs.path().join(BLOBS);
    for entry in std::fs::read_dir(&blobs).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.len() == 64 && name.chars().all(|c| c.is_ascii_hexdigit()) && !named.contains(&name) {
            std::fs::remove_file(entry.path())?;
        }
        // A clone a crash left before it was checked and named: gone after an hour.
        let stale = || entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() > 3600);
        if name.starts_with(super::PENDING) && stale() {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}
