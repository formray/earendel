//! No-follow, directory-descriptor file operations of `Workspace` (`_parent`, `_mkdir`, `_bytes`,
//! `_atomic`).
//!
//! Every access walks from the workspace root with `O_NOFOLLOW | O_DIRECTORY` descriptors, so a
//! symlink at any level, or a directory swapped for one after the walk, can never redirect it
//! outside the workspace. Reads accept only regular files with one link; writes go through an
//! `O_EXCL | O_NOFOLLOW` temporary, `fsync` and `renameat` relative to the parent descriptor.
//! All descriptors are `O_CLOEXEC` (Python's `os.open` default since PEP 446), so none leaks
//! into a sandboxed child.

use std::fs::File;
use std::io::Read;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};

use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use rustix::io::Errno;

use crate::paths::parts;
use crate::{WorkspaceError, MAX_FILE_BYTES};

/// The result of a workspace file operation. `Os` is only the raw `OSError` Python lets escape
/// (opening the root itself, outside `_parent`'s `try`); everything else is a closed reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsError {
    Workspace(WorkspaceError),
    Os(Errno),
    /// `WorkspaceError('unsafe_root')` from `Workspace.__init__`.
    UnsafeRoot,
}

impl From<WorkspaceError> for FsError {
    fn from(error: WorkspaceError) -> Self {
        FsError::Workspace(error)
    }
}

/// What the body of [`Root::parent`] may fail with: an OS error (mapped to `unsafe_path`, as
/// `except OSError` in `_parent`) or a closed reason that passes through unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Os(Errno),
    Workspace(WorkspaceError),
}

impl From<Errno> for Failure {
    fn from(error: Errno) -> Self {
        Failure::Os(error)
    }
}

impl From<WorkspaceError> for Failure {
    fn from(error: WorkspaceError) -> Self {
        Failure::Workspace(error)
    }
}

