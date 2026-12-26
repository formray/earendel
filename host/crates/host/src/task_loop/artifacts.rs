//! The app's Artifacts page: what Arc delivered across sessions, from the host's job receipts and,
//! for the local person, the new chat's delivered jobs (6d's G4: in 0.6.0 every job is a v1 job,
//! kept in the chat's store with no receipt; [`chat_deliveries`]).
//!
//! Only a `verified_build` receipt, or a v1 job delivered, makes a project's files artifacts; chat text never does
//! (Hermes reads them out of messages, `output/hermes-ui-tour/RAPPORTO-sorgenti.md` §7). Every
//! file is reached from the account folder by `O_NOFOLLOW` descriptors, so a link anywhere in a
//! project (written by model code) is never listed, read or copied.
//!
//! - `GET /earendel/artifacts` → `{"artifacts": [row]}`, row from [`list`] plus `chat_title`
//! - `GET /earendel/artifacts/{id}/content` → the file's bytes, for the page's preview
//! - `POST /earendel/artifacts/{id}/desktop` → a copy on the Desktop, never over another file
//! - `POST /earendel/artifacts/{id}/live` → `{"url"}`: a web page's project served file by file as the
//!   page asks (node_modules included) on a private 127.0.0.1 port, for the app's live preview with console;
//!   one at a time, replaced by the next, stopped by `POST /earendel/artifacts/live/stop` or after
//!   [`LIVE_TTL`]
//! - `POST /earendel/artifacts/{assignment}/delegated/{chat}`: only the local chat can open
//!   its applied proposal. Serves a static snapshot, never the project or a project server.
//!
//! Only the native app reaches them (`capabilities::refusal`): a local Host, no browser Origin or
//! Sec-Fetch-Site, and a Bearer login; a cookie is never accepted. Project files are model-written:
//! served on the chat's origin with the chat's cookie, a page's scripts would run as the signed-in
//! person, so a content reply is also a sandboxed download (CSP sandbox, nosniff, attachment).
//! The Python host has none of these routes: the app shows the page as unavailable on 404.

use crate::language::{tr, trf};
use super::http::reply_json;
use super::services::{projects_dir, Writer};
use super::state::Host;
use super::view::{self, dumps, Headers};
use super::{Fail, Res};
use earendel_core::py::get;
use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

mod service;

pub const ARTIFACTS: &str = "/earendel/artifacts";

/// Receipts read per listing, newest first (as the sidebar).
const RECEIPTS_READ: usize = 400;
const RECEIPT_BYTES: u64 = 1024 * 1024;
const MAX_DEPTH: usize = 6;
/// Directory entries looked at per project, and rows per listing.
const MAX_VISITS: usize = 4000;
const MAX_ROWS: usize = 2000;
/// A text file larger than this is listed but not previewed as text.
const TEXT_PREVIEW_BYTES: u64 = 1024 * 1024;
const CONTENT_BYTES: u64 = 32 * 1024 * 1024;
const COPY_BYTES: u64 = 1024 * 1024 * 1024;
/// A live preview stops after this long.
pub const LIVE_TTL: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Folders that hold caches or host state, never something a person asked for.
const SKIPPED: &[&str] = &["target", "node_modules", "__pycache__", "venv", "build/web-check", "build/checker-in", "build/checker-run"];
const IMAGES: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "ico", "svg"];
const DOCUMENTS: &[&str] = &["pdf", "md", "markdown", "txt", "csv", "tsv", "rtf", "docx", "xlsx", "pptx", "odt", "ods", "odp"];
const SCRIPTS: &[&str] = &["py", "js", "mjs", "cjs", "sh", "command", "rb", "pl"];
const TEXTS: &[&str] = &[
    "txt", "md", "markdown", "csv", "tsv", "json", "py", "js", "mjs", "cjs", "ts", "rs", "toml", "yaml", "yml", "sh", "css",
    "xml", "c", "h", "cpp", "swift", "go", "rb", "pl", "log", "ini", "cfg", "command",
];

pub fn is_route(route: &str) -> bool {
    route == ARTIFACTS || route.starts_with("/earendel/artifacts/")
}

// ---------------------------------------------------------------------------------------------
// Receipts

/// The newest delivery of a project: a receipt's, or the new chat's delivered jobs'.
#[derive(Debug, Clone)]
pub struct Delivery {
    /// The project folder, opened from `/` without following links.
    root: PathBuf,
    /// What the ids are made from: a receipt's slug, a v1 job's folder.
    key: String,
    /// The project's name as the page shows it.
    project: String,
    chat_id: Value,
    at: f64,
    verification: Value,
    desktop_saved: bool,
    /// What the delivery recorded: the ZIP's files and the output file the request names. None for
    /// a receipt written before it was recorded.
    delivered: Option<(Vec<String>, String)>,
    /// Also the built program (`build/app`, a bundle in `build/`): a v1 job's record of what it
    /// wrote never looks in `build/` (chat_v1 runner `skipped`).
    built: bool,
}

/// Where a listing looks: the account's receipts and the new chat's deliveries (none for an Open
/// WebUI login).
#[derive(Debug, Clone, Copy)]
pub struct Scope<'a> {
    pub account: &'a Path,
    pub chat: &'a [Delivery],
}

impl<'a> From<&'a Path> for Scope<'a> {
    fn from(account: &'a Path) -> Self {
        Scope { account, chat: &[] }
    }
}

impl<'a> From<&'a PathBuf> for Scope<'a> {
    fn from(account: &'a PathBuf) -> Self {
        Scope { account, chat: &[] }
    }
}

