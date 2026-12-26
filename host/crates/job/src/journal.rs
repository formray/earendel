//! The per-job action journal and
//! "review and undo the last job" built on it.
//!
//! One append-only JSONL file per job, `<project>/.earendel/journal/<job_id>.jsonl`, in the
//! host-owned folder the sandbox cannot write. Each line is
//! `{"v":1,"seq":n,"t":"…","kind":"…",…,"crc":"…"}`: `seq` is gap-free and `crc` is the first 16
//! hex digits of the SHA-256 of the line without its `crc`. A torn last line (a crash mid-write)
//! is ignored by the reader, never repaired in place.
//!
//! The intent of every side-effecting tool is written and fsynced before the tool runs, its result
//! right after; reads (`effect: none`) are appended without fsync. The tool loop's tool names,
//! schemas, result dicts and Ollama bodies are unchanged: the journal only watches them.
//!
//! At job start every source file is copied once into a content-addressed store
//! (`.earendel/journal/blobs/<sha256>`, shared by all jobs of the project), so the project as it
//! was before any job can be shown and restored. Journal failures stop the log, not the job, except when
//! a durable builder checkpoint would otherwise permit a repeated effect.

use earendel_sandbox::check_profile::CheckProfile;
use crate::pyshared::Fut;
use crate::jobs_host::{JobError, Workspace, JR};
use crate::jobs_py as py;
use earendel_sandbox::fsops::{FsError, Root};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
mod recovery;
pub use recovery::{interrupted_delivery, interrupted_snapshot};
pub(crate) use recovery::{check_builder_claim, project_digest, resume_still_current};

/// The journal folder, relative to the project root.
pub const DIR: &str = ".earendel/journal";
pub(crate) const BLOBS: &str = ".earendel/journal/blobs";
/// Each job's starting snapshot: `<SNAPSHOTS>/<job_id>`, a clone of the project (APFS), kept until
/// the job ends and the earlier version of every file it changed has its blob. Outside
/// [`DIR`], whose size decides how many journals are kept.
pub const SNAPSHOTS: &str = ".earendel/snapshots";
/// A blob being cloned keeps this prefix until its content is checked (pruned when left behind).
pub(crate) const PENDING: &str = ".pending-";
const VERSION: i64 = 1;
/// A stream keeps its first 64 KB and its last 192 KB (design §2.6).
const STREAM_HEAD: usize = 64 * 1024;
const STREAM_TAIL: usize = 192 * 1024;
/// A `check` record's evidence and a review diff are bounded.
const EVIDENCE_LIMIT: usize = 4096;
const DIFF_LIMIT: usize = 64 * 1024;
/// Source files are at most 128 KB (`MAX_FILE_BYTES`); a file a command wrote (a picture, a table)
/// is kept for the undo up to this size. A larger one is named in the changes without a copy.
const READ_LIMIT: usize = 32 * 1024 * 1024;
/// History rows of the job that are checks with evidence (`check` records).
const CHECK_PHASES: [&str; 18] = [
    "helper_check",
    "check", "real_input", "acceptance", "acceptance_overridden", "checker", "observe", "input_variants", "review_unavailable",
    "review_overridden", "working_directory",
    // What decided the end of the job (collaudo-app, 2026-11-24: none of it was in the journal).
    "contract", "rework_requested", "rework_declined", "review_skipped", "review_insufficient", "review_progress", "edit_required",
];

/// path → sha256 of a project's source files.
pub type Manifest = BTreeMap<String, String>;

/// Effect class of a tool: `none` (read-only), `files`, `process` or `publish`.
pub fn effect(tool: &str) -> &'static str {
    match tool {
        "find_tools" | "list_files" | "read_file" | "search_files" | "view_image" | "query_table" | "ask_person" | "update_plan" | "read_skill" | "report_environment" => "none",
        "write_file" | "apply_edit" | "notebook_edit" | "delete_file" => "files",
        "finish" => "publish",
        _ => "process",
    }
}

// -- time and ids ----------------------------------------------------------------------------

/// Seconds since the epoch, with milliseconds (the builder rows' start and end).
pub fn now_s() -> f64 {
    now_ms() as f64 / 1000.0
}

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// (year, month, day) of a day count since 1970-01-01 (H. Hinnant's civil_from_days).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn parts_of(ms: u128) -> (i64, i64, i64, i64, i64, i64, i64) {
    let secs = (ms / 1000) as i64;
    let (y, mo, d) = civil(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    (y, mo, d, rem / 3600, rem % 3600 / 60, rem % 60, (ms % 1000) as i64)
}

/// Days since 1970-01-01 of a civil date (H. Hinnant's days_from_civil), the inverse of [`civil`].
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Milliseconds since the epoch of a journal time ([`timestamp`]'s form); None for anything else.
pub fn parse_timestamp(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 24 || [4, 7, 10, 13, 16, 19, 23].iter().zip(b"--T::.Z").any(|(i, c)| b[*i] != *c) {
        return None;
    }
    let n = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, s, f) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?, n(20, 23)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    Some(((days(y, mo, d) * 86_400 + h * 3600 + mi * 60 + s) * 1000) + f)
}

/// `2026-10-29T10:15:00.123Z`
pub(crate) fn timestamp(ms: u128) -> String {
    let (y, mo, d, h, mi, s, f) = parts_of(ms);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{f:03}Z")
}

fn now() -> String {
    timestamp(now_ms())
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    if File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buf)).is_err() {
        buf.iter_mut().enumerate().for_each(|(i, b)| *b = (now_ms() >> (i * 8)) as u8);
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// A new job id, `20261029T101500123Z-1a2b3c4d`: ids sort by start time, also within one
/// millisecond of this process.
pub fn new_job_id() -> String {
    static LAST: Mutex<u128> = Mutex::new(0);
    let ms = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        *last = now_ms().max(*last + 1);
        *last
    };
    let (y, mo, d, h, mi, s, f) = parts_of(ms);
    format!("{y:04}{mo:02}{d:02}T{h:02}{mi:02}{s:02}{f:03}Z-{}", random_hex(4))
}

fn valid_job_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn fs_error(e: FsError) -> io::Error {
    match e {
        FsError::Os(errno) => io::Error::from_raw_os_error(errno.raw_os_error()),
        FsError::Workspace(error) => io::Error::other(error.code()),
        FsError::UnsafeRoot => io::Error::other("unsafe_root"),
    }
}

fn sha(bytes: &[u8]) -> String {
    py::sha256_hex(bytes)
}

// -- the writer ------------------------------------------------------------------------------

struct Writer {
    file: File,
    seq: u64,
    /// The first write error; once set, nothing more is written.
    broken: bool,
    /// (turn, calls in that turn), for call ids `turn.n`.
    calls: (i64, u64),
    /// The tool call running now, for the commands it starts.
    current: Option<String>,
    /// A serial builder working only in a disposable copy, before its first check.
    copy_only: Option<(String, String)>,
    streams: u64,
    // None marks an archive already present on first observation. It is never a job output.
    archives: BTreeMap<String, Option<String>>,
    /// The paths the job's calls changed (their `file` records).
    changed: BTreeSet<String>,
    /// Last confirmed builder version per path, for overlapping before/after scans.
    builder_versions: BTreeMap<String, (u64, Option<String>)>,
    /// ARC.md's version from before the job's first rewrite is recorded (a `memory` record).
    memory_seen: bool,
}

/// One open job journal.
pub struct Journal {
    fs: Root,
    job_id: String,
    path: PathBuf,
    w: Mutex<Writer>,
    /// `end` was written: a journal ends once.
    ended: std::sync::atomic::AtomicBool,
    /// The job's starting snapshot (a host path of the project), while it is kept: the project's
    /// files as they were at the start, from which the blobs of the files the job changes are made.
    snapshot: Mutex<Option<String>>,
    /// Only a helper created by this journal is eligible for automatic cleanup.
    data_helper: std::sync::OnceLock<(String, String, File)>,
    /// The baseline manifest: which digest each file had in the snapshot.
    baseline: Manifest,
}

impl std::fmt::Debug for Journal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Journal").field("path", &self.path).finish()
    }
}

/// A tool call as its intent named it.
#[derive(Debug, Clone)]
pub struct Call {
    pub call_id: String,
    intent_seq: u64,
    /// The host runs this kind in a private workspace with no copy-back.
    private_experiment: bool,
    pub tool: String,
    pub effect: &'static str,
}

/// The line for `fields`: everything but the checksum, then the checksum.
fn line_of(fields: Map<String, Value>) -> String {
    let body = Value::Object(fields).to_string();
    let crc = &sha(body.as_bytes())[..16];
    format!("{},\"crc\":\"{crc}\"}}\n", &body[..body.len() - 1])
}

fn root_zip(name: &str) -> bool {
    name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '(' | ')'))
        && name.to_ascii_lowercase().ends_with(".zip")
}

impl Journal {
    /// An archive named by the finish and created by this job, bound to its last observed bytes.
    pub fn declared_archive(&self, summary: &str) -> Option<(String, String)> {
        let w = self.lock();
        let boundary = |c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-' | '/' | '\\');
        let mut named = w.archives.iter().filter_map(|(name, hash)| {
            let hash = hash.as_ref().filter(|hash| !hash.is_empty())?;
            summary.match_indices(name).any(|(i, _)| {
                summary[..i].chars().next_back().is_none_or(boundary)
                    && summary[i + name.len()..].chars().next().is_none_or(boundary)
            }).then(|| (name.clone(), hash.clone()))
        });
        let first = named.next()?;
        named.next().is_none().then_some(first)
    }

    /// Open a new journal for `job_id` under `root` and write `job_start`, `request` and the
    /// `baseline` (every source file's hash, each file copied to the blob store), fsynced.
    /// `fields` may hold `request` (its text), `model`, `route` and anything else for `job_start`.
    pub fn start(root: &Path, job_id: &str, fields: Value, baseline: &Manifest) -> io::Result<Journal> {
        Journal::start_at(root, job_id, fields, baseline, true)
    }

    /// [`Journal::start`]; `snapshot`: the start may be one clone of the project folder (the open
    /// level). The fenced levels copy each listed file into the blob store, so nothing they do not
    /// list is copied under the host's folder.
    pub fn start_at(root: &Path, job_id: &str, fields: Value, baseline: &Manifest, snapshot: bool) -> io::Result<Journal> {
        if !valid_job_id(job_id) {
            return Err(io::Error::other("invalid_job_id"));
        }
        let fs = Root::create(root).map_err(fs_error)?;
        fs.mkdir(BLOBS).map_err(fs_error)?;
        let path = fs.path().join(DIR).join(format!("{job_id}.jsonl"));
        let file = OpenOptions::new().append(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&path)?;
        let journal = Journal {
            fs,
            job_id: job_id.to_string(),
            path,
            w: Mutex::new(Writer { file, seq: 0, broken: false, calls: (0, 0), current: None, copy_only: None, streams: 0, archives: baseline.keys().filter(|p| root_zip(p)).map(|p| (p.clone(), None)).collect(), changed: BTreeSet::new(), builder_versions: BTreeMap::new(), memory_seen: false }),
            ended: std::sync::atomic::AtomicBool::new(false),
            snapshot: Mutex::new(None),
            baseline: baseline.clone(),
            data_helper: std::sync::OnceLock::new(),
        };
        let mut start = Map::new();
        start.insert("job_id".into(), json!(job_id));
        let request = fields.get("request").and_then(Value::as_str).map(str::to_string);
        if let Some(text) = &request {
            start.insert("request_sha256".into(), json!(sha(text.as_bytes())));
        }
        if let Some(map) = fields.as_object() {
            for (k, v) in map.iter().filter(|(k, _)| k.as_str() != "request") {
                start.insert(k.clone(), v.clone());
            }
        }
        start.insert("host_version".into(), json!(env!("CARGO_PKG_VERSION")));
        journal.append("job_start", start, false);
        if let Some(text) = request {
            journal.append("request", obj(vec![("text", json!(text))]), false);
        }
        // The project as it is now: one clone of the tree where the volume can (APFS, instant, no
        // disk used), whose files become blobs only when the job changes them; elsewhere every file
        // is copied to the blob store now.
        let allowed = snapshot;
        let snapshot = format!("{SNAPSHOTS}/{job_id}");
        let cloned = allowed && journal.fs.clone_tree(&snapshot, earendel_sandbox::files::outside_snapshot).ok().flatten().is_some();
        let mut missing = Vec::new();
        if cloned {
            *journal.snapshot.lock().unwrap_or_else(|e| e.into_inner()) = Some(snapshot.clone());
        }
        // A listed file the snapshot left out (none, as the listings walk today) is copied now.
        let outside = |path: &str| earendel_sandbox::files::outside_snapshot(path.split('/').next().unwrap_or(path));
        for (path, digest) in baseline {
            if !cloned || outside(path) {
                if journal.store_blob(path, digest).is_err() {
                    missing.push(json!(path));
                }
            }
        }
        let mut row = obj(vec![("files", json!(baseline))]);
        if cloned {
            row.insert("snapshot".into(), json!(snapshot));
        }
        if !missing.is_empty() {
            row.insert("unsaved".into(), Value::Array(missing));
        }
        journal.append("baseline", row, true);
        Ok(journal)
    }

