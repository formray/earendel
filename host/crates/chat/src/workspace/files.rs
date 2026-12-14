//! The project folder of a conversation as the workspace panels see it (contract §4.4): a tree, a
//! file as the editor shows it, its raw bytes, and a save that never overwrites a change made on
//! disk. The rules are those of the Swift panel (packaging/ProjectPanel.swift, CodeEditor.swift):
//! the host decides kind, line ends, «Open» and writability; the client shows them.
//!
//! Nothing leaves the folder. A path is relative, `/`-separated, without `.`, `..` or empty pieces;
//! every folder on the way is opened from the project folder's descriptor with `O_NOFOLLOW |
//! O_DIRECTORY`, so a link (or a folder swapped for one after a check) is never followed, and a
//! file is opened no-follow with one hard link. Writes reuse the sandbox's atomic replace
//! ([`earendel_sandbox::fsops::atomic_in`]: temporary, fsync, rename in the parent's descriptor).
//! The sandbox's own walk is not used for the rest: it refuses names a person's file may have
//! (`:`, long names) and reports every failure on the way as one error, where the panel must tell
//! «missing» from «a link».

use crate::model::{LineEnds, ProjectEntry, ProjectEntryKind, ProjectFile, ProjectFileKind};
use crate::terminal::Refusal;
use rustix::fs::{AtFlags, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;
use std::collections::VecDeque;
use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::path::Path;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// The editor opens text up to this size (CodeEditor.swift `EditorText.limit`).
pub const TEXT_LIMIT: usize = 10 * 1024 * 1024;
/// Entries listed per folder, and the matches of a filter (ProjectNode.limit).
pub const LIST_LIMIT: usize = 2_000;
/// Entries a filter looks at before it stops.
pub const SEARCH_SEEN: usize = 10_000;
/// The most bytes one raw-content answer carries; a larger file is read in ranges.
pub const CHUNK: u64 = 8 * 1024 * 1024;

/// Names Earendel and git keep for themselves, and Finder's litter: never listed nor reached.
const HIDDEN: [&str; 4] = [".earendel", ".earendel-tmp", ".git", ".DS_Store"];

const DIR_FLAGS: OFlags = OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);
const FILE_FLAGS: OFlags = OFlags::RDONLY.union(OFlags::NOFOLLOW).union(OFlags::NONBLOCK).union(OFlags::CLOEXEC);

fn refuse(status: u16, code: &'static str, message: impl Into<String>) -> Refusal {
    (status, code, message.into())
}

/// The pieces of a relative path, or why it is refused.
fn pieces(path: &str) -> Result<Vec<&str>, Refusal> {
    let invalid = || refuse(400, "invalid_path", "a path is relative to the project folder, without . or ..");
    if path.is_empty() || path.starts_with('/') || path.contains('\0') {
        return Err(invalid());
    }
    let pieces: Vec<&str> = path.split('/').collect();
    if pieces.iter().any(|p| matches!(*p, "" | "." | "..")) {
        return Err(invalid());
    }
    if pieces.iter().any(|p| HIDDEN.contains(p)) {
        return Err(refuse(403, "restricted", "Earendel's and git's own folders are not part of the project's files"));
    }
    Ok(pieces)
}

fn os(e: Errno) -> Refusal {
    refuse(500, "io", format!("the file system refused: {e}"))
}

fn kind_of(st: &Stat) -> FileType {
    FileType::from_raw_mode(st.st_mode as _)
}

fn millis(st: &Stat) -> i64 {
    st.st_mtime * 1000 + st.st_mtime_nsec / 1_000_000
}

/// A file's version on disk: inode, size and modification time (CodeEditor.swift `DiskStamp`).
fn stamp(st: &Stat) -> String {
    format!("{:x}-{:x}-{:x}.{:x}", st.st_ino, st.st_size, st.st_mtime, st.st_mtime_nsec)
}

/// The project folder, opened once per request.
pub struct Folder {
    root: OwnedFd,
}

