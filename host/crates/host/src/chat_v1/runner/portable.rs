//! Build chat downloads exclusively from the job's bounded, sealed ZIP. A dependency
//! from another turn must have been handed to this conversation on the same branch
//! and still match those exact bytes. Never scan the folder for inferred additions.
use super::{Archive, AttachmentSource, JobStatus, Message, Part, Role, TurnSink};
use earendel_chat::store::{self, sha256_hex};
use earendel_sandbox::{artifacts::ZipWriter, paths, MAX_ARCHIVE_BYTES};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};
use std::path::Path;

pub(super) type Prior = BTreeMap<String, String>;

/// Only trust a delivered job on the visible branch of this project.
pub(super) fn previous(sink: &TurnSink, history: &[Message], dir: &Path) -> Prior {
    let store = sink.service().store_of(&sink.conversation_id);
    let mut prior = Prior::new();
    for m in history.iter().rev().filter(|m| m.role == Role::Assistant) {
        for part in m.parts.iter().rev() {
            let Part::Job { job_id } = part else { continue };
            let Ok(job) = store.read(|db| store::get_job(db, job_id)) else {
                return prior;
            };
            if job.conversation_id != sink.conversation_id
                || job.message_id != m.id
                || Path::new(&job.project_dir) != dir
                || job.undone == Some(true)
            {
                return prior;
            }
            if job.status != JobStatus::Delivered {
                continue;
            }
            let Some(delivery) = job.delivery else { return prior };
            let mut budget = MAX_ARCHIVE_BYTES;
            for card in delivery.files {
                let Ok(a) = store.read(|db| store::get_attachment(db, &card.attachment_id)) else {
                    continue;
                };
                if a.source != AttachmentSource::Job
                    || a.message_id.as_deref() != Some(&m.id)
                    || a.conversation_id.as_deref() != Some(&job.conversation_id)
                    || a.name != card.name
                    || a.size < 0
                    || a.size as usize > budget
                {
                    continue;
                }
                budget -= a.size as usize;
                if a.media_type == "application/zip" {
                    let Some(bytes) = super::super::tools::job_archive(sink, &a) else {
                        continue;
                    };
                    if let Some(entries) = members(&bytes, None) {
                        for (name, entry) in entries {
                            if reusable(&name) {
                                prior.insert(name, sha256_hex(&entry.bytes));
                            }
                        }
                    }
                } else if reusable(&a.name) {
                    prior.insert(a.name, a.sha256);
                }
            }
            return prior;
        }
    }
    prior
}

struct Member {
    bytes: Vec<u8>,
    mode: u32,
}
type Members = BTreeMap<String, Member>;

fn members(bytes: &[u8], manifest: Option<&[Value]>) -> Option<Members> {
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return None;
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    if zip.len() > 8192 || manifest.is_some_and(|p| p.len() != zip.len()) {
        return None;
    }
    let mut remaining = MAX_ARCHIVE_BYTES as u64;
    let mut files = Members::new();
    for i in 0..zip.len() {
        let f = zip.by_index(i).ok()?;
        let name = f.name().to_owned();
        if manifest.is_some_and(|p| p[i].as_str() != Some(&name)) || paths::parts(&name, true).is_err() {
            return None;
        }
        let mode = f.unix_mode()?;
        if !matches!(mode, 0o100644 | 0o100755 | 0o100600 | 0o600) {
            return None;
        }
        let size = f.size();
        remaining = remaining.checked_sub(size)?;
        let mut data = Vec::new();
        f.take(size + 1).read_to_end(&mut data).ok()?;
        if data.len() as u64 != size
            || files
                .insert(
                    name,
                    Member {
                        bytes: data,
                        mode: mode & 0o777,
                    },
                )
                .is_some()
        {
            return None;
        }
    }
    Some(files)
}

pub(super) fn payload(result: &Value) -> Option<Vec<u8>> {
    let bytes = earendel_core::developer_context::pyobj::bytes_of(&result["payload"])?;
    if bytes.len() > MAX_ARCHIVE_BYTES || result["sha256"].as_str().is_some_and(|s| sha256_hex(&bytes) != s) {
        return None;
    }
    Some(bytes)
}

fn snapshot(result: &Value) -> Option<Members> {
    members(&payload(result)?, Some(result["delivered_files"].as_array()?))
}

