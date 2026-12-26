//! The window's backup: `earendel-setup backup native|verify|extract|restore`.
//!
//! No Docker and no GnuPG. A copy of the person's data in Application Support/Earendel: Open
//! WebUI's SQLite file and Chroma store (`open-webui`, without its re-creatable `cache` and
//! `static`), the projects (`Projects`), Arc's memory and lessons, the learned skills and the
//! settings files ([`ENTRIES`]; what stays out and why is [`NOT_COPIED`]). Every
//! SQLite file is copied with `VACUUM INTO`, a consistent snapshot even while the chat writes;
//! links and special files are skipped and listed. The copy is packed with macOS's `/usr/bin/tar`
//! and encrypted with AES-256-GCM (ring) into `backups/earendel-<time>.earendel-backup`, 0600.
//!
//! Encryption: the key file `backup.key` (64 hex characters, made once, 0600; also kept by
//! installs from before 0.3.1) is the input of HKDF-SHA256 with a random 32-byte salt per archive. The
//! archive is a header (`EARENDEL-BACKUP\0`, version 1, salt, 7-byte nonce prefix) and chunks of
//! at most 1 MiB, each `u32` length + ciphertext + tag. A chunk's nonce is the prefix, its 32-bit
//! counter and a last-chunk flag (the STREAM construction), and the header is the associated data
//! of every chunk: a changed, reordered, cut or extended archive does not open.
//!
//! Restore ([`restore`]): the archive is opened and checked against its manifest in a private
//! folder first; only then are the services stopped and, for each name of [`ENTRIES`], what is in
//! the support folder moved aside to `backups/before-restore-<time>` (never deleted) and the copy's
//! version moved in. The key: this Mac's `backup.key`, or the key file the person chooses when the
//! copy was made on another Mac ([`RestoreError::NeedsKey`]); a restore never makes a key, and keeps
//! the chosen one as `backup.key` only on a Mac that has none.

use crate::backup;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::hkdf;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Value};
use sha2::Digest;
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const MAGIC: &[u8; 16] = b"EARENDEL-BACKUP\0";
pub const VERSION: u8 = 1;
pub const EXTENSION: &str = "earendel-backup";
/// Archives kept in `backups`; older ones are removed after a new one is written.
pub const KEEP: usize = 14;
const SALT: usize = 32;
const PREFIX: usize = 7;
const HEADER: usize = MAGIC.len() + 1 + SALT + PREFIX;
pub const CHUNK: usize = 1 << 20;
const TAG: usize = 16;
const INFO: &[u8] = b"earendel native backup v1";

/// What is copied, relative to the support folder (missing entries are skipped): the chats (Open
/// WebUI's and Earendel's own), the
/// projects, what Arc remembers and learned (`memory`, `learned`, `learned-skills`, `SkillUsage`),
/// the files Arc's commands made in the chat (`ChatSandboxes`), and every choice the person made
/// (connectors, cloud, Arc, warm-up, language, the model last chosen and the rest).
pub const ENTRIES: [&str; 23] = [
    "open-webui",
    // Earendel's own chat (0.5.0, host/crates/chat): conversations, attachments, session token.
    "chat",
    "Projects",
    "memory",
    "learned",
    "learned-skills",
    "SkillUsage",
    "ChatSandboxes",
    ".env",
    "developer-settings.json",
    "arc-settings.json",
    "model-engine.json",
    "web-search.json",
    "chat-mode",
    "connectors.json",
    "cloud.json",
    "cloud-chats",
    "prewarm-settings.json",
    "language",
    "resident-model",
    // Memory › Instructions for every project: the person's own words every job reads (handle.rs).
    "ARC.md",
    // The person saw the onboarding (chat_v1 `onboarding_marker`, the 0.5 app's marker): a restored
    // Mac does not show the welcome again to someone whose chats and settings came back.
    "onboarding-seen",
    // Which conversations of the chat in Docker came over (docker_chats.rs): none comes twice.
    crate::docker_chats::MARKER,
];

/// Why a store stays out of the copy; the copy dialog names each kind
/// (EarendelWindow.swift `makeBackup`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    /// The archive's own key and files.
    Backup,
    /// Model weights, downloaded tools and packages: downloaded again.
    Downloads,
    /// Logs, diagnostics and check reports.
    Logs,
    /// Keys, sign-ins and approvals bound to this Mac: made, signed or approved again.
    ThisMac,
    /// Running state, caches and files made again at every start.
    MadeAgain,
    /// What an install from before 0.3.1 kept for its chat in Docker: setup brings its
    /// conversations over (docker_chats.rs); the rest stays where it is.
    Docker,
}