    /// The host seeds this before the first tool call. Use exclusive creation,
    /// even if the workspace was empty a moment ago. Journal only the exact
    /// bytes supplied by the bundle, never a later scan of the project.
    pub(crate) fn seed_data_helper(&self, name: &str, text: &str) -> io::Result<()> {
        use rustix::fs::{openat, Mode, OFlags};
        if !matches!(name, "leggi_dati.py" | "leggi_dati.js") || self.baseline.contains_key(name)
            || self.data_helper.get().is_some() || text.len() > earendel_sandbox::MAX_FILE_BYTES {
            return Err(io::Error::other("helper_not_new"));
        }
        let call = self.intent(0, "write_file", &json!({"path":name,"content":text,"source":"host"}));
        let written = (|| -> io::Result<File> {
            let fd = self.fs.parent(name, false, false, |dir, leaf| {
                Ok(openat(dir, leaf, OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::from_bits_truncate(0o600))?)
            }).map_err(fs_error)?;
            let mut file = File::from(fd);
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            Ok(file)
        })();
        let mut after = Manifest::new();
        let written = written.map(|file| {
            let digest = sha(text.as_bytes());
            after.insert(name.to_owned(), digest.clone());
            let _ = self.data_helper.set((name.to_owned(), digest, file));
        });
        self.result(&call, &json!({"ok":written.is_ok()}), Some(&Manifest::new()), Some(&after));
        written
    }

    /// Never unlink a path that may have been replaced between checking and
    /// removal. Move it into private history without clobbering another file,
    /// verify both the pinned inode and the content again, and restore on a race.
    pub(crate) fn remove_data_helper(&self, name: &str) -> bool {
        use rustix::fs::{renameat_with, statat, AtFlags, RenameFlags};
        use std::os::unix::fs::MetadataExt;
        let Some((owned, digest, file)) = self.data_helper.get() else { return false };
        let Ok(meta) = file.metadata() else { return false };
        let original = |path: &str, internal: bool| {
            self.fs.parent(path, false, internal, |dir, leaf| {
                let stat = statat(dir, leaf, AtFlags::SYMLINK_NOFOLLOW)?;
                Ok(stat.st_dev as u64 == meta.dev() && stat.st_ino as u64 == meta.ino() && stat.st_nlink == 1)
            }).unwrap_or(false) && self.fs.bytes(path, internal, earendel_sandbox::MAX_FILE_BYTES).is_ok_and(|data| sha(&data) == *digest)
        };
        if owned != name || !original(name, false) {
            return false;
        }
        // A guarded finish already journals the deletion. At the turn limit
        // there may be no surrounding tool call, so record our own instead.
        let call = self.current_call().is_none().then(|| self.intent(0, "delete_file", &json!({"path":name,"source":"host"})));
        let backup = format!(".earendel/history/{}", random_hex(16));
        let removed = self.fs.parent(name, false, false, |dir, leaf| {
            Ok(self.fs.parent(&backup, true, true, |history, entry| {
                renameat_with(dir, leaf, history, entry, RenameFlags::NOREPLACE)?;
                if !original(&backup, true) {
                    renameat_with(history, entry, dir, leaf, RenameFlags::NOREPLACE)?;
                    return Ok(false);
                }
                Ok(true)
            }).unwrap_or(false))
        }).unwrap_or(false);
        if let Some(call) = call {
            let before = Manifest::from([(name.to_owned(), digest.clone())]);
            let after = Manifest::new();
            self.result(&call, &json!({"ok":removed}), Some(&before), Some(if removed { &after } else { &before }));
        }
        removed
    }