pub(super) fn source(dir: &Path, result: &Value, path: &str) -> Option<Vec<u8>> {
    let limit = crate::developer_runtime::MEDIA_BYTES;
    if result.get("payload").is_none() && result.get("sha256").is_none() {
        return crate::task_loop::artifacts::project_attachment(dir, path, limit);
    }
    let data = if result["declared_output"] == path {
        payload(result)?
    } else {
        snapshot(result)?.remove(path)?.bytes
    };
    (data.len() as u64 <= limit).then_some(data)
}

/// A desktop copy is a single bundle taken from verified build artifacts.
/// Do not send a model-written installer as a way out of the protected workspace.
pub(super) fn bundle(result: &Value) -> Option<Archive> {
    let names = result["delivered_files"].as_array()?;
    let mut bundles = names.iter().filter_map(|v| {
        let name = v
            .as_str()?
            .strip_prefix("build/")?
            .strip_suffix("/Contents/Info.plist")?;
        (name.ends_with(".app") && !name.contains('/') && !name.starts_with('.')).then_some(name)
    });
    let name = bundles.next()?;
    let bin = format!("build/{name}/Contents/MacOS/");
    if bundles.next().is_some() || !names.iter().any(|v| v.as_str().is_some_and(|s| s.starts_with(&bin))) {
        return None;
    }
    Some(Archive::Bundle(name.to_owned()))
}

/// The workspace disambiguates a sealed copy from a project build. Retain the
/// signed executable name inside Contents while restoring the outer display name.
pub(super) fn bundle_name(name: &str) -> String {
    name.strip_suffix(" - Earendel.app").filter(|base| !base.is_empty())
        .map_or_else(|| name.to_owned(), |base| format!("{base}.app"))
}

pub(super) fn bundle_bytes(result: &Value, name: &str) -> Option<(Vec<u8>, usize)> {
    let mut zip = ZipWriter::default();
    let mut count = 0;
    let mut executable = false;
    let prefix = format!("build/{name}/Contents/");
    for (path, member) in snapshot(result)? {
        let Some(local) = path.strip_prefix(&prefix) else {
            continue;
        };
        if local.starts_with("MacOS/") && member.mode == 0o755 {
            executable = true;
        }
        zip.add(&format!("{}/Contents/{local}", bundle_name(name)), &member.bytes, member.mode).ok()?;
        count += 1;
    }
    let bytes = zip.finish();
    (executable && count >= 2 && bytes.len() <= MAX_ARCHIVE_BYTES).then_some((bytes, count))
}

pub(super) fn subset(dir: &Path, result: &Value, paths: &[String]) -> Option<(Vec<u8>, usize)> {
    // Older, unsealed receipts have no payload. A failed integrity check on a
    // current receipt must never fall back to another version on disk.
    if result.get("payload").is_none() && result.get("sha256").is_none() {
        return crate::task_loop::completion::files_archive(dir, paths);
    }
    let mut files = snapshot(result)?;
    let mut zip = ZipWriter::default();
    for path in paths {
        let member = files.remove(path)?;
        zip.add(path, &member.bytes, member.mode).ok()?;
    }
    let bytes = zip.finish();
    (!paths.is_empty() && bytes.len() <= MAX_ARCHIVE_BYTES).then_some((bytes, paths.len()))
}

fn reusable(name: &str) -> bool {
    paths::parts(name, false).is_ok()
        && name != earendel_core::developer_memory::FILE
        && !earendel_job::developer_brief::is_test_file(name)
        && !name.split('/').any(|p| p.starts_with('.') || p.ends_with(".app"))
        && !name.ends_with(".zip")
        && !name.ends_with(".command")
}

