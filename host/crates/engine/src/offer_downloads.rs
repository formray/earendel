//! «Scarica» for the catalog's models (offers.rs, final26 point 46): files from a pinned Hugging Face commit
//! or an Ollama registry blob digest, resumed where the download stopped
//! (`Range`), its size and SHA-256 checked against the catalog before it counts as installed. A
//! file whose bytes do not match is deleted, never used. Files go to `<models>/offers/<repo>/`.

use crate::offers::{Offer, Origin, OFFERS};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const HUGGING_FACE: &str = "https://huggingface.co";

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// downloading, verifying, installed, failed, cancelled
    pub state: String,
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
    pub projector: Option<String>,
}

#[derive(Default)]
pub struct OfferDownloads {
    running: Mutex<HashMap<String, (Progress, Arc<AtomicBool>)>>,
}

/// Where an offer's files go.
pub fn folder(models: &Path, offer: &Offer) -> PathBuf {
    models.join("offers").join(offer.repo.replace('/', "--"))
}

/// The model's and the projector's paths, when both are on disk with the catalog's size and the
/// SHA-256 recorded at download time (`<file>.sha256`).
/// Models found and downloaded from Hugging Face (not in the catalog): each verified `.gguf` under
/// `<models>/offers/`, with a verified projector of the same folder when there is one.
/// The parts of a split GGUF by its name (`<stem>-0000i-of-0000N.gguf`, llama.cpp's `gguf-split` names), from
/// any one of them: every part's path, first to last, and which one `path` is (1-based). None for a whole file.
pub fn split_parts(path: &Path) -> Option<(Vec<PathBuf>, u32)> {
    let name = path.file_name()?.to_str()?;
    let body = name.strip_suffix(".gguf")?;
    let (head, count) = body.rsplit_once("-of-")?;
    let (stem, index) = head.rsplit_once('-')?;
    let digits = |s: &str| s.len() == 5 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(index) || !digits(count) {
        return None;
    }
    let (index, count): (u32, u32) = (index.parse().ok()?, count.parse().ok()?);
    if count < 2 || index == 0 || index > count {
        return None;
    }
    Some(((1..=count).map(|i| path.with_file_name(format!("{stem}-{i:05}-of-{count:05}.gguf"))).collect(), index))
}

// Split sets use their own directory. A missing manifest here means a transfer
// is incomplete, never an old download. Detect changes since verification
// without rehashing tens of GB on each /found poll. Retry rehashes every part.
const SPLIT_PREFIX: &str = ".split-";

fn file_stamp(path: &Path) -> std::io::Result<Value> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_file() { return Err(std::io::Error::other("expected regular file")); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(json!([meta.ino(), meta.ctime(), meta.ctime_nsec(), meta.mtime(), meta.mtime_nsec()]))
    }
    #[cfg(not(unix))]
    Ok(json!(meta.modified()?))
}

fn selected_projector(model: &Path, projectors: &[&Path], split_dir: bool) -> Option<Option<PathBuf>> {
    let bytes = match std::fs::read(model.with_extension("gguf.selection.json")) {
        Ok(bytes) => bytes,
        Err(e) if !split_dir && e.kind() == std::io::ErrorKind::NotFound => {
            return Some(match projectors { [only] => Some(only.to_path_buf()), _ => None });
        }
        Err(_) => return None,
    };
    let choice: Value = serde_json::from_slice(&bytes).ok()?;
    let matches = |p: &Path, spec: &Value| {
        p.file_name().and_then(|n| n.to_str()) == spec["file"].as_str()
            && spec["size"].as_u64().zip(spec["sha256"].as_str()).is_some_and(|(size, sha)| receipt_matches(p, size, sha))
            && (!split_dir || file_stamp(p).is_ok_and(|stamp| stamp == spec["stamp"]))
    };
    if split_dir {
        let (paths, index) = split_parts(model)?;
        let specs = choice["parts"].as_array()?;
        if index != 1 || paths.len() != specs.len() || !paths.iter().zip(specs).all(|(p, spec)| matches(p, spec)) {
            return None;
        }
    } else if !matches(model, &choice["model"]) { return None; }
    match choice.get("projector")? {
        Value::Null => Some(None),
        spec => projectors.iter().find(|p| matches(p, spec)).map(|p| Some(p.to_path_buf())),
    }
}

