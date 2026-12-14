//! Workspace files: the admitted source tree (`_sources`, `list_files`), guarded writes with
//! history (`write_file`, `rollback_file`), host-written outputs under `build/`
//! (`write_output`, `remove_output`, `remove_stray_outputs`) and the project memory `ARC.md`.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use rustix::io::Errno;

use crate::exec::uuid4_hex;
use crate::fsops::Failure;
use crate::paths::parts;
use crate::workspace::{
    digest, Error, Kind, Result, Row, Workspace, MAX_FILES, MAX_SOURCE_BYTES, MEMORY_FILE,
    MEMORY_MAX_BYTES,
};
use crate::WorkspaceError;

/// `read_output`'s default `limit` (`1024 * 1024`).
pub const READ_OUTPUT_LIMIT: usize = 1024 * 1024;

/// What `write_file` returns: `{'path', 'bytes', 'sha256'}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

/// One directory of `os.walk(top, followlinks=False)`: its subdirectories (entries that are
/// directories, following links, as `DirEntry.is_dir()`) and other names, in `readdir` order.
/// `None` when the directory cannot be listed (`os.walk` without `onerror` skips it).
/// A name that is not UTF-8 fails closed with `unsafe_path` (Python keeps it with surrogate
/// escapes; D4).
fn listing(directory: &Path) -> Result<Option<(Vec<String>, Vec<String>)>> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Ok(None);
    };
    let (mut dirs, mut names) = (Vec::new(), Vec::new());
    for entry in entries {
        let Ok(entry) = entry else { return Ok(None) };
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| Error::Workspace(WorkspaceError::UnsafePath))?;
        let is_dir = match entry.file_type() {
            Ok(kind) if kind.is_symlink() => std::fs::metadata(entry.path())
                .map(|m| m.is_dir())
                .unwrap_or(false),
            Ok(kind) => kind.is_dir(),
            Err(_) => false,
        };
        if is_dir {
            dirs.push(name);
        } else {
            names.push(name);
        }
    }
    Ok(Some((dirs, names)))
}

/// [`listing`] through a directory descriptor (D10, L2): the same classification (`is_dir`
/// follows links, like `DirEntry.is_dir()`) without naming the directory by path.
fn listing_at(directory: BorrowedFd<'_>) -> Result<Option<(Vec<String>, Vec<String>)>> {
    let Ok(entries) = rustix::fs::Dir::read_from(directory) else {
        return Ok(None);
    };
    let (mut dirs, mut names) = (Vec::new(), Vec::new());
    for entry in entries {
        let Ok(entry) = entry else { return Ok(None) };
        let raw = entry.file_name().to_bytes();
        if raw == b"." || raw == b".." {
            continue;
        }
        let name = std::str::from_utf8(raw)
            .map_err(|_| Error::Workspace(WorkspaceError::UnsafePath))?
            .to_owned();
        let is_dir = match entry.file_type() {
            FileType::Directory => true,
            FileType::Symlink | FileType::Unknown => {
                rustix::fs::statat(directory, name.as_str(), AtFlags::empty())
                    .map(|info| FileType::from_raw_mode(info.st_mode as _) == FileType::Directory)
                    .unwrap_or(false)
            }
            _ => false,
        };
        if is_dir {
            dirs.push(name);
        } else {
            names.push(name);
        }
    }
    Ok(Some((dirs, names)))
}