/// The receipt's record of the delivery (`{"files": [...], "output": "..."}`).
fn delivered_of(receipt: &Value) -> Option<(Vec<String>, String)> {
    let delivered = get(receipt, "delivered");
    let files: Vec<String> = delivered.get("files")?.as_array()?.iter().filter_map(Value::as_str).map(str::to_string).collect();
    Some((files, get(delivered, "output").as_str().unwrap_or("").to_string()))
}

/// Whether a project file is part of what the job delivered. With the delivery recorded: its files,
/// and the named output where a run left it (the project folder or build/). Without: the sources
/// and the built program only, since everything else under build/ is the model's own scratch
/// (live test final6, job 10: its fixtures in build/test_files were listed).
fn delivered(entry: &Entry, record: Option<&(Vec<String>, String)>, built: bool) -> bool {
    let relative = entry.relative.as_str();
    let program = relative == "build/app" || (entry.bundle && relative.starts_with("build/") && relative.matches('/').count() == 1);
    if built && program {
        return true;
    }
    match record {
        Some((files, output)) => {
            // A bundle is listed whole when the record names a file inside it.
            if files.iter().any(|f| f == relative || (entry.bundle && f.starts_with(relative) && f[relative.len()..].starts_with('/'))) {
                return true;
            }
            let name = output.rsplit('/').next().unwrap_or("");
            !name.is_empty() && [output.clone(), name.to_string(), format!("build/{name}")].iter().any(|p| p == relative)
        }
        None => {
            !relative.starts_with("build/") || relative == "build/app"
                || (entry.bundle && relative.matches('/').count() == 1)
        }
    }
}