impl Folder {
    pub fn open(dir: &Path) -> Result<Folder, Refusal> {
        match rustix::fs::open(dir, DIR_FLAGS, Mode::empty()) {
            Ok(root) => Ok(Folder { root }),
            Err(Errno::NOENT) => Err(refuse(404, "not_found", "the project folder is not on disk")),
            Err(Errno::LOOP | Errno::NOTDIR) => Err(refuse(403, "outside_project", "the project folder is a link")),
            Err(e) => Err(os(e)),
        }
    }

    /// The folder at `dirs` (empty: the project folder), each piece no-follow.
    fn dir(&self, dirs: &[&str]) -> Result<OwnedFd, Refusal> {
        let mut current = rustix::fs::openat(&self.root, ".", DIR_FLAGS, Mode::empty()).map_err(os)?;
        for name in dirs {
            let st = match rustix::fs::statat(&current, *name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(st) => st,
                Err(Errno::NOENT) => return Err(refuse(404, "not_found", "no such folder in the project")),
                Err(e) => return Err(os(e)),
            };
            match kind_of(&st) {
                FileType::Directory => {}
                FileType::Symlink => return Err(refuse(403, "outside_project", "a link is never followed")),
                _ => return Err(refuse(400, "not_a_folder", "this path is not a folder")),
            }
            current = match rustix::fs::openat(&current, *name, DIR_FLAGS, Mode::empty()) {
                Ok(fd) => fd,
                // Swapped for a link since the check.
                Err(Errno::LOOP | Errno::NOTDIR) => return Err(refuse(403, "outside_project", "a link is never followed")),
                Err(e) => return Err(os(e)),
            };
        }
        Ok(current)
    }