pub fn found(models: &Path) -> Vec<Value> {
    // The offers' files and every file of the catalog's own models (a level's Qwen4 35B-A3B has no offer): each
    // has its row in the library, never one here (bug060 A2).
    let pinned = crate::catalog::Catalog::pinned();
    let catalog: HashSet<PathBuf> = OFFERS.iter().map(|o| folder(models, o).join(o.file))
        .chain(pinned.entries.iter().chain(pinned.alternatives.iter()).flat_map(|e| e.hf_files()).map(|f| f.path(models))).collect();
    found_excluding(models, &catalog)
}

/// This store contains only manual downloads. Even files named like catalog
/// entries are separate copies, not the shared files shown in catalog rows.
pub(crate) fn found_private(models: &Path) -> Vec<Value> {
    found_excluding(models, &HashSet::new())
}

fn found_excluding(models: &Path, catalog: &HashSet<PathBuf>) -> Vec<Value> {
    let mut out = Vec::new();
    let Ok(dirs) = std::fs::read_dir(models.join("offers")) else { return out };
    for entry in dirs.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
        let dir = entry.path();
        let repo = entry.file_name().to_string_lossy().replacen("--", "/", 1);
        let mut scan = |folder: &Path, split_dir: bool| {
            let verified = |p: &Path| p.extension().is_some_and(|e| e == "gguf") && p.is_file() && p.with_extension("gguf.sha256").is_file();
            let files: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| verified(p)).collect();
            let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let projectors: Vec<_> = files.iter().filter(|p| name(p).to_ascii_lowercase().contains("mmproj")).map(PathBuf::as_path).collect();
            for f in &files {
                let lower = name(f).to_ascii_lowercase();
                if lower.contains("mmproj") || crate::model_search::auxiliary(&lower) || catalog.contains(f) { continue; }
                let bytes = match split_parts(f) {
                    Some((parts, 1)) if parts.iter().all(|p| verified(p)) => parts.iter().map(|q| std::fs::metadata(q).map(|m| m.len()).unwrap_or(0)).sum(),
                    Some(_) => continue,
                    None if split_dir => continue,
                    None => std::fs::metadata(f).map(|m| m.len()).unwrap_or(0),
                };
                if crate::gguf::is_mtp_head(f).unwrap_or(false) { continue; }
                let Some(projector) = selected_projector(f, &projectors, split_dir) else { continue };
                let sha = std::fs::read_to_string(f.with_extension("gguf.sha256")).ok()
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
                out.push(json!({"repo": repo, "file": name(f), "path": f, "mmproj_path": projector, "size_bytes": bytes, "sha256": sha}));
            }
        };
        scan(&dir, false);
        for child in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if child.file_type().is_ok_and(|t| t.is_dir()) && child.file_name().to_string_lossy().starts_with(SPLIT_PREFIX) {
                scan(&child.path(), true);
            }
        }
    }
    out
}

/// The file «Rimuovi» may delete: a model `.gguf` Earendel downloaded, inside a repository's folder
/// under `<models>/offers/`. A file anywhere else (one added from the Mac, Arc's own models) is refused.
pub fn removable(models: &Path, gguf: &Path, protected: &HashSet<PathBuf>) -> Result<PathBuf, String> {
    let root = models.join("offers").canonicalize().map_err(|_| earendel_i18n::tr("nessun modello scaricato da Earendel").to_string())?;
    let file = gguf.canonicalize().map_err(|_| earendel_i18n::tr("il file non c'è più").to_string())?;
    let name = file.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let inside = file.parent().is_some_and(|dir| dir != root && dir.starts_with(&root));
    if !inside || !name.ends_with(".gguf") || name.contains("mmproj") || split_parts(&file).is_some_and(|(_, index)| index != 1) {
        return Err(earendel_i18n::tr("Earendel rimuove solo i modelli che ha scaricato nella sua cartella").into());
    }
    if protected.contains(&file) {
        return Err(earendel_i18n::pick("Questo file serve a un modello di Arc.", "An Arc model requires this file.").into());
    }
    Ok(file)
}