/// A project folder name as the host makes them (`progetto-…`, an imported project's slug).
fn slug_ok(slug: &str) -> bool {
    (1..=80).contains(&slug.len()) && !slug.starts_with('.') && slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The host's label for a delivery: `Verificato` only when the receipt says so; otherwise the
/// reservation sentence the delivery itself carried.
fn verification(receipt: &Value) -> Value {
    let acceptance = get(receipt, "acceptance");
    if get(receipt, "labelled_verified") == &json!(true) {
        let (ran, checks) = (get(acceptance, "ran").as_i64().unwrap_or(0), get(acceptance, "checks").as_i64().unwrap_or(0));
        let detail = if checks > 0 { trf!("Le prove dell’host sono passate ({} su {}).", ran, checks) } else { tr("Le prove dell’host sono passate.").to_string() };
        return json!({"verified": true, "label": tr("Verificato"), "detail": detail});
    }
    if get(acceptance, "state").as_str() == Some("facts") {
        return facts();
    }
    let detail = if get(acceptance, "state").as_str() == Some("observed_pass") {
        tr("la revisione del codice ha segnalato dei problemi").to_string()
    } else {
        earendel_job::developer_checker::reservation(acceptance)
    };
    json!({"verified": false, "label": tr("Con riserve"), "detail": detail})
}

/// A delivery the host does not judge (founder decision 2026-11-25): what ran is in the chat.
fn facts() -> Value {
    json!({"verified": false, "label": tr("Consegnato"), "detail": tr("Nessun giudizio dell’host: cosa è stato eseguito è nella chat.")})
}

/// The new chat's delivered jobs as deliveries, one per project folder (its newest delivery), with
/// every file its delivered jobs wrote and what `record` says each delivered (the delivered ZIP's
/// names and a named output, as a receipt's `delivered`). Only a folder inside `projects` (as given
/// or resolved), and the newest [`RECEIPTS_READ`] jobs.
pub fn chat_deliveries(
    jobs: &[earendel_chat::model::Job],
    projects: &Path,
    record: impl Fn(&earendel_chat::model::Job) -> (Vec<String>, String),
) -> Vec<Delivery> {
    use earendel_chat::model::{ChangeKind, JobStatus};
    let resolved = projects.canonicalize().ok();
    let inside = |dir: &Path| {
        dir.is_absolute()
            && dir.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
            && [Some(projects), resolved.as_deref()].into_iter().flatten().any(|p| dir.starts_with(p) && dir != p)
    };
    let mut delivered: Vec<&earendel_chat::model::Job> = jobs.iter().filter(|j| j.status == JobStatus::Delivered).collect();
    delivered.sort_by_key(|j| std::cmp::Reverse(j.finished_at.unwrap_or(j.started_at)));
    let mut found: Vec<Delivery> = Vec::new();
    for job in delivered.into_iter().take(RECEIPTS_READ) {
        let dir = PathBuf::from(&job.project_dir);
        if !inside(&dir) {
            continue;
        }
        let (zipped, output) = record(job);
        let mut written: Vec<String> = job.changes.iter().filter(|c| c.change != ChangeKind::Deleted).map(|c| c.path.clone()).collect();
        written.extend(zipped);
        if let Some(known) = found.iter_mut().find(|d| d.root == dir) {
            merge_record(known, Some(&(written, output)));
            continue;
        }
        found.push(Delivery {
            key: dir.to_string_lossy().into_owned(),
            root: dir,
            project: job.project.clone(),
            chat_id: json!(job.conversation_id),
            at: job.finished_at.unwrap_or(job.started_at) as f64 / 1000.0,
            verification: facts(),
            desktop_saved: false,
            delivered: Some((written, output)),
            built: true,
        });
    }
    for delivery in found.iter_mut() {
        if let Some((files, _)) = delivery.delivered.as_mut() {
            let mut seen = std::collections::HashSet::new();
            files.retain(|f| seen.insert(f.clone()));
        }
    }
    found
}

/// `more`'s files added to `known`'s record (its output kept, else `more`'s). A record of None
/// stays None: the receipt's lenient rule already lists every source.
fn merge_record(known: &mut Delivery, more: Option<&(Vec<String>, String)>) {
    if let (Some((files, output)), Some((extra, other))) = (known.delivered.as_mut(), more) {
        files.extend(extra.iter().filter(|f| !files.contains(f)).cloned().collect::<Vec<_>>());
        if output.is_empty() {
            output.clone_from(other);
        }
    }
}

/// What a v1 job delivered, from its delivery's files in the chat's store: a ZIP's member names,
/// else the delivered file's name as the output.
fn chat_record(store: &earendel_chat::store::Store, job: &earendel_chat::model::Job) -> (Vec<String>, String) {
    let (mut names, mut output) = (Vec::new(), String::new());
    for file in job.delivery.iter().flat_map(|d| d.files.iter()) {
        if file.name.ends_with(".zip") || file.media_type == "application/zip" {
            let Ok(found) = store.read(|c| earendel_chat::store::get_attachment(c, &file.attachment_id)) else { continue };
            let Ok(handle) = std::fs::File::open(store.bytes_path(&found.sha256)) else { continue };
            if let Some(bytes) = read_limited(handle, CONTENT_BYTES) {
                names.extend(earendel_job::tool_loop::zip_names(&bytes));
            }
        } else if output.is_empty() {
            output = file.name.clone();
        }
    }
    (names, output)
}

fn deliveries(account: &Path) -> Vec<Delivery> {
    let records = account.join(".earendel-jobs");
    let mut files: Vec<(f64, PathBuf)> = std::fs::read_dir(records)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".json") || name.contains('-') {
                return None;
            }
            let meta = std::fs::symlink_metadata(entry.path()).ok()?;
            if !meta.is_file() || meta.len() > RECEIPT_BYTES {
                return None;
            }
            let at = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64();
            Some((at, entry.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut found: Vec<Delivery> = Vec::new();
    for (at, path) in files.into_iter().take(RECEIPTS_READ) {
        let Some(receipt) = std::fs::read(&path).ok().and_then(|raw| view::loads_bytes(&raw).ok()) else { continue };
        let Some(slug) = get(&receipt, "workspace_slug").as_str().filter(|s| slug_ok(s)) else { continue };
        if get(&receipt, "state").as_str() != Some("verified_build") || found.iter().any(|d| d.key == slug) {
            continue;
        }
        found.push(Delivery {
            root: account.join(slug),
            key: slug.to_string(),
            project: slug.to_string(),
            chat_id: get(&receipt, "chat_id").clone(),
            at,
            verification: verification(&receipt),
            desktop_saved: get(&receipt, "desktop_saved") == &json!(true),
            delivered: delivered_of(&receipt),
            built: false,
        });
    }
    found
}

// ---------------------------------------------------------------------------------------------
// No-follow file access

const DIR_FLAGS: OFlags = OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);
const FILE_FLAGS: OFlags = OFlags::RDONLY.union(OFlags::NOFOLLOW).union(OFlags::NONBLOCK).union(OFlags::CLOEXEC);

/// An absolute folder opened component by component from `/`, refusing a link at any level.
fn dir_fd(path: &Path) -> Option<OwnedFd> {
    if !path.is_absolute() {
        return None;
    }
    let mut current = rustix::fs::open("/", DIR_FLAGS, Mode::empty()).ok()?;
    for component in path.components() {
        match component {
            Component::RootDir => {}
            Component::Normal(name) => current = rustix::fs::openat(&current, name, DIR_FLAGS, Mode::empty()).ok()?,
            _ => return None,
        }
    }
    Some(current)
}

/// `relative` (folders separated by `/`) under `root`, as a folder.
fn subdir(root: &OwnedFd, relative: &str) -> Option<OwnedFd> {
    let mut current = rustix::io::dup(root).ok()?;
    for part in relative.split('/').filter(|p| !p.is_empty()) {
        if part == "." || part == ".." {
            return None;
        }
        current = rustix::fs::openat(&current, part, DIR_FLAGS, Mode::empty()).ok()?;
    }
    Some(current)
}

/// A regular file with one link, opened without following links.
fn open_file(folder: &OwnedFd, name: &str) -> Option<(std::fs::File, rustix::fs::Stat)> {
    let handle = rustix::fs::openat(folder, name, FILE_FLAGS, Mode::empty()).ok()?;
    let info = rustix::fs::fstat(&handle).ok()?;
    if FileType::from_raw_mode(info.st_mode) != FileType::RegularFile || info.st_nlink != 1 {
        return None;
    }
    Some((std::fs::File::from(handle), info))
}

fn read_limited(mut file: std::fs::File, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    Read::by_ref(&mut file).take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn names(folder: &OwnedFd) -> Vec<String> {
    let mut names: Vec<String> = rustix::fs::Dir::read_from(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| std::str::from_utf8(entry.file_name().to_bytes()).ok().map(str::to_string))
        .filter(|name| name != "." && name != "..")
        .collect();
    names.sort();
    names
}

/// The total size of a bundle's regular files, or `None` when it holds anything else.
fn bundle_size(folder: &OwnedFd, depth: usize) -> Option<u64> {
    let mut total = 0;
    for name in names(folder) {
        let info = rustix::fs::statat(folder, name.as_str(), AtFlags::SYMLINK_NOFOLLOW).ok()?;
        match FileType::from_raw_mode(info.st_mode) {
            FileType::RegularFile => total += info.st_size as u64,
            FileType::Directory if depth < 16 => {
                total += bundle_size(&rustix::fs::openat(folder, name.as_str(), DIR_FLAGS, Mode::empty()).ok()?, depth + 1)?
            }
            _ => return None,
        }
    }
    Some(total)
}

// ---------------------------------------------------------------------------------------------
// Listing

struct Entry {
    relative: String,
    size: u64,
    modified: f64,
    executable: bool,
    bundle: bool,
}

fn walk(folder: &OwnedFd, prefix: &str, depth: usize, visits: &mut usize, out: &mut Vec<Entry>) {
    for name in names(folder) {
        if *visits >= MAX_VISITS {
            return;
        }
        *visits += 1;
        if name.starts_with('.') {
            continue;
        }
        let relative = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        let Ok(info) = rustix::fs::statat(folder, name.as_str(), AtFlags::SYMLINK_NOFOLLOW) else { continue };
        let modified = info.st_mtime as f64 + info.st_mtime_nsec as f64 / 1e9;
        match FileType::from_raw_mode(info.st_mode) {
            FileType::RegularFile => {
                out.push(Entry { relative, size: info.st_size as u64, modified, executable: info.st_mode & 0o111 != 0, bundle: false })
            }
            FileType::Directory => {
                let Ok(child) = rustix::fs::openat(folder, name.as_str(), DIR_FLAGS, Mode::empty()) else { continue };
                if name.ends_with(".app") {
                    let size = bundle_size(&child, 0).unwrap_or(0);
                    out.push(Entry { relative, size, modified, executable: true, bundle: true });
                } else if depth < MAX_DEPTH && !SKIPPED.contains(&name.as_str()) && !SKIPPED.contains(&relative.as_str()) {
                    walk(&child, &relative, depth + 1, visits, out);
                }
            }
            _ => {}
        }
    }
}

fn extension(relative: &str) -> String {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// `program`, `web`, `image`, `document` or `file`.
fn kind_of(entry: &Entry) -> &'static str {
    let ext = extension(&entry.relative);
    if entry.bundle || (ext.is_empty() && entry.executable) || (!entry.relative.contains('/') && SCRIPTS.contains(&ext.as_str())) {
        "program"
    } else if ext == "html" || ext == "htm" {
        "web"
    } else if IMAGES.contains(&ext.as_str()) {
        "image"
    } else if DOCUMENTS.contains(&ext.as_str()) {
        "document"
    } else {
        "file"
    }
}

/// How the page previews it: `image`, `pdf`, `html`, `text`, or null.
fn preview_of(entry: &Entry) -> Value {
    let ext = extension(&entry.relative);
    if entry.bundle {
        Value::Null
    } else if IMAGES.contains(&ext.as_str()) {
        json!("image")
    } else if ext == "pdf" {
        json!("pdf")
    } else if ext == "html" || ext == "htm" {
        json!("html")
    } else if TEXTS.contains(&ext.as_str()) && entry.size <= TEXT_PREVIEW_BYTES {
        json!("text")
    } else {
        Value::Null
    }
}

fn content_type(relative: &str) -> &'static str {
    match extension(relative).as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        "ico" => "image/x-icon",
        _ => "text/plain; charset=utf-8",
    }
}