    /// The parent folder of `path` and its last piece.
    fn parent<'p>(&self, path: &'p str) -> Result<(OwnedFd, &'p str), Refusal> {
        let all = pieces(path)?;
        let (name, dirs) = all.split_last().expect("pieces are never empty");
        Ok((self.dir(dirs)?, name))
    }

    /// One folder's entries: folders first, then files, each in natural order; at most [`LIST_LIMIT`].
    pub fn list(&self, path: &str) -> Result<(Vec<ProjectEntry>, bool), Refusal> {
        let dirs = if path.is_empty() { vec![] } else { pieces(path)? };
        let fd = self.dir(&dirs)?;
        let prefix = if path.is_empty() { String::new() } else { format!("{path}/") };
        entries(fd.as_fd(), &prefix)
    }

    /// The paths that hold `query` (any case, accents ignored), breadth first as the tree shows
    /// them, never through a link: at most [`LIST_LIMIT`] matches of [`SEARCH_SEEN`] entries.
    pub fn search(&self, query: &str) -> Result<(Vec<ProjectEntry>, bool), Refusal> {
        let want = fold(query.trim());
        let (first, mut truncated) = self.list("")?;
        let mut queue: VecDeque<ProjectEntry> = first.into();
        let (mut found, mut seen) = (Vec::new(), 0);
        while let Some(entry) = queue.pop_front() {
            if seen >= SEARCH_SEEN || found.len() >= LIST_LIMIT {
                truncated = true;
                break;
            }
            seen += 1;
            if entry.kind == ProjectEntryKind::Folder {
                // A folder that went away or became a link meanwhile is skipped.
                if let Ok((children, cut)) = self.list(&entry.path) {
                    truncated |= cut;
                    queue.extend(children);
                }
            }
            if fold(&entry.path).contains(&want) {
                found.push(entry);
            }
        }
        Ok((found, truncated))
    }

    /// A regular file of the project, opened no-follow, with its status.
    fn file(&self, path: &str) -> Result<(File, Stat), Refusal> {
        let (parent, name) = self.parent(path)?;
        let st = match rustix::fs::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(st) => st,
            Err(Errno::NOENT) => return Err(refuse(404, "not_found", "no such file in the project")),
            Err(e) => return Err(os(e)),
        };
        regular(&st)?;
        let fd = match rustix::fs::openat(&parent, name, FILE_FLAGS, Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::LOOP) => return Err(refuse(403, "outside_project", "a link is never followed")),
            Err(Errno::NOENT) => return Err(refuse(404, "not_found", "no such file in the project")),
            Err(e) => return Err(os(e)),
        };
        let st = rustix::fs::fstat(&fd).map_err(os)?;
        regular(&st)?;
        Ok((File::from(fd), st))
    }

    /// The file as the editor shows it. `busy`: a job of the conversation runs.
    pub fn read(&self, path: &str, busy: bool) -> Result<ProjectFile, Refusal> {
        let (file, st) = self.file(path)?;
        let (mut kind, media_type) = media(path);
        let (mut text, mut ends) = (None, None);
        if kind != ProjectFileKind::Media {
            match decode(&read_up_to(&file, TEXT_LIMIT)?) {
                Decoded::TooLarge => kind = ProjectFileKind::TooLarge,
                Decoded::Binary => kind = ProjectFileKind::Binary,
                Decoded::Text(t, e) => {
                    kind = ProjectFileKind::Text;
                    (text, ends) = (Some(t), Some(e));
                }
            }
        }
        let media_type = match (kind, media_type) {
            (ProjectFileKind::Text, None) => "text/plain; charset=utf-8".to_string(),
            (ProjectFileKind::Text, Some(t)) if t.starts_with("text/") || t.ends_with("json") || t.ends_with("xml") => format!("{t}; charset=utf-8"),
            (_, Some(t)) => t.to_string(),
            (_, None) => "application/octet-stream".to_string(),
        };
        Ok(ProjectFile {
            path: path.to_string(),
            writable: kind == ProjectFileKind::Text && ends != Some(LineEnds::Mixed) && !busy,
            kind,
            text,
            line_ends: ends,
            media_type,
            size: st.st_size,
            modified: millis(&st),
            stamp: stamp(&st),
        })
    }

    /// Raw bytes for the media views: `range` is one `bytes=` span (open or suffix allowed); at
    /// most [`CHUNK`] bytes are read, and a larger file must be asked for in ranges.
    pub fn content(&self, path: &str, range: Option<&str>) -> Result<Served, Refusal> {
        let (file, st) = self.file(path)?;
        let total = st.st_size as u64;
        let (_, media_type) = media(path);
        let media_type = media_type.map(str::to_string).unwrap_or_else(|| "application/octet-stream".into());
        let span = match range.map(str::trim).filter(|r| r.starts_with("bytes=")) {
            None => None,
            Some(r) => match span(&r["bytes=".len()..], total) {
                Some(s) => Some(s),
                None => return Ok(Served::Unsatisfiable { total }),
            },
        };
        if span.is_none() && total > CHUNK {
            return Err(refuse(413, "too_large", "a file this large is read with Range"));
        }
        let (start, end) = span.unwrap_or((0, total.saturating_sub(1)));
        let len = if total == 0 { 0 } else { end - start + 1 };
        let mut bytes = vec![0u8; len as usize];
        file.read_exact_at(&mut bytes, start).map_err(|e| refuse(500, "io", e.to_string()))?;
        Ok(Served::Bytes(Content { bytes, span, total, media_type, stamp: stamp(&st) }))
    }

    /// Writes `text` (line ends as LF) to `path`. `if_match`: the stamp it was read at; `create`
    /// (`If-None-Match: *`): the file must not exist and is made with `new_ends`. Keeps the
    /// file's permissions and its line ends; never creates a folder. Ok((stamp, size, created)).
    pub fn save(&self, path: &str, text: &str, if_match: Option<&str>, create: bool, new_ends: LineEnds) -> Result<(String, i64, bool), Refusal> {
        let (parent, name) = self.parent(path)?;
        let existing = match rustix::fs::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(st) => Some(st),
            Err(Errno::NOENT) => None,
            Err(e) => return Err(os(e)),
        };
        if let Some(st) = &existing {
            regular(st)?;
        }
        let (ends, mode) = match (existing, if_match) {
            (Some(_), None) => return Err(refuse(409, "exists", "the file exists: save it with the stamp it was read at")),
            (None, _) if create => (new_ends, 0o644),
            (None, _) => return Err(refuse(409, "changed_on_disk", "the file was removed since it was read")),
            (Some(st), Some(wanted)) => {
                if wanted != stamp(&st) {
                    return Err(refuse(409, "changed_on_disk", "the file changed on disk since it was read"));
                }
                let (file, _) = self.file(path)?;
                let ends = match decode(&read_up_to(&file, TEXT_LIMIT)?) {
                    Decoded::Text(_, LineEnds::Mixed) => return Err(refuse(409, "mixed_line_ends", "a file with mixed line ends is read-only")),
                    Decoded::Text(_, ends) => ends,
                    Decoded::TooLarge => return Err(refuse(413, "too_large", "the file is too large for the editor")),
                    Decoded::Binary => return Err(refuse(409, "not_text", "only text files are saved from the editor")),
                };
                (ends, st.st_mode as u32 & 0o7777)
            }
        };
        if ends == LineEnds::Mixed {
            return Err(refuse(400, "invalid", "line_ends is lf or crlf"));
        }
        let payload = encode(text, ends);
        if payload.len() > TEXT_LIMIT {
            return Err(refuse(413, "too_large", "the text is too large for the editor"));
        }
        earendel_sandbox::fsops::atomic_in(parent.as_fd(), name, &payload, mode).map_err(|e| refuse(500, "io", format!("not saved: {e:?}")))?;
        // The temporary was made under the umask: the file keeps its own permissions exactly.
        rustix::fs::chmodat(&parent, name, Mode::from_bits_truncate(mode as _), AtFlags::SYMLINK_NOFOLLOW).map_err(os)?;
        let st = rustix::fs::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW).map_err(os)?;
        Ok((stamp(&st), st.st_size, existing.is_none()))
    }
}