/// Removes a downloaded model ([`removable`]): the file, its recorded SHA-256, the folder's
/// projector when no other model is left beside it, the folder when empty. The bytes freed.
pub fn remove(models: &Path, gguf: &Path, protected: &HashSet<PathBuf>) -> Result<u64, String> {
    let file = removable(models, gguf, protected)?;
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let mut freed = size(&file);
    std::fs::remove_file(&file).map_err(|e| earendel_i18n::trf!("non rimosso: {}", e))?;
    let _ = std::fs::remove_file(file.with_extension("gguf.sha256"));
    let _ = std::fs::remove_file(file.with_extension("gguf.selection.json"));
    // A split model leaves whole: its other parts with it, never part by part (bug060 A2).
    for part in split_parts(&file).map(|(all, _)| all).unwrap_or_default().into_iter().filter(|p| *p != file && p.is_file()) {
        if part.canonicalize().is_ok_and(|f| protected.contains(&f)) {
            continue;
        }
        let bytes = size(&part);
        if std::fs::remove_file(&part).is_ok() {
            freed += bytes;
            let _ = std::fs::remove_file(part.with_extension("gguf.sha256"));
            let _ = std::fs::remove_file(part.with_extension("gguf.selection.json"));
        }
    }
    let left: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    let model_left = left.iter().any(|p| {
        let n = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        (n.ends_with(".gguf") || n.ends_with(".gguf.part")) && !n.contains("mmproj")
    });
    if !model_left {
        for p in left {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            if name.contains("mmproj") && name.ends_with(".gguf") && p.canonicalize().is_ok_and(|f| !protected.contains(&f)) {
                let bytes = size(&p);
                if std::fs::remove_file(&p).is_ok() {
                    freed += bytes;
                    let _ = std::fs::remove_file(p.with_extension("gguf.sha256"));
                }
            }
        }
        let _ = std::fs::remove_dir(&dir);
    }
    Ok(freed)
}

fn receipt_matches(path: &Path, size: u64, sha: &str) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() == size)
        && std::fs::read_to_string(path.with_extension("gguf.sha256")).is_ok_and(|s| s.trim() == sha)
}

pub fn installed(models: &Path, offer: &Offer) -> Option<(PathBuf, Option<PathBuf>)> {
    let dir = folder(models, offer);
    let ok = |file: &str, size: u64, sha: &str| {
        let path = dir.join(file);
        receipt_matches(&path, size, sha).then_some(path)
    };
    let model = ok(offer.file, offer.size_bytes, offer.sha256)?;
    match offer.mmproj {
        Some((file, size, sha)) => Some((model, Some(ok(file, size, sha)?))),
        None => Some((model, None)),
    }
}

/// Hash bytes already on disk before resuming a partial file or reusing a complete part.
fn hash_existing(mut file: std::fs::File, progress: &mut dyn FnMut(u64), stop: &AtomicBool) -> Result<(Sha256, u64), String> {
    let mut hasher = Sha256::new();
    let mut have = 0;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if stop.load(Ordering::SeqCst) { return Err("annullato".into()); }
        let count = file.read(&mut buf).map_err(|e| e.to_string())?;
        if count == 0 { return Ok((hasher, have)); }
        hasher.update(&buf[..count]);
        have += count as u64;
        progress(have);
    }
}