/// The id the Artifacts page and its live preview know a delivered file by (also a page job's «Open»).
pub fn artifact_id(slug: &str, relative: &str) -> String {
    pycompat::text::sha256_hex(format!("{slug}/{relative}").as_bytes())[..32].to_string()
}

/// The id [`list`] gives `relative` in a v1 job's project `dir`: a receipt's project (its account
/// folder is `dir`'s parent) keeps its slug's ids, any other is keyed by its folder (6a's N7.5).
pub fn chat_artifact_id(dir: &Path, relative: &str) -> String {
    let receipt = dir.parent().map(deliveries).unwrap_or_default().into_iter().find(|d| d.root == dir);
    artifact_id(&receipt.map(|d| d.key).unwrap_or_else(|| dir.to_string_lossy().into_owned()), relative)
}

/// Every artifact of the account folder and of the chat's deliveries, newest delivery first.
pub fn list<'a>(scope: impl Into<Scope<'a>>) -> Vec<Value> {
    let scope = scope.into();
    let mut all = deliveries(scope.account);
    for chat in scope.chat {
        match all.iter_mut().find(|d| d.root == chat.root) {
            // A receipt's project a v1 job continued: the newer delivery names the chat, the
            // receipt's ids stay and both deliveries' files are listed.
            Some(known) => {
                if chat.at > known.at {
                    known.chat_id = chat.chat_id.clone();
                    known.at = chat.at;
                    known.verification = chat.verification.clone();
                }
                known.built |= chat.built;
                merge_record(known, chat.delivered.as_ref());
            }
            None => all.push(chat.clone()),
        }
    }
    all.sort_by(|a, b| b.at.total_cmp(&a.at));
    let mut rows = Vec::new();
    for delivery in all {
        let Some(project) = dir_fd(&delivery.root) else { continue };
        let (mut visits, mut entries) = (0, Vec::new());
        walk(&project, "", 0, &mut visits, &mut entries);
        entries.retain(|entry| delivered(entry, delivery.delivered.as_ref(), delivery.built));
        entries.sort_by(|a, b| b.modified.total_cmp(&a.modified).then_with(|| a.relative.cmp(&b.relative)));
        for entry in entries {
            if rows.len() >= MAX_ROWS {
                return rows;
            }
            let name = entry.relative.rsplit('/').next().unwrap_or(&entry.relative).to_string();
            rows.push(json!({
                "id": artifact_id(&delivery.key, &entry.relative),
                "name": name,
                "relative": entry.relative,
                "kind": kind_of(&entry),
                "preview": preview_of(&entry),
                "size": entry.size,
                "modified": entry.modified,
                "path": delivery.root.join(&entry.relative).to_string_lossy(),
                "project": delivery.project,
                "project_path": delivery.root.to_string_lossy(),
                "chat_id": delivery.chat_id,
                "delivered_at": delivery.at,
                "verification": delivery.verification,
                "desktop_saved": delivery.desktop_saved && entry.bundle,
            }));
        }
    }
    rows
}