/// What a raw-content request gets.
pub enum Served {
    Bytes(Content),
    /// The range lies outside the file (`416`, with the file's length).
    Unsatisfiable { total: u64 },
}

/// Raw bytes of a file and where they sit in it.
pub struct Content {
    pub bytes: Vec<u8>,
    /// The inclusive span sent, None for the whole file.
    pub span: Option<(u64, u64)>,
    pub total: u64,
    pub media_type: String,
    pub stamp: String,
}

fn regular(st: &Stat) -> Result<(), Refusal> {
    match kind_of(st) {
        FileType::RegularFile if st.st_nlink == 1 => Ok(()),
        // A second hard link may be a file outside the project.
        FileType::RegularFile => Err(refuse(403, "outside_project", "a file with several hard links is not opened")),
        FileType::Symlink => Err(refuse(403, "outside_project", "a link is never followed")),
        FileType::Directory => Err(refuse(400, "not_a_file", "this path is a folder")),
        _ => Err(refuse(400, "not_a_file", "this path is not a regular file")),
    }
}

/// A `bytes=` span over `total` bytes (`a-b`, `a-`, `-n`), capped at [`CHUNK`]; None when it lies
/// outside the file or names several spans.
fn span(spec: &str, total: u64) -> Option<(u64, u64)> {
    if spec.contains(',') || total == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (start, end) = match (a.trim(), b.trim()) {
        ("", n) => {
            let n: u64 = n.parse().ok().filter(|n| *n > 0)?;
            (total.saturating_sub(n), total - 1)
        }
        (a, "") => (a.parse().ok()?, total - 1),
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(total - 1)),
    };
    (start <= end && start < total).then(|| (start, end.min(start + CHUNK - 1)))
}

fn read_up_to(file: &File, limit: usize) -> Result<Vec<u8>, Refusal> {
    use std::io::Read;
    let mut out = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut out).map_err(|e| refuse(500, "io", e.to_string()))?;
    Ok(out)
}

enum Decoded {
    Text(String, LineEnds),
    Binary,
    TooLarge,
}

/// Text when it is UTF-8 without NUL bytes (a BOM kept, so a save writes it back), with its line
/// ends counted on bytes (`EditorText.decode`).
fn decode(data: &[u8]) -> Decoded {
    if data.len() > TEXT_LIMIT {
        return Decoded::TooLarge;
    }
    if data.contains(&0) {
        return Decoded::Binary;
    }
    let Ok(text) = std::str::from_utf8(data) else { return Decoded::Binary };
    let (mut cr, mut lf, mut pairs, mut previous) = (0, 0, 0, 0u8);
    for &b in data {
        cr += usize::from(b == b'\r');
        if b == b'\n' {
            lf += 1;
            pairs += usize::from(previous == b'\r');
        }
        previous = b;
    }
    if cr == 0 {
        Decoded::Text(text.to_string(), LineEnds::Lf)
    } else if pairs == cr && pairs == lf {
        Decoded::Text(text.replace("\r\n", "\n"), LineEnds::Crlf)
    } else {
        Decoded::Text(text.to_string(), LineEnds::Mixed)
    }
}