    pub fn job_id(&self) -> &str {
        &self.job_id
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether `end` was written.
    pub fn ended(&self) -> bool {
        self.ended.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The last sequence number written.
    pub fn last_seq(&self) -> u64 {
        self.lock().seq
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Writer> {
        self.w.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Copy the project file `path` into the blob store under its hash, once.
    fn store_blob(&self, path: &str, digest: &str) -> io::Result<()> {
        self.store_blob_from(path, false, digest)
    }

    /// The blob of `path`'s version `digest`, from before this job changed it: already in the store,
    /// or made now from the job's starting snapshot when that is the version the snapshot holds.
    fn ensure_before(&self, path: &str, digest: &str) -> io::Result<()> {
        if self.fs.path().join(format!("{BLOBS}/{digest}")).is_file() {
            return Ok(());
        }
        let snapshot = self.snapshot.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match snapshot {
            Some(snapshot) if self.baseline.get(path).map(String::as_str) == Some(digest) => self.store_blob_from(&format!("{snapshot}/{path}"), true, digest),
            _ => Err(io::Error::other("no_copy")),
        }
    }

    /// [`Journal::store_blob`] of a file named by `source` (`internal`: a host path).
    fn store_blob_from(&self, path: &str, internal: bool, digest: &str) -> io::Result<()> {
        let name = format!("{BLOBS}/{digest}");
        if self.fs.path().join(&name).is_file() {
            return Ok(());
        }
        // A copy-on-write clone where the volume can (APFS): no data is copied and no disk is used
        // until the project's file changes. It takes the blob's name only once its content is the
        // one the listing hashed (a file written meanwhile is not saved under a wrong name).
        let pending = format!("{BLOBS}/{PENDING}{}", random_hex(8));
        match self.fs.clone_file(path, internal, &pending, true) {
            Ok(Some(_)) => {
                let checked = self.fs.bytes(&pending, true, READ_LIMIT).map(|bytes| sha(&bytes) == digest);
                let named = match checked {
                    Ok(true) => self.fs.parent(&pending, false, true, |dir, from| {
                        rustix::fs::renameat(dir, from, dir, digest)?;
                        Ok(())
                    }),
                    Ok(false) => Err(FsError::Workspace(earendel_sandbox::WorkspaceError::FileTooLarge)),
                    Err(error) => Err(error),
                };
                if named.is_err() {
                    let _ = std::fs::remove_file(self.fs.path().join(&pending));
                }
                match (named, checked) {
                    (Ok(()), _) => Ok(()),
                    (_, Ok(false)) => Err(io::Error::other("changed_while_saved")),
                    (Err(error), _) => Err(fs_error(error)),
                }
            }
            // Not a volume that clones: the bytes are copied.
            Ok(None) => {
                let bytes = self.fs.bytes(path, internal, READ_LIMIT).map_err(fs_error)?;
                if sha(&bytes) != digest {
                    return Err(io::Error::other("changed_while_saved"));
                }
                self.fs.atomic(&name, &bytes, true, 0o600).map_err(fs_error)
            }
            Err(error) => Err(fs_error(error)),
        }
    }

    /// ARC.md as it was before this job first rewrote it (`None`: there was none), recorded once as a
    /// `memory` record with its blob, so an undo of the job puts it back ([`restore_files`]). ARC.md
    /// is not one of the job's changes (`manifest_of`): this is its only record.
    pub fn memory_before(&self, text: Option<&str>) {
        let mut w = self.lock();
        if w.memory_seen {
            return;
        }
        w.memory_seen = true;
        let before = match text {
            Some(text) => match save_blob(&self.fs, text.as_bytes()) {
                Ok(digest) => json!(digest),
                Err(_) => return,
            },
            None => Value::Null,
        };
        self.append_locked(&mut w, "memory", obj(vec![("before", before)]), false);
    }

    fn append(&self, kind: &str, fields: Map<String, Value>, durable: bool) {
        let mut w = self.lock();
        self.append_locked(&mut w, kind, fields, durable);
    }

    fn append_locked(&self, w: &mut Writer, kind: &str, fields: Map<String, Value>, durable: bool) {
        if w.broken {
            return;
        }
        let mut row = Map::new();
        row.insert("v".into(), json!(VERSION));
        row.insert("seq".into(), json!(w.seq + 1));
        row.insert("t".into(), json!(now()));
        row.insert("kind".into(), json!(kind));
        row.extend(fields);
        let line = line_of(row);
        let written = w.file.write_all(line.as_bytes()).and_then(|()| if durable { w.file.sync_data() } else { Ok(()) });
        match written {
            Ok(()) => w.seq += 1,
            Err(error) => {
                w.broken = true;
                eprintln!("earendel journal {}: {error}; journaling stops for this job", self.path.display());
            }
        }
    }

    /// Recovery needs both the durable record and an independent ticket.
    /// A full or broken journal can then be disarmed without another append.
    fn ticket_path(copy: &str) -> Option<String> {
        (1..=96).contains(&copy.len()).then_some(())?;
        copy.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            .then(|| format!("{}/{copy}/.earendel/builder-restart", crate::developer_builder::PARTS_DIR))
    }

    pub(crate) fn builder_copy(&self, copy: &str) {
        let mut w = self.lock();
        let Some(id) = w.current.clone() else { return };
        let Some(ticket) = Self::ticket_path(copy) else { return };
        if w.broken || self.fs.atomic(&ticket, id.as_bytes(), true, 0o600).is_err() {
            return; // No checkpoint. The ordinary pending delegate still blocks recovery.
        }
        w.copy_only = Some((id.clone(), ticket));
        self.append_locked(&mut w, "builder_copy", obj(vec![("call_id", json!(id)), ("copy", json!(copy))]), true);
    }

    // Each private copy has its own checkpoint directory. A spent ticket
    // stays spent even if the old file is restored before a journal append.
    const SPENT_TICKET: &'static str = "builder-restart-used";

    fn ticket_available(fs: &Root, ticket: &str, id: &str) -> bool {
        use rustix::fs::{statat, AtFlags};
        fs.bytes(ticket, true, 64).is_ok_and(|bytes| bytes == id.as_bytes())
            && fs.parent(ticket, false, true, |dir, _| {
                Ok(matches!(statat(dir, Self::SPENT_TICKET, AtFlags::SYMLINK_NOFOLLOW),
                    Err(rustix::io::Errno::NOENT)))
            }).unwrap_or(false)
    }

    /// Two concurrent unlink calls can both report success on this Mac.
    /// An exclusive rename arbitrates between the original and a replacement
    /// in one filesystem operation. A Stop may also revoke an absent ticket.
    fn disarm_ticket(fs: &Root, ticket: &str, stopping: bool) -> bool {
        use rustix::fs::{renameat_with, RenameFlags};
        fs.parent(ticket, false, true, |dir, name| {
            match renameat_with(dir, name, dir, Self::SPENT_TICKET, RenameFlags::NOREPLACE) {
                Ok(()) => (),
                Err(rustix::io::Errno::NOENT) if stopping => (),
                Err(error) => return Err(error.into()),
            }
            rustix::fs::fsync(dir)?;
            Ok(())
        }).is_ok()
    }

    pub(crate) fn builder_stopped(&self) -> bool {
        let mut w = self.lock();
        let Some(id) = w.current.clone() else { return true };
        self.append_locked(&mut w, "builder_stopped", obj(vec![("call_id", json!(id))]), true);
        w.copy_only.as_ref().is_none_or(|(_, ticket)| Self::disarm_ticket(&self.fs, ticket, true)) || !w.broken
    }

    /// The marker must reach stable storage *before* running project code,
    /// even in the private copy. If the disk failed, never cross this barrier.
    pub(crate) fn before_builder_effect(&self) -> JR<()> {
        let mut w = self.lock();
        let Some((id, ticket)) = w.copy_only.clone() else { return Ok(()) };
        self.append_locked(&mut w, "builder_effect", obj(vec![("call_id", json!(id))]), true);
        if !Self::disarm_ticket(&self.fs, &ticket, false) || w.broken {
            return Err(JobError::value("builder_checkpoint_unavailable"));
        }
        w.copy_only = None;
        Ok(())
    }

    /// The `plan` as soon as the brief is ready, before Arc's first turn: the brief's goal, its
    /// pieces, the parts note Arc reads and whether the host starts the helpers itself.
    pub fn plan(&self, brief: &Value, parts_note: Option<&str>, host_builds: bool) {
        let row = obj(vec![
            ("goal", brief.get("goal").cloned().unwrap_or(Value::Null)),
            ("parts", brief.get("parts").cloned().unwrap_or(json!([]))),
            ("parts_note", parts_note.map_or(Value::Null, |n| json!(n))),
            ("host_builds", json!(host_builds)),
        ]);
        self.append("plan", row, true);
    }

    /// The model's complete note; the running conversation shows only its first few lines.
    pub fn assistant_note(&self, turn: i64, body: &str) {
        self.append("assistant_note", obj(vec![("turn", json!(turn)), ("text", json!(body))]), false);
    }

    /// The `intent` of a tool call, before it runs (fsynced unless read-only).
    pub fn intent(&self, turn: i64, tool: &str, arguments: &Value) -> Call {
        let mut w = self.lock();
        w.calls = if w.calls.0 == turn { (turn, w.calls.1 + 1) } else { (turn, 1) };
        let call = Call {
            intent_seq: w.seq + 1,
            call_id: format!("{turn}.{}", w.calls.1),
            private_experiment: tool == "delegate" && arguments["kind"] == "experiment",
            tool: tool.to_string(),
            effect: effect(tool),
        };
        let mut args = arguments.clone();
        if let Some(map) = args.as_object_mut() {
            for key in ["content", "old", "new", "send_line"] {
                if let Some(text) = map.get(key).and_then(Value::as_str) {
                    let replaced = json!({"sha256": sha(text.as_bytes()), "bytes": text.len()});
                    map.insert(key.into(), replaced);
                }
            }
        }
        let row = obj(vec![("call_id", json!(call.call_id)), ("tool", json!(tool)), ("args", args), ("effect", json!(call.effect))]);
        self.append_locked(&mut w, "intent", row, call.effect != "none");
        w.current = Some(call.call_id.clone());
        call
    }

    /// The call's `file` records (from the manifests before and after it) and its `result`; the
    /// files it changed, each new version copied to the blob store so the call's diff can be shown.
    pub fn result(&self, call: &Call, result: &Value, before: Option<&Manifest>, after: Option<&Manifest>) -> Vec<Change> {
        let mut w = self.lock();
        let mut changes = Vec::new();
        // An isolated builder reports exactly which paths it copied back, including
        // unverified drafts. A concurrent change elsewhere belongs to neither the
        // live diff nor Undo, even if the final manifest still contains it.
        // The experiment has no authority to hand back files, including on an
        // error or a Stop. Never infer that authority from its reported result.
        let copied: Option<&[Value]> = if call.private_experiment {
            if before.is_none() || after.is_none() {
                let row = obj(vec![("call_id", json!(call.call_id)), ("unknown_paths", json!(true))]);
                self.append_locked(&mut w, "outside_builder", row, false);
            }
            Some(&[])
        } else if call.tool == "delegate" {
            result[if result["ok"] == true { "merged" } else { "kept" }].as_array().map(Vec::as_slice)
        } else {
            None
        };
        if let (Some(before), Some(after)) = (before, after) {
            for path in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
                let (b, a) = (before.get(path), after.get(path));
                if b == a {
                    continue;
                }
                if copied.is_some_and(|paths| !paths.iter().any(|p| p.as_str() == Some(path.as_str()))) {
                    // A sibling may have already committed this exact version
                    // while this builder was working on its own copy.
                    if w.builder_versions.get(path).is_some_and(|(seq, hash)| *seq > call.intent_seq && hash.as_ref() == a) {
                        continue;
                    }
                    let row = obj(vec![("call_id", json!(call.call_id)), ("path", json!(path))]);
                    self.append_locked(&mut w, "outside_builder", row, false);
                    continue;
                }
                if root_zip(path) {
                    let output = w.archives.entry(path.clone()).or_insert_with(|| b.is_none().then(String::new));
                    if let Some(hash) = output {
                        *hash = a.cloned().unwrap_or_default();
                    }
                }
                changes.push(Change { path: path.clone(), before: b.cloned(), after: a.cloned() });
                w.changed.insert(path.clone());
                let op = match (b, a) {
                    (None, _) => "create",
                    (_, None) => "delete",
                    _ => "modify",
                };
                let row = obj(vec![("call_id", json!(call.call_id)), ("path", json!(path)), ("op", json!(op)), ("before_sha256", json!(b)), ("after_sha256", json!(a))]);
                self.append_locked(&mut w, "file", row, false);
                if copied.is_some() {
                    let seq = w.seq;
                    w.builder_versions.insert(path.clone(), (seq, a.cloned()));
                }
            }
        }
        let ok = py::truthy(py::get(result, "ok"));
        let effect_state = match call.effect {
            "none" => "none",
            "files" if !changes.is_empty() => "applied",
            "files" => "not_applied",
            "process" if ok || !py::get(result, "exit_code").is_null() => "applied",
            "publish" if ok => "applied",
            _ => "not_applied",
        };
        let mut summary = Map::new();
        // A failed part check keeps the tail of its output, so its cause can be read afterwards (live
        // test final17: four "NO TESTS RAN" nobody could read).
        for key in ["ok", "reason", "exit_code", "output"] {
            if let Some(v) = result.get(key) {
                summary.insert(key.into(), v.clone());
            }
        }
        // What the person answered a job's question (H-047, final28r: it was dropped, so nobody could
        // tell afterwards what the job was told), cut to the longest answer the card takes.
        if call.tool == crate::person_questions::NAME {
            if let Some(answer) = result.get("answer") {
                let cut = answer.as_str().map_or(Value::Null, |a| json!(a.chars().take(crate::person_questions::ANSWER_CHARS).collect::<String>()));
                summary.insert("answer".into(), cut);
            }
            if let Some(written) = result.get("written") {
                summary.insert("written".into(), written.clone());
            }
        }
        // A refusal always says where and why (tempi-lavori 2026-11-24: 18 jobs, 32 min of finishes
        // refused with no reason recorded): its stage, and the stage as reason when it gave none.
        let stage = py::get(result, "stage").clone();
        let reason = match py::get(result, "reason") {
            Value::Null if !ok && stage.is_string() => stage.clone(),
            other => other.clone(),
        };
        let mut row = obj(vec![
            ("call_id", json!(call.call_id)),
            ("ok", json!(ok)),
            ("reason", reason),
            ("summary", Value::Object(summary)),
            ("effect_state", json!(effect_state)),
        ]);
        if stage.is_string() {
            row.insert("stage".into(), stage);
        }
        self.append_locked(&mut w, "result", row, call.effect != "none");
        w.current = None;
        w.copy_only = None;
        drop(w);
        for change in &changes {
            if let Some(digest) = &change.before {
                let _ = self.ensure_before(&change.path, digest);
            }
            if let Some(digest) = &change.after {
                let _ = self.store_blob(&change.path, digest);
            }
        }
        changes
    }

    /// One call's changes as unified diffs from the blob store (each file before and after the
    /// call), each diff cut to `limit` bytes: what the chat shows in the call's step. A file whose
    /// copy is missing or that is not text has no diff.
    pub fn call_diff(&self, changes: &[Change], limit: usize) -> Vec<Value> {
        let content = |digest: &Option<String>| match digest {
            Some(digest) => blob(&self.fs, digest),
            None => Some(Vec::new()),
        };
        changes
            .iter()
            .map(|change| {
                let mut item = obj(vec![("path", json!(change.path)), ("op", json!(change.op()))]);
                match (content(&change.before), content(&change.after)) {
                    (Some(a), Some(b)) if !a.contains(&0) && !b.contains(&0) => {
                        let (plus, minus, diff, truncated) = diff_of(&change.path, &a, &b, limit);
                        item.extend(obj(vec![("plus", json!(plus)), ("minus", json!(minus)), ("diff", json!(diff)), ("diff_truncated", json!(truncated))]));
                    }
                    _ => item.extend(obj(vec![("plus", Value::Null), ("minus", Value::Null), ("diff", Value::Null), ("diff_truncated", json!(false))])),
                }
                Value::Object(item)
            })
            .collect()
    }

    /// What the host offers the actor at the start of this attempt, even if it never returns.
    pub(crate) fn actor_request(&self, turn: i64, tools: &Value) {
        let names: Vec<_> = tools.as_array().into_iter().flatten().filter_map(|tool| tool["function"]["name"].as_str()).collect();
        self.append("model_request", obj(vec![("turn", json!(turn)), ("role", json!("actor")), ("tools", json!(names))]), false);
    }

    /// One model turn of the job (`role`: actor, review…): the prompt tokens it read, those the
    /// engine reused from its cache (null when it did not say), its output tokens and seconds.
    pub fn model_call(&self, turn: i64, role: &str, metrics: &Value) {
        let count = |key: &str| metrics.get(key).and_then(Value::as_i64).map_or(Value::Null, |n| json!(n));
        let seconds = |key: &str| metrics.get(key).and_then(Value::as_f64).map_or(Value::Null, |ns| json!((ns / 1e7).round() / 100.0));
        let row = obj(vec![
            ("turn", json!(turn)),
            ("role", json!(role)),
            ("prompt_tokens", count("prompt_eval_count")),
            ("cached_tokens", count("prompt_cached_count")),
            ("output_tokens", count("eval_count")),
            ("prompt_s", seconds("prompt_eval_duration")),
            ("output_s", seconds("eval_duration")),
        ]);
        let mut row = row;
        // The model and the level it thought at, as the engine applied them (not as asked).
        if let Some(r) = metrics.get("earendel_reasoning").filter(|v| v.is_object()) {
            row.insert("model".into(), r.get("model").cloned().unwrap_or(Value::Null));
            row.insert("reasoning".into(), r.get("level").cloned().unwrap_or(Value::Null));
            row.insert("thinking_tokens_cap".into(), r.get("tokens").cloned().unwrap_or(Value::Null));
        }
        self.append("model", row, false);
    }

    /// Only the guide identity in the next actor input. Never log the body.
    pub(crate) fn experience_guide(&self, turn: i64, name: &str, profile: &str) {
        self.append("experience_guide", obj(vec![("turn", json!(turn)), ("name", json!(name)), ("profile", json!(profile))]), false);
    }

    /// A check, acceptance or review step of the job (a history row of a check phase).
    pub fn check(&self, call_id: Option<&str>, row: &Value) {
        let phase = py::get(row, "phase").as_str().unwrap_or("");
        if !CHECK_PHASES.contains(&phase) {
            return;
        }
        let text = row.to_string();
        let evidence = if text.len() <= EVIDENCE_LIMIT {
            row.clone()
        } else {
            json!({"truncated": true, "bytes": text.len(), "sha256": sha(text.as_bytes()), "head": pycompat::text::head(&text, EVIDENCE_LIMIT)})
        };
        let mut fields = obj(vec![("call_id", json!(call_id)), ("stage", json!(phase))]);
        for key in ["ok", "profile", "reason"] {
            if let Some(v) = row.get(key) {
                fields.insert(key.into(), v.clone());
            }
        }
        fields.insert("evidence".into(), evidence);
        self.append("check", fields, false);
    }

    /// A process the job ran: its output goes to `<job_id>/streams/<n>.log`, ending with
    /// `[exit N]`; the record keeps the command, cwd, times, exit code and byte counts.
    pub fn command(&self, what: Map<String, Value>, cwd: &str, report: &Value, started: &str) {
        self.command_of(None, what, cwd, report, started)
    }

    /// The call being journaled now (between its intent and its result).
    pub fn current_call(&self) -> Option<String> {
        self.lock().current.clone()
    }

    /// [`Self::command`] for the call `call_id` (a background command, recorded when it ends,
    /// under the call that started it); None is the current call.
    pub fn command_of(&self, call_id: Option<String>, what: Map<String, Value>, cwd: &str, report: &Value, started: &str) {
        let mut w = self.lock();
        if w.broken {
            return;
        }
        w.streams += 1;
        let n = w.streams;
        let text = |key: &str| py::get(report, key).as_str().unwrap_or("").to_string();
        let (stdout, stderr) = (text("stdout"), text("stderr"));
        let exit = py::get(report, "exit_code").clone();
        let shown = what.get("line").or_else(|| what.get("argv")).or_else(|| what.get("profile")).map(|v| match v {
            Value::String(s) => s.clone(),
            Value::Array(items) => items.iter().map(py::str_of).collect::<Vec<_>>().join(" "),
            other => other.to_string(),
        });
        let mut stream = format!("$ {}\n", shown.unwrap_or_default());
        push_bounded(&mut stream, &stdout);
        if !stderr.is_empty() {
            stream.push_str("[stderr]\n");
            push_bounded(&mut stream, &stderr);
        }
        stream.push_str(&format!("[exit {}]\n", if exit.is_null() { "none".to_string() } else { exit.to_string() }));
        let name = format!("{DIR}/{}/streams/{n}.log", self.job_id);
        let saved = self.fs.atomic(&name, stream.as_bytes(), true, 0o600).is_ok();
        let mut row = obj(vec![("call_id", json!(call_id.or_else(|| w.current.clone()))), ("stream", json!(n))]);
        row.extend(what);
        row.extend(obj(vec![
            ("cwd", json!(cwd)),
            ("backend", json!(py::get(report, "backend").as_str().unwrap_or("sandbox"))),
            ("started", json!(started)),
            ("ended", json!(now())),
            ("exit_code", exit),
            ("ok", json!(py::truthy(py::get(report, "ok")))),
            ("timed_out", json!(py::truthy(py::get(report, "timed_out")))),
            ("cancelled", json!(py::truthy(py::get(report, "cancelled")))),
            ("stdout_bytes", json!(stdout.len())),
            ("stderr_bytes", json!(stderr.len())),
            ("stream_saved", json!(saved)),
        ]));
        self.append_locked(&mut w, "command", row, false);
    }

    /// The job's `end`, with the project's final manifest when it could be read (fsynced).
    pub fn end(&self, outcome: &str, reason: &Value, manifest: Option<&Manifest>) {
        if self.ended.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let mut row = obj(vec![("outcome", json!(outcome)), ("reason", reason.clone())]);
        if let Some(manifest) = manifest {
            row.insert("manifest".into(), json!(manifest));
        }
        // Every file the job changed keeps its earlier version as a blob, made from the starting
        // snapshot; then the snapshot goes (in the background: removing a clone of thousands of
        // files takes half a second). A version that could not be saved is named, and the snapshot
        // is kept with the journal.
        let unsaved = self.save_befores(manifest);
        if !unsaved.is_empty() {
            row.insert("unsaved".into(), json!(unsaved));
        }
        // Without the end's manifest (a Stop, a deadline, a listing that failed) a command may have
        // changed files no record names: the snapshot stays as long as the journal does.
        let keep = !unsaved.is_empty() || manifest.is_none();
        let has_snapshot = self.snapshot.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        if keep && has_snapshot {
            row.insert("snapshot_kept".into(), json!(true));
        }
        self.append("end", row, true);
        if !keep {
            if let Some(snapshot) = self.snapshot.lock().unwrap_or_else(|e| e.into_inner()).take() {
                let path = self.fs.path().join(snapshot);
                let _ = std::thread::Builder::new().name("earendel-snapshot-removal".into()).spawn(move || {
                    let _ = std::fs::remove_dir_all(path);
                });
            }
        }
    }

    /// The blobs of the earlier versions of the files this job changed, from its snapshot: those
    /// that differ between the baseline and `manifest` (the project at the end), and those its calls
    /// recorded. The paths whose earlier version could not be saved.
    fn save_befores(&self, manifest: Option<&Manifest>) -> Vec<String> {
        if self.snapshot.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            return Vec::new();
        }
        let mut paths: BTreeSet<String> = std::mem::take(&mut self.lock().changed);
        if let Some(manifest) = manifest {
            paths.extend(self.baseline.iter().filter(|(path, digest)| manifest.get(*path) != Some(*digest)).map(|(path, _)| path.clone()));
        }
        paths.into_iter().filter(|path| self.baseline.get(path).is_some_and(|digest| self.ensure_before(path, digest).is_err())).collect()
    }
}

fn obj(fields: Vec<(&str, Value)>) -> Map<String, Value> {
    fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

fn push_bounded(stream: &mut String, body: &str) {
    stream.push_str(&bounded(body));
    if !stream.ends_with('\n') {
        stream.push('\n');
    }
}

/// First 64 KB and last 192 KB of a stream, with the dropped byte count between them.
fn bounded(text: &str) -> String {
    if text.len() <= STREAM_HEAD + STREAM_TAIL {
        return text.to_string();
    }
    let mut head = STREAM_HEAD;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - STREAM_TAIL;
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    format!("{}\n[… {} bytes dropped …]\n{}", &text[..head], tail - head, &text[tail..])
}

/// The exit code a stream file recorded on its last line (`[exit N]`).
pub fn stream_exit(stream: &str) -> Option<i64> {
    stream.lines().last()?.strip_prefix("[exit ")?.strip_suffix(']')?.parse().ok()
}

// -- the job's side --------------------------------------------------------------------------

/// The workspace's source files as path → sha256, and with them the project files that are no
/// sources (a picture or a data file a command wrote, where commands may write in the project): a
/// command's files show in the job's changes and are undone like the ones written with write_file.
/// The project's ARC.md is left out: it is memory, not the job's work, and undoing a job must not
/// take the person's «## Your notes» with it (ARC.md is in view since 0.6.0-rc.12).
pub fn manifest_of(ws: &dyn Workspace) -> JR<Manifest> {
    let mut manifest = match ws.manifest()? {
        Some(manifest) => manifest,
        None => {
            let mut manifest = Manifest::new();
            for row in py::list(&ws.list_files()?).iter().chain(py::list(&ws.list_other_files()?).iter()) {
                manifest.insert(py::str_of(py::get(row, "path")), py::str_of(py::get(row, "sha256")));
            }
            manifest
        }
    };
    manifest.remove(earendel_sandbox::workspace::MEMORY_FILE);
    Ok(manifest)
}

/// Open the journal of a new job on `ws`'s project, or None when journaling is off
/// (`EARENDEL_JOURNAL=0`, used by the parity differentials) or impossible (reported on stderr).
pub fn begin(ws: &dyn Workspace, fields: Value) -> Option<Arc<Journal>> {
    if std::env::var("EARENDEL_JOURNAL").is_ok_and(|v| v == "0") {
        return None;
    }
    let root = ws.root().ok()??;
    // Old journals go before a new one starts; a failure here never stops the job.
    if let Err(error) = prune(Path::new(&root), KEEP_JOBS, KEEP_BYTES) {
        eprintln!("earendel journal: not pruned in {root}: {error}");
    }
    let opened = manifest_of(ws).map_err(|e| io::Error::other(e.message().to_string())).and_then(|m| Journal::start_at(Path::new(&root), &new_job_id(), fields, &m, ws.terminal() == "open"));
    match opened {
        Ok(journal) => Some(Arc::new(journal)),
        Err(error) => {
            eprintln!("earendel journal: not started in {root}: {error}");
            None
        }
    }
}

/// Write the job's `end` from what `run` returned.
pub fn finish_job(journal: &Journal, result: &JR<Value>, ws: &dyn Workspace) {
    let manifest = manifest_of(ws).ok();
    let (outcome, reason) = match result {
        Ok(value) => {
            let reason = py::get(value, "reason").clone();
            let outcome = if py::truthy(py::get(value, "ok")) {
                "delivered"
            } else if reason == json!("needs_clarification") {
                "needs_input"
            } else if reason == json!("cancelled") {
                "cancelled"
            } else {
                "failed"
            };
            (outcome, reason)
        }
        Err(error) => ("failed", json!(format!("{}: {}", error.type_name(), pycompat::text::head(error.message(), 200)))),
    };
    journal.end(outcome, &reason, manifest.as_ref());
}

/// A job dropped before it wrote its `end` (a Stop cancels its future, a deadline expires): its
/// journal ends here as `outcome`, so the job list does not show it running for ever.
pub fn close_dropped(journal: &Journal, outcome: &str) {
    if !journal.ended() {
        journal.end(outcome, &json!("dropped"), None);
    }
}

/// A background command, recorded in the journal with a stream of its own the first time its end
/// is read (command_status, or the job's end, which stops and waits for it), under the call that
/// started it.
struct JournaledRun {
    inner: std::sync::Arc<dyn crate::jobs_host::Background>,
    journal: Arc<Journal>,
    call: Option<String>,
    line: String,
    started: String,
    recorded: std::sync::atomic::AtomicBool,
    /// Started as a background command (false: a foreground command the job waited for).
    background: bool,
}

impl crate::jobs_host::Background for JournaledRun {
    fn submit_line(&self, line: &str) -> bool { self.inner.submit_line(line) }
    fn close_input(&self) -> bool { self.inner.close_input() }
    fn console_tail(&self, limit: usize) -> (Vec<u8>, usize, Vec<u16>) {
        self.inner.console_tail(limit)
    }
    fn output_since(&self, from: usize) -> (String, usize, usize) {
        self.inner.output_since(from)
    }
    fn bytes_since(&self, from: usize) -> (Vec<u8>, usize, usize) {
        self.inner.bytes_since(from)
    }
    fn finished(&self) -> Option<Value> {
        let result = self.inner.finished()?;
        if !self.recorded.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let what = obj(vec![("line", json!(self.line)), ("background", json!(self.background))]);
            self.journal.command_of(self.call.clone(), what, ".", &result, &self.started);
        }
        Some(result)
    }
    fn stop(&self) {
        self.inner.stop()
    }
    fn lift_idle_stop(&self) {
        self.inner.lift_idle_stop()
    }
    fn ports(&self) -> Vec<u16> {
        self.inner.ports()
    }
}

/// The job's workspace with every process it runs recorded in the journal.
pub struct Journaled<'w> {
    inner: &'w dyn Workspace,
    journal: Arc<Journal>,
}

impl<'w> Journaled<'w> {
    pub fn new(inner: &'w dyn Workspace, journal: Arc<Journal>) -> Journaled<'w> {
        Journaled { inner, journal }
    }

    fn run(&self, inner: std::sync::Arc<dyn crate::jobs_host::Background>, call: Option<String>, line: &str, started: String, background: bool) -> std::sync::Arc<dyn crate::jobs_host::Background> {
        std::sync::Arc::new(JournaledRun { inner, journal: self.journal.clone(), call, line: line.to_string(), started, recorded: std::sync::atomic::AtomicBool::new(false), background })
    }

    fn recorded<'a>(&'a self, what: Map<String, Value>, cwd: &'static str, run: Fut<'a, JR<Value>>) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let started = now();
            let report = run.await;
            match &report {
                Ok(value) => self.journal.command(what, cwd, value, &started),
                Err(error) => {
                    let failed = json!({"ok": false, "exit_code": null, "reason": error.message()});
                    self.journal.command(what, cwd, &failed, &started)
                }
            }
            report
        })
    }
}