/// What the host keeps in the support folder and the backup leaves out on purpose, with why. A
/// test fails when the code (the crates, the Swift app, mac-setup.sh) names one that is in neither list.
pub const NOT_COPIED: [(&str, LeftOut, &str); 52] = [
    ("codex-local", LeftOut::ThisMac, "the private local Codex CLI profile stays on this Mac and is recreated on demand"),
    ("backup.key", LeftOut::Backup, "the archive's own key: it never travels inside the archive"),
    ("backup.lock", LeftOut::Backup, "the running backup's lock"),
    ("backups", LeftOut::Backup, "the archives themselves"),
    ("backup.log", LeftOut::Logs, "the log of the backup scripts of releases before 0.3.1"),
    ("models", LeftOut::Downloads, "model weights: downloaded again"),
    ("pieces", LeftOut::Downloads, "model download parts: downloaded again"),
    ("offline-packages", LeftOut::Downloads, "the package copy of the fenced terminal levels: downloaded again only when Protected or Ask is on"),
    ("toolchains", LeftOut::Downloads, "downloaded toolchains: installed again"),
    ("Tools", LeftOut::Downloads, "downloaded tools: installed again"),
    ("heavy-download.lock", LeftOut::Downloads, "a running download's lock"),
    ("engine", LeftOut::MadeAgain, "the engine's running state"),
    ("cua-driver", LeftOut::ThisMac, "use_app's driver home: its settings and the request for macOS's permissions, which are granted again on each Mac"),
    ("engine-port", LeftOut::MadeAgain, "the port the engine bound (earendel-address): written again at every start"),
    (".engine-port.", LeftOut::MadeAgain, "engine-port while mac-setup.sh writes it: renamed to engine-port at once"),
    ("task-loop.engine-port", LeftOut::MadeAgain, "the engine port the running host was started with: written again at every start"),
    ("Runs", LeftOut::MadeAgain, "the processes of the jobs running now, so the next start ends what a crash left: running state"),
    ("media", LeftOut::MadeAgain, "the media engine's running state and models"),
    ("web-cache.sqlite3", LeftOut::MadeAgain, "a cache of web pages"),
    ("tables", LeftOut::MadeAgain, "a cache of the app's tables"),
    ("session-index.sqlite3", LeftOut::MadeAgain, "the search index: rebuilt from the chat"),
    ("connectors-chat.json", LeftOut::MadeAgain, "written from connectors.json at every start"),
    ("connectors", LeftOut::MadeAgain, "a connector's own working files: made again when it starts"),
    ("scripts", LeftOut::MadeAgain, "the app's support scripts: copied from the app at every start"),
    ("packaging", LeftOut::MadeAgain, "the app's chat files: copied from the app at every start"),
    ("resident.lock", LeftOut::MadeAgain, "the resident model's lock"),
    ("task-loop.pid", LeftOut::MadeAgain, "the running host's process id"),
    ("setup-running", LeftOut::MadeAgain, "the process id of a setup running now (chat_v1 `setup_running`)"),
    ("cloud-usage.json", LeftOut::MadeAgain, "today's cloud spending: it starts again each day"),
    ("primo-accesso.txt", LeftOut::MadeAgain, "the first sign-in note: the account is in .env"),
    ("web-search-key", LeftOut::ThisMac, "a local key made again at start"),
    ("connectors-key", LeftOut::ThisMac, "a local key made again at start"),
    ("session-search-key", LeftOut::ThisMac, "a local key made again at start"),
    ("engine-admin-key", LeftOut::ThisMac, "a local key made again at start"),
    ("engine-cloud-key", LeftOut::ThisMac, "a local key made again at start"),
    ("native-project-access", LeftOut::ThisMac, "this Mac's key to the project sessions: made again"),
    ("chatgpt.json", LeftOut::ThisMac, "the ChatGPT sign-in of this Mac: sign in again"),
    ("external-clients.json", LeftOut::ThisMac, "apps approved on this Mac: approve them again"),
    ("external-clients", LeftOut::ThisMac, "apps' pairing tokens on this Mac: pair them again"),
    ("connectors-egress.jsonl", LeftOut::Logs, "a log of what connectors sent out of this Mac"),
    ("cloud-egress.jsonl", LeftOut::Logs, "a log of what cloud models received from this Mac"),
    ("engine.log", LeftOut::Logs, "a log"),
    ("task-loop.log", LeftOut::Logs, "a log"),
    ("open-webui.log", LeftOut::Logs, "a log"),
    ("resident-model.log", LeftOut::Logs, "a log"),
    ("voice.log", LeftOut::Logs, "a log of voice calls' timings"),
    ("Diagnostics", LeftOut::Logs, "exported diagnostics"),
    ("RuntimeDiagnostics", LeftOut::Logs, "the host's diagnostics"),
    ("Verification", LeftOut::Logs, "the reports of Verifica Earendel"),
    ("docker-compose.yml", LeftOut::Docker, "the earlier chat in Docker"),
    ("data", LeftOut::Docker, "the earlier chat in Docker: its database and files"),
    ("searxng", LeftOut::Docker, "the earlier web search in Docker"),
];
/// A plaintext staging folder older than this was left by a killed run: removed at the next backup.
/// A younger one may belong to a `verify` or `extract` running now (they do not take the lock).
const STALE_WORK: std::time::Duration = std::time::Duration::from_secs(86_400);
/// Inside `open-webui`: re-creatable folders (embedding and speech models, the copied frontend).
const CHAT_SKIP: [&str; 2] = ["cache", "static"];

fn io_err(context: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", context.display())
}

fn derive(ikm: &[u8], salt: &[u8]) -> Result<LessSafeKey, String> {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(ikm);
    let okm = prk.expand(&[INFO], &AES_256_GCM).map_err(|_| "key derivation failed")?;
    Ok(LessSafeKey::new(UnboundKey::from(okm)))
}