/// The bytes a save writes: the editor's text with the file's own line ends.
fn encode(text: &str, ends: LineEnds) -> Vec<u8> {
    let plain = text.replace("\r\n", "\n");
    match ends {
        LineEnds::Crlf => plain.replace('\n', "\r\n").into_bytes(),
        _ => plain.into_bytes(),
    }
}

fn extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// Shown from raw bytes (images but SVG, PDF, audio, video) and, when known, the media type.
fn media(path: &str) -> (ProjectFileKind, Option<&'static str>) {
    let media = |t| (ProjectFileKind::Media, Some(t));
    let text = |t| (ProjectFileKind::Text, Some(t));
    match extension(path).as_str() {
        "png" => media("image/png"),
        "jpg" | "jpeg" => media("image/jpeg"),
        "gif" => media("image/gif"),
        "webp" => media("image/webp"),
        "bmp" => media("image/bmp"),
        "tif" | "tiff" => media("image/tiff"),
        "heic" => media("image/heic"),
        "heif" => media("image/heif"),
        "avif" => media("image/avif"),
        "ico" => media("image/x-icon"),
        "pdf" => media("application/pdf"),
        "mp3" => media("audio/mpeg"),
        "wav" => media("audio/wav"),
        "m4a" => media("audio/mp4"),
        "aac" => media("audio/aac"),
        "flac" => media("audio/flac"),
        "ogg" | "oga" => media("audio/ogg"),
        "opus" => media("audio/opus"),
        "aif" | "aiff" => media("audio/aiff"),
        "caf" => media("audio/x-caf"),
        "mp4" | "m4v" => media("video/mp4"),
        "mov" => media("video/quicktime"),
        "webm" => media("video/webm"),
        "mkv" => media("video/x-matroska"),
        "avi" => media("video/x-msvideo"),
        // Text kinds still depend on the bytes; these only name the type.
        "md" | "markdown" => text("text/markdown"),
        "txt" | "log" => text("text/plain"),
        "csv" => text("text/csv"),
        "tsv" => text("text/tab-separated-values"),
        "json" => text("application/json"),
        "html" | "htm" => text("text/html"),
        "css" => text("text/css"),
        "js" | "mjs" | "cjs" => text("text/javascript"),
        "svg" => text("image/svg+xml"),
        "xml" => text("application/xml"),
        _ => (ProjectFileKind::Binary, None),
    }
}

/// Opening would run it: an executable bit, or a script or app by its name (ProjectNode.runnable).
fn runnable(ext: &str, mode: u32) -> bool {
    const RISKY: [&str; 19] = ["app", "command", "tool", "sh", "zsh", "bash", "pkg", "mpkg", "workflow", "scpt", "applescript", "terminal", "webloc", "inetloc", "jar", "py", "rb", "pl", "js"];
    mode & 0o111 != 0 || RISKY.contains(&ext)
}

/// «Open» hands a document to its app: types that are read, never run (ProjectNode.openable):
/// text and source, images but SVG, PDF, JSON, CSV, RTF, audio and video; never HTML, XML or links.
fn openable(path: &str, mode: u32) -> bool {
    const READ: [&str; 34] = [
        "txt", "md", "markdown", "log", "csv", "tsv", "json", "rtf", "rs", "swift", "c", "h", "cc", "cpp", "hpp", "m", "mm",
        "java", "kt", "go", "ts", "tsx", "jsx", "css", "scss", "toml", "yaml", "yml", "ini", "cfg", "conf", "sql", "tex", "r",
    ];
    let ext = extension(path);
    !runnable(&ext, mode) && (media(path).0 == ProjectFileKind::Media || READ.contains(&ext.as_str()))
}