/// A projector may fail after the much larger model was verified. On retry the receipt names
/// the expected download; check the current bytes too before counting that part as complete.
fn fetch_offer_part(url: &str, path: &Path, size: u64, sha: &str, progress: &mut dyn FnMut(&'static str, u64), stop: &AtomicBool) -> Result<(), String> {
    if receipt_matches(path, size, sha) {
        if let Ok(file) = std::fs::File::open(path) {
            let (hasher, bytes) = hash_existing(file, &mut |n| progress("verifying", n), stop)?;
            if bytes == size && hex(&hasher.finalize()) == sha { return Ok(()); }
            std::fs::remove_file(path.with_extension("gguf.sha256")).map_err(|e| e.to_string())?;
            progress("downloading", 0);
        }
    }
    fetch_with_phase(url, path, size, sha, progress, stop)
}

/// One file: resumed from `<path>.part`, hashed as it arrives, renamed into place only when its
/// size and SHA-256 are the catalog's. `progress(done)` after each piece; `stop` ends it.
pub fn fetch(url: &str, path: &Path, size: u64, sha256: &str, progress: &mut dyn FnMut(u64), stop: &AtomicBool) -> Result<(), String> {
    fetch_with_phase(url, path, size, sha256, &mut |_, n| progress(n), stop)
}

fn fetch_with_phase(url: &str, path: &Path, size: u64, sha256: &str, progress: &mut dyn FnMut(&'static str, u64), stop: &AtomicBool) -> Result<(), String> {
    let part = path.with_extension("gguf.part");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let (mut hasher, mut have) = match std::fs::File::open(&part) {
        Ok(file) => hash_existing(file, &mut |n| progress("verifying", n), stop)?,
        Err(_) => (Sha256::new(), 0),
    };
    if have > size {
        let _ = std::fs::remove_file(&part);
        return Err(earendel_i18n::tr("il file parziale è più grande di quello vero: riparto da zero").into());
    }
    if have < size {
        progress("downloading", have);
        let mut headers = vec![("User-Agent".to_string(), format!("Earendel/{}", env!("CARGO_PKG_VERSION")))];
        if have > 0 {
            headers.push(("Range".into(), format!("bytes={have}-")));
        }
        let request = earendel_setup::http::Request { url: url.to_string(), method: Some("GET".into()), data: None, headers, timeout: Some(60.0) };
        let mut response = earendel_setup::http::urlopen(&request).map_err(|e| earendel_i18n::trf!("download interrotto: {}", e.message))?;
        if have > 0 && response.status != 206 {
            // The server sent the whole file: start again from the first byte.
            hasher = Sha256::new();
            have = 0;
        }
        let mut out = std::fs::OpenOptions::new().create(true).write(true).append(have > 0).truncate(have == 0).open(&part).map_err(|e| e.to_string())?;
        loop {
            if stop.load(Ordering::SeqCst) {
                return Err("annullato".into());
            }
            let chunk = response.read(1 << 20).map_err(|e| earendel_i18n::trf!("download interrotto: {}", e.message))?;
            if chunk.is_empty() {
                break;
            }
            if have + chunk.len() as u64 > size {
                let _ = std::fs::remove_file(&part);
                return Err(earendel_i18n::tr("il server ha mandato più byte di quelli del catalogo: file scartato").into());
            }
            out.write_all(&chunk).map_err(|e| e.to_string())?;
            hasher.update(&chunk);
            have += chunk.len() as u64;
            progress("downloading", have);
        }
    }
    if have != size {
        return Err(earendel_i18n::trf!("arrivati {} byte su {}: riprova, il download riparte da qui", have, size));
    }
    progress("verifying", have);
    let got = hex(&hasher.finalize());
    if got != sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(earendel_i18n::tr("l'impronta SHA-256 non è quella del catalogo: file scartato").into());
    }
    std::fs::rename(&part, path).map_err(|e| e.to_string())?;
    std::fs::write(path.with_extension("gguf.sha256"), sha256).map_err(|e| e.to_string())?;
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn catalog_parts(offer: &Offer, hf_base: &str, registry: &str) -> Vec<(String, String, u64, String)> {
    std::iter::once((offer.file, offer.size_bytes, offer.sha256)).chain(offer.mmproj).map(|(name, size, sha)| {
        let url = match offer.origin {
            Origin::HuggingFace(commit) => format!("{}/{}/resolve/{commit}/{name}", hf_base.trim_end_matches('/'), offer.repo),
            Origin::Ollama { .. } => format!("{}/v2/{}/blobs/sha256:{sha}", registry.trim_end_matches('/'), offer.repo),
        };
        (url, name.to_owned(), size, sha.to_owned())
    }).collect()
}

fn is_found_key(key: &str) -> bool {
    key.split('/').nth(2).is_some()
}

type DownloadPart = (String, String, u64, String);

// Valid paths are repository-relative URL segments. A shard set must be the
// complete, ordered series at the exact same remote path as the first part.
fn found_part(v: &Value, projector: bool) -> Result<(String, u64, String), String> {
    let bad = earendel_i18n::tr("file, dimensione o impronta non validi");
    let name = v["file"].as_str().ok_or(bad)?;
    let lower = name.to_ascii_lowercase();
    if name.len() > 1024 || !name.ends_with(".gguf") || name.contains("..")
        || name.split('/').any(|s| s.is_empty() || s.len() > 220 || s.starts_with('.') ||
            !s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')))
        || crate::model_search::auxiliary(&lower) || lower.rsplit('/').next().is_some_and(|s| s.contains("mmproj")) != projector {
        return Err(bad.into());
    }
    let sha = v["sha256"].as_str().filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())).ok_or(bad)?;
    let size = v["size_bytes"].as_u64().filter(|n| *n > 0).ok_or(bad)?;
    Ok((name.into(), size, sha.to_ascii_lowercase()))
}

fn looks_split(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower).trim_end_matches(".gguf");
    file.rsplit_once("-of-").is_some_and(|(head, count)| {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        digits(count) || head.rsplit_once('-').is_some_and(|(_, index)| digits(index))
    })
}