fn nonce(prefix: &[u8], counter: u32, last: bool) -> Nonce {
    let mut bytes = [0u8; 12];
    bytes[..PREFIX].copy_from_slice(prefix);
    bytes[PREFIX..PREFIX + 4].copy_from_slice(&counter.to_be_bytes());
    bytes[11] = u8::from(last);
    Nonce::assume_unique_for_key(bytes)
}

/// Up to `n` bytes; fewer only at the end of the input.
fn read_up_to(input: &mut impl Read, n: usize) -> std::io::Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(n);
    input.take(n as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

/// Encrypts `input` into `out` with a key derived from `ikm`.
pub fn encrypt(ikm: &[u8], mut input: impl Read, mut out: impl Write) -> Result<(), String> {
    let rng = SystemRandom::new();
    let mut salt = [0u8; SALT];
    let mut prefix = [0u8; PREFIX];
    rng.fill(&mut salt).map_err(|_| "no random bytes")?;
    rng.fill(&mut prefix).map_err(|_| "no random bytes")?;
    let mut header = Vec::with_capacity(HEADER);
    header.extend_from_slice(MAGIC);
    header.push(VERSION);
    header.extend_from_slice(&salt);
    header.extend_from_slice(&prefix);
    out.write_all(&header).map_err(|e| e.to_string())?;
    let key = derive(ikm, &salt)?;
    let mut counter: u32 = 0;
    let mut current = read_up_to(&mut input, CHUNK).map_err(|e| e.to_string())?;
    loop {
        let next = if current.len() == CHUNK { read_up_to(&mut input, CHUNK).map_err(|e| e.to_string())? } else { Vec::new() };
        let last = next.is_empty();
        let mut sealed = current;
        key.seal_in_place_append_tag(nonce(&prefix, counter, last), Aad::from(&header), &mut sealed).map_err(|_| "encryption failed")?;
        out.write_all(&(sealed.len() as u32).to_be_bytes()).map_err(|e| e.to_string())?;
        out.write_all(&sealed).map_err(|e| e.to_string())?;
        if last {
            break;
        }
        counter = counter.checked_add(1).ok_or("archive too large")?;
        current = next;
    }
    out.flush().map_err(|e| e.to_string())
}

/// Decrypts what [`encrypt`] wrote; any change, cut or extra byte is an error.
pub fn decrypt(ikm: &[u8], mut input: impl Read, mut out: impl Write) -> Result<(), String> {
    let refused = || "the archive is damaged or was made with another key".to_string();
    let header = read_up_to(&mut input, HEADER).map_err(|e| e.to_string())?;
    if header.len() != HEADER || &header[..MAGIC.len()] != MAGIC {
        return Err("not an Earendel backup".into());
    }
    if header[MAGIC.len()] != VERSION {
        return Err(format!("unknown backup version {}", header[MAGIC.len()]));
    }
    let salt = &header[MAGIC.len() + 1..MAGIC.len() + 1 + SALT];
    let prefix = header[HEADER - PREFIX..].to_vec();
    let key = derive(ikm, salt)?;
    let mut counter: u32 = 0;
    loop {
        let length = read_up_to(&mut input, 4).map_err(|e| e.to_string())?;
        if length.len() != 4 {
            return Err(refused());
        }
        let length = u32::from_be_bytes([length[0], length[1], length[2], length[3]]) as usize;
        if !(TAG..=CHUNK + TAG).contains(&length) {
            return Err(refused());
        }
        let sealed = read_up_to(&mut input, length).map_err(|e| e.to_string())?;
        if sealed.len() != length {
            return Err(refused());
        }
        let mut last = false;
        let mut plain = sealed.clone();
        let opened = match key.open_in_place(nonce(&prefix, counter, false), Aad::from(&header), &mut plain) {
            Ok(text) => text.len(),
            Err(_) => {
                plain = sealed;
                last = true;
                key.open_in_place(nonce(&prefix, counter, true), Aad::from(&header), &mut plain).map_err(|_| refused())?.len()
            }
        };
        out.write_all(&plain[..opened]).map_err(|e| e.to_string())?;
        if last {
            let mut extra = [0u8; 1];
            if input.read(&mut extra).map_err(|e| e.to_string())? != 0 {
                return Err(refused());
            }
            return out.flush().map_err(|e| e.to_string());
        }
        counter = counter.checked_add(1).ok_or_else(refused)?;
    }
}

/// The key material: `backup.key`, made on first use (random, 64 hex characters, 0600).
pub fn key(support: &Path) -> Result<Vec<u8>, String> {
    let path = support.join("backup.key");
    if key_absent(&path) {
        let mut raw = [0u8; 32];
        SystemRandom::new().fill(&mut raw).map_err(|_| "no random bytes")?;
        let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        install_key(&path, hex.as_bytes())?;
    }
    let text = std::fs::read_to_string(&path).map_err(|e| io_err(&path, e))?;
    let material = text.trim().as_bytes().to_vec();
    if material.len() < 32 {
        return Err(format!("{}: the key is too short", path.display()));
    }
    Ok(material)
}

/// No key in `path`: no file, or one that holds only blanks (a write cut short before the key was
/// made whole left it so). Such a file never made a copy: no archive opens with it.
fn key_absent(path: &Path) -> bool {
    match std::fs::read(path) {
        Ok(bytes) => bytes.iter().all(u8::is_ascii_whitespace),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Writes `material` as the key file `path` (0600) whole or not at all: into `backup.key.new` first,
/// synced, then linked into place where there is no key ([`key_absent`]; an empty file goes). A
/// failure leaves no file behind. `false`: a key appeared there meanwhile, and it stays.
fn install_key(path: &Path, material: &[u8]) -> Result<bool, String> {
    let tmp = path.with_file_name("backup.key.new");
    let _ = std::fs::remove_file(&tmp);
    let written = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        file.write_all(material)?;
        file.write_all(b"\n")?;
        file.sync_all()
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: the key could not be written", io_err(&tmp, e)));
    }
    if path.exists() && key_absent(path) {
        let _ = std::fs::remove_file(path);
    }
    let linked = std::fs::hard_link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(format!("{}: the key could not be written", io_err(path, e))),
    }
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| io_err(path, e))?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf).map_err(|e| io_err(path, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn is_sqlite(path: &Path) -> bool {
    let mut head = [0u8; 16];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"SQLite format 3\0"
}

/// A consistent copy of a SQLite file, even while another process writes it.
fn snapshot(source: &Path, target: &Path) -> Result<(), String> {
    let db = rusqlite::Connection::open_with_flags(source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| format!("{}: {e}", source.display()))?;
    db.busy_timeout(std::time::Duration::from_secs(30)).map_err(|e| e.to_string())?;
    db.execute("VACUUM INTO ?1", [target.to_string_lossy()]).map_err(|e| format!("{}: {e}", source.display()))?;
    Ok(())
}

/// [`snapshot`], or `Ok(false)` when the file went away before or during it (a running job removed
/// it): skipped like any other file that went away.
fn snapshot_or_gone(source: &Path, target: &Path) -> Result<bool, String> {
    match snapshot(source, target) {
        Ok(()) => Ok(true),
        Err(_) if !source.exists() => {
            let _ = std::fs::remove_file(target);
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

struct Staged {
    files: Vec<Value>,
    skipped: Vec<String>,
}

/// A file a running job removed between the folder listing and the copy: listed as skipped.
fn gone(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::NotFound
}

fn stage(source: &Path, target: &Path, relative: &str, staged: &mut Staged) -> Result<(), String> {
    let meta = match std::fs::symlink_metadata(source) {
        Ok(meta) => meta,
        Err(e) if gone(&e) => {
            staged.skipped.push(relative.to_string());
            return Ok(());
        }
        Err(e) => return Err(io_err(source, e)),
    };
    if meta.is_dir() {
        std::fs::create_dir_all(target).map_err(|e| io_err(target, e))?;
        let mut entries: Vec<_> = match std::fs::read_dir(source) {
            Ok(listing) => listing.flatten().collect(),
            Err(e) if gone(&e) => {
                staged.skipped.push(relative.to_string());
                return Ok(());
            }
            Err(e) => return Err(io_err(source, e)),
        };
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if relative == "open-webui" && CHAT_SKIP.contains(&name.as_str()) {
                continue;
            }
            // VACUUM INTO includes this database's journal. Project files with the same
            // suffix are ordinary data, as are pid files outside the native chat's runtime.
            if relative == "open-webui" && name == "open-webui.pid" {
                continue;
            }
            let sidecar_of = ["-wal", "-shm", "-journal"].iter().find_map(|suffix| name.strip_suffix(suffix));
            if let Some(database) = sidecar_of {
                let db = source.join(database);
                if entry.file_type().is_ok_and(|kind| kind.is_file())
                    && std::fs::symlink_metadata(&db).is_ok_and(|m| m.is_file())
                    && is_sqlite(&db)
                {
                    continue;
                }
            }
            stage(&entry.path(), &target.join(&name), &format!("{relative}/{name}"), staged)?;
        }
        return Ok(());
    }
    if !meta.is_file() {
        staged.skipped.push(relative.to_string());
        return Ok(());
    }
    if is_sqlite(source) {
        if !snapshot_or_gone(source, target)? {
            staged.skipped.push(relative.to_string());
            return Ok(());
        }
    } else if let Err(e) = std::fs::copy(source, target) {
        if gone(&e) && !source.exists() {
            let _ = std::fs::remove_file(target);
            staged.skipped.push(relative.to_string());
            return Ok(());
        }
        return Err(io_err(source, e));
    }
    let bytes = std::fs::metadata(target).map_err(|e| io_err(target, e))?.len();
    staged.files.push(json!({"path": relative, "bytes": bytes, "sha256": sha256_file(target)?}));
    Ok(())
}

/// The lock folder `backup.lock` (the name the backup scripts of releases before 0.3.1 also took):
/// one backup at a time.
struct Lock(PathBuf);

impl Lock {
    fn take(support: &Path) -> Result<Lock, String> {
        let dir = support.join("backup.lock");
        for _ in 0..2 {
            match std::fs::create_dir(&dir) {
                Ok(()) => {
                    std::fs::write(dir.join("pid"), format!("{}\n", std::process::id())).map_err(|e| io_err(&dir, e))?;
                    return Ok(Lock(dir));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let pid = std::fs::read_to_string(dir.join("pid")).ok().and_then(|t| t.trim().parse::<i32>().ok());
                    if pid.is_some_and(|p| p > 0 && unsafe { libc::kill(p, 0) } == 0) {
                        return Err("Una copia è già in corso.".into());
                    }
                    // A lock left by a backup that is gone: only its own pid file is inside.
                    let _ = std::fs::remove_file(dir.join("pid"));
                    let _ = std::fs::remove_dir(&dir);
                }
                Err(e) => return Err(io_err(&dir, e)),
            }
        }
        Err("Una copia è già in corso.".into())
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join("pid"));
        let _ = std::fs::remove_dir(&self.0);
    }
}

/// A private folder under `backups` for this run; removed when dropped (it holds plaintext).
struct Work(PathBuf);

impl Work {
    fn new(backups: &Path) -> Result<Work, String> {
        let dir = backups.join(format!(".work-{}", earendel_host::resident_model::io::uuid4_hex()));
        std::fs::create_dir(&dir).map_err(|e| io_err(&dir, e))?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| io_err(&dir, e))?;
        Ok(Work(dir))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn private_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| io_err(path, e))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(|e| io_err(path, e))
}

/// Removes the `.work-*` staging folders in `backups` older than [`STALE_WORK`]: plaintext a killed
/// backup, verify or extract left behind (their `Drop` never ran).
fn sweep_stale_work(backups: &Path) {
    let Ok(listing) = std::fs::read_dir(backups) else { return };
    for entry in listing.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let old = entry.metadata().ok().filter(|m| m.is_dir()).and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > STALE_WORK);
        if name.starts_with(".work-") && old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// The archives in `backups`, oldest first.
pub fn archives(backups: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(backups)
        .map(|d| d.flatten().map(|e| e.path()).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|p: &PathBuf| {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            name.starts_with("earendel-") && name.ends_with(&format!(".{EXTENSION}"))
        })
        .collect();
    found.sort();
    found
}

/// Makes the archive; `stamp` names it (`YYYYMMDD-HHMMSS`). Returns its path.
pub fn backup(support: &Path, stamp: &str) -> Result<PathBuf, String> {
    backup_counted(support, stamp).map(|(path, _)| path)
}

/// [`backup`] with what was skipped (links, special files, files that went away during the copy).
pub fn backup_counted(support: &Path, stamp: &str) -> Result<(PathBuf, Vec<String>), String> {
    let _lock = Lock::take(support)?;
    let ikm = key(support)?;
    let backups = support.join("backups");
    private_dir(&backups)?;
    sweep_stale_work(&backups);
    let work = Work::new(&backups)?;
    let tree = work.0.join("earendel");
    private_dir(&tree)?;
    let mut staged = Staged { files: Vec::new(), skipped: Vec::new() };
    for entry in ENTRIES {
        let source = support.join(entry);
        if std::fs::symlink_metadata(&source).is_ok() {
            stage(&source, &tree.join(entry), entry, &mut staged)?;
        }
    }
    // `entries`: the names this copy holds the whole of, even when empty here (restore swaps only these).
    let manifest = json!({"format": "earendel-native-backup", "version": VERSION, "created": stamp, "entries": ENTRIES,
                          "files": staged.files, "skipped": staged.skipped});
    std::fs::write(tree.join("manifest.json"), serde_json::to_vec_pretty(&manifest).unwrap_or_default()).map_err(|e| io_err(&tree, e))?;
    let target = backups.join(format!("earendel-{stamp}.{EXTENSION}"));
    let partial = backups.join(format!(".earendel-{stamp}.{EXTENSION}.partial"));
    let out = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&partial).map_err(|e| io_err(&partial, e))?;
    let mut child = Command::new("/usr/bin/tar")
        .args(["--no-mac-metadata", "--no-xattrs", "-c", "-f", "-", "-C"])
        .arg(&work.0)
        .arg("earendel")
        .env_clear()
        .env("COPYFILE_DISABLE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("/usr/bin/tar: {e}"))?;
    let stdout = child.stdout.take().ok_or("tar gave no output")?;
    let sealed = encrypt(&ikm, stdout, std::io::BufWriter::new(out));
    let status = child.wait_with_output().map_err(|e| format!("/usr/bin/tar: {e}"))?;
    if let Err(e) = sealed.and_then(|()| {
        if status.status.success() { Ok(()) } else { Err(format!("/usr/bin/tar: {}", String::from_utf8_lossy(&status.stderr).trim())) }
    }) {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    std::fs::rename(&partial, &target).map_err(|e| io_err(&target, e))?;
    let all = archives(&backups);
    for old in all.iter().take(all.len().saturating_sub(KEEP)) {
        let _ = std::fs::remove_file(old);
    }
    Ok((target, staged.skipped))
}

/// Opens `archive` into `dest` (a new or empty folder) and checks every file against the
/// manifest. Returns the number of files.
pub fn extract(archive: &Path, support: &Path, dest: &Path) -> Result<usize, String> {
    let ikm = key(support)?;
    open_checked(&ikm, archive, support, dest)
}

/// [`extract`] with the key material given.
fn open_checked(ikm: &[u8], archive: &Path, support: &Path, dest: &Path) -> Result<usize, String> {
    if dest.exists() && std::fs::read_dir(dest).map(|mut d| d.next().is_some()).unwrap_or(true) {
        return Err(format!("{} is not empty", dest.display()));
    }
    let backups = support.join("backups");
    private_dir(&backups)?;
    let work = Work::new(&backups)?;
    let tar = work.0.join("archive.tar");
    {
        let input = std::fs::File::open(archive).map_err(|e| io_err(archive, e))?;
        let out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tar).map_err(|e| io_err(&tar, e))?;
        decrypt(ikm, std::io::BufReader::new(input), std::io::BufWriter::new(out))?;
    }
    private_dir(dest)?;
    backup::extract(&tar, dest, false).map_err(|e| e.message.clone())?;
    let root = dest.join("earendel");
    let manifest: Value = serde_json::from_slice(&std::fs::read(root.join("manifest.json")).map_err(|e| io_err(&root, e))?).map_err(|e| e.to_string())?;
    let files = manifest["files"].as_array().ok_or("the manifest lists no files")?;
    for row in files {
        let relative = row["path"].as_str().ok_or("a manifest row without a path")?;
        let path = root.join(relative);
        let bytes = std::fs::metadata(&path).map_err(|e| io_err(&path, e))?.len();
        if Some(bytes) != row["bytes"].as_u64() || Some(sha256_file(&path)?.as_str()) != row["sha256"].as_str() {
            return Err(format!("{relative} does not match the manifest"));
        }
    }
    Ok(files.len())
}

/// Opens `archive` in a private temporary folder, checks it, removes the folder.
pub fn verify(archive: &Path, support: &Path) -> Result<usize, String> {
    let backups = support.join("backups");
    private_dir(&backups)?;
    let work = Work::new(&backups)?;
    extract(archive, support, &work.0.join("open"))
}

/// One line per kind of [`LeftOut`], as the copy dialog says it (Italian; the app translates it).
pub fn left_out_lines() -> Vec<(LeftOut, &'static str)> {
    vec![
        (LeftOut::Downloads, "i modelli e gli strumenti scaricati: si scaricano di nuovo"),
        (LeftOut::Backup, "la chiave della copia, backup.key: tienila a parte, senza di lei la copia non si apre su un altro Mac"),
        (LeftOut::ThisMac, "le chiavi e gli accessi di questo Mac (l'accesso a ChatGPT, le app approvate): si rifanno"),
        (LeftOut::Logs, "i registri e le diagnosi"),
        (LeftOut::MadeAgain, "cache e file che Earendel rifà a ogni avvio"),
        (LeftOut::Docker, "la vecchia chat in Docker, che l'avvio porta nella chat"),
    ]
}

/// Why a restore did not happen. Nothing in the support folder changed.
#[derive(Debug, Clone, PartialEq)]
pub enum RestoreError {
    /// The archive does not open with this Mac's key (made on another Mac, or damaged) or there is
    /// no key: the person chooses the `backup.key` of the Mac that made it.
    NeedsKey(String),
    /// Before the services were stopped.
    Failed(String),
    /// After the services were stopped (everything moved is back): the app starts them again.
    FailedAfterStop(String),
}

impl RestoreError {
    pub fn message(&self) -> &str {
        match self {
            RestoreError::NeedsKey(m) | RestoreError::Failed(m) | RestoreError::FailedAfterStop(m) => m,
        }
    }
}

/// What a restore did.
#[derive(Debug, Clone, PartialEq)]
pub struct Restored {
    pub files: usize,
    /// Where what was in the support folder went (never deleted).
    pub aside: PathBuf,
    /// The chosen key file became this Mac's `backup.key` (it had none).
    pub key_installed: bool,
}

const NEEDS_KEY: &str = "Questa copia non si apre con la chiave di questo Mac: è stata fatta su un altro Mac, o è danneggiata. Scegli il file backup.key del Mac che l'ha fatta.";

/// Key material from a key file (64 hex characters, as [`key`] writes them).
fn key_from(path: &Path) -> Result<Vec<u8>, RestoreError> {
    let text = std::fs::read_to_string(path).map_err(|e| RestoreError::Failed(io_err(path, e)))?;
    let material = text.trim().as_bytes().to_vec();
    if material.len() < 32 {
        return Err(RestoreError::NeedsKey(NEEDS_KEY.into()));
    }
    Ok(material)
}

/// Not an archive Earendel made.
const NOT_A_BACKUP: &str = "Questo file non è una copia di Earendel: scegli un file .earendel-backup.";

/// Puts the copy in `archive` back into `support`. The archive is opened with `key_file` (a key
/// brought from the Mac that made it) or this Mac's `backup.key`, and checked against its manifest
/// in a private folder; then `stop` stops the services that hold the chat's files, and for each
/// name of [`ENTRIES`] what is in `support` goes to `backups/before-restore-<stamp>` and the copy's
/// version comes in. A failure before the swap changes nothing; one during it puts back what moved.
pub fn restore(archive: &Path, support: &Path, key_file: Option<&Path>, stamp: &str, stop: impl FnOnce() -> Result<(), RestoreError>) -> Result<Restored, RestoreError> {
    restore_with(archive, support, key_file, stamp, stop, |from, to| std::fs::rename(from, to))
}

/// [`restore`] with the swap's `rename` (a test makes one fail).
fn restore_with(
    archive: &Path,
    support: &Path,
    key_file: Option<&Path>,
    stamp: &str,
    stop: impl FnOnce() -> Result<(), RestoreError>,
    rename: impl Fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<Restored, RestoreError> {
    let failed = RestoreError::Failed;
    // GnuPG's symmetric AES256 packet in the 0.3.0 backup (also after the file is renamed).
    // Check before taking the lock or asking for a native key on a new Mac.
    let mut packet = [0u8; 5];
    let mut file = std::fs::File::open(archive).map_err(|e| failed(io_err(archive, e)))?;
    if file.read_exact(&mut packet).is_ok() && matches!(packet, [0x8c | 0xc3, 13, 4, 9, 3]) {
        return Err(failed(earendel_i18n::pick(
            "Su un Mac di recupero con Docker, GnuPG ed Earendel 0.3.0 avviato, apri in Terminale ~/Library/Application Support/Earendel, metti lì il backup.key originale e un file VERSION contenente 0.3.0, esegui ./scripts/restore.sh --yes con il percorso completo della copia e apri Earendel 0.3.1 con Docker attivo per importare le conversazioni; impostazioni, allegati e indici dei documenti restano nell’installazione 0.3.0.",
            "On a recovery Mac running Docker, GnuPG and Earendel 0.3.0, open ~/Library/Application Support/Earendel in Terminal, put the original backup.key and a VERSION file containing 0.3.0 there, run ./scripts/restore.sh --yes with the full archive path, then open Earendel 0.3.1 with Docker running to import the conversations; settings, attachments and document indexes stay in the 0.3.0 installation.",
        ).into()));
    }
    let _lock = Lock::take(support).map_err(failed)?;
    let own = support.join("backup.key");
    let ikm = match key_file {
        Some(path) => key_from(path)?,
        None if own.exists() => key_from(&own)?,
        None => return Err(RestoreError::NeedsKey(NEEDS_KEY.into())),
    };
    let backups = support.join("backups");
    private_dir(&backups).map_err(failed)?;
    let work = Work::new(&backups).map_err(failed)?;
    let opened = work.0.join("open");
    let files = open_checked(&ikm, archive, support, &opened).map_err(|e| {
        if e.contains("another key") {
            RestoreError::NeedsKey(NEEDS_KEY.into())
        } else if e.contains("not an Earendel backup") || e.contains("unknown backup version") {
            RestoreError::Failed(NOT_A_BACKUP.into())
        } else if let Some(name) = e.strip_suffix(" does not match the manifest") {
            RestoreError::Failed(format!("La copia è danneggiata: {name} non corrisponde al suo elenco dei file."))
        } else {
            RestoreError::Failed(e)
        }
    })?;
    let root = opened.join("earendel");
    let names = restored_names(&root);
    stop()?;
    // From here the services are down: a failure says so, so the app brings them back.
    let after_stop = RestoreError::FailedAfterStop;
    // The carried key becomes this Mac's (it has none) before anything moves, written whole: a key
    // that cannot be written stops the restore with nothing changed, and any later failure takes
    // it back, so "nothing was changed" is always true.
    let key_installed = match key_file {
        Some(_) if key_absent(&own) => install_key(&own, &ikm).map_err(after_stop)?,
        _ => false,
    };
    let undo = |e: String| {
        if key_installed {
            let _ = std::fs::remove_file(&own);
        }
        after_stop(e)
    };
    let aside = backups.join(format!("before-restore-{stamp}"));
    std::fs::create_dir(&aside).map_err(|e| undo(io_err(&aside, e)))?;
    if let Err(e) = std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o700)) {
        let _ = std::fs::remove_dir(&aside);
        return Err(undo(io_err(&aside, e)));
    }
    if let Err(e) = swap(support, &aside, &root, &names, rename) {
        let _ = std::fs::remove_dir(&aside);
        return Err(undo(e));
    }
    Ok(Restored { files, aside, key_installed })
}

/// The names a restore puts back: the ones the archive's manifest says it copied (`entries`), or,
/// in an archive made before the manifest listed them, the ones it holds. Only names of
/// [`ENTRIES`]: a store the archive never copied stays as it is on this Mac (an archive of 8 names
/// would otherwise set the memory, the lessons and the settings aside with nothing in their place).
fn restored_names(root: &Path) -> Vec<&'static str> {
    let manifest: Value = std::fs::read(root.join("manifest.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    match manifest["entries"].as_array() {
        Some(listed) => ENTRIES.iter().copied().filter(|n| listed.iter().any(|l| l.as_str() == Some(n))).collect(),
        None => ENTRIES.iter().copied().filter(|n| std::fs::symlink_metadata(root.join(n)).is_ok()).collect(),
    }
}

/// For each of `names`: what is in `support` goes to `aside`, the copy's version (in `root`) comes
/// in. The chat's re-creatable folders ([`CHAT_SKIP`], never in an archive) stay with the chat on
/// this Mac. A move that fails puts back every move made, in reverse; `rename` is `std::fs::rename`
/// (a test makes one fail).
fn swap(support: &Path, aside: &Path, root: &Path, names: &[&str], rename: impl Fn(&Path, &Path) -> std::io::Result<()>) -> Result<(), String> {
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut step = |from: PathBuf, to: PathBuf| -> Result<(), String> {
        rename(&from, &to).map_err(|e| io_err(&from, e))?;
        moved.push((from, to));
        Ok(())
    };
    let mut run = || -> Result<(), String> {
        for name in names {
            let (live, kept, copy) = (support.join(name), aside.join(name), root.join(name));
            if std::fs::symlink_metadata(&live).is_ok() {
                step(live.clone(), kept)?;
            }
            if std::fs::symlink_metadata(&copy).is_ok() {
                step(copy, live)?;
            }
        }
        if names.contains(&"open-webui") && support.join("open-webui").is_dir() {
            for skip in CHAT_SKIP {
                let (kept, live) = (aside.join("open-webui").join(skip), support.join("open-webui").join(skip));
                if kept.exists() && !live.exists() {
                    step(kept, live)?;
                }
            }
        }
        Ok(())
    };
    let outcome = run();
    if outcome.is_err() {
        for (from, to) in moved.iter().rev() {
            let _ = std::fs::rename(to, from);
        }
    }
    outcome
}

/// Stops what holds the chat's files before a restore: the host on 47321 (`earendel-host`) and the
/// chat it runs on 47322 (Open WebUI's `serve.py`), each only when it is Earendel's own; waits up to
/// 40 s for them to go. Another program on those ports stops the restore before anything stops.
fn stop_services(support: &Path, services: &[(u16, &str)]) -> Result<(), RestoreError> {
    let listeners = |port: u16| -> Vec<(i32, String)> {
        let out = Command::new("/usr/sbin/lsof").args(["-nP", "-t", &format!("-iTCP:{port}"), "-sTCP:LISTEN"]).output();
        let pids: Vec<i32> = out.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect()).unwrap_or_default();
        pids.into_iter()
            .map(|pid| {
                let args = Command::new("/bin/ps").args(["-p", &pid.to_string(), "-o", "args="]).output();
                (pid, args.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default())
            })
            .filter(|(_, args)| !args.is_empty())
            .collect()
    };
    let ours = |args: &str| args.contains("earendel-host") || args.contains("open-webui") || args.contains("open_webui");
    // Every listener is looked at before any is stopped: another program on either port stops the
    // restore with both services still running.
    let mut found = Vec::new();
    for &(port, pid_file) in services {
        let recorded = std::fs::read_to_string(support.join(pid_file)).ok().and_then(|s| s.trim().parse::<i32>().ok());
        for (pid, args) in listeners(port) {
            // A command line can mention open-webui simply because the program is reading its files.
            if Some(pid) != recorded || !ours(&args) {
                return Err(RestoreError::Failed(format!("La porta {port} è usata da un altro programma ({args}, pid {pid}): chiudilo e riprova il ripristino.")));
            }
            found.push(pid);
        }
    }
    for pid in found {
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    for _ in 0..160 {
        if services.iter().all(|(port, _)| listeners(*port).is_empty()) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err(RestoreError::FailedAfterStop("Il servizio locale di Earendel non si è fermato: esci da Earendel e riprova il ripristino.".into()))
}

fn stamp() -> String {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&now, &mut tm) };
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

fn support_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/Earendel")
}