// Literal local links and module imports only. No shell, path evaluation,
// filesystem lookup, or treating arbitrary project files as dependencies.
fn references(file: &str, data: &[u8], candidates: &BTreeSet<String>) -> BTreeSet<String> {
    if data.len() > 2 * 1024 * 1024 {
        return BTreeSet::new();
    }
    let Ok(source) = std::str::from_utf8(data) else {
        return BTreeSet::new();
    };
    let ext = file.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    if !matches!(
        ext,
        "py" | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "ts"
            | "tsx"
            | "css"
            | "html"
            | "htm"
            | "rs"
            | "swift"
            | "go"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "json"
            | "toml"
            | "rb"
            | "php"
            | "java"
            | "sh"
    ) {
        return BTreeSet::new();
    }
    let base = file.rsplit_once('/').map_or("", |(base, _)| base);
    let mut refs = BTreeSet::new();
    let mut add = |name: &str| {
        let clean = name.trim_start_matches("./").trim_start_matches('/');
        if clean.is_empty() || clean.len() > 960 {
            return;
        }
        if !base.is_empty() && !name.starts_with('/') {
            let local = format!("{base}/{clean}");
            if candidates.contains(&local) {
                refs.insert(local);
                return;
            }
        }
        if candidates.contains(clean) {
            refs.insert(clean.to_string());
        }
    };
    for part in source.split(['\'', '"', '\x60']) {
        if part.len() > 960 || part.contains(['\n', '\r']) {
            continue;
        }
        let path = part.split(['?', '#']).next().unwrap_or("");
        add(path);
        if path.starts_with("./") && !path[2..].contains('.') {
            for suffix in [".js", ".mjs", ".ts", ".tsx", "/index.js"] {
                add(&format!("{path}{suffix}"));
            }
        }
    }
    for line in source.lines() {
        let mut words = line.split_whitespace();
        match (ext, words.next(), words.next()) {
            ("py", Some("from" | "import"), Some(module)) if module.len() < 240 => {
                let module = module.trim_start_matches('.').trim_end_matches(',').replace('.', "/");
                add(&format!("{module}.py"));
                add(&format!("{module}/__init__.py"));
            }
            ("rs", Some("mod"), Some(module)) if module.len() < 240 => {
                add(&format!("{}.rs", module.trim_end_matches(';')));
            }
            _ => {}
        }
    }
    refs
}

/// Expand only the existing chat scope. A host-provided SDK is a participant
/// by its job digest. The sandbox adds sealed native artifacts only after
/// verifying the application, never by walking an untrusted build directory.
pub(super) fn expand(result: &Value, scope: &Archive, prior: &Prior) -> Option<Archive> {
    let edited;
    let changed = match scope {
        Archive::Only(paths) => paths,
        Archive::Project if !prior.is_empty() => {
            let delivered = result["delivered_files"].as_array()?;
            edited = result["changed_files"]
                .as_array()?
                .iter()
                .filter(|v| delivered.contains(v))
                .filter_map(Value::as_str)
                .filter(|p| reusable(p))
                .map(str::to_owned)
                .collect::<Vec<_>>();
            if !edited.iter().any(|p| prior.contains_key(p)) {
                return None;
            }
            &edited
        }
        _ => return None,
    };
    if changed.is_empty() || result["run_only"] == true {
        return None;
    }
    let sdk = &result["host_support"];
    let rust = changed.iter().any(|name| name.ends_with(".rs"));
    if prior.is_empty() && !rust {
        return None;
    }
    let files = snapshot(result)?;
    let mut selected: BTreeSet<_> = changed.iter().cloned().collect();
    if rust && sdk["path"] == "earendel_macos.rs" {
        let name = "earendel_macos.rs";
        if files
            .get(name)
            .is_some_and(|f| sdk["workspace_sha256"] == sha256_hex(&f.bytes))
        {
            selected.insert(name.to_string());
            for path in files
                .keys()
                .filter(|p| p.starts_with("build/") && p.contains(".app/Contents/"))
            {
                selected.insert(path.clone());
            }
        }
    }
    let mut candidates = selected.clone();
    for (name, hash) in prior {
        if reusable(name) && files.get(name).is_some_and(|f| sha256_hex(&f.bytes) == *hash) {
            candidates.insert(name.clone());
        }
    }
    let mut links = BTreeMap::<String, Vec<String>>::new();
    for name in &candidates {
        let Some(f) = files.get(name) else { continue };
        for dest in references(name, &f.bytes, &candidates) {
            links.entry(name.clone()).or_default().push(dest.clone());
            links.entry(dest).or_default().push(name.clone());
        }
    }
    let mut todo = selected.iter().cloned().collect::<Vec<_>>();
    while let Some(node) = todo.pop() {
        for other in links.remove(&node).unwrap_or_default() {
            if selected.insert(other.clone()) {
                todo.push(other);
            }
        }
    }
    (selected.len() > changed.len() || matches!(scope, Archive::Project))
        .then(|| Archive::Only(selected.into_iter().collect()))
}
