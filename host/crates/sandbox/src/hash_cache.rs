//! What a listing knows about a project's file contents, kept between jobs.
//!
//! A tolerant listing hashes a file again only when its stamp (size, modification and change
//! times in nanoseconds, inode) changed since it was hashed. The cache lived as long as one
//! workspace, and a job opens a new one: on a project of 6,823 files every job start read all of
//! them again (0.6 s; 2 s on a cold disk). It is now kept in the host's folder of the project,
//! `.earendel/hashes-v1`, and read when a workspace opens.
//!
//! The cache only saves reading: every place where a digest names an undo copy or decides a
//! restore hashes the bytes it holds itself (journal `store_blob`, `restore_files`). An entry is
//! not kept when its file changed less than [`RACY_S`] seconds before it was hashed, so a write
//! that lands within the same clock tick as the hash cannot hide behind an equal stamp.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::files::Stamp;
use crate::fsops::Root;

/// The cache file, in the host's folder of the project.
pub const FILE: &str = ".earendel/hashes-v1";
/// An entry whose file changed this recently when it was hashed is not written to the file.
pub const RACY_S: i128 = 2;
/// The cache file is read up to this size; a larger one is ignored (rebuilt).
const MAX_BYTES: usize = 64 * 1024 * 1024;

struct Entry {
    stamp: Stamp,
    sha256: String,
    text: bool,
    /// Asked for or hashed by this workspace: only these are written back, so a file deleted
    /// from the project leaves the cache with the next save.
    seen: bool,
    /// Nanoseconds since the epoch when it was hashed (0: loaded from the file).
    hashed_at: i128,
}

#[derive(Default)]
pub(crate) struct HashCache {
    map: Mutex<HashMap<String, Entry>>,
    dirty: AtomicBool,
}

fn now_ns() -> i128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i128)
}

impl HashCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.map.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The SHA-256 and text flag of `path` when its stamp is still `stamp`.
    pub(crate) fn get(&self, path: &str, stamp: &Stamp) -> Option<(String, bool)> {
        let mut map = self.lock();
        let entry = map.get_mut(path).filter(|entry| entry.stamp == *stamp)?;
        if !entry.seen {
            entry.seen = true;
            self.dirty.store(true, Ordering::Relaxed);
        }
        Some((entry.sha256.clone(), entry.text))
    }

    pub(crate) fn insert(&self, path: &str, stamp: Stamp, sha256: String, text: bool) {
        self.lock().insert(path.to_owned(), Entry { stamp, sha256, text, seen: true, hashed_at: now_ns() });
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// The entries of the project's cache file; a missing, unreadable or malformed file leaves the
    /// cache empty (every file is hashed again).
    pub(crate) fn load(&self, root: &Root) {
        let Ok(payload) = root.bytes(FILE, true, MAX_BYTES) else { return };
        let Ok(text) = std::str::from_utf8(&payload) else { return };
        let mut map = self.lock();
        for line in text.lines() {
            let mut fields = line.splitn(7, ' ');
            let mut next = || fields.next();
            let parsed = (|| {
                let size = next()?.parse().ok()?;
                let mtime = next()?.parse().ok()?;
                let ctime = next()?.parse().ok()?;
                let inode = next()?.parse().ok()?;
                let text = match next()? {
                    "1" => true,
                    "0" => false,
                    _ => return None,
                };
                let sha256 = next()?.to_owned();
                let path = next()?.to_owned();
                (sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()) && !path.is_empty())
                    .then_some((path, Entry { stamp: (size, mtime, ctime, inode), sha256, text, seen: false, hashed_at: 0 }))
            })();
            match parsed {
                Some((path, entry)) => {
                    map.insert(path, entry);
                }
                None => {
                    map.clear();
                    return;
                }
            }
        }
    }

    /// Write the entries this workspace saw to the project's cache file when any changed. A failure
    /// is ignored: the cache only saves time.
    pub(crate) fn save(&self, root: &Root) {
        if !self.dirty.swap(false, Ordering::Relaxed) {
            return;
        }
        let mut out = String::new();
        {
            let map = self.lock();
            let mut paths: Vec<&String> = map.keys().collect();
            paths.sort();
            for path in paths {
                let entry = &map[path];
                let (size, mtime, ctime, inode) = entry.stamp;
                let racy = entry.hashed_at != 0 && entry.hashed_at - mtime.max(ctime) < RACY_S * 1_000_000_000;
                if !entry.seen || racy || path.contains('\n') {
                    continue;
                }
                out.push_str(&format!("{size} {mtime} {ctime} {inode} {} {} {path}\n", u8::from(entry.text), entry.sha256));
            }
        }
        let _ = root.atomic(FILE, out.as_bytes(), true, 0o600);
    }
}