/// Exit status of `backup restore` when the archive needs the key of the Mac that made it.
pub const EXIT_NEEDS_KEY: i32 = 3;

/// `earendel-setup backup native | verify ARCHIVE | extract ARCHIVE DEST | restore ARCHIVE [KEYFILE]
/// | left-out`.
pub fn cli(args: &[String]) -> i32 {
    let support = support_dir();
    cli_in(args, &support, || stop_services(&support, &[(47321, "task-loop.pid"), (47322, "open-webui/open-webui.pid")]))
}

fn cli_in(args: &[String], support: &Path, stop: impl FnOnce() -> Result<(), RestoreError>) -> i32 {
    let outcome = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        // `backup:` is the line the app reads; `skipped:` how many files were not copied (links,
        // special files, files that went away during the copy).
        ["native"] => backup_counted(support, &stamp()).map(|(p, skipped)| format!("backup: {}\nskipped: {}", p.display(), skipped.len())),
        ["verify", archive] => verify(Path::new(archive), support).map(|n| format!("backup ok: {n} files")),
        ["extract", archive, dest] => extract(Path::new(archive), support, Path::new(dest)).map(|n| format!("extracted: {n} files")),
        ["left-out"] => Ok(left_out_lines().iter().map(|(_, line)| *line).collect::<Vec<_>>().join("\n")),
        ["restore", archive, rest @ ..] if rest.len() <= 1 => {
            match restore(Path::new(archive), support, rest.first().map(Path::new), &stamp(), stop) {
                Ok(done) => Ok(format!("restored: {} files\naside: {}\nkey: {}", done.files, done.aside.display(), if done.key_installed { "installed" } else { "kept" })),
                Err(RestoreError::NeedsKey(message)) => {
                    eprintln!("{message}");
                    return EXIT_NEEDS_KEY;
                }
                Err(RestoreError::Failed(message)) => Err(message),
                // The app starts the services again on this line.
                Err(RestoreError::FailedAfterStop(message)) => Err(format!("services: stopped\n{message}")),
            }
        }
        _ => {
            eprintln!("usage: earendel-setup backup native | verify ARCHIVE | extract ARCHIVE DEST | restore ARCHIVE [KEYFILE] | left-out");
            return 2;
        }
    };
    match outcome {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

#[cfg(test)]
mod tests;