// Never resume a partial file or overwrite a receipt through a link. The
// preview's writable tree must not provide a path into the shared store.
fn unlinked_target(file: &Path) -> bool {
    let meta = match std::fs::symlink_metadata(file) {
        Ok(meta) => meta,
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
    };
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 { return false; }
    meta.is_file()
}

fn safe_destination(file: &Path) -> bool {
    ["gguf", "gguf.sha256", "gguf.part", "gguf.selection.tmp", "gguf.selection.json"]
        .iter().all(|ext| unlinked_target(&file.with_extension(ext)))
}

pub(crate) fn private_offer_safe(models: &Path, offer: &Offer) -> bool {
    let dir = folder(models, offer);
    !dir.is_symlink() && safe_destination(&dir.join(offer.file))
        && offer.mmproj.is_none_or(|(name, _, _)| safe_destination(&dir.join(name)))
}

// For an ordinary model record the chosen projector before the download,
// including an explicit model-only choice. For split sets publish the manifest
// only after all shards and the optional projector have been verified.
fn record_selection(dir: &Path, parts: &[DownloadPart], model_parts: usize, stamps: &[Value]) -> std::io::Result<()> {
    let spec = |i: usize| {
        let (_, name, size, sha) = &parts[i];
        let file = Path::new(name).file_name().unwrap_or_default();
        let mut v = json!({"file": file.to_str(), "size": size, "sha256": sha});
        if let Some(stamp) = stamps.get(i) { v["stamp"] = stamp.clone(); }
        v
    };
    let mut choice = json!({"projector": (parts.len() > model_parts).then(|| spec(model_parts))});
    if model_parts > 1 {
        choice["parts"] = Value::Array((0..model_parts).map(spec).collect());
    } else {
        choice["model"] = spec(0);
    }
    let model = dir.join(Path::new(&parts[0].1).file_name().unwrap_or_default());
    let tmp = model.with_extension("gguf.selection.tmp");
    std::fs::create_dir_all(dir)?;
    std::fs::write(&tmp, choice.to_string())?;
    std::fs::rename(tmp, model.with_extension("gguf.selection.json"))
}