impl Workspace for Journaled<'_> {
    fn has(&self, name: &str) -> bool {
        self.inner.has(name)
    }
    fn start_interactive_shell(&self, line: &str, timeout: f64) -> JR<Option<std::sync::Arc<dyn crate::jobs_host::Background>>> {
        let started = now();
        let call = self.journal.current_call();
        Ok(self.inner.start_interactive_shell(line, timeout)?.map(|inner| self.run(inner, call, line, started, true)))
    }
    fn start_shell(&self, line: &str, timeout: f64, stdin: Option<Vec<u8>>) -> JR<Option<std::sync::Arc<dyn crate::jobs_host::Background>>> {
        let started = now();
        let call = self.journal.current_call();
        Ok(self.inner.start_shell(line, timeout, stdin)?.map(|inner| self.run(inner, call, line, started, true)))
    }
    fn start_shell_idle(&self, line: &str, timeout: f64, stdin: Option<Vec<u8>>, idle_s: f64) -> JR<Option<std::sync::Arc<dyn crate::jobs_host::Background>>> {
        let started = now();
        let call = self.journal.current_call();
        Ok(self.inner.start_shell_idle(line, timeout, stdin, idle_s)?.map(|inner| self.run(inner, call, line, started, false)))
    }
    fn prepare_background<'a>(&'a self, line: &'a str) -> Fut<'a, JR<()>> {
        self.inner.prepare_background(line)
    }
    fn root(&self) -> JR<Option<String>> {
        self.inner.root()
    }
    fn list_files(&self) -> JR<Value> {
        self.inner.list_files()
    }
    fn read_file(&self, path: &Value) -> JR<Value> {
        self.inner.read_file(path)
    }
    fn write_file(&self, path: &Value, text: &Value) -> JR<()> {
        self.inner.write_file(path, text)
    }
    fn rollback_file(&self, path: &Value) -> JR<()> {
        self.inner.rollback_file(path)
    }
    fn delete_file(&self, path: &Value) -> JR<Value> {
        self.inner.delete_file(path)
    }
    fn read_output(&self, path: &Value, limit: usize) -> JR<Value> {
        self.inner.read_output(path, limit)
    }
    fn read_output_bytes(&self, path: &str, limit: usize) -> JR<Option<Vec<u8>>> {
        self.inner.read_output_bytes(path, limit)
    }
    fn parts(&self, path: &Value) -> JR<()> {
        self.inner.parts(path)
    }
    fn lock(&self) -> JR<()> {
        self.inner.lock()
    }
    fn unlock(&self) -> JR<()> {
        self.inner.unlock()
    }
    fn running(&self) -> JR<bool> {
        self.inner.running()
    }
    fn prerequisites(&self) -> JR<Value> {
        self.inner.prerequisites()
    }
    fn commands(&self) -> JR<Value> {
        self.inner.commands()
    }
    fn check_identity(&self, profile: &Value, path: &Value) -> JR<Value> {
        self.inner.check_identity(profile, path)
    }
    fn run<'a>(&'a self, profile: Value, path: Value, cancel: Value, timeout: Value) -> Fut<'a, JR<Value>> {
        // The Rust test binary and a window app start in an empty private folder (runs.rs).
        let cwd = if matches!(profile.as_str().and_then(CheckProfile::from_name), Some(CheckProfile::RustTest | CheckProfile::LaunchGui)) { "private" } else { "." };
        let what = obj(vec![("profile", profile.clone()), ("path", path.clone())]);
        self.recorded(what, cwd, self.inner.run(profile, path, cancel, timeout))
    }
    fn run_command<'a>(&'a self, argv: Value, cancel: Option<Value>, timeout: Value, stdin: Option<Value>) -> Fut<'a, JR<Value>> {
        let what = obj(vec![("argv", argv.clone())]);
        self.recorded(what, ".", self.inner.run_command(argv, cancel, timeout, stdin))
    }
    fn run_command_in<'a>(&'a self, argv: Value, cancel: Option<Value>, timeout: Value, stdin: Option<Value>, cwd: String) -> Fut<'a, JR<Value>> {
        let what = obj(vec![("argv", argv.clone())]);
        self.recorded(what, ".", self.inner.run_command_in(argv, cancel, timeout, stdin, cwd))
    }
    fn run_shell<'a>(&'a self, line: Value, cancel: Value, timeout: Value, stdin: Value) -> Fut<'a, JR<Value>> {
        let what = obj(vec![("line", line.clone())]);
        self.recorded(what, ".", self.inner.run_shell(line, cancel, timeout, stdin))
    }
    fn terminal(&self) -> String {
        self.inner.terminal()
    }
    fn run_shell_open<'a>(&'a self, line: Value, cancel: Value, timeout: Value, stdin: Value) -> Fut<'a, JR<Value>> {
        let what = obj(vec![("line", line.clone())]);
        self.recorded(what, ".", self.inner.run_shell_open(line, cancel, timeout, stdin))
    }
    fn list_other_files(&self) -> JR<Value> {
        self.inner.list_other_files()
    }
    fn clone_into(&self, copy_root: &Path) -> JR<Option<Value>> {
        self.inner.clone_into(copy_root)
    }
    fn manifest(&self) -> JR<Option<Manifest>> {
        self.inner.manifest()
    }
    fn observe_app<'a>(&'a self, seconds: Value, keys: Value, cancel: Value, screen: Value, screen_after: Value) -> Fut<'a, JR<Value>> {
        self.inner.observe_app(seconds, keys, cancel, screen, screen_after)
    }
    fn check_web<'a>(&'a self, path: Value, steps: Value, cancel: Value, print: bool) -> Fut<'a, JR<Value>> {
        self.inner.check_web(path, steps, cancel, print)
    }
    fn remove_output(&self, path: &str) -> JR<()> {
        self.inner.remove_output(path)
    }
    fn write_output(&self, path: &str, data: &Value) -> JR<()> {
        self.inner.write_output(path, data)
    }
    fn remove_stray_outputs(&self) -> JR<Value> {
        self.inner.remove_stray_outputs()
    }
    fn bring_libraries(&self) -> JR<Value> {
        self.inner.bring_libraries()
    }
    fn install_package(&self, name: &Value, ecosystem: &Value) -> JR<Value> {
        self.inner.install_package(name, ecosystem)
    }
    fn package_app(&self) -> JR<()> {
        self.inner.package_app()
    }
    fn package_swift_app(&self, files: Vec<(String, String)>) -> Fut<'_, JR<Value>> {
        self.inner.package_swift_app(files)
    }
    fn export_declared_archive(&self, name: &str, digest: &str) -> JR<(Value, bool)> {
        self.inner.export_declared_archive(name, digest)
    }
    fn export_zip(&self) -> JR<Value> {
        self.inner.export_zip()
    }
    fn read_memory(&self) -> JR<Value> {
        self.inner.read_memory()
    }
    fn write_memory(&self, text: &str) -> JR<()> {
        if let Ok(before) = self.inner.read_memory() {
            if before.is_null() || before.is_string() {
                self.journal.memory_before(before.as_str());
            }
        }
        self.inner.write_memory(text)
    }
    fn data_inspect(&self, data_id: &Value) -> JR<Value> {
        self.inner.data_inspect(data_id)
    }
    fn discard_migration(&self, stage: &Value) -> JR<()> {
        self.inner.discard_migration(stage)
    }
    fn promote_migration(&self, stage: &Value, cancel: Value) -> JR<Value> {
        self.inner.promote_migration(stage, cancel)
    }
    fn recover_migration_promotion(&self, stage: &Value) -> JR<Value> {
        self.inner.recover_migration_promotion(stage)
    }
    fn stage_migration<'a>(&'a self, data_id: Value, version: Value, path: Value, cancel: Value, timeout: Value) -> Fut<'a, JR<Value>> {
        self.inner.stage_migration(data_id, version, path, cancel, timeout)
    }
    fn open_fresh<'a>(&'a self, root: &'a Path) -> Fut<'a, JR<Box<dyn Workspace + 'a>>> {
        self.inner.open_fresh(root)
    }
}