fn find(scope: Scope<'_>, id: &str) -> Option<Value> {
    list(scope).into_iter().find(|row| row["id"] == json!(id))
}

/// The folder and file name of a listed artifact, opened again from `/` without following links.
fn locate(row: &Value) -> Option<(OwnedFd, String)> {
    let root = dir_fd(Path::new(row["project_path"].as_str()?))?;
    let relative = row["relative"].as_str()?;
    let (folders, name) = relative.rsplit_once('/').unwrap_or(("", relative));
    let folder = subdir(&root, folders)?;
    Some((folder, name.to_string()))
}

/// Read through the no-follow descriptor first. The HTML preview, saved copy and live server
/// then deliver the same standalone bytes without changing a past job's recorded source.
fn delivery_bytes(file: std::fs::File, relative: &str, limit: u64) -> Result<Vec<u8>, &'static str> {
    let source = read_limited(file, limit).ok_or("too_large")?;
    earendel_sandbox::offline_html::package(relative, source, limit as usize).map_err(|_| "too_large")
}

/// Read a source without following links outside the authorized workspace.
pub(crate) fn project_source_bytes(root: &Path, relative: &str, limit: u64) -> Option<Vec<u8>> {
    if Path::new(relative).is_absolute() { return None; }
    let root = rustix::fs::open(root, DIR_FLAGS, Mode::empty()).ok()?;
    let (parent, name) = relative.rsplit_once('/').unwrap_or(("", relative));
    let (file, info) = open_file(&subdir(&root, parent)?, name)?;
    if info.st_size < 0 || info.st_size as u64 > limit { return None; }
    read_limited(file, limit)
}

/// Bytes for a standalone chat attachment; the workspace stays editable in its authored form.
pub(crate) fn project_attachment(root: &Path, relative: &str, limit: u64) -> Option<Vec<u8>> {
    let source = project_source_bytes(root, relative, limit)?;
    if source.is_empty() { return None; }
    earendel_sandbox::offline_html::package(relative, source, limit as usize).ok()
}

/// The bytes the preview shows, with their content type.
pub fn content<'a>(scope: impl Into<Scope<'a>>, id: &str) -> Result<(Vec<u8>, &'static str), &'static str> {
    let row = find(scope.into(), id).ok_or("not_found")?;
    if row["preview"].is_null() {
        return Err("not_previewable");
    }
    let (folder, name) = locate(&row).ok_or("not_found")?;
    let (file, _) = open_file(&folder, &name).ok_or("not_found")?;
    let bytes = delivery_bytes(file, row["relative"].as_str().ok_or("not_found")?, CONTENT_BYTES)?;
    Ok((bytes, content_type(&name)))
}

/// A live preview's page: its path in the project and the project's folder. The page must be a
/// delivered web page; the server then reads the project's files as the page asks ([`live_read`]).
pub fn live_page<'a>(scope: impl Into<Scope<'a>>, id: &str) -> Result<(String, PathBuf), &'static str> {
    let page = find(scope.into(), id).ok_or("not_found")?;
    let relative = page["relative"].as_str().ok_or("not_found")?.to_string();
    let root = PathBuf::from(page["project_path"].as_str().ok_or("not_found")?);
    // A page file, or the server's source that holds the page it serves (`project_server::served_page`).
    if page["kind"] != json!("web") && super::project_server::served_page(&root).as_deref() != Some(relative.as_str()) {
        return Err("not_a_page");
    }
    live_read(&root, &relative).ok_or("not_found")?;
    Ok((relative, root))
}

/// The host's own output areas in a project: never part of a page.
const LIVE_HIDDEN: &[&str] = &["build/web-check/", "build/checker-in/", "build/checker-run/"];

/// One file of a live preview's project, read when the page asks for it: opened from `/` without
/// following a link at any level, a regular file with one link, at most [`CONTENT_BYTES`]. What the
/// page imports from node_modules is served this way, file by file, never the folder in memory.
/// An app bundle is not served; a page gets the same packaged bytes as its preview and download.
fn live_read(root: &Path, relative: &str) -> Option<Vec<u8>> {
    // The Mac's file system folds case: `BUILD/Web-Check/` and `Game.APP/` are the same folders.
    let folded = relative.to_ascii_lowercase();
    if folded.split('/').any(|part| part.is_empty() || part == "." || part == ".." || part.starts_with('.') || part.ends_with(".app"))
        || LIVE_HIDDEN.iter().any(|area| folded.starts_with(area))
    {
        return None;
    }
    let (folders, name) = relative.rsplit_once('/').unwrap_or(("", relative));
    let (file, info) = open_file(&subdir(&dir_fd(root)?, folders)?, name)?;
    if info.st_size < 0 || info.st_size as u64 > CONTENT_BYTES {
        return None;
    }
    delivery_bytes(file, relative, CONTENT_BYTES).ok()
}