impl OfferDownloads {
    /// Found downloads are keyed by owner/repository/path. Catalog keys are filenames.
    pub fn found_transfers(&self) -> Vec<Value> {
        let running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        running.iter().filter(|(key, _)| is_found_key(key)).map(|(key, (p, _))| {
            json!({"key": key, "state": p.state, "done": p.done, "total": p.total, "projector": p.projector, "error": p.error})
        }).collect()
    }

    pub fn progress(&self, file: &str) -> Option<Progress> {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).get(file).map(|(p, _)| p.clone())
    }

    fn set(&self, file: &str, update: impl FnOnce(&mut Progress)) {
        if let Some((p, _)) = self.running.lock().unwrap_or_else(|e| e.into_inner()).get_mut(file) {
            update(p);
        }
    }

    /// A model found on Hugging Face (model_search.rs), not in the catalog: `{repo, revision, file,
    /// size_bytes, sha256, parts?, mmproj?}`. For a split GGUF, file/size/hash refer to
    /// part one, repeated as the first entry in the complete ordered parts array.
    pub fn start_found(self: &Arc<Self>, v: &Value, models: &Path, base: &str) -> Result<Value, String> {
        let repo = v["repo"].as_str().filter(|r| crate::model_search::repo_ok(r)).ok_or(earendel_i18n::tr("repository non valido"))?;
        let revision = v["revision"].as_str().filter(|s| s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())).ok_or(earendel_i18n::tr("commit non valido"))?;
        let model = found_part(v, false)?;
        let key = format!("{repo}/{}", model.0);
        let mut dir = models.join("offers").join(repo.replace('/', "--"));
        if dir.is_symlink() { return Err(earendel_i18n::tr("cartella del modello non valida").into()); }
        let mut parts = if looks_split(&model.0) || v.get("parts").is_some() {
            let bad = earendel_i18n::tr("parti GGUF mancanti o non valide");
            let rows = v["parts"].as_array().filter(|a| (2..=128).contains(&a.len())).ok_or(bad)?;
            let suffix = format!("-00001-of-{:05}.gguf", rows.len());
            let stem = model.0.strip_suffix(&suffix).filter(|s| !s.is_empty() && !s.ends_with('/')).ok_or(bad)?;
            let mut shards = Vec::with_capacity(rows.len());
            for (i, row) in rows.iter().enumerate() {
                let part = found_part(row, false)?;
                if part.0 != format!("{stem}-{:05}-of-{:05}.gguf", i + 1, rows.len()) || (i == 0 && part != model) {
                    return Err(bad.into());
                }
                shards.push(part);
            }
            // Keep basenames for llama.cpp, but never let subfolders with equal
            // basenames overwrite one another or a catalog model.
            dir.push(format!("{SPLIT_PREFIX}{}", hex(&Sha256::digest(model.0.as_bytes()))));
            if dir.is_symlink() { return Err(bad.into()); }
            shards
        } else {
            vec![model]
        };
        let model_parts = parts.len();
        if !v["mmproj"].is_null() {
            let projector = found_part(&v["mmproj"], true)?;
            if looks_split(&projector.0) { return Err(earendel_i18n::tr("il proiettore delle immagini non è valido").into()); }
            parts.push(projector);
        }
        for (name, _, _) in &parts {
            let file = dir.join(Path::new(name).file_name().unwrap_or_default());
            if !safe_destination(&file) {
                return Err(earendel_i18n::tr("destinazione del download non valida").into());
            }
        }
        let urls = parts.into_iter().map(|(name, size, sha)| {
            (format!("{}/{repo}/resolve/{revision}/{name}", base.trim_end_matches('/')), name, size, sha)
        }).collect();
        self.run(&key, dir, urls, model_parts)
    }

    /// Starts the offer named by its model `file`, from its pinned origin.
    pub fn start(self: &Arc<Self>, file: &str, models: &Path, hf_base: &str, registry: &str) -> Result<Value, String> {
        let offer = OFFERS.iter().find(|o| o.file == file).ok_or(earendel_i18n::tr("questo modello non è nel catalogo"))?;
        if installed(models, offer).is_some() {
            return Ok(json!({"file": file, "state": "installed"}));
        }
        let urls = catalog_parts(offer, hf_base, registry);
        self.run(file, folder(models, offer), urls, 1)
    }

    fn run(self: &Arc<Self>, file: &str, dir: PathBuf, parts: Vec<DownloadPart>, model_parts: usize) -> Result<Value, String> {
        let total = parts.iter().try_fold(0u64, |sum, p| sum.checked_add(p.2)).ok_or(earendel_i18n::tr("dimensione totale non valida"))?;
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
            if running.get(file).is_some_and(|(p, _)| p.state == "downloading" || p.state == "verifying") {
                return Ok(json!({"file": file, "state": "downloading"}));
            }
            let projector = parts.get(model_parts).map(|p| p.1.clone());
            running.insert(file.into(), (Progress { state: "downloading".into(), done: 0, total, error: None, projector }, stop.clone()));
        }
        let me = self.clone();
        let answer = json!({"file": file, "state": "downloading"});
        let file = file.to_string();
        std::thread::spawn(move || {
            let fail = |why: String| me.set(&file, |p| {
                p.state = if stop.load(Ordering::SeqCst) { "cancelled".into() } else { "failed".into() };
                p.error = Some(why);
            });
            let mut stamps = Vec::new();
            if is_found_key(&file) && model_parts == 1 {
                if let Err(e) = record_selection(&dir, &parts, model_parts, &[]) { return fail(e.to_string()); }
            }
            let mut before = 0u64;
            for (url, name, size, sha) in &parts {
                let local = dir.join(Path::new(name).file_name().unwrap_or_default());
                let result = fetch_offer_part(url, &local, *size, sha, &mut |phase, done| me.set(&file, |p| {
                    if p.state != phase { p.state = phase.into(); }
                    p.done = before + done.min(*size);
                }), &stop);
                if let Err(why) = result { return fail(why); }
                // Save each stamp at verification time. An earlier shard can
                // change on disk while the remaining GB are still in flight.
                if model_parts > 1 {
                    match file_stamp(&local) {
                        Ok(stamp) => stamps.push(stamp),
                        Err(e) => return fail(e.to_string()),
                    }
                }
                before += size;
            }
            if model_parts > 1 {
                if let Err(e) = record_selection(&dir, &parts, model_parts, &stamps) { return fail(e.to_string()); }
            }
            me.set(&file, |p| {
                p.state = "installed".into();
                p.done = p.total;
            });
        });
        Ok(answer)
    }

    pub fn cancel(&self, file: &str) -> bool {
        match self.running.lock().unwrap_or_else(|e| e.into_inner()).get(file) {
            Some((_, stop)) => {
                stop.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_urls_sizes_and_checksums_match_the_archived_manifest() {
        let bytes = include_bytes!("../tests/fixtures/qwen36-mtp-manifest.json");
        let manifest: Value = serde_json::from_slice(bytes).unwrap();
        let digest = format!("{:x}", Sha256::digest(bytes));
        let offer = OFFERS.iter().find(|o| matches!(o.origin, Origin::Ollama { manifest, .. } if manifest == digest)).unwrap();
        let parts = catalog_parts(offer, HUGGING_FACE, crate::REGISTRY);
        assert_eq!(parts.len(), 2);
        for ((url, file, size, sha), kind) in parts.iter().zip(["model", "projector"]) {
            let media_type = format!("application/vnd.ollama.image.{kind}");
            let layer = manifest["layers"].as_array().unwrap().iter().find(|layer| layer["mediaType"] == media_type).unwrap();
            let blob = layer["digest"].as_str().unwrap();
            assert_eq!(url, &format!("https://registry.ollama.ai/v2/library/qwen3.6/blobs/{blob}"));
            assert_eq!(Some(sha.as_str()), blob.strip_prefix("sha256:"));
            assert_eq!(Some(*size), layer["size"].as_u64());
            assert_eq!(file.starts_with("mmproj-"), kind == "projector");
        }
    }
}