/// `Path.is_symlink()` (False when it cannot be queried).
pub(crate) fn is_symlink(path: &Path) -> bool {
    path.symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// What says a file is unchanged since it was hashed: its size, modification and change times (in
/// nanoseconds) and its inode.
pub(crate) type Stamp = (u64, i128, i128, u64);

fn stamp(info: &std::fs::Metadata) -> Stamp {
    use std::os::unix::fs::MetadataExt;
    let ns = |s: i64, n: i64| i128::from(s) * 1_000_000_000 + i128::from(n);
    (info.len(), ns(info.mtime(), info.mtime_nsec()), ns(info.ctime(), info.ctime_nsec()), info.ino())
}

/// The host directories `_sources` and `remove_stray_outputs` skip at the root.
const ROOT_SKIPPED: &[&str] = &[".earendel", ".earendel-tmp", "build"];

/// The entries at the top of a project that a job's starting snapshot leaves out
/// (`journal::SNAPSHOTS`): the host's folders and what no listing walks at any level (the open
/// level walks the most): dependencies, caches, venvs, version control.
pub fn outside_snapshot(name: &str) -> bool {
    let lower = name.to_lowercase();
    ROOT_SKIPPED.contains(&name)
        || crate::paths::INTERNAL.contains(&lower.as_str())
        || crate::paths::GENERATED_HIDDEN.contains(&lower.as_str())
        || matches!(name, "venv" | "env" | "dist-packages" | "site-packages")
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}

impl Workspace {
    /// `_sources()`: every admitted source file (regular, one link, UTF-8, not restricted), sorted
    /// by path; fails closed on links, restricted names, binary files and the limits.
    ///
    /// Sibling host modules use it too (developer_context, developer_preview, developer_jobs).
    pub fn sources(&self) -> Result<Vec<Row>> {
        #[cfg(test)]
        {
            let hook = {
                let mut hooks = self.hooks.lock().unwrap_or_else(|e| e.into_inner());
                hooks.sources_calls += 1;
                hooks.sources.take().map(|hook| (hook, hooks.sources_calls))
            };
            if let Some((mut hook, calls)) = hook {
                hook(calls);
                self.hooks.lock().unwrap_or_else(|e| e.into_inner()).sources = Some(hook);
            }
        }
        let mut rows = Vec::new();
        let mut total = 0u64;
        self.walk_sources(
            self.root.path().to_path_buf(),
            String::new(),
            &mut rows,
            &mut total,
        )?;
        rows.sort_by(|a: &Row, b: &Row| a.path.cmp(&b.path));
        self.save_hashes();
        Ok(rows)
    }

    /// Keep what the listing learnt about the files' contents for the next workspace on this
    /// project ([`crate::hash_cache`]).
    pub(crate) fn save_hashes(&self) {
        if self.tolerant && self.persist_hashes {
            self.hashes.save(&self.root);
        }
    }

    fn walk_sources(
        &self,
        base: PathBuf,
        relative: String,
        rows: &mut Vec<Row>,
        total: &mut u64,
    ) -> Result<()> {
        if self.tolerant {
            return self.walk_tolerant(base, relative, rows, total, &mut None);
        }
        let Some((mut dirs, mut names)) = listing(&base)? else {
            return Ok(());
        };
        if relative.is_empty() {
            dirs.retain(|d| !ROOT_SKIPPED.contains(&d.as_str()));
        }
        for name in dirs.clone() {
            if is_symlink(&base.join(&name)) {
                return Err(WorkspaceError::UnsafePath.into());
            }
            if name == "__pycache__" {
                dirs.retain(|d| *d != name);
                continue;
            }
            parts(&join(&relative, &name), false)?;
        }
        names.sort();
        for name in names {
            let path = join(&relative, &name);
            // The library copies the host places beside a page are not sources (offline_html).
            if crate::offline_html::is_library_file(&path) {
                continue;
            }
            parts(&path, false)?;
            let payload = self.root.read(&path, false)?;
            if std::str::from_utf8(&payload).is_err() {
                return Err(WorkspaceError::BinarySource.into());
            }
            *total += payload.len() as u64;
            let (max_files, max_source_bytes, _) = self.limits();
            if *total > max_source_bytes || rows.len() >= max_files {
                return Err(WorkspaceError::SourceLimit.into());
            }
            rows.push(Row {
                path,
                bytes: payload.len() as u64,
                sha256: digest(&payload),
                kind: Kind::Source,
                executable: false,
                mode: None,
            });
        }
        for name in dirs {
            let child = base.join(&name);
            if !is_symlink(&child) {
                self.walk_sources(child, join(&relative, &name), rows, total)?;
            }
        }
        Ok(())
    }

    /// The listing of a workspace whose commands may write in the project
    /// ([`crate::terminal::Terminal::tolerant`]): the same sources, but what a command left that is
    /// no source is skipped, never an error. Folders tools generate, hidden folders and links are
    /// not walked; a file with a restricted name or a link is left out; every text file up to
    /// [`Workspace::source_file_limit`] is a source, however many there are, and a file that is not
    /// text or is larger goes to `others` when the caller asks. Contents come from
    /// [`Workspace::hashes`] while a file's stamp is unchanged.
    fn skipped_folder(&self, name: &str) -> bool {
        if self.terminal == crate::terminal::Terminal::Open {
            // The person's terminal: any folder of the project but those its tools generate.
            let lower = name.to_lowercase();
            return crate::paths::INTERNAL.contains(&lower.as_str())
                || crate::paths::GENERATED_HIDDEN.contains(&lower.as_str())
                || matches!(name, "venv" | "env" | "dist-packages" | "site-packages");
        }
        crate::terminal::skipped_folder(name)
    }

    fn walk_tolerant(
        &self,
        base: PathBuf,
        relative: String,
        rows: &mut Vec<Row>,
        total: &mut u64,
        others: &mut Option<&mut Vec<Row>>,
    ) -> Result<()> {
        let Ok(Some((mut dirs, mut names))) = listing(&base) else {
            return Ok(());
        };
        dirs.retain(|d| {
            !(relative.is_empty() && ROOT_SKIPPED.contains(&d.as_str()))
                && !self.skipped_folder(d)
                && !is_symlink(&base.join(d))
                && self.named(&join(&relative, d)).is_ok()
        });
        dirs.sort();
        names.sort();
        let limit = self.source_file_limit() as u64;
        for name in names {
            let path = join(&relative, &name);
            if self.named(&path).is_err() || crate::offline_html::is_library_file(&path) {
                continue;
            }
            let full = base.join(&name);
            let Ok(info) = full.symlink_metadata() else { continue };
            if !info.is_file() {
                continue;
            }
            let hashed = if info.len() <= limit || (others.is_some() && info.len() <= crate::terminal::MAX_OTHER_HASH_BYTES) {
                self.hashed(&path, &info)
            } else {
                None
            };
            match hashed {
                Some((sha256, true)) if info.len() <= limit => {
                    *total += info.len();
                    rows.push(Row { path, bytes: info.len(), sha256, kind: Kind::Source, executable: false, mode: None });
                }
                hashed => {
                    if let Some(others) = others.as_deref_mut() {
                        let sha256 = match hashed {
                            Some((sha256, _)) => sha256,
                            None => {
                                use std::os::unix::fs::MetadataExt;
                                format!("size-{}-mtime-{}", info.len(), info.mtime())
                            }
                        };
                        others.push(Row { path, bytes: info.len(), sha256, kind: Kind::Other, executable: false, mode: None });
                    }
                }
            }
        }
        for name in dirs {
            self.walk_tolerant(base.join(&name), join(&relative, &name), rows, total, others)?;
        }
        Ok(())
    }

    /// The row a tolerant listing would give `path` as a source, found without walking the project:
    /// the same rules as [`Workspace::walk_tolerant`] for its folders (none skipped, hidden or a
    /// link) and for the file (a regular UTF-8 file up to the size of a source). The writers ask
    /// this of the one path they change, where they once listed every file (0.5.0: on 6,823 files
    /// each write walked the whole project, and a builder's copy took 408 s).
    pub(crate) fn listed_source(&self, path: &str) -> Option<Row> {
        if self.named(path).is_err() || crate::offline_html::is_library_file(path) {
            return None;
        }
        let pieces: Vec<&str> = path.split('/').collect();
        let mut folder = self.root.path().to_path_buf();
        for (depth, piece) in pieces[..pieces.len() - 1].iter().enumerate() {
            folder.push(piece);
            if (depth == 0 && ROOT_SKIPPED.contains(piece))
                || self.skipped_folder(piece)
                || !folder.symlink_metadata().is_ok_and(|info| info.is_dir())
                || self.named(&pieces[..=depth].join("/")).is_err()
            {
                return None;
            }
        }
        let info = folder.join(pieces[pieces.len() - 1]).symlink_metadata().ok()?;
        if !info.is_file() || info.len() > self.source_file_limit() as u64 {
            return None;
        }
        match self.hashed(path, &info)? {
            (sha256, true) => Some(Row { path: path.to_owned(), bytes: info.len(), sha256, kind: Kind::Source, executable: false, mode: None }),
            _ => None,
        }
    }

    /// A project file's SHA-256 and whether it is UTF-8 text, read without following a link, or
    /// from [`Workspace::hashes`] when its stamp has not changed since; None when it cannot be read.
    fn hashed(&self, path: &str, info: &std::fs::Metadata) -> Option<(String, bool)> {
        let now = stamp(info);
        if let Some(known) = self.hashes.get(path, &now) {
            return Some(known);
        }
        let internal = self.named(path).ok()?;
        let payload = self.root.bytes(path, internal, info.len() as usize + 1).ok()?;
        // Changed while it was read: hashed again at the next listing.
        if payload.len() as u64 != info.len() {
            return None;
        }
        let found = (digest(&payload), std::str::from_utf8(&payload).is_ok());
        self.hashes.insert(path, now, found.0.clone(), found.1);
        Some(found)
    }

    /// The project files a tolerant listing does not hold as sources (a picture a program drew, a
    /// database, a file past the limits), sorted by path, each with the hash of its content; empty
    /// for a strict workspace. The journal follows them beside the sources, so what a command
    /// created or changed shows in the delivery and can be undone.
    pub fn other_files(&self) -> Result<Vec<Row>> {
        if !self.tolerant {
            return Ok(Vec::new());
        }
        let (mut rows, mut total, mut others) = (Vec::new(), 0u64, Vec::new());
        self.walk_tolerant(self.root.path().to_path_buf(), String::new(), &mut rows, &mut total, &mut Some(&mut others))?;
        others.sort_by(|a: &Row, b: &Row| a.path.cmp(&b.path));
        self.save_hashes();
        Ok(others)
    }

    /// [`Workspace::sources`] and [`Workspace::other_files`] from one walk of the project: what the
    /// journal compares before and after each tool call.
    pub fn listing(&self) -> Result<(Vec<Row>, Vec<Row>)> {
        if !self.tolerant {
            return Ok((self.sources()?, Vec::new()));
        }
        let (mut rows, mut total, mut others) = (Vec::new(), 0u64, Vec::new());
        self.walk_tolerant(self.root.path().to_path_buf(), String::new(), &mut rows, &mut total, &mut Some(&mut others))?;
        rows.sort_by(|a: &Row, b: &Row| a.path.cmp(&b.path));
        others.sort_by(|a: &Row, b: &Row| a.path.cmp(&b.path));
        self.save_hashes();
        Ok((rows, others))
    }

    /// Put a project file back as it was, or remove it (`None`): the undo of what a command wrote,
    /// for files the guarded writer does not hold (not text, or past its limits). No link is
    /// followed and no restricted name is touched.
    pub fn restore_bytes(&mut self, relative_path: &str, payload: Option<&[u8]>) -> Result<()> {
        if self.writes_held() {
            return Err(WorkspaceError::WorkspaceBusy.into());
        }
        let internal = self.named(relative_path)?;
        self.note_host_write(relative_path);
        match payload {
            Some(payload) => self.root.atomic(relative_path, payload, internal, 0o600)?,
            None => self.root.parent(relative_path, false, internal, |parent, name| {
                let info = rustix::fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
                if FileType::from_raw_mode(info.st_mode as _) != FileType::RegularFile {
                    return Err(Failure::Workspace(WorkspaceError::UnsafePath));
                }
                rustix::fs::unlinkat(parent, name, AtFlags::empty())?;
                Ok(())
            })?,
        }
        self.invalidate_artifacts();
        Ok(())
    }

    /// Gives back the owner's read and write (and search, for a folder) to every project file and
    /// folder a command took them from: commands may change modes (`chmod +x`), and a `chmod 000`
    /// would otherwise make every later source listing fail. Links are not followed; build/ and the
    /// host's folders are not walked (the run's private folders are the host's own).
    pub(crate) fn repair_modes(&self) {
        use std::os::unix::fs::PermissionsExt;
        fn fix(path: &Path, want: u32) -> bool {
            let Ok(info) = path.symlink_metadata() else { return false };
            if info.file_type().is_symlink() {
                return false;
            }
            let mode = info.permissions().mode() & 0o7777;
            if mode & want != want {
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | want));
            }
            info.is_dir()
        }
        let mut pending = vec![self.root.path().to_path_buf()];
        while let Some(dir) = pending.pop() {
            if !fix(&dir, 0o700) {
                continue;
            }
            let top = dir == self.root.path();
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let name = entry.file_name();
                if top && ROOT_SKIPPED.iter().any(|skipped| name == *skipped) {
                    continue;
                }
                let path = entry.path();
                if path.symlink_metadata().is_ok_and(|info| info.is_dir()) {
                    pending.push(path);
                } else {
                    fix(&path, 0o600);
                }
            }
        }
    }

    /// `{row['path']: row['sha256'] for row in self._sources()}`
    pub(crate) fn source_hashes(&self) -> Result<Vec<(String, String)>> {
        Ok(self
            .sources()?
            .into_iter()
            .map(|row| (row.path, row.sha256))
            .collect())
    }

    /// `remove_stray_outputs()`: delete build/ directories a project's own tests or programs
    /// created below the root (2026-10-20: tests/build/ from a node test made every later listing
    /// fail). The listing stays fail-closed; only real directories inside the root named build
    /// are removed.
    ///
    /// D10 (security review L2, stricter than Python): walked and removed through directory
    /// descriptors opened without following links from the root, so a process that renames or
    /// replaces a parent with a symlink between the check and the removal cannot redirect the
    /// removal outside the project (Python checks `is_symlink`/`resolve()` and then calls
    /// `shutil.rmtree(path)` by path). Same walk order, same result on an unchanged tree.
    pub fn remove_stray_outputs(&mut self) -> Result<Vec<String>> {
        let mut removed = Vec::new();
        // A tolerant listing skips a nested build/ instead of failing on it: nothing to remove.
        if self.tolerant {
            return Ok(removed);
        }
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let Ok(root) = rustix::fs::open(self.root.path(), flags, Mode::empty()) else {
            return Ok(removed);
        };
        let Some((mut dirs, _)) = listing_at(root.as_fd())? else {
            return Ok(removed);
        };
        dirs.retain(|d| !ROOT_SKIPPED.contains(&d.as_str()));
        let mut pending: Vec<(OwnedFd, String)> = Vec::new();
        for name in dirs {
            // A link (ELOOP) is not walked (`followlinks=False`); an unreadable one is skipped.
            if let Ok(child) = rustix::fs::openat(root.as_fd(), name.as_str(), flags, Mode::empty())
            {
                pending.push((child, name));
            }
        }
        // os.walk is depth first, top down: a stack of directories still to visit, in order.
        pending.reverse();
        while let Some((base, relative)) = pending.pop() {
            let Some((dirs, _)) = listing_at(base.as_fd())? else {
                continue;
            };
            let mut children = Vec::new();
            for name in dirs {
                let is_link =
                    rustix::fs::statat(base.as_fd(), name.as_str(), AtFlags::SYMLINK_NOFOLLOW)
                        .map(|info| FileType::from_raw_mode(info.st_mode as _) == FileType::Symlink)
                        .unwrap_or(false);
                if is_link {
                    continue;
                }
                if name == "build" {
                    // Inside the root by construction: every descriptor above was opened no-follow
                    // from it (Python's `resolve().is_relative_to(root)`).
                    remove_tree_at(base.as_fd(), name.as_str())
                        .map_err(|e| Error::Os(e.raw_os_error()))?;
                    removed.push(join(&relative, &name));
                    continue;
                }
                if let Ok(child) =
                    rustix::fs::openat(base.as_fd(), name.as_str(), flags, Mode::empty())
                {
                    children.push((child, join(&relative, &name)));
                }
            }
            for child in children.into_iter().rev() {
                pending.push(child);
            }
        }
        Ok(removed)
    }

    /// The project's listed files (its sources, and where commands may write the other files it
    /// follows) copied under `dest`, a host folder of this project (a builder's copy,
    /// `.earendel/parts/<id>`), with the same relative paths and modes: clones where the volume can
    /// ([`crate::snapshot`]: instant, no disk used), byte copies elsewhere. Each file is reached
    /// through no-follow descriptors; another file that cannot be (a link, a hard link, one too large
    /// to copy) is left out, as the listing would refuse it. Returns how many files and how.
    pub fn clone_listed_into(&self, dest: &str) -> Result<(usize, crate::snapshot::How)> {
        use crate::snapshot::How;
        let sources = self.sources()?;
        let others = self.other_files()?;
        // At the open level, one clone of the project's top entries (as a job's starting snapshot):
        // 74 ms on 6,823 files where a clone per file took 1.6 s. It also holds what no listing
        // shows (large or unlisted files), as the project does; links stay links.
        // The fenced levels copy only what they list, one file at a time.
        if self.terminal == crate::terminal::Terminal::Open {
            match self.root.clone_tree(dest, outside_snapshot) {
                Ok(Some(_)) => return Ok((sources.len() + others.len(), How::Cloned)),
                Ok(None) => {}
                Err(_) => {
                    let _ = std::fs::remove_dir_all(self.root.path().join(dest));
                }
            }
        }
        let (mut count, mut how) = (0, How::Cloned);
        for (row, required) in sources.iter().map(|r| (r, true)).chain(others.iter().map(|r| (r, false))) {
            let internal = self.named(&row.path)?;
            let target = format!("{dest}/{}", row.path);
            let copied = match self.root.clone_file(&row.path, internal, &target, false) {
                Ok(Some(_)) => Ok(()),
                Ok(None) => {
                    how = How::Copied;
                    let limit = if required { self.source_file_limit() } else { crate::terminal::MAX_OTHER_HASH_BYTES as usize };
                    self.root.bytes(&row.path, internal, limit).and_then(|bytes| self.root.atomic(&target, &bytes, true, 0o600))
                }
                Err(error) => Err(error),
            };
            match copied {
                Ok(()) => count += 1,
                Err(error) if required => return Err(error.into()),
                Err(_) => {}
            }
        }
        Ok((count, how))
    }

    /// `_bytes(relative, internal, limit)`: the no-follow reader sibling host modules use
    /// (developer_preview, developer_sessions).
    pub fn bytes(&self, relative: &str, internal: bool, limit: usize) -> Result<Vec<u8>> {
        Ok(self.root.bytes(relative, internal, limit)?)
    }

    /// `_atomic(relative, payload, internal, mode)`: the no-follow atomic writer (developer_sessions).
    pub fn atomic(&self, relative: &str, payload: &[u8], internal: bool, mode: u32) -> Result<()> {
        Ok(self.root.atomic(relative, payload, internal, mode)?)
    }

    /// `list_files()`
    pub fn list_files(&self) -> Result<Vec<Row>> {
        self.sources()
    }

    /// A project file's bytes up to the size of one source ([`Workspace::source_file_limit`]), read
    /// without following a link: what every reader of sources uses, so a source the listing holds is
    /// never refused by one of them (audit 2026-11-29: a 300 KB source failed the ZIP and the recipe).
    pub(crate) fn source_bytes(&self, relative: &str) -> std::result::Result<Vec<u8>, crate::fsops::FsError> {
        let internal = self.terminal == crate::terminal::Terminal::Open && crate::paths::open_parts(relative).is_ok();
        self.root.bytes(relative, internal, self.source_file_limit())
    }

    /// A project path the job names, checked by its level's rule: at the open level
    /// [`crate::paths::open_parts`] (any name inside the project but the host's and the tools'
    /// folders), else [`parts`] (no hidden or secret names). The answer is the `internal` flag to
    /// pass to the root's calls: true at the open level, where the name was checked here.
    pub(crate) fn named(&self, relative: &str) -> Result<bool> {
        if self.terminal == crate::terminal::Terminal::Open {
            crate::paths::open_parts(relative)?;
            return Ok(true);
        }
        parts(relative, false)?;
        Ok(false)
    }

    /// `read_file(relative_path)`
    pub fn read_file(&self, relative_path: &str) -> Result<String> {
        let internal = self.named(relative_path)?;
        let payload = self.root.bytes(relative_path, internal, self.source_file_limit())?;
        String::from_utf8(payload).map_err(|_| WorkspaceError::BinarySource.into())
    }

    /// `write_file(relative_path, text)`: the guarded source writer. The previous version (or its
    /// absence) is kept in the history for `rollback_file`; verified artifacts are invalidated.
    pub fn write_file(&mut self, relative_path: &str, text: &str) -> Result<Written> {
        let payload = text.as_bytes();
        if payload.len() > self.source_file_limit() {
            return Err(WorkspaceError::FileTooLarge.into());
        }
        if self.writes_held() {
            return Err(WorkspaceError::WorkspaceBusy.into());
        }
        let internal = self.named(relative_path)?;
        // Where commands write in the project, text files they generated (tables, logs) are listed
        // as sources too and would use up the writer's budget: there the listing bounds itself
        // (what is past the limits is listed apart) and the writer keeps only its per-file limit,
        // so it asks about the one file it writes instead of listing the project.
        let tolerant_row;
        let rows;
        let old_row = if self.tolerant {
            tolerant_row = self.listed_source(relative_path);
            tolerant_row.as_ref()
        } else {
            rows = self.sources()?;
            let old_row = rows.iter().find(|row| row.path == relative_path);
            let size = rows.iter().map(|row| row.bytes).sum::<u64>() - old_row.map_or(0, |row| row.bytes) + payload.len() as u64;
            if size > MAX_SOURCE_BYTES || (old_row.is_none() && rows.len() >= MAX_FILES) {
                return Err(WorkspaceError::SourceLimit.into());
            }
            old_row
        };
        // A file a tolerant listing holds apart (past the size of a source, or past its limits)
        // exists all the same: its bytes are the previous version, or a rollback would delete it.
        let unlisted = old_row.is_none()
            && self.tolerant
            && self.root.path().join(relative_path).symlink_metadata().is_ok_and(|info| info.is_file());
        let previous = if old_row.is_some() {
            Some(self.root.bytes(relative_path, internal, self.source_file_limit())?)
        } else if unlisted {
            match self.root.bytes(relative_path, internal, crate::terminal::MAX_OTHER_HASH_BYTES as usize) {
                Err(crate::fsops::FsError::Workspace(WorkspaceError::FileTooLarge)) => {
                    return Err(WorkspaceError::PreviousVersionTooLarge.into());
                }
                read => Some(read?),
            }
        } else {
            None
        };
        let had_previous = previous.is_some();
        match previous {
            Some(previous) => {
                let snapshot = format!(".earendel/history/{}", uuid4_hex());
                self.root.atomic(&snapshot, &previous, true, 0o600)?;
                self.history
                    .entry(relative_path.to_owned())
                    .or_default()
                    .push(Some(snapshot));
            }
            None => self
                .history
                .entry(relative_path.to_owned())
                .or_default()
                .push(None),
        }
        // A script the job made executable (chmod +x, 2026-11-26) stays executable when rewritten.
        let executable = had_previous
            && self.root.path().join(relative_path).symlink_metadata().is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o100 != 0);
        self.note_host_write(relative_path);
        self.root.atomic(relative_path, payload, internal, if executable { 0o700 } else { 0o600 })?;
        self.invalidate_artifacts();
        Ok(Written {
            path: relative_path.to_owned(),
            bytes: payload.len() as u64,
            sha256: digest(payload),
        })
    }

    /// `delete_file(relative_path)`: remove one source file (a regular file, never build/ or host
    /// files); kept in the file's history like a write, so rollback_file restores it. Returns
    /// `{'path': relative_path, 'deleted': True}`.
    pub fn delete_file(&mut self, relative_path: &str) -> Result<serde_json::Value> {
        if self.writes_held() {
            return Err(WorkspaceError::WorkspaceBusy.into());
        }
        let internal = self.named(relative_path)?;
        let listed = if self.tolerant {
            self.listed_source(relative_path).is_some()
        } else {
            self.sources()?.iter().any(|row| row.path == relative_path)
        };
        if !listed {
            return Err(WorkspaceError::FileMissing.into());
        }
        let previous = self.root.bytes(relative_path, internal, self.source_file_limit())?;
        let snapshot = format!(".earendel/history/{}", uuid4_hex());
        self.root.atomic(&snapshot, &previous, true, 0o600)?;
        self.note_host_write(relative_path);
        self.root
            .parent(relative_path, false, internal, |parent, name| {
                let info = rustix::fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
                if FileType::from_raw_mode(info.st_mode as _) != FileType::RegularFile {
                    return Err(Failure::Workspace(WorkspaceError::UnsafePath));
                }
                rustix::fs::unlinkat(parent, name, AtFlags::empty())?;
                Ok(())
            })?;
        self.history
            .entry(relative_path.to_owned())
            .or_default()
            .push(Some(snapshot));
        self.invalidate_artifacts();
        Ok(serde_json::json!({"path": relative_path, "deleted": true}))
    }

    /// `rollback_file(relative_path)`: restore the version before the last write (or remove a
    /// file that write created).
    pub fn rollback_file(&mut self, relative_path: &str) -> Result<()> {
        if self.writes_held() {
            return Err(WorkspaceError::WorkspaceBusy.into());
        }
        let internal = self.named(relative_path)?;
        let previous = match self
            .history
            .get(relative_path)
            .and_then(|versions| versions.last())
        {
            None => return Err(WorkspaceError::NoPreviousVersion.into()),
            Some(previous) => previous.clone(),
        };
        self.note_host_write(relative_path);
        match previous {
            None => self
                .root
                .parent(relative_path, false, internal, |parent, name| {
                    let info = rustix::fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
                    if FileType::from_raw_mode(info.st_mode as _) != FileType::RegularFile {
                        return Err(Failure::Workspace(WorkspaceError::UnsafePath));
                    }
                    rustix::fs::unlinkat(parent, name, AtFlags::empty())?;
                    Ok(())
                })?,
            Some(snapshot) => {
                // A previous version is a source, or a file kept whole before a write over it.
                let payload = self.root.bytes(&snapshot, true, crate::terminal::MAX_OTHER_HASH_BYTES as usize)?;
                // Where the listing bounds itself the restore keeps only the writer's rule (no
                // total limit), or a full listing could never put a version back.
                if !self.tolerant {
                    let rows = self.sources()?;
                    let total = rows.iter().filter(|row| row.path != relative_path).map(|row| row.bytes).sum::<u64>() + payload.len() as u64;
                    let existing = rows.iter().any(|row| row.path == relative_path);
                    if total > MAX_SOURCE_BYTES || (!existing && rows.len() >= MAX_FILES) {
                        return Err(WorkspaceError::SourceLimit.into());
                    }
                }
                self.root.atomic(relative_path, &payload, internal, 0o600)?;
            }
        }
        if let Some(versions) = self.history.get_mut(relative_path) {
            versions.pop();
        }
        self.invalidate_artifacts();
        Ok(())
    }

    /// `_output_path(relative)`: a path below `build/` (never `build` itself).
    fn output_path(relative: &str) -> Result<()> {
        if parts(relative, true)?[0] != "build" || !relative.contains('/') {
            return Err(WorkspaceError::UnsafePath.into());
        }
        Ok(())
    }

    /// `write_output(relative, payload)`: host-written input for a program run (input variants):
    /// only under build/, never through a link a program left there. (`None` is a payload that
    /// is not `bytes`.)
    pub fn write_output(&mut self, relative: &str, payload: Option<&[u8]>) -> Result<()> {
        Self::output_path(relative)?;
        let Some(payload) = payload.filter(|p| p.len() <= 1024 * 1024) else {
            return Err(WorkspaceError::FileTooLarge.into());
        };
        if self.busy() {
            return Err(WorkspaceError::WorkspaceBusy.into());
        }
        self.root.atomic(relative, payload, true, 0o600)?;
        Ok(())
    }

    /// `read_output(relative, limit)` without its final `.decode('utf-8')`: a file a run wrote
    /// under build/, opened component by component without following any link (a program can
    /// leave links in build/), regular files with one link only. Python's default `limit` is
    /// 1 MiB ([`READ_OUTPUT_LIMIT`]).
    pub fn read_output_bytes(&self, relative: &str, limit: usize) -> Result<Vec<u8>> {
        Self::output_path(relative)?;
        Ok(self.root.bytes(relative, true, limit)?)
    }

    /// `read_output(relative, limit)`: [`Workspace::read_output_bytes`] decoded as strict UTF-8.
    /// Python's `UnicodeDecodeError` (a `ValueError`) is [`Error::Value`] here; the helper uses
    /// `read_output_bytes` to raise the exact exception.
    pub fn read_output(&self, relative: &str, limit: usize) -> Result<String> {
        String::from_utf8(self.read_output_bytes(relative, limit)?).map_err(|_| Error::Value)
    }

    /// `remove_output(relative)`: remove one file or folder under build/; a link is removed,
    /// never followed.
    pub fn remove_output(&mut self, relative: &str) -> Result<()> {
        Self::output_path(relative)?;
        if self.busy() {
            return Err(WorkspaceError::WorkspaceBusy.into());
        }
        self.root.parent(relative, false, true, |parent, name| {
            let removed = match rustix::fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(info) if FileType::from_raw_mode(info.st_mode as _) == FileType::Directory => {
                    remove_tree_at(parent, name)
                }
                Ok(_) => rustix::fs::unlinkat(parent, name, AtFlags::empty()),
                Err(error) => Err(error),
            };
            match removed {
                Ok(()) | Err(Errno::NOENT) => Ok(()),
                Err(error) => Err(Failure::Os(error)),
            }
        })?;
        Ok(())
    }

    /// `read_memory()`: the project's ARC.md (M1.16), or None when missing, a link, or not a
    /// plain file.
    pub fn read_memory(&self) -> Result<Option<String>> {
        for (file, internal) in [(MEMORY_FILE, false), (crate::workspace::LEGACY_MEMORY_FILE, true)] {
            match self.root.bytes(file, internal, MEMORY_MAX_BYTES) {
                Ok(payload) => return Ok(String::from_utf8(payload).ok()),
                Err(crate::fsops::FsError::Workspace(_)) => continue,
                Err(error) => return Err(error.into()),
            }
        }
        Ok(None)
    }

    /// `write_memory(text)`: the project's ARC.md at its top, in view (the person reads and edits it;
    /// their «## Your notes» section is kept by `developer_memory::render`);
    /// refused over the cap. (`None` is a non-`str` argument: `invalid_text`.)
    pub fn write_memory(&mut self, text: Option<&str>) -> Result<()> {
        let payload = text.unwrap_or("").as_bytes();
        if payload.is_empty() || payload.len() > MEMORY_MAX_BYTES {
            return Err(if payload.is_empty() {
                WorkspaceError::InvalidText
            } else {
                WorkspaceError::MemoryTooLarge
            }
            .into());
        }
        // A folder the person imported (their own repository) keeps it hidden: only the projects
        // Earendel builds get an ARC.md in view (Giuseppe, 2026-12-08).
        if self.root.bytes(".earendel/import.json", true, 64 * 1024).is_ok() {
            self.root.atomic(crate::workspace::LEGACY_MEMORY_FILE, payload, true, 0o600)?;
            return Ok(());
        }
        self.root.atomic(MEMORY_FILE, payload, false, 0o644)?;
        // The hidden copy of earlier builds goes: one ARC.md per project.
        let _ = self.root.parent(crate::workspace::LEGACY_MEMORY_FILE, false, true, |parent, name| {
            match rustix::fs::unlinkat(parent, name, AtFlags::empty()) {
                Ok(()) | Err(Errno::NOENT) => Ok(()),
                Err(error) => Err(Failure::Os(error)),
            }
        });
        Ok(())
    }
}