// -- reading ---------------------------------------------------------------------------------

/// A journal read up to its last valid line.
#[derive(Debug, Clone, Default)]
pub struct Read {
    pub records: Vec<Value>,
    /// The file ends with an incomplete line (ignored).
    pub torn: bool,
    /// The 1-based number of the first complete line that is not valid; reading stops there.
    pub invalid: Option<usize>,
}

fn valid_line(line: &str, seq: u64) -> Option<Value> {
    // `…,"crc":"<16 hex>"}`: the body is the line without that suffix, closed again.
    const SUFFIX: usize = ",\"crc\":\"".len() + 16 + "\"}".len();
    if line.len() < SUFFIX + 2 || !line.is_char_boundary(line.len() - SUFFIX) {
        return None;
    }
    let (body, tail) = line.split_at(line.len() - SUFFIX);
    let crc = tail.strip_prefix(",\"crc\":\"")?.strip_suffix("\"}")?;
    if sha(format!("{body}}}").as_bytes())[..16] != *crc {
        return None;
    }
    let value: Value = serde_json::from_str(line).ok()?;
    (value["v"] == json!(VERSION) && value["seq"].as_u64() == Some(seq) && value["kind"].is_string()).then_some(value)
}

/// Read just the matching job's original brief and most recent accepted plan. Older journal
/// headers bind by chat and request digest. A torn final record is ignored, as in `read`.
pub fn resume_notes(file: File, chat: &Value, reply: &Value, digest: &Value) -> Option<(String, Value)> {
    use std::io::BufRead;
    let mut lines = io::BufReader::new(file).lines();
    let first = valid_line(&lines.next()?.ok()?, 1)?;
    if first["kind"] != "job_start" || &first["chat_id"] != chat { return None; }
    if let Some(id) = first.get("assistant_message_id").filter(|id| id.is_string()) {
        if id != reply { return None; }
    } else if !digest.is_string() || &first["request_sha256"] != digest {
        return None;
    }
    let mut request = None;
    let mut plan = Value::Null;
    let mut pending = None;
    for (i, line) in lines.enumerate() {
        let Some(row) = line.ok().and_then(|s| valid_line(&s, i as u64 + 2)) else { break };
        match row["kind"].as_str() {
            Some("request") => request = row["text"].as_str().map(str::to_owned),
            Some("plan") => plan = json!({"goal":row["goal"],"parts":row["parts"]}),
            Some("intent") if row["tool"] == "update_plan" => {
                pending = Some((row["call_id"].clone(), row["args"]["steps"].clone()));
            }
            Some("result") if pending.as_ref().is_some_and(|(id, _)| *id == row["call_id"]) => {
                if let Some((_, steps)) = pending.take() {
                    if row["ok"] == true {
                        if let Ok((accepted, _)) = crate::tool_loop::checked_plan(&steps) { plan = accepted; }
                    }
                }
            }
            _ => {}
        }
    }
    Some((request?, plan))
}

/// Read an already opened, no-follow journal for one chat job. Reject a bad
/// sequence or checksum. A torn last line is never considered a result.
pub fn chat_records(file: File, key: &str) -> Option<Vec<Value>> {
    use std::io::BufRead;
    const MAX: u64 = 8 * 1024 * 1024;
    let mut reader = io::BufReader::new(file.take(MAX + 1));
    let mut line = String::new();
    let mut rows = Vec::new();
    let mut size = 0;
    loop {
        line.clear();
        let n = reader.read_line(&mut line).ok()?;
        size += n as u64;
        if size > MAX {
            return None;
        }
        let Some(text) = line.strip_suffix('\n') else { break };
        let row = valid_line(text, rows.len() as u64 + 1)?;
        if rows.is_empty() && (row["kind"] != "job_start" || row["chat_id"] != key) {
            return None;
        }
        rows.push(row);
    }
    (!rows.is_empty()).then_some(rows)
}