/// What a live preview runs: the host's server of the project's files, or the project's own server
/// started for a page that calls it ([`super::project_server`]).
enum Live {
    Files(earendel_sandbox::web::Server),
    Project(super::project_server::ProjectServer),
    Delegated { key:String, server:super::project_server::ProjectServer, url:String },
}

impl Live {
    fn stop(self) {
        match self {
            Live::Files(server) => server.stop(),
            Live::Project(server) | Live::Delegated { server, .. } => server.stop(),
        }
    }
}

/// The one live preview: what it runs and when it started.
fn live_slot() -> &'static std::sync::Mutex<Option<(Live, std::time::Instant)>> {
    static SLOT: std::sync::OnceLock<std::sync::Mutex<Option<(Live, std::time::Instant)>>> = std::sync::OnceLock::new();
    SLOT.get_or_init(|| std::sync::Mutex::new(None))
}

/// Stops the live preview, if any; and one older than [`LIVE_TTL`] on any call. Also on the host's
/// quit signals (`chat_server::on_host_signals`): a project's server never outlives the host.
pub fn stop_live(expired_only: bool) {
    let taken = {
        let mut slot = live_slot().lock().unwrap_or_else(|e| e.into_inner());
        let stale = slot.as_ref().is_some_and(|(_, started)| started.elapsed() >= LIVE_TTL);
        if !expired_only || stale { slot.take() } else { None }
    };
    if let Some((live, _)) = taken {
        live.stop();
    }
}

/// Whether the live preview now runs the project's own server (its address has no secret segment).
pub fn live_on_its_server() -> bool {
    matches!(live_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref(), Some((Live::Project(_) | Live::Delegated { .. }, _)))
}

/// Serves a page's project and gives its address; the previous live preview stops first. A page that
/// calls its own server opens on that server, started for it at the open level ([`super::project_server`]).
pub fn start_live<'a>(scope: impl Into<Scope<'a>>, id: &str) -> Result<String, &'static str> {
    start_live_at(scope, id, super::project_server::terminal_open())
}

/// [`start_live`] at a level: `open` is the Mac's own terminal ([`super::project_server::terminal_open`]).
pub fn start_live_at<'a>(scope: impl Into<Scope<'a>>, id: &str, open: bool) -> Result<String, &'static str> {
    let (page, root) = live_page(scope, id)?;
    stop_live(false);
    // A page held in its server's own source exists only on that server: it is started, and opens at /.
    if !(page.ends_with(".html") || page.ends_with(".htm")) {
        let (server, address) = open.then(|| super::project_server::start_served(&root)).flatten().ok_or("server_failed")?;
        keep_live(Live::Project(server));
        return Ok(address);
    }
    if let Some((server, address)) = open.then(|| super::project_server::start(&root, &page)).flatten() {
        keep_live(Live::Project(server));
        return Ok(address);
    }
    // A secret first segment and a Host check (earendel_sandbox::web): another program on this Mac,
    // or a page that rebinds a name to 127.0.0.1, cannot read the project.
    let read: earendel_sandbox::web::Reader = std::sync::Arc::new(move |relative: &str| live_read(&root, relative));
    serve_page(&page, read)
}

/// No file lookup after validation and no execution of a server supplied by an agent.
pub(super) fn start_delegated_live(files: std::collections::BTreeMap<String, String>) -> Result<String, &'static str> {
    let page = files.keys()
        .filter(|path| matches!(extension(path).as_str(), "html" | "htm"))
        .min_by_key(|path| {
            let name = path.rsplit('/').next().unwrap_or_default();
            (!matches!(name.to_ascii_lowercase().as_str(), "index.html" | "index.htm"), path.matches('/').count())
        })
        .cloned()
        .ok_or("not_a_page")?;
    let read: earendel_sandbox::web::Reader = Arc::new(move |relative| files.get(relative).map(|s| s.as_bytes().to_vec()));
    stop_live(false);
    serve_page(&page, read)
}

fn serve_page(page: &str, read: earendel_sandbox::web::Reader) -> Result<String, &'static str> {
    let server = earendel_sandbox::web::Server::start_private(read).map_err(|_| "server_failed")?;
    let encoded: Vec<String> = page.split('/').map(|part| url::form_urlencoded::byte_serialize(part.as_bytes()).collect::<String>().replace('+', "%20")).collect();
    let address = format!("http://127.0.0.1:{}/{}/{}", server.port(), server.prefix(), encoded.join("/"));
    keep_live(Live::Files(server));
    Ok(address)
}

/// The new live preview in the slot, stopped by itself after [`LIVE_TTL`] if nothing replaced it.
fn keep_live(live: Live) {
    let replaced = live_slot().lock().unwrap_or_else(|e| e.into_inner()).replace((live, std::time::Instant::now()));
    if let Some((old, _)) = replaced { old.stop(); }
    let _ = std::thread::Builder::new().name("live-preview-ttl".into()).spawn(|| {
        std::thread::sleep(LIVE_TTL);
        stop_live(true);
    });
}

/// `Demo.app`, `Demo 2.app`, … the first name free in `desktop`.
fn free_name(desktop: &OwnedFd, name: &str) -> Option<String> {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    (1..100)
        .map(|n| if n == 1 { name.to_string() } else { format!("{stem} {n}{ext}") })
        .find(|candidate| matches!(rustix::fs::statat(desktop, candidate.as_str(), AtFlags::SYMLINK_NOFOLLOW), Err(rustix::io::Errno::NOENT)))
}