const DIRECTORY_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// `uuid.uuid4().hex`: 32 lowercase hex digits from the system CSPRNG, version 4 / RFC 4122 bits.
fn uuid4_hex() -> Result<String, Errno> {
    let mut bytes = [0u8; 16];
    File::open("/dev/urandom")
        .and_then(|mut source| source.read_exact(&mut bytes))
        .map_err(|error| {
            error
                .raw_os_error()
                .map(Errno::from_raw_os_error)
                .unwrap_or(Errno::IO)
        })?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// A resolved workspace root (`Workspace.root`).
#[derive(Debug, Clone)]
pub struct Root {
    path: PathBuf,
}

impl Root {
    /// The first lines of `Workspace.__init__`: refuse a symlinked root, create it, resolve it.
    pub fn create(root: &Path) -> Result<Root, FsError> {
        let incoming = std::path::absolute(root).map_err(|_| FsError::UnsafeRoot)?;
        if incoming
            .symlink_metadata()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            return Err(FsError::UnsafeRoot);
        }
        std::fs::create_dir_all(&incoming).map_err(|e| {
            FsError::Os(Errno::from_raw_os_error(
                e.raw_os_error().unwrap_or(libc::EIO),
            ))
        })?;
        let resolved = incoming.canonicalize().map_err(|_| FsError::UnsafeRoot)?;
        if !resolved.is_dir() {
            return Err(FsError::UnsafeRoot);
        }
        Ok(Root { path: resolved })
    }

    /// A root that is already resolved (absolute, no symlinks), as `Workspace.root` holds it.
    pub fn from_resolved(path: PathBuf) -> Root {
        Root { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `_parent(relative, create, internal)`: open every directory of `relative` without following
    /// links (creating missing ones with mode 0700 when `create`), then run `body` with the
    /// parent descriptor and the last piece. Descriptors close in reverse order.
    pub fn parent<T>(
        &self,
        relative: &str,
        create: bool,
        internal: bool,
        body: impl FnOnce(BorrowedFd<'_>, &str) -> Result<T, Failure>,
    ) -> Result<T, FsError> {
        let pieces = parts(relative, internal)?;
        // Outside the `try` in Python: an error here is a raw OSError.
        let root =
            rustix::fs::open(&self.path, DIRECTORY_FLAGS, Mode::empty()).map_err(FsError::Os)?;
        let mut opened: Vec<OwnedFd> = vec![root];
        let walked = (|| -> Result<T, Failure> {
            for part in &pieces[..pieces.len() - 1] {
                let current = opened.last().expect("root is open").as_fd();
                if create {
                    match rustix::fs::mkdirat(current, *part, Mode::from_bits_truncate(0o700)) {
                        Ok(()) | Err(Errno::EXIST) => {}
                        Err(error) => return Err(Failure::Os(error)),
                    }
                }
                let next = rustix::fs::openat(current, *part, DIRECTORY_FLAGS, Mode::empty())?;
                opened.push(next);
            }
            body(
                opened.last().expect("root is open").as_fd(),
                pieces[pieces.len() - 1],
            )
        })();
        // `finally: for fd in reversed(opened): os.close(fd)`
        while let Some(fd) = opened.pop() {
            drop(fd);
        }
        walked.map_err(|failure| match failure {
            Failure::Os(_) => FsError::Workspace(WorkspaceError::UnsafePath),
            Failure::Workspace(error) => FsError::Workspace(error),
        })
    }

    /// `_mkdir(relative)`: create one directory (internal paths), then prove it is a directory and
    /// not a link by opening it no-follow.
    pub fn mkdir(&self, relative: &str) -> Result<(), FsError> {
        self.parent(relative, true, true, |parent, name| {
            match rustix::fs::mkdirat(parent, name, Mode::from_bits_truncate(0o700)) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(error) => return Err(Failure::Os(error)),
            }
            drop(rustix::fs::openat(
                parent,
                name,
                DIRECTORY_FLAGS,
                Mode::empty(),
            )?);
            Ok(())
        })
    }

    /// `_bytes(relative, internal, limit)`: the bytes of a regular file with one link, at most
    /// `limit` of them (`file_too_large` beyond), `file_not_found` when the last piece is missing.
    pub fn bytes(&self, relative: &str, internal: bool, limit: usize) -> Result<Vec<u8>, FsError> {
        self.bytes_with_executable(relative, internal, limit).map(|(bytes, _)| bytes)
    }

    /// Read the owner execute bit from the same no-follow descriptor as the bytes.
    pub(crate) fn bytes_with_executable(&self, relative: &str, internal: bool, limit: usize) -> Result<(Vec<u8>, bool), FsError> {
        self.parent(relative, false, internal, |parent, name| {
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            let fd = match rustix::fs::openat(parent, name, flags, Mode::empty()) {
                Ok(fd) => fd,
                Err(Errno::NOENT) => return Err(Failure::Workspace(WorkspaceError::FileNotFound)),
                Err(error) => return Err(Failure::Os(error)),
            };
            let info = rustix::fs::fstat(&fd)?;
            if FileType::from_raw_mode(info.st_mode as _) != FileType::RegularFile
                || info.st_nlink != 1
            {
                return Err(Failure::Workspace(WorkspaceError::UnsafePath));
            }
            // Reject a known oversized regular file before allocating or reading its contents.
            // Keep the bounded read as well in case the file grows after fstat.
            if info.st_size > 0 && info.st_size as u64 > limit as u64 {
                return Err(Failure::Workspace(WorkspaceError::FileTooLarge));
            }
            // `stream.read(limit + 1)`: read until limit + 1 bytes or end of file.
            let want = limit.saturating_add(1);
            let mut payload = Vec::with_capacity(want.min(1 << 20));
            let mut chunk = vec![0u8; 64 * 1024];
            while payload.len() < want {
                let take = (want - payload.len()).min(chunk.len());
                match rustix::io::read(&fd, &mut chunk[..take]) {
                    Ok(0) => break,
                    Ok(count) => payload.extend_from_slice(&chunk[..count]),
                    Err(Errno::INTR) => continue,
                    Err(error) => return Err(Failure::Os(error)),
                }
            }
            if payload.len() > limit {
                return Err(Failure::Workspace(WorkspaceError::FileTooLarge));
            }
            Ok((payload, info.st_mode & 0o100 != 0))
        })
    }

    /// A copy-on-write clone ([`crate::snapshot`]) of the regular one-link file `relative` as the new
    /// host path `dest` (its folders created 0700; the clone is 0600), both reached through
    /// no-follow descriptors like every other call here. With `private` the clone is 0600 (a host
    /// copy), else it keeps the file's mode (a builder's copy of the project). `Ok(Some(size))`, the
    /// clone's size, when cloned; `Ok(None)` when this volume cannot clone, with nothing created: the
    /// caller copies the bytes instead. `dest` must not exist.
    pub fn clone_file(&self, relative: &str, internal: bool, dest: &str, private: bool) -> Result<Option<u64>, FsError> {
        let source = self.parent(relative, false, internal, |parent, name| {
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            let fd = match rustix::fs::openat(parent, name, flags, Mode::empty()) {
                Ok(fd) => fd,
                Err(Errno::NOENT) => return Err(Failure::Workspace(WorkspaceError::FileNotFound)),
                Err(error) => return Err(Failure::Os(error)),
            };
            let info = rustix::fs::fstat(&fd)?;
            if FileType::from_raw_mode(info.st_mode as _) != FileType::RegularFile || info.st_nlink != 1 {
                return Err(Failure::Workspace(WorkspaceError::UnsafePath));
            }
            Ok(fd)
        })?;
        self.parent(dest, true, true, |parent, name| {
            match crate::ffi::fclonefileat(source.as_fd(), parent, name) {
                Ok(()) => {}
                Err(error) if matches!(error.raw_os_error(), Some(libc::ENOTSUP) | Some(libc::EXDEV) | Some(libc::EOPNOTSUPP)) => return Ok(None),
                Err(error) => return Err(Failure::Os(Errno::from_io_error(&error).unwrap_or(Errno::IO))),
            }
            if private {
                rustix::fs::chmodat(parent, name, Mode::from_bits_truncate(0o600), AtFlags::SYMLINK_NOFOLLOW)?;
            }
            let info = rustix::fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
            Ok(Some(info.st_size as u64))
        })
    }

    /// The project as it is now, cloned into the new host folder `dest` (created 0700): one
    /// `clonefileat` per entry at the top of the root that `skip` does not refuse, each a whole
    /// folder with everything below it (a link as a link), both sides reached by descriptor. On
    /// APFS this is instant and uses no disk until either side changes. `Ok(Some(entries))` when
    /// cloned; `Ok(None)` when this volume cannot clone, with `dest` removed again.
    pub fn clone_tree(&self, dest: &str, skip: impl Fn(&str) -> bool) -> Result<Option<usize>, FsError> {
        let root = rustix::fs::open(&self.path, DIRECTORY_FLAGS, Mode::empty()).map_err(FsError::Os)?;
        self.mkdir(dest)?;
        let target = self.parent(dest, false, true, |parent, name| Ok(rustix::fs::openat(parent, name, DIRECTORY_FLAGS, Mode::empty())?))?;
        let mut names = Vec::new();
        for entry in rustix::fs::Dir::read_from(&root).map_err(FsError::Os)? {
            let entry = entry.map_err(FsError::Os)?;
            let Ok(name) = std::str::from_utf8(entry.file_name().to_bytes()) else { continue };
            if name != "." && name != ".." && !skip(name) {
                names.push(name.to_owned());
            }
        }
        names.sort();
        for name in &names {
            match crate::ffi::clonefileat(root.as_fd(), name, target.as_fd()) {
                Ok(()) => {}
                Err(error) if matches!(error.raw_os_error(), Some(libc::ENOTSUP) | Some(libc::EXDEV) | Some(libc::EOPNOTSUPP)) => {
                    drop(target);
                    let _ = std::fs::remove_dir_all(self.path.join(dest));
                    return Ok(None);
                }
                // Gone since it was listed: not part of the snapshot.
                Err(error) if error.raw_os_error() == Some(libc::ENOENT) => {}
                Err(error) => return Err(FsError::Os(Errno::from_io_error(&error).unwrap_or(Errno::IO))),
            }
        }
        Ok(Some(names.len()))
    }

    /// `_bytes` with its default limit, `MAX_FILE_BYTES`.
    pub fn read(&self, relative: &str, internal: bool) -> Result<Vec<u8>, FsError> {
        self.bytes(relative, internal, MAX_FILE_BYTES)
    }

    /// `_atomic(relative, payload, internal, mode)`: replace (or create) a regular one-link file
    /// atomically. Missing directories are created (0700); an existing non-regular or multiply
    /// linked target is refused before anything is written.
    pub fn atomic(
        &self,
        relative: &str,
        payload: &[u8],
        internal: bool,
        mode: u32,
    ) -> Result<(), FsError> {
        self.parent(relative, true, internal, |parent, name| {
            atomic_in(parent, name, payload, mode)
        })
    }
}

/// The body of `_atomic` once the parent descriptor is open (also the chat editor's save).
pub fn atomic_in(
    parent: BorrowedFd<'_>,
    name: &str,
    payload: &[u8],
    mode: u32,
) -> Result<(), Failure> {
    match rustix::fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(previous) => {
            if FileType::from_raw_mode(previous.st_mode as _) != FileType::RegularFile
                || previous.st_nlink != 1
            {
                return Err(Failure::Workspace(WorkspaceError::UnsafePath));
            }
        }
        Err(Errno::NOENT) => {}
        Err(error) => return Err(Failure::Os(error)),
    }
    let temporary = format!(".earendel-write-{}", uuid4_hex()?);
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let fd = rustix::fs::openat(
        parent,
        temporary.as_str(),
        flags,
        Mode::from_bits_truncate(mode as _),
    )?;
    let written = (|| -> Result<(), Failure> {
        let mut rest = payload;
        while !rest.is_empty() {
            match rustix::io::write(&fd, rest) {
                Ok(0) => return Err(Failure::Os(Errno::IO)),
                Ok(count) => rest = &rest[count..],
                Err(Errno::INTR) => continue,
                Err(error) => return Err(Failure::Os(error)),
            }
        }
        rustix::fs::fsync(&fd)?;
        drop(fd);
        rustix::fs::renameat(parent, temporary.as_str(), parent, name)?;
        Ok(())
    })();
    // `finally: os.unlink(temporary, dir_fd=parent)`, FileNotFoundError ignored; any other error
    // replaces the original one, as an exception raised in a Python `finally` does.
    match rustix::fs::unlinkat(parent, temporary.as_str(), AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT) => written,
        Err(error) => Err(Failure::Os(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn temp(tag: &str) -> PathBuf {
        let base =
            std::env::temp_dir().join(format!("earendel-sandbox-{tag}-{}", uuid4_hex().unwrap()));
        std::fs::create_dir_all(&base).unwrap();
        base.canonicalize().unwrap()
    }

    /// A parent directory renamed away and replaced by a symlink to the outside after the walk:
    /// the write lands in the directory that was walked, never through the new link
    /// (cf. tests/test_developer_projects.py::test_directory_swapped_for_symlink_before_open_fails_closed,
    /// test_source_ancestor_renamed_and_replaced_with_symlink_is_rejected).
    #[test]
    fn replaced_parent_keeps_writes_in_the_walked_directory() {
        let base = temp("swap");
        let root = Root::create(&base.join("project")).unwrap();
        let outside = base.join("outside");
        std::fs::create_dir(&outside).unwrap();
        root.atomic("sub/keep.txt", b"first", false, 0o600).unwrap();
        let result = root.parent("sub/file.txt", true, false, |parent, name| {
            std::fs::rename(root.path().join("sub"), base.join("moved")).unwrap();
            symlink(&outside, root.path().join("sub")).unwrap();
            atomic_in(parent, name, b"payload", 0o600)
        });
        assert_eq!(result, Ok(()));
        assert!(
            std::fs::read_dir(&outside).unwrap().next().is_none(),
            "nothing written outside"
        );
        assert_eq!(
            std::fs::read(base.join("moved/file.txt")).unwrap(),
            b"payload"
        );
        // The link now at sub/ is refused by the next walk.
        assert_eq!(
            root.atomic("sub/file.txt", b"x", false, 0o600),
            Err(FsError::Workspace(WorkspaceError::UnsafePath))
        );
        assert_eq!(
            root.read("sub/keep.txt", false),
            Err(FsError::Workspace(WorkspaceError::UnsafePath))
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// A file replaced by a symlink after its parent was opened: the leaf open refuses the link.
    /// (cf. tests/test_developer_projects.py::test_file_renamed_during_fd_read_rejected_without_following_replacement)
    #[test]
    fn leaf_swapped_for_symlink_after_walk_is_refused() {
        let base = temp("leaf");
        let root = Root::create(&base.join("project")).unwrap();
        std::fs::write(base.join("secret"), b"outside").unwrap();
        root.atomic("a.txt", b"inside", false, 0o600).unwrap();
        let result = root.parent("a.txt", false, false, |parent, name| {
            std::fs::rename(root.path().join("a.txt"), base.join("saved")).unwrap();
            symlink(base.join("secret"), root.path().join("a.txt")).unwrap();
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            rustix::fs::openat(parent, name, flags, Mode::empty())?;
            Ok(())
        });
        assert_eq!(result, Err(FsError::Workspace(WorkspaceError::UnsafePath)));
        // atomic_in refuses to replace the link too.
        let replaced = root.parent("a.txt", false, false, |parent, name| {
            atomic_in(parent, name, b"x", 0o600)
        });
        assert_eq!(
            replaced,
            Err(FsError::Workspace(WorkspaceError::UnsafePath))
        );
        assert_eq!(std::fs::read(base.join("secret")).unwrap(), b"outside");
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Write failure (directory not writable): unsafe_path, and no temporary is left behind.
    #[test]
    fn failed_write_leaves_no_temporary() {
        let base = temp("ro");
        let root = Root::create(&base.join("project")).unwrap();
        root.mkdir("ro").unwrap();
        std::fs::set_permissions(
            root.path().join("ro"),
            std::fs::Permissions::from_mode(0o500),
        )
        .unwrap();
        assert_eq!(
            root.atomic("ro/x.txt", b"x", false, 0o600),
            Err(FsError::Workspace(WorkspaceError::UnsafePath))
        );
        std::fs::set_permissions(
            root.path().join("ro"),
            std::fs::Permissions::from_mode(0o700),
        )
        .unwrap();
        assert!(std::fs::read_dir(root.path().join("ro"))
            .unwrap()
            .next()
            .is_none());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn uuid4_shape() {
        let hex = uuid4_hex().unwrap();
        assert_eq!(hex.len(), 32);
        assert_eq!(&hex[12..13], "4");
        assert!(hex
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }
}