pub fn read(path: &Path) -> io::Result<Read> {
    let bytes = std::fs::read(path)?;
    let mut out = Read::default();
    let mut pieces: Vec<&[u8]> = bytes.split(|b| *b == b'\n').collect();
    // The piece after the last newline is empty, or a torn line.
    let last = pieces.pop().unwrap_or_default();
    out.torn = !last.is_empty();
    for (i, piece) in pieces.iter().enumerate() {
        match std::str::from_utf8(piece).ok().and_then(|line| valid_line(line, out.records.len() as u64 + 1)) {
            Some(value) => out.records.push(value),
            None => {
                out.invalid = Some(i + 1);
                break;
            }
        }
    }
    Ok(out)
}

/// Intents with no later `result` (or `reconcile`): what was under way when the job stopped.
pub fn open_intents(records: &[Value]) -> Vec<Value> {
    let closed: BTreeSet<&str> =
        records.iter().filter(|r| r["kind"] == "result" || r["kind"] == "reconcile").filter_map(|r| r["call_id"].as_str()).collect();
    records.iter().filter(|r| r["kind"] == "intent" && !r["call_id"].as_str().is_some_and(|c| closed.contains(c))).cloned().collect()
}

/// `earendel-host journal inspect <file>`: what a journal says, for people and tests.
pub fn inspect(path: &Path) -> io::Result<Value> {
    let read = read(path)?;
    let first = |kind: &str| read.records.iter().find(|r| r["kind"] == kind).cloned().unwrap_or(Value::Null);
    let end = first("end");
    let mut kinds: BTreeMap<String, u64> = BTreeMap::new();
    for row in &read.records {
        *kinds.entry(py::str_of(&row["kind"])).or_default() += 1;
    }
    Ok(json!({
        "job_id": first("job_start")["job_id"],
        "records": read.records.len(),
        "last_seq": read.records.last().map(|r| r["seq"].clone()).unwrap_or(json!(0)),
        "kinds": kinds,
        "torn": read.torn,
        "invalid_line": read.invalid,
        "ended": !end.is_null(),
        "outcome": end["outcome"],
        "open_intents": open_intents(&read.records),
    }))
}

// -- the commands of a chat's job ------------------------------------------------------------

/// One command a job ran, from its journal: ended (`command` record) or still running (a process
/// tool's `intent` with no `result`, in a journal with no `end`). What the app's «Arc's commands»
/// shows (packaging/WorkspaceLocal.swift `JournalReader`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CommandRecord {
    /// The journal's job id.
    pub job_id: String,
    pub call_id: String,
    /// The command as run (`line`, else the argv joined); empty for a host check (`profile`).
    pub line: String,
    pub cwd: Option<String>,
    /// A host check's profile (`diagnose`, `python_test`…) and the path it looked at.
    pub profile: Option<String>,
    pub path: Option<String>,
    pub started_ms: Option<i64>,
    pub ended_ms: Option<i64>,
    pub exit_code: Option<i64>,
    pub timed_out: bool,
    pub cancelled: bool,
    pub running: bool,
    pub check_passed: bool,
    /// Its saved output: `<job_id>/streams/<n>.log` ([`command_output`]).
    pub stream: Option<u64>,
}

/// The commands of every job whose `job_start` names `chat`, oldest journal first, each journal's
/// in order. Journals already pruned give nothing.
pub fn chat_commands(root: &Path, chat: &str) -> io::Result<Vec<CommandRecord>> {
    use std::io::BufRead;
    let dir = root.join(DIR);
    let mut ids: Vec<String> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries.filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".jsonl").map(str::to_string)).filter(|id| valid_job_id(id)).collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    ids.sort();
    let mut out = Vec::new();
    for id in ids {
        let path = dir.join(format!("{id}.jsonl"));
        // The header alone decides; only the chat's journals are read whole.
        let first = File::open(&path).ok().and_then(|f| io::BufReader::new(f).lines().next()?.ok()).and_then(|l| valid_line(&l, 1));
        if first.is_some_and(|row| row["kind"] == "job_start" && row["chat_id"] == chat) {
            out.extend(commands_of(&id, &read(&path)?.records));
        }
    }
    Ok(out)
}

/// The journals of `root` whose `job_start` names a chat job, oldest first: (journal job id, its
/// `chat_id`). Only each journal's first line is read.
pub fn chat_ids(root: &Path) -> io::Result<Vec<(String, String)>> {
    use std::io::BufRead;
    let dir = root.join(DIR);
    let mut ids: Vec<String> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries.filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".jsonl").map(str::to_string)).filter(|id| valid_job_id(id)).collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    ids.sort();
    Ok(ids
        .into_iter()
        .filter_map(|id| {
            let first = File::open(dir.join(format!("{id}.jsonl"))).ok().and_then(|f| io::BufReader::new(f).lines().next()?.ok()).and_then(|l| valid_line(&l, 1))?;
            let chat = first["chat_id"].as_str().filter(|_| first["kind"] == "job_start")?.to_string();
            Some((id, chat))
        })
        .collect())
}

pub(crate) fn commands_of(job_id: &str, records: &[Value]) -> Vec<CommandRecord> {
    let text = |row: &Value, key: &str| row[key].as_str().filter(|v| !v.is_empty()).map(str::to_string);
    let time = |row: &Value, key: &str| row[key].as_str().and_then(parse_timestamp);
    let mut done = Vec::new();
    let mut open: Vec<CommandRecord> = Vec::new();
    let mut checks = BTreeMap::new();
    for row in records {
        let call_id = py::str_of(&row["call_id"]);
        match row["kind"].as_str().unwrap_or("") {
            "intent" if row["effect"] == "process" => {
                let args = &row["args"];
                if row["tool"] == "run_check" && (args["on"].is_null() || args["on"] == "current") {
                    checks.insert(call_id.clone(), (text(args, "profile"), text(args, "path")));
                }
                let line = match &args["command"] {
                    Value::String(c) => c.clone(),
                    Value::Array(argv) => argv.iter().map(py::str_of).collect::<Vec<_>>().join(" "),
                    _ => String::new(),
                };
                open.push(CommandRecord { job_id: job_id.into(), call_id, line, profile: text(args, "profile"), path: text(args, "path"), started_ms: time(row, "t"), running: true, ..CommandRecord::default() });
            }
            "command" => {
                let line = text(row, "line").unwrap_or_else(|| match &row["argv"] {
                    Value::Array(argv) => argv.iter().map(py::str_of).collect::<Vec<_>>().join(" "),
                    _ => String::new(),
                });
                open.retain(|c| c.call_id != call_id);
                if row["ok"] != true || row["exit_code"] != 0 || row["timed_out"] == true || row["cancelled"] == true {
                    checks.remove(&call_id);
                }
                done.push(CommandRecord {
                    job_id: job_id.into(),
                    call_id,
                    line,
                    cwd: text(row, "cwd"),
                    profile: text(row, "profile"),
                    path: text(row, "path"),
                    started_ms: time(row, "started"),
                    ended_ms: time(row, "ended"),
                    exit_code: row["exit_code"].as_i64(),
                    timed_out: row["timed_out"] == true,
                    cancelled: row["cancelled"] == true,
                    running: false,
                    check_passed: false,
                    stream: if row["stream_saved"] == true { row["stream"].as_u64() } else { None },
                });
            }
            // A process tool that ran no command (refused, or a web tool) ends here.
            "result" => {
                open.retain(|c| c.call_id != call_id);
                if let Some((Some(profile), path)) = checks.remove(&call_id) {
                    if let Some(cmd) = done.iter_mut().rev().find(|c| c.call_id == call_id) {
                        cmd.check_passed = row["ok"] == true && cmd.profile.as_ref() == Some(&profile) && cmd.path == path;
                    }
                }
            }
            "end" => open.clear(),
            _ => {}
        }
    }
    done.extend(open);
    done
}

/// The saved output of command `stream` of journal `job_id`: no link followed, at most what a
/// stream keeps.
pub fn command_output(root: &Path, job_id: &str, stream: u64) -> io::Result<Vec<u8>> {
    if !valid_job_id(job_id) {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such job"));
    }
    let fs = Root::from_resolved(root.canonicalize()?);
    let limit = STREAM_HEAD + STREAM_TAIL + 64 * 1024;
    fs.bytes(&format!("{DIR}/{job_id}/streams/{stream}.log"), true, limit).map_err(|e| match e {
        FsError::Workspace(earendel_sandbox::WorkspaceError::FileNotFound) => io::Error::new(io::ErrorKind::NotFound, "no such output"),
        other => fs_error(other),
    })
}

// -- review and restore of the last job ------------------------------------------------------

/// Why a restore was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The job is not the last one that changed files (or there is none).
    NotLastJob,
    /// Files the job changed were changed again afterwards, outside Arc.
    ChangedOutside(Vec<String>),
    /// The job stopped during a file change whose result is unknown.
    OpenIntent(Vec<String>),
    /// The pre-job copy of a file is missing or does not match its hash.
    SnapshotMissing(Vec<String>),
    /// The guarded writer refused (for example a running preview holds the project).
    Workspace(String),
    Io(String),
    /// No undone job to redo, or the id is not the last one undone.
    NothingToRedo,
    /// A job ran after the undo: redoing would overwrite its work.
    NewerJob,
}

impl Refusal {
    pub fn reason(&self) -> &'static str {
        match self {
            Refusal::NotLastJob => "not_last_job",
            Refusal::ChangedOutside(_) => "changed_outside_arc",
            Refusal::OpenIntent(_) => "job_interrupted_during_write",
            Refusal::SnapshotMissing(_) => "snapshot_missing",
            Refusal::Workspace(_) => "workspace_refused",
            Refusal::Io(_) => "journal_unreadable",
            Refusal::NothingToRedo => "nothing_to_redo",
            Refusal::NewerJob => "newer_job",
        }
    }

    pub fn paths(&self) -> Vec<String> {
        match self {
            Refusal::ChangedOutside(p) | Refusal::OpenIntent(p) | Refusal::SnapshotMissing(p) => p.clone(),
            _ => Vec::new(),
        }
    }
}

/// One file a job (or one call) changed: its hash before and after (None: absent).
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

impl Change {
    /// As `review` names it: added, deleted or modified.
    pub fn op(&self) -> &'static str {
        match (&self.before, &self.after) {
            (None, _) => "added",
            (_, None) => "deleted",
            _ => "modified",
        }
    }
}

/// The unified diff from `a` to `b` (`a/<path>`, `b/<path>`), its added and removed lines, cut to
/// `limit` bytes.
fn diff_of(path: &str, a: &[u8], b: &[u8], limit: usize) -> (usize, usize, String, bool) {
    // A file that is not text (a picture a command drew) or is very large has no line diff.
    if std::str::from_utf8(a).is_err() || std::str::from_utf8(b).is_err() || a.len().max(b.len()) > 2 * 1024 * 1024 {
        return (0, 0, String::new(), false);
    }
    let (a, b) = (lines(&String::from_utf8_lossy(a)), lines(&String::from_utf8_lossy(b)));
    let options = pycompat::difflib::UnifiedOptions { fromfile: &format!("a/{path}"), tofile: &format!("b/{path}"), ..Default::default() };
    let diff = pycompat::difflib::unified_diff(&a, &b, &options);
    let plus = diff.iter().skip(2).filter(|l| l.starts_with('+')).count();
    let minus = diff.iter().skip(2).filter(|l| l.starts_with('-')).count();
    let mut text: String = diff.concat();
    let truncated = text.len() > limit;
    if truncated {
        text = pycompat::text::head(&text, limit).to_string();
    }
    (plus, minus, text, truncated)
}