/// `shutil.rmtree(name, dir_fd=parent)`: remove a directory tree through descriptors, never
/// following a link (a link inside is unlinked).
pub fn remove_tree_at<P: rustix::path::Arg + Copy>(
    parent: BorrowedFd<'_>,
    name: P,
) -> std::result::Result<(), Errno> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let directory = rustix::fs::openat(parent, name, flags, Mode::empty())?;
    // Names as the kernel gives them (a non-UTF-8 name is removed too, not skipped).
    let mut children: Vec<(std::ffi::CString, bool)> = Vec::new();
    {
        let entries = rustix::fs::Dir::read_from(&directory)?;
        for entry in entries {
            let entry = entry?;
            let child = entry.file_name().to_owned();
            if child.as_bytes() == b"." || child.as_bytes() == b".." {
                continue;
            }
            let is_dir =
                match rustix::fs::statat(&directory, child.as_c_str(), AtFlags::SYMLINK_NOFOLLOW) {
                    Ok(info) => FileType::from_raw_mode(info.st_mode as _) == FileType::Directory,
                    Err(Errno::NOENT) => continue,
                    Err(error) => return Err(error),
                };
            children.push((child, is_dir));
        }
    }
    for (child, is_dir) in children {
        let removed = if is_dir {
            remove_tree_at(std::os::fd::AsFd::as_fd(&directory), child.as_c_str())
        } else {
            rustix::fs::unlinkat(&directory, child.as_c_str(), AtFlags::empty())
        };
        match removed {
            Ok(()) | Err(Errno::NOENT) => {}
            Err(error) => return Err(error),
        }
    }
    drop(directory);
    rustix::fs::unlinkat(parent, name, AtFlags::REMOVEDIR)
}