fn entries(dir: BorrowedFd<'_>, prefix: &str) -> Result<(Vec<ProjectEntry>, bool), Refusal> {
    let mut out = Vec::new();
    let mut truncated = false;
    for item in rustix::fs::Dir::read_from(dir).map_err(os)? {
        let item = item.map_err(os)?;
        // APFS names are UTF-8; anything else could not be named back in a path.
        let Ok(name) = item.file_name().to_str() else { continue };
        if matches!(name, "." | "..") || HIDDEN.contains(&name) {
            continue;
        }
        if out.len() >= LIST_LIMIT {
            truncated = true;
            break;
        }
        // Gone since it was listed: skipped.
        let Ok(st) = rustix::fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) else { continue };
        let path = format!("{prefix}{name}");
        let kind = match kind_of(&st) {
            FileType::Directory => ProjectEntryKind::Folder,
            FileType::Symlink => ProjectEntryKind::Link,
            _ => ProjectEntryKind::File,
        };
        let file = kind == ProjectEntryKind::File;
        out.push(ProjectEntry {
            name: name.to_string(),
            openable: file && kind_of(&st) == FileType::RegularFile && openable(&path, st.st_mode as u32),
            size: file.then_some(st.st_size),
            modified: Some(millis(&st)),
            path,
            kind,
        });
    }
    out.sort_by(|a, b| {
        let folder = |e: &ProjectEntry| e.kind != ProjectEntryKind::Folder;
        folder(a).cmp(&folder(b)).then_with(|| natural(&a.name, &b.name))
    });
    Ok((out, truncated))
}

/// Lower case without accents: what a filter compares.
fn fold(text: &str) -> String {
    text.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect()
}

/// Finder's order: case ignored, runs of digits compared as numbers ("file9" before "file10").
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (a_folded, b_folded) = (fold(a), fold(b));
    let (mut x, mut y) = (a_folded.chars().peekable(), b_folded.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut digits = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        digits.push(c);
                        it.next();
                    }
                    digits.trim_start_matches('0').to_string()
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let order = m.len().cmp(&n.len()).then_with(|| m.cmp(&n));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(c), Some(d)) => {
                if c != d {
                    return c.cmp(&d);
                }
                x.next();
                y.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_counts_numbers_and_ignores_case() {
        let mut names = vec!["file10.txt", "File9.txt", "readme.md", "a", "B", "file9.txt"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["a", "B", "File9.txt", "file9.txt", "file10.txt", "readme.md"]);
    }

    #[test]
    fn spans_follow_the_range_header() {
        assert_eq!(span("0-3", 10), Some((0, 3)));
        assert_eq!(span("5-", 10), Some((5, 9)));
        assert_eq!(span("-3", 10), Some((7, 9)));
        assert_eq!(span("8-100", 10), Some((8, 9)));
        assert_eq!(span("10-", 10), None);
        assert_eq!(span("4-2", 10), None);
        assert_eq!(span("0-1,3-4", 10), None);
        assert_eq!(span("0-", CHUNK * 3), Some((0, CHUNK - 1)));
    }

    #[test]
    fn line_ends_are_counted_on_bytes_and_written_back() {
        assert!(matches!(decode(b"a\nb\n"), Decoded::Text(t, LineEnds::Lf) if t == "a\nb\n"));
        assert!(matches!(decode(b"a\r\nb\r\n"), Decoded::Text(t, LineEnds::Crlf) if t == "a\nb\n"));
        assert!(matches!(decode(b"a\r\nb\n"), Decoded::Text(_, LineEnds::Mixed)));
        assert!(matches!(decode(b"a\rb"), Decoded::Text(_, LineEnds::Mixed)));
        assert!(matches!(decode(b"\xff\xfe"), Decoded::Binary));
        assert!(matches!(decode(b"a\0b"), Decoded::Binary));
        assert_eq!(encode("a\nb\n", LineEnds::Crlf), b"a\r\nb\r\n");
        assert_eq!(encode("a\r\nb\n", LineEnds::Lf), b"a\nb\n");
        let bom = "\u{feff}x\n";
        assert!(matches!(decode(bom.as_bytes()), Decoded::Text(t, _) if t == bom));
    }

    #[test]
    fn filters_ignore_case_and_accents() {
        assert_eq!(fold("Città/ÉTÉ.md"), "citta/ete.md");
    }
}