struct JobView {
    id: String,
    records: Vec<Value>,
    changes: Vec<Change>,
    /// Paths of file changes the job started and never finished (no result).
    open: Vec<String>,
}

fn restored_marker(id: &str) -> String {
    format!("{DIR}/{id}.restored.json")
}

/// The files a job changed, from its baseline and its end manifest; for a job without an end
/// (interrupted), from its `file` records.
fn changes_of(records: &[Value]) -> Vec<Change> {
    let as_manifest = |v: &Value| -> Manifest { v.as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), py::str_of(v))).collect()).unwrap_or_default() };
    let baseline = records.iter().find(|r| r["kind"] == "baseline").map(|r| as_manifest(&r["files"])).unwrap_or_default();
    let mut out: BTreeMap<String, Change> = BTreeMap::new();
    let end = records.iter().find(|r| r["kind"] == "end" && r["manifest"].is_object());
    if let Some(end) = end {
        let last = as_manifest(&end["manifest"]);
        for path in baseline.keys().chain(last.keys()) {
            out.insert(path.clone(), Change { path: path.clone(), before: baseline.get(path).cloned(), after: last.get(path).cloned() });
        }
    } else {
        for row in records.iter().filter(|r| r["kind"] == "file") {
            let path = py::str_of(&row["path"]);
            let after = row["after_sha256"].as_str().map(str::to_string);
            let entry = out.entry(path.clone()).or_insert_with(|| Change {
                path: path.clone(),
                before: baseline.get(&path).cloned().or_else(|| row["before_sha256"].as_str().map(str::to_string)),
                after: None,
            });
            entry.after = after;
        }
    }
    // If a later action touches the same path we still cannot safely roll it
    // back to the job baseline, which predates the person's change.
    for row in records.iter().filter(|r| r["kind"] == "outside_builder") {
        if let Some(path) = row["path"].as_str() {
            out.remove(path);
        }
    }
    // A missing scan can hide any external edit. In that case the end
    // manifest alone proves nothing about ownership. Keep only file records
    // that form an unbroken chain from the job baseline to the final version.
    if records.iter().any(|r| r["kind"] == "outside_builder" && r["unknown_paths"] == true) {
        let mut confirmed = BTreeMap::new();
        for row in records.iter().filter(|r| r["kind"] == "file") {
            let Some(path) = row["path"].as_str() else { continue };
            let expected = confirmed.entry(path).or_insert_with(|| baseline.get(path).map(String::as_str));
            if *expected != row["before_sha256"].as_str() {
                out.remove(path);
            }
            *expected = row["after_sha256"].as_str();
        }
        out.retain(|path, change| confirmed.get(path.as_str()) == Some(&change.after.as_deref()));
    }
    out.into_values().filter(|c| c.before != c.after).collect()
}

fn jobs(fs: &Root) -> io::Result<Vec<JobView>> {
    let dir = fs.path().join(DIR);
    let mut ids: Vec<String> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries.filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".jsonl").map(str::to_string)).filter(|id| valid_job_id(id)).collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    ids.sort();
    let mut out = Vec::new();
    for id in ids {
        if fs.path().join(restored_marker(&id)).exists() {
            continue;
        }
        let read = read(&dir.join(format!("{id}.jsonl")))?;
        let changes = changes_of(&read.records);
        let ended = read.records.iter().any(|r| r["kind"] == "end");
        let open = if ended {
            Vec::new()
        } else {
            open_intents(&read.records).iter().filter(|r| r["effect"] == "files").map(|r| py::str_of(&r["args"]["path"])).collect()
        };
        out.push(JobView { id, records: read.records, changes, open });
    }
    Ok(out)
}

/// The last job, not restored, that changed files (or stopped while changing one).
fn last_job(fs: &Root) -> io::Result<Option<JobView>> {
    Ok(jobs(fs)?.into_iter().rev().find(|j| !j.changes.is_empty() || !j.open.is_empty()))
}

/// The current bytes of a project file: None when absent; Err when it cannot be read safely.
fn current(fs: &Root, path: &str) -> Result<Option<Vec<u8>>, ()> {
    match fs.bytes(path, false, READ_LIMIT) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(FsError::Workspace(earendel_sandbox::WorkspaceError::FileNotFound)) => Ok(None),
        Err(_) => Err(()),
    }
}

fn blob(fs: &Root, digest: &str) -> Option<Vec<u8>> {
    let bytes = fs.bytes(&format!("{BLOBS}/{digest}"), true, READ_LIMIT).ok()?;
    (sha(&bytes) == digest).then_some(bytes)
}

/// The earlier version `digest` of `path` changed by job `job_id`: its blob, or else the file in the
/// job's starting snapshot when that still holds the same bytes (a job stopped before its `end`,
/// whose blobs are made at the end).
fn before_blob(fs: &Root, job_id: &str, path: &str, digest: &str) -> Option<Vec<u8>> {
    blob(fs, digest).or_else(|| {
        let bytes = fs.bytes(&format!("{SNAPSHOTS}/{job_id}/{path}"), true, READ_LIMIT).ok()?;
        (sha(&bytes) == digest).then_some(bytes)
    })
}

/// `str.splitlines(keepends=True)` for `\n` line ends.
fn lines(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(str::to_string).collect()
}

/// The files of the last job, each with a unified diff from its pre-job state to the file now.
pub fn review(root: &Path) -> io::Result<Value> {
    let fs = Root::create(root).map_err(fs_error)?;
    let Some(job) = last_job(&fs)? else {
        return Ok(json!({"job_id": null, "files": [], "restorable": false, "restorable_skipping": false, "changed_outside": [], "open_intents": [],
                         "history": [], "redo": redo_offer(&fs)?}));
    };
    let record = |kind: &str| job.records.iter().find(|r| r["kind"] == kind).cloned().unwrap_or(Value::Null);
    let mut files = Vec::new();
    let mut outside = Vec::new();
    let mut missing = false;
    for change in &job.changes {
        let now = current(&fs, &change.path);
        let now_sha = match &now {
            Ok(Some(bytes)) => Some(sha(bytes)),
            _ => None,
        };
        let changed_outside = now.is_err() || now_sha != change.after;
        if changed_outside {
            outside.push(change.path.clone());
        }
        let before = match &change.before {
            Some(digest) => before_blob(&fs, &job.id, &change.path, digest),
            None => Some(Vec::new()),
        };
        missing |= before.is_none();
        let mut item = obj(vec![
            ("path", json!(change.path)),
            ("op", json!(change.op())),
            ("before_sha256", json!(change.before)),
            ("after_sha256", json!(change.after)),
            ("current_sha256", json!(now_sha)),
            ("changed_outside", json!(changed_outside)),
        ]);
        if let (Some(a), Ok(b)) = (before.as_deref(), now.as_ref()) {
            let (plus, minus, text, truncated) = diff_of(&change.path, a, b.as_deref().unwrap_or_default(), DIFF_LIMIT);
            item.extend(obj(vec![("plus", json!(plus)), ("minus", json!(minus)), ("diff", json!(text)), ("diff_truncated", json!(truncated))]));
        } else {
            item.extend(obj(vec![("plus", Value::Null), ("minus", Value::Null), ("diff", Value::Null), ("diff_truncated", json!(false))]));
        }
        files.push(Value::Object(item));
    }
    let end = record("end");
    Ok(json!({
        "job_id": job.id,
        "started": record("job_start")["t"],
        "ended": end["t"],
        "outcome": if end.is_null() { json!("interrupted") } else { end["outcome"].clone() },
        "request": record("request")["text"],
        "files": files,
        "changed_outside": outside,
        "open_intents": job.open,
        "restorable": outside.is_empty() && job.open.is_empty() && !missing,
        // Files changed outside Arc can be skipped: the others are put back (Hermes study, point 6).
        "restorable_skipping": job.open.is_empty() && !missing && files.len() > outside.len(),
        "history": history(&fs)?,
        "redo": redo_offer(&fs)?,
    }))
}

/// The jobs that can still be undone, newest first: undoing one undoes every newer one first.
const HISTORY_SHOWN: usize = 20;

fn summary_of(job: &JobView) -> Value {
    let record = |kind: &str| job.records.iter().find(|r| r["kind"] == kind).cloned().unwrap_or(Value::Null);
    json!({
        "job_id": job.id,
        "request": record("request")["text"],
        "started": record("job_start")["t"],
        "ended": record("end")["t"],
        "files": job.changes.iter().map(|c| c.path.clone()).collect::<Vec<_>>(),
    })
}

fn history(fs: &Root) -> io::Result<Vec<Value>> {
    Ok(jobs(fs)?.iter().rev().filter(|j| !j.changes.is_empty() || !j.open.is_empty()).take(HISTORY_SHOWN).map(summary_of).collect())
}

/// The restore markers, oldest first: (job id, marker).
fn markers(fs: &Root) -> io::Result<Vec<(String, Value)>> {
    let dir = fs.path().join(DIR);
    let mut out: Vec<(String, Value)> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".restored.json").map(str::to_string))
            .filter(|id| valid_job_id(id))
            .filter_map(|id| {
                let text = std::fs::read_to_string(dir.join(format!("{id}.restored.json"))).ok()?;
                Some((id, serde_json::from_str::<Value>(&text).ok()?))
            })
            .collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    out.sort_by(|a, b| py::str_of(&a.1["t"]).cmp(&py::str_of(&b.1["t"])).then(a.0.cmp(&b.0)));
    Ok(out)
}

/// The last undo, when it can be redone: it kept its snapshot and no job changed files after it.
fn redoable(fs: &Root) -> io::Result<Option<(String, Value)>> {
    let Some((id, marker)) = markers(fs)?.pop() else { return Ok(None) };
    if !marker["redo"].is_array() {
        return Ok(None);
    }
    let newer = jobs(fs)?.iter().any(|j| j.id > id && !j.changes.is_empty());
    Ok((!newer).then_some((id, marker)))
}

fn redo_offer(fs: &Root) -> io::Result<Value> {
    Ok(match redoable(fs)? {
        Some((id, marker)) => json!({
            "job_id": id,
            "request": marker["request"],
            "files": marker["redo"].as_array().map(|rows| rows.iter().map(|r| r["path"].clone()).collect::<Vec<_>>()).unwrap_or_default(),
        }),
        None => Value::Null,
    })
}

/// Store bytes in the blob store; their digest.
fn save_blob(fs: &Root, bytes: &[u8]) -> io::Result<String> {
    let digest = sha(bytes);
    let name = format!("{BLOBS}/{digest}");
    if !fs.path().join(&name).is_file() {
        fs.mkdir(BLOBS).map_err(fs_error)?;
        fs.atomic(&name, bytes, true, 0o600).map_err(fs_error)?;
    }
    Ok(digest)
}

/// Bring the project back to how it was before the last job, through the guarded writer of `ws`
/// (whose own history keeps the job's version of each file). Refused, touching nothing, when
/// `job_id` is not the last job, when a file it changed was changed again outside Arc, when it
/// stopped mid-write, or when a pre-job copy is missing.
pub fn restore(root: &Path, job_id: &str, ws: &mut earendel_sandbox::Workspace) -> Result<Value, Refusal> {
    restore_files(root, job_id, ws, false)
}