fn create(folder: &OwnedFd, name: &str, bytes: &[u8], mode: u32) -> Result<(), &'static str> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let handle = rustix::fs::openat(folder, name, flags, Mode::from_raw_mode(mode as _)).map_err(|_| "copy_failed")?;
    // SAFETY: the descriptor was just opened and is owned by the File from here on.
    let mut file = unsafe { std::fs::File::from_raw_fd(handle.into_raw_fd()) };
    file.write_all(bytes).and_then(|_| file.sync_all()).map_err(|_| "copy_failed")
}

fn file_mode(info: &rustix::fs::Stat) -> u32 {
    if info.st_mode & 0o111 != 0 { 0o755 } else { 0o644 }
}

/// A bundle copied entry by entry; any link or special file inside refuses the whole copy.
fn copy_tree(source: &OwnedFd, target: &OwnedFd, depth: usize, budget: &mut u64) -> Result<(), &'static str> {
    for name in names(source) {
        let info = rustix::fs::statat(source, name.as_str(), AtFlags::SYMLINK_NOFOLLOW).map_err(|_| "unsafe_bundle")?;
        match FileType::from_raw_mode(info.st_mode) {
            FileType::RegularFile => {
                let (file, info) = open_file(source, &name).ok_or("unsafe_bundle")?;
                let bytes = read_limited(file, *budget).ok_or("too_large")?;
                *budget -= bytes.len() as u64;
                create(target, &name, &bytes, file_mode(&info))?;
            }
            FileType::Directory if depth < 16 => {
                let child = rustix::fs::openat(source, name.as_str(), DIR_FLAGS, Mode::empty()).map_err(|_| "unsafe_bundle")?;
                rustix::fs::mkdirat(target, name.as_str(), Mode::from_raw_mode(0o755)).map_err(|_| "copy_failed")?;
                let made = rustix::fs::openat(target, name.as_str(), DIR_FLAGS, Mode::empty()).map_err(|_| "copy_failed")?;
                copy_tree(&child, &made, depth + 1, budget)?;
            }
            _ => return Err("unsafe_bundle"),
        }
    }
    Ok(())
}

/// A copy of the artifact in `desktop` under a free name; returns where it is.
pub fn copy_to_desktop<'a>(scope: impl Into<Scope<'a>>, id: &str, desktop: &Path) -> Result<PathBuf, &'static str> {
    let row = find(scope.into(), id).ok_or("not_found")?;
    let (folder, name) = locate(&row).ok_or("not_found")?;
    let target = dir_fd(desktop).ok_or("desktop_unavailable")?;
    let free = free_name(&target, &name).ok_or("name_unavailable")?;
    let info = rustix::fs::statat(&folder, name.as_str(), AtFlags::SYMLINK_NOFOLLOW).map_err(|_| "not_found")?;
    if FileType::from_raw_mode(info.st_mode) == FileType::Directory {
        let source = rustix::fs::openat(&folder, name.as_str(), DIR_FLAGS, Mode::empty()).map_err(|_| "not_found")?;
        // Built under a hidden name and renamed when complete: no half bundle on the Desktop.
        let staging = format!(".earendel-copy-{}", &crate::resident_model::io::uuid4_hex()[..12]);
        rustix::fs::mkdirat(&target, staging.as_str(), Mode::from_raw_mode(0o755)).map_err(|_| "copy_failed")?;
        let made = rustix::fs::openat(&target, staging.as_str(), DIR_FLAGS, Mode::empty()).map_err(|_| "copy_failed")?;
        let copied = copy_tree(&source, &made, 0, &mut { COPY_BYTES })
            .and_then(|_| rustix::fs::renameat(&target, staging.as_str(), &target, free.as_str()).map_err(|_| "copy_failed"));
        if let Err(reason) = copied {
            let _ = std::fs::remove_dir_all(desktop.join(&staging));
            return Err(reason);
        }
    } else {
        let (file, info) = open_file(&folder, &name).ok_or("not_found")?;
        let bytes = delivery_bytes(file, row["relative"].as_str().ok_or("not_found")?, COPY_BYTES)?;
        create(&target, &free, &bytes, file_mode(&info))?;
    }
    Ok(desktop.join(free))
}

// ---------------------------------------------------------------------------------------------
// Routes

fn text(value: &Value) -> String {
    String::from_utf8(dumps(value)).unwrap_or_default()
}

fn id_ok(id: &str) -> bool {
    id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Res<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| Fail::new("RuntimeError", e.to_string()))
}

/// A content reply: never a page of the chat's origin, even if a browser is sent to it.
fn download(body: &[u8], content_type: &str) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 200\r\nContent-Type: {content_type}\r\nContent-Security-Policy: sandbox; default-src 'none'\r\n\
         X-Content-Type-Options: nosniff\r\nContent-Disposition: attachment\r\nCache-Control: no-store\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

/// The new chat's delivered jobs as deliveries (none when the chat is not running).
fn chat_deliveries_now(projects: &Path) -> Vec<Delivery> {
    let Some(chat) = crate::chat_v1::service() else { return Vec::new() };
    let jobs = chat.store().read(|c| earendel_chat::store::jobs_where(c, None, false)).unwrap_or_else(|e| {
        eprintln!("[earendel-host] artifacts: the chat's jobs: {e:?}");
        Vec::new()
    });
    chat_deliveries(&jobs, projects, |job| chat_record(chat.store(), job))
}