/// [`restore`], file by file: with `skip_changed`, the files changed outside Arc after the job are
/// left as they are and listed in `skipped`, and the others are put back. Before any file is
/// written its current version is saved, so the undo can be redone ([`redo`]).
pub fn restore_files(root: &Path, job_id: &str, ws: &mut earendel_sandbox::Workspace, skip_changed: bool) -> Result<Value, Refusal> {
    let io = |e: io::Error| Refusal::Io(e.to_string());
    let fs = Root::create(root).map_err(|e| io(fs_error(e)))?;
    let job = last_job(&fs).map_err(io)?.filter(|j| j.id == job_id).ok_or(Refusal::NotLastJob)?;
    if !job.open.is_empty() {
        return Err(Refusal::OpenIntent(job.open));
    }
    let outside: Vec<String> = job
        .changes
        .iter()
        .filter(|c| match current(&fs, &c.path) {
            Ok(now) => now.as_deref().map(sha) != c.after,
            Err(()) => true,
        })
        .map(|c| c.path.clone())
        .collect();
    if !outside.is_empty() && (!skip_changed || outside.len() == job.changes.len()) {
        return Err(Refusal::ChangedOutside(outside));
    }
    let mut plan: Vec<(&Change, Option<Vec<u8>>)> = Vec::new();
    let mut missing = Vec::new();
    for change in job.changes.iter().filter(|c| !outside.contains(&c.path)) {
        match &change.before {
            None => plan.push((change, None)),
            Some(digest) => match before_blob(&fs, &job.id, &change.path, digest) {
                Some(bytes) => plan.push((change, Some(bytes))),
                None => missing.push(change.path.clone()),
            },
        }
    }
    if !missing.is_empty() {
        return Err(Refusal::SnapshotMissing(missing));
    }
    // The snapshot for redo: what each file is now (the job's version), saved before anything changes.
    let mut redo = Vec::new();
    for (change, _) in &plan {
        if let Some(after) = &change.after {
            let bytes = current(&fs, &change.path).ok().flatten().ok_or_else(|| Refusal::SnapshotMissing(vec![change.path.clone()]))?;
            if save_blob(&fs, &bytes).map_err(io)? != *after {
                return Err(Refusal::ChangedOutside(vec![change.path.clone()]));
            }
        }
        redo.push(json!({"path": change.path, "after": change.after, "before": change.before}));
    }
    let mut restored = Vec::new();
    for (change, bytes) in plan {
        // A source goes back through the guarded writer; a file it does not hold (not text, past
        // its limits, or beside files a command left) is put back byte for byte.
        let done = match &bytes {
            Some(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) => ws.write_file(&change.path, text).map(|_| ()).or_else(|_| ws.restore_bytes(&change.path, Some(bytes))),
                Err(_) => ws.restore_bytes(&change.path, Some(bytes)),
            },
            None if change.after.is_some() => ws.delete_file(&change.path).map(|_| ()).or_else(|_| ws.restore_bytes(&change.path, None)),
            None => Ok(()),
        };
        done.map_err(|e| Refusal::Workspace(e.to_string()))?;
        let op = match (&change.before, &change.after) {
            (None, _) => "removed",
            (_, None) => "recreated",
            _ => "reverted",
        };
        restored.push(json!({"path": change.path, "op": op}));
    }
    let request = job.records.iter().find(|r| r["kind"] == "request").map(|r| r["text"].clone()).unwrap_or(Value::Null);
    let mut marker = json!({"job_id": job.id, "t": now(), "files": restored, "skipped": outside, "redo": redo, "request": request});
    let before = job.records.iter().find(|r| r["kind"] == "memory").map(|r| r["before"].as_str().map(str::to_string));
    if let Some(now) = before.and_then(|before| put_memory(&fs, ws, before.as_deref())) {
        marker["memory"] = json!({"now": now});
    }
    fs.atomic(&restored_marker(&job.id), marker.to_string().as_bytes(), true, 0o600).map_err(|e| io(fs_error(e)))?;
    Ok(json!({"job_id": job.id, "restored": restored, "skipped": outside}))
}

/// Put ARC.md back to the version saved under `digest` (`None`: no ARC.md), keeping the person's
/// current «## Your notes» (their writing, never the job's). Best effort, never a refusal: an
/// undo or redo of the files does not fail on the memory. Returns the digest of what ARC.md was
/// (JSON null: none), for the way back; `None` when nothing was changed.
fn put_memory(fs: &Root, ws: &mut earendel_sandbox::Workspace, digest: Option<&str>) -> Option<Value> {
    use earendel_core::developer_memory::NOTES;
    let target = match digest {
        Some(digest) => Some(String::from_utf8(blob(fs, digest)?).ok()?),
        None => None,
    };
    let now = ws.read_memory().ok()?;
    let notes = now.as_deref().and_then(|text| earendel_core::developer_memory::parse(&json!(text)).ok()).and_then(|p| p["notes"].as_str().map(str::to_string)).unwrap_or_default();
    // The saved version without its own notes, then the person's notes as they are now.
    let mut text = target.map(|t| match t.lines().position(|l| l == NOTES) {
        Some(at) => t.split_inclusive('\n').take(at).collect::<String>().trim_end().to_string() + "\n",
        None => t,
    });
    if !notes.trim().is_empty() {
        let kept = text.take().map(|t| t + "\n").unwrap_or_default();
        text = Some(format!("{kept}{NOTES}\n{notes}\n"));
    }
    if text == now {
        return None;
    }
    let was = match &now {
        Some(now) => json!(save_blob(fs, now.as_bytes()).ok()?),
        None => Value::Null,
    };
    let written = match &text {
        Some(text) => ws.write_memory(Some(text)).is_ok(),
        // No ARC.md before the job: it goes, in view or (a folder the person imported) hidden.
        None => {
            let shown = ws.restore_bytes(earendel_sandbox::workspace::MEMORY_FILE, None).is_ok();
            let hidden = fs
                .parent(earendel_sandbox::workspace::LEGACY_MEMORY_FILE, false, true, |parent, name| {
                    rustix::fs::unlinkat(parent, name, rustix::fs::AtFlags::empty())?;
                    Ok(())
                })
                .is_ok();
            shown || hidden
        }
    };
    written.then_some(was)
}

/// Undo `job_id`, an earlier job, and first every job after it, newest first, each as [`restore_files`]
/// does. `last_job_id` is the newest job the person saw: a newer one means the screen is stale.
/// Stops at the first job that cannot be undone and says which; the jobs undone until then stay
/// undone (each one is a whole step, and each can be redone).
pub fn restore_through(root: &Path, job_id: &str, last_job_id: &str, ws: &mut earendel_sandbox::Workspace, skip_changed: bool) -> Result<Value, Refusal> {
    let io = |e: io::Error| Refusal::Io(e.to_string());
    let fs = Root::create(root).map_err(|e| io(fs_error(e)))?;
    let undoable = history(&fs).map_err(io)?;
    if undoable.first().map(|j| j["job_id"] != json!(last_job_id)).unwrap_or(true) || !undoable.iter().any(|j| j["job_id"] == json!(job_id)) {
        return Err(Refusal::NotLastJob);
    }
    let mut undone: Vec<Value> = Vec::new();
    for job in &undoable {
        let id = py::str_of(&job["job_id"]);
        match restore_files(root, &id, ws, skip_changed) {
            Ok(result) => undone.push(result),
            Err(refusal) if undone.is_empty() => return Err(refusal),
            Err(refusal) => {
                return Ok(json!({"job_id": job_id, "undone": undone, "stopped": {"job_id": id, "reason": refusal.reason(), "paths": refusal.paths()}}));
            }
        }
        if id == job_id {
            break;
        }
    }
    Ok(json!({"job_id": job_id, "undone": undone, "stopped": null}))
}

/// Redo the last undo: the files go back to the job's version, from the snapshot taken before the
/// undo. Refused, touching nothing, when `job_id` is not the last undo, when a job ran after it, or
/// when a file changed since the undo.
pub fn redo(root: &Path, job_id: &str, ws: &mut earendel_sandbox::Workspace) -> Result<Value, Refusal> {
    let io = |e: io::Error| Refusal::Io(e.to_string());
    let fs = Root::create(root).map_err(|e| io(fs_error(e)))?;
    let Some((id, marker)) = markers(&fs).map_err(io)?.pop() else { return Err(Refusal::NothingToRedo) };
    if id != job_id || !marker["redo"].is_array() {
        return Err(Refusal::NothingToRedo);
    }
    if redoable(&fs).map_err(io)?.is_none() {
        return Err(Refusal::NewerJob);
    }
    let rows: Vec<(String, Option<String>, Option<String>)> = marker["redo"]
        .as_array()
        .map(|rows| rows.iter().map(|r| (py::str_of(&r["path"]), r["after"].as_str().map(str::to_string), r["before"].as_str().map(str::to_string))).collect())
        .unwrap_or_default();
    let changed: Vec<String> = rows
        .iter()
        .filter(|(path, _, before)| match current(&fs, path) {
            Ok(now) => now.as_deref().map(sha) != *before,
            Err(()) => true,
        })
        .map(|(path, _, _)| path.clone())
        .collect();
    if !changed.is_empty() {
        return Err(Refusal::ChangedOutside(changed));
    }
    let mut plan = Vec::new();
    let mut missing = Vec::new();
    for (path, after, _) in &rows {
        match after {
            None => plan.push((path, None)),
            Some(digest) => match blob(&fs, digest) {
                Some(bytes) => plan.push((path, Some(bytes))),
                None => missing.push(path.clone()),
            },
        }
    }
    if !missing.is_empty() {
        return Err(Refusal::SnapshotMissing(missing));
    }
    let mut redone = Vec::new();
    for (path, bytes) in plan {
        match &bytes {
            Some(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) => ws.write_file(path, text).map(|_| ()).or_else(|_| ws.restore_bytes(path, Some(bytes))),
                Err(_) => ws.restore_bytes(path, Some(bytes)),
            },
            None => ws.delete_file(path).map(|_| ()).or_else(|_| ws.restore_bytes(path, None)),
        }
        .map_err(|e| Refusal::Workspace(e.to_string()))?;
        redone.push(json!(path));
    }
    if marker["memory"].is_object() {
        put_memory(&fs, ws, marker["memory"]["now"].as_str());
    }
    std::fs::remove_file(fs.path().join(restored_marker(&id))).map_err(|e| io(e))?;
    Ok(json!({"job_id": id, "redone": redone}))
}

mod retention;
pub use retention::{prune, KEEP_BYTES, KEEP_JOBS};

impl From<JobError> for Refusal {
    fn from(e: JobError) -> Refusal {
        Refusal::Workspace(e.message().to_string())
    }
}

#[test]
fn builder_restart_stop_survives_a_broken_journal() {
    // Fault injection on our own disposable descriptor. Simulate a write
    // failure after the private checkpoint was already durable.
    use crate::agent_board::{Board, Stop};
    for scenario in ["stop", "effect", "both"] {
        let root = std::env::temp_dir().canonicalize().unwrap().join(new_job_id());
        std::fs::create_dir(&root).unwrap();
        let j = Arc::new(Journal::start(&root, "test", json!({"chat_id":"job","request":"Build sizes.py"}), &Manifest::new()).unwrap());
        j.intent(1, "delegate", &json!({"kind":"build","files":["sizes.py","tests/test_sizes.py"]}));
        let board = Arc::new(Board::default());
        let agent = board.open("build", "sizes.py", "mock");
        agent.checkpoint(&j, "test-copy");
        let load = || interrupted_snapshot(&root, File::open(j.path()).unwrap(), "job").unwrap();
        assert_eq!(load()["uncertain"], 0);
        j.lock().file = File::open(j.path()).unwrap();
        if scenario == "effect" {
            assert_eq!(j.before_builder_effect().unwrap_err().message(), "builder_checkpoint_unavailable");
            assert!(j.before_builder_effect().is_err(), "retry must remain blocked");
        } else {
            if scenario == "both" {
                // Make the second channel unreachable as well.
                let ticket = root.join(Journal::ticket_path("test-copy").unwrap());
                std::fs::rename(ticket.parent().unwrap(), root.join("held")).unwrap();
            }
            assert_eq!(board.stop(&agent.id), if scenario == "both" { Stop::RestartNotRevoked } else { Stop::Asked });
            assert!(agent.stop_asked());
        }
        let snap = load();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(snap["uncertain"], 1, "{snap}");
        assert!(snap.get("builder_files").is_none());
    }
}