pub async fn handle(host: &Arc<Host>, method: &str, route: &str, headers: &Headers, writer: &Writer) -> Res<()> {
    let desktop = PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Desktop");
    handle_in(host, &projects_dir(), &desktop, method, route, headers, writer).await
}

/// `handle` with the Projects and Desktop folders given (tests pass scratch ones).
pub async fn handle_in(host: &Arc<Host>, projects: &Path, desktop: &Path, method: &str, route: &str, headers: &Headers, writer: &Writer) -> Res<()> {
    let header = |name: &str| headers.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let caller = crate::web_search::Caller {
        host: header("host"),
        origin: header("origin"),
        fetch_site: header("sec-fetch-site"),
        authorization: header("authorization"),
    };
    // The chat's session (identity.rs) passes its own origin check; otherwise no web page.
    if !super::identity::chat_session(headers) {
        if let Some(reason) = crate::capabilities::refusal(&caller) {
            return writer.write(&reply_json(403, &text(&json!({"reason": reason})))).await;
        }
    }
    // The Bearer login alone: Open WebUI's cookie never signs a request here.
    let auth: Headers = [("authorization".to_string(), json!(caller.authorization))].into_iter().collect();
    let Some(account) = super::workspace::account(host, headers, &auth, projects).await? else {
        return writer.write(&reply_json(403, &text(&json!({"reason": "authentication_required"})))).await;
    };
    let answer = |code: i64, value: Value| reply_json(code, &text(&value));
    let rest = route.strip_prefix("/earendel/artifacts/").unwrap_or("");
    if let Some((id, action)) = rest.split_once("/service/") {
        if !super::identity::chat_session(headers) {
            return writer.write(&answer(403, json!({"reason":"authentication_required"}))).await;
        }
        let (code, data) = service::handle(method, id, action).await?;
        return writer.write(&answer(code, data)).await;
    }
    if let Some((id, chat)) = rest.split_once("/delegated/") {
        if !super::identity::chat_session(headers) {
            return writer.write(&answer(403, json!({"reason":"authentication_required"}))).await;
        }
        if method != "POST" || !id_ok(id) || !id_ok(chat) {
            return writer.write(&answer(404, json!({"reason":"not_found"}))).await;
        }
        let (id, chat) = (id.to_owned(), chat.to_owned());
        let opened = blocking(move || {
            let files = crate::chat_v1::service().and_then(|s| s.delegated_preview(&chat, &id)).ok_or("not_found")?;
            start_delegated_live(files)
        }).await?;
        return writer.write(&match opened {
            Ok(url) => answer(200, json!({"url":url,"server":false})),
            Err(reason) => answer(if reason == "server_failed" { 409 } else { 404 }, json!({"reason":reason})),
        }).await;
    }
    // The local person's new chat: its delivered jobs (G4). An Open WebUI login has none.
    let chat: Vec<Delivery> = if super::identity::chat_session(headers) && route != "/earendel/artifacts/live/stop" {
        let projects = projects.to_path_buf();
        blocking(move || chat_deliveries_now(&projects)).await?
    } else {
        Vec::new()
    };
    if method == "GET" && route == ARTIFACTS {
        let titles = super::workspace::chat_titles(host, headers, &auth).await?;
        let mut rows = blocking(move || list(Scope { account: &account, chat: &chat })).await?;
        for row in rows.iter_mut() {
            let title = row["chat_id"].as_str().and_then(|id| titles.get(id)).cloned().unwrap_or(Value::Null);
            row["chat_title"] = title;
        }
        return writer.write(&answer(200, json!({"artifacts": rows}))).await;
    }
    stop_live(true);
    if method == "POST" && rest == "live/stop" {
        blocking(|| stop_live(false)).await?;
        return writer.write(&answer(200, json!({"stopped": true}))).await;
    }
    let (id, action) = rest.split_once('/').unwrap_or((rest, ""));
    if !id_ok(id) {
        return writer.write(&answer(404, json!({"reason": "not_found"}))).await;
    }
    let id = id.to_string();
    if method == "GET" && action == "content" {
        return writer.write(&match blocking(move || content(Scope { account: &account, chat: &chat }, &id)).await? {
            Ok((bytes, kind)) => download(&bytes, kind),
            Err(reason) => answer(if reason == "not_found" { 404 } else { 415 }, json!({"reason": reason})),
        })
        .await;
    }
    if method == "POST" && action == "live" {
        return writer.write(&match blocking(move || start_live(Scope { account: &account, chat: &chat }, &id)).await? {
            Ok(url) => answer(200, json!({"url": url, "server": live_on_its_server()})),
            Err(reason) => answer(if reason == "not_found" { 404 } else { 409 }, json!({"reason": reason})),
        })
        .await;
    }
    if method == "POST" && action == "desktop" {
        let desktop = desktop.to_path_buf();
        return writer.write(&match blocking(move || copy_to_desktop(Scope { account: &account, chat: &chat }, &id, &desktop)).await? {
            Ok(path) => {
                let name = path.file_name().map(OsStr::as_bytes).map(String::from_utf8_lossy).unwrap_or_default().to_string();
                answer(200, json!({"saved": true, "name": name, "path": path.to_string_lossy()}))
            }
            Err(reason) => answer(if reason == "not_found" { 404 } else { 409 }, json!({"saved": false, "reason": reason})),
        })
        .await;
    }
    writer.write(&answer(404, json!({"reason": "not_found"}))).await
}
