//! GGUF files for the pinned models, found by digest.
//!
//! Two roots, searched in order: Earendel's own store (`<support>/models`, written only by
//! [`crate::pull`]) and Ollama's (`OLLAMA_MODELS` or `~/.ollama/models`), which is only read.
//! A model is usable when a manifest whose SHA-256 equals the pinned digest is found (as a blob,
//! Ollama 0.40's `manifests-v2` layout, or as a tag file, the older `manifests` layout), and every
//! layer it lists is a blob of the stated size. The manifest's digest pins the layers' digests,
//! so the files are mapped by digest and never copied, renamed or written.
//!
//! Aliases made by `/api/copy` live in `<own>/aliases.json`; deleting a name only removes an
//! alias, never a file.
//!
//! A Hugging Face model may also be kept in the person's external models folder (Settings › Models,
//! `external_models_dir`; founder 2026-12-09: «se non abbiamo l'opzione per usare un SSD esterno,
//! creiamola»), laid out as the internal one (`offers/<repo>/<file>` with its `.sha256` marker) and
//! searched after it. The names kept there (`external_models`) are remembered, so with the disk
//! unplugged such a model is «disk not connected», never «not downloaded», and nothing downloads it
//! again onto the internal disk.

use crate::catalog::{Catalog, Entry};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Own,
    Ollama,
    /// A GGUF file the person chose for a level («Usa per», role_files.rs).
    File,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Own => "earendel",
            Origin::Ollama => "ollama",
            Origin::File => "file",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub media_type: String,
    /// Hex SHA-256 without the `sha256:` prefix.
    pub hex: String,
    pub size: u64,
}

impl Layer {
    pub fn kind(&self) -> &str {
        self.media_type.rsplit('.').next().unwrap_or("")
    }
}

#[derive(Debug, Clone)]
pub struct Resolved {
    pub entry: Entry,
    pub model: PathBuf,
    pub model_hex: String,
    pub projector: Option<PathBuf>,
    /// The Modelfile parameters (`application/vnd.ollama.image.params`): sampling defaults.
    pub params: Map<String, Value>,
    pub origin: Origin,
    /// Sum of the model and projector sizes.
    pub size: u64,
    /// The separate MTP head (`spec-draft-model`), for a Hugging Face level that has one.
    pub draft: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Store {
    pub own: PathBuf,
    pub ollama: Option<PathBuf>,
    /// The external models folder and the models kept there, shared by every clone: a change in
    /// Settings applies at once.
    pub external: Arc<RwLock<External>>,
    /// `own` is the folder the person chose (`models_dir`), which may be on a disk that is unplugged.
    pub own_chosen: bool,
}

/// The person's external models folder (`external_models_dir`) and the catalog names kept there
/// (`external_models`): their downloads go there, and with the folder missing they are «disk not connected».
#[derive(Debug, Clone, Default, PartialEq)]
pub struct External {
    pub dir: Option<PathBuf>,
    pub models: Vec<String>,
}

/// The reason a model kept on the external folder cannot be used or downloaded now.
pub fn disk_not_connected(name: &str, dir: &Path) -> String {
    format!("{name}: disk not connected ({} is not there)", dir.display())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether the file's SHA-256 is `hex` (reads the whole file).
pub fn verify_file(path: &Path, expected: &str) -> std::io::Result<bool> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()) == expected.to_ascii_lowercase())
}

pub fn parse_manifest(bytes: &[u8]) -> Result<Vec<Layer>, String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("manifest is not JSON: {e}"))?;
    let layers = v["layers"].as_array().ok_or("manifest has no layers")?;
    layers
        .iter()
        .map(|l| {
            let digest = l["digest"].as_str().ok_or("layer without digest")?;
            let hex = digest.strip_prefix("sha256:").ok_or("layer digest is not sha256")?;
            if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("bad layer digest {digest}"));
            }
            Ok(Layer { media_type: l["mediaType"].as_str().unwrap_or("").into(), hex: hex.to_ascii_lowercase(), size: l["size"].as_u64().ok_or("layer without size")? })
        })
        .collect()
}

impl Store {
    pub fn new(own: PathBuf, ollama: Option<PathBuf>) -> Store {
        Store { own, ollama, external: Arc::default(), own_chosen: false }
    }

    /// This store with an external models folder and the names kept there.
    pub fn with_external(self, dir: Option<PathBuf>, models: Vec<String>) -> Store {
        self.set_external(dir, models);
        self
    }

    pub fn external(&self) -> External {
        self.external.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_external(&self, dir: Option<PathBuf>, models: Vec<String>) {
        *self.external.write().unwrap_or_else(|e| e.into_inner()) = External { dir, models };
    }

    /// The external folder is set and there (its disk plugged in).
    pub fn external_connected(&self) -> bool {
        self.external().dir.is_some_and(|d| d.is_dir())
    }

    /// `name` is kept on the external folder: its download goes there.
    pub fn kept_external(&self, name: &str) -> bool {
        self.external().models.iter().any(|m| m == name)
    }

    /// Remembers `name` as kept on the external folder; whether the list changed.
    pub fn remember_external(&self, name: &str) -> bool {
        let mut x = self.external.write().unwrap_or_else(|e| e.into_inner());
        if x.models.iter().any(|m| m == name) {
            return false;
        }
        x.models.push(name.to_string());
        true
    }

    /// Whether `path` is inside the external folder.
    pub fn is_external(&self, path: &Path) -> bool {
        self.external().dir.is_some_and(|d| path.starts_with(&d))
    }

    /// «internal» or «external»: where a model's file is.
    pub fn location(&self, path: &Path) -> &'static str {
        if self.is_external(path) { "external" } else { "internal" }
    }

    /// The models folder the person chose (`models_dir`) is on another disk than the Mac's own: Settings
    /// says so instead of «this Mac's disk» (founder, 2026-12-09: rc.15 said the models stayed on the Mac
    /// while every one was on the external SSD).
    pub fn own_on_external_disk(&self) -> bool {
        self.own_chosen && std::env::var_os("HOME").is_some_and(|home| on_other_disk(&self.own, Path::new(&home)))
    }

    /// «external» or «mac»: the disk a model's file is on, for Settings (the external folder, or a models
    /// folder chosen on an external disk). `location` keeps saying which folder.
    pub fn disk(&self, path: &Path) -> &'static str {
        if self.is_external(path) || (self.own_on_external_disk() && path.starts_with(&self.own)) { "external" } else { "mac" }
    }

    /// A Hugging Face file on disk with its size and marker: the internal folder first, then the external one.
    pub fn hf_present(&self, f: &crate::catalog::HfFile) -> Option<PathBuf> {
        f.present(&self.own).or_else(|| self.external().dir.filter(|d| d.is_dir()).and_then(|d| f.present(&d)))
    }

    /// The models folder the person chose (`models_dir`) is on a disk that is not connected now: the folder
    /// is not there and neither is its parent, or it is a volume's own root (`/Volumes/<disk>`). A chosen
    /// folder whose parent is there is only new, and its first download creates it.
    pub fn own_unplugged(&self) -> bool {
        self.own_chosen && !self.own.is_dir()
            && (self.own.parent().is_none_or(|p| !p.is_dir()) || self.own.parent() == Some(Path::new("/Volumes")))
    }

    /// A model that cannot be used because its disk is not connected now: «not available: disk not
    /// connected», never downloaded by itself. A Hugging Face model kept on the external folder with that
    /// folder gone and not on the internal disk either; or, with the chosen models folder unplugged, any
    /// model not found elsewhere (the external folder, Ollama's store).
    pub fn disconnected(&self, e: &Entry) -> bool {
        self.external_unplugged(e) || (e.file.is_none() && self.own_unplugged() && self.resolve_files(e).is_err())
    }

    fn external_unplugged(&self, e: &Entry) -> bool {
        let x = self.external();
        e.hf.is_some() && e.file.is_none() && x.models.iter().any(|m| *m == e.name) && x.dir.as_ref().is_some_and(|d| !d.is_dir())
            && e.hf_files().iter().any(|f| f.present(&self.own).is_none())
    }

    /// Where `e`'s download goes: the external folder for a model kept there (an error while its disk
    /// is not connected), else the internal one.
    pub fn download_root(&self, e: &Entry) -> Result<PathBuf, String> {
        let x = self.external();
        match x.dir {
            Some(d) if x.models.iter().any(|m| *m == e.name) => {
                if d.is_dir() { Ok(d) } else { Err(disk_not_connected(&e.name, &d)) }
            }
            _ if self.own_unplugged() => Err(disk_not_connected(&e.name, &self.own)),
            _ => Ok(self.own.clone()),
        }
    }

    /// A file put in the external folder by hand (copied, or downloaded by another program) with the
    /// catalog's size and no marker yet: its SHA-256 is read once (the whole file) and, when it is the
    /// catalog's, the marker is written beside it, so the model counts. A file that does not match is left
    /// as it is and not used. Whether the file is now present there.
    pub fn adopt_external(&self, f: &crate::catalog::HfFile) -> bool {
        let Some(dir) = self.external().dir.filter(|d| d.is_dir()) else { return false };
        if f.present(&dir).is_some() {
            return true;
        }
        let path = f.path(&dir);
        if !std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == f.size) || path.with_extension("gguf.sha256").exists() {
            return false;
        }
        match verify_file(&path, &f.sha256) {
            Ok(true) => std::fs::write(path.with_extension("gguf.sha256"), &f.sha256).is_ok() && f.present(&dir).is_some(),
            _ => false,
        }
    }

    /// The folders of this launch: own models in `EARENDEL_MODELS_DIR`, else model-engine.json
    /// `models_dir`, else `<support>/models`. Ollama's store is read (never written) only when
    /// asked: `OLLAMA_MODELS`, or `ollama_models` (a path, or `true` for `~/.ollama/models`).
    pub fn for_settings(s: &crate::settings::Settings, support: &Path, env: &dyn Fn(&str) -> Option<String>) -> Store {
        let var = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let env_own = var("EARENDEL_MODELS_DIR");
        let own_chosen = env_own.is_none() && s.models_dir.is_some();
        let own = env_own.or_else(|| s.models_dir.clone()).unwrap_or_else(|| support.join("models"));
        let ollama = var("OLLAMA_MODELS").or_else(|| match &s.ollama_models {
            Some(Value::String(p)) if !p.is_empty() => Some(PathBuf::from(p)),
            Some(Value::Bool(true)) => Some(PathBuf::from(env("HOME").unwrap_or_else(|| "/".into())).join(".ollama/models")),
            _ => None,
        });
        let mut store = Store::new(own, ollama).with_external(s.external_models_dir.clone(), s.external_models.clone());
        store.own_chosen = own_chosen;
        store
    }

    pub fn default_paths() -> Store {
        let s = crate::settings::Settings::read(&crate::settings::support_dir().join(crate::settings::FILE));
        Store::for_settings(&s, &crate::settings::support_dir(), &|k| std::env::var(k).ok())
    }

    fn roots(&self) -> Vec<(&Path, Origin)> {
        let mut r = vec![(self.own.as_path(), Origin::Own)];
        if let Some(o) = &self.ollama {
            r.push((o.as_path(), Origin::Ollama));
        }
        r
    }

    pub fn own_blob(&self, hex: &str) -> PathBuf {
        self.own.join("blobs").join(format!("sha256-{hex}"))
    }

    /// The blob with this digest and size, own store first.
    pub fn blob(&self, hex: &str, size: Option<u64>) -> Result<(PathBuf, Origin), String> {
        let mut wrong = None;
        for (root, origin) in self.roots() {
            let path = root.join("blobs").join(format!("sha256-{hex}"));
            match std::fs::metadata(&path) {
                Ok(m) if m.is_file() && size.is_none_or(|s| s == m.len()) => return Ok((path, origin)),
                Ok(m) if m.is_file() => wrong = Some(format!("blob sha256:{hex} has size {} instead of {}", m.len(), size.unwrap_or(0))),
                _ => {}
            }
        }
        Err(wrong.unwrap_or_else(|| format!("blob sha256:{hex} not found")))
    }

    /// The manifest bytes whose SHA-256 is the entry's pinned digest.
    pub fn manifest(&self, e: &Entry) -> Result<(Vec<u8>, Origin), String> {
        let check = |bytes: Vec<u8>| (sha256_hex(&bytes) == e.manifest_digest).then_some(bytes);
        for (root, origin) in self.roots() {
            // As a blob (Earendel's store and Ollama's manifests-v2 both keep it there).
            if let Some(b) = std::fs::read(root.join("blobs").join(format!("sha256-{}", e.manifest_digest))).ok().and_then(check) {
                return Ok((b, origin));
            }
            // As a tag file: Earendel's `manifests/<repo>/<tag>`, Ollama's older layout.
            let dirs = [root.join("manifests").join(&e.repo), root.join("manifests/registry.ollama.ai/library").join(&e.repo)];
            for dir in dirs {
                let Ok(items) = std::fs::read_dir(&dir) else { continue };
                for item in items.flatten() {
                    if let Some(b) = std::fs::read(item.path()).ok().and_then(check) {
                        return Ok((b, origin));
                    }
                }
            }
        }
        Err(format!("{} is not on this Mac (manifest sha256:{} not found)", e.name, &e.manifest_digest[..12]))
    }

    /// Every file of `e` on disk: usable ([`Store::resolve`]) and, for a Hugging Face level, its picture
    /// projector too. A level usable without its projector (an install from before 2026-12-11) is still
    /// downloaded, the projector alone.
    pub fn complete(&self, e: &Entry) -> bool {
        self.resolve(e).is_ok() && (e.file.is_some() || e.mmproj.as_ref().is_none_or(|p| self.hf_present(p).is_some()))
    }

    pub fn resolve(&self, e: &Entry) -> Result<Resolved, String> {
        if self.external_unplugged(e) {
            return Err(disk_not_connected(&e.name, &self.external().dir.unwrap_or_default()));
        }
        let found = self.resolve_files(e);
        if found.is_err() && e.file.is_none() && self.own_unplugged() {
            return Err(disk_not_connected(&e.name, &self.own));
        }
        found
    }

    /// `e`'s files where they are, with no word on an unplugged disk.
    fn resolve_files(&self, e: &Entry) -> Result<Resolved, String> {
        if let (Some(h), None) = (&e.hf, &e.file) {
            let model = self.hf_present(h).ok_or_else(|| format!("{} is not on this Mac ({} {} not found)", e.name, h.repo, h.file))?;
            if let Some(part) = e.parts.iter().find(|p| self.hf_present(p).is_none()) {
                return Err(format!("{} is not on this Mac ({} {} not found)", e.name, part.repo, part.file));
            }
            let draft = match &e.draft {
                Some(d) => Some(self.hf_present(d).ok_or_else(|| format!("{}: MTP head {} not found", e.name, d.file))?),
                None => None,
            };
            // The picture projector once it is on disk; until its download ends the model answers in words.
            let projector = e.mmproj.as_ref().and_then(|p| self.hf_present(p));
            let size = e.hf_files().iter().filter(|f| e.mmproj.as_ref() != Some(*f) || projector.is_some()).map(|f| f.size).sum();
            let params = e.defaults.iter().map(|(k, v)| (k.clone(), serde_json::json!(v))).collect();
            return Ok(Resolved { entry: e.clone(), model, model_hex: h.sha256.clone(), projector, params, origin: Origin::Own, size, draft });
        }
        if let Some(file) = &e.file {
            let len = |p: &std::path::Path| std::fs::metadata(p).map(|m| m.len()).map_err(|err| format!("{}: {} ({err})", e.name, p.display()));
            let model_len = crate::gguf::metadata(&file.gguf).ok()
                .and_then(|meta| crate::gguf::model_bytes(&file.gguf, &meta).ok());
            let size = match model_len { Some(n) => n, None => len(&file.gguf)? } + match &file.mmproj { Some(p) => len(p)?, None => 0 } + match &file.draft { Some(p) => len(p)?, None => 0 };
            return Ok(Resolved { entry: e.clone(), model: file.gguf.clone(), model_hex: format!("file-{size}"), projector: file.mmproj.clone(),
                                 params: Map::new(), origin: Origin::File, size, draft: None });
        }
        let (bytes, _) = self.manifest(e)?;
        let layers = parse_manifest(&bytes)?;
        let model = layers.iter().find(|l| l.kind() == "model").ok_or_else(|| format!("{}: manifest has no model layer", e.name))?;
        let (model_path, origin) = self.blob(&model.hex, Some(model.size)).map_err(|err| format!("{}: {err}", e.name))?;
        let mut size = model.size;
        let projector = match layers.iter().find(|l| l.kind() == "projector") {
            Some(p) => {
                size += p.size;
                Some(self.blob(&p.hex, Some(p.size)).map_err(|err| format!("{}: projector {err}", e.name))?.0)
            }
            None => None,
        };
        let params = match layers.iter().find(|l| l.kind() == "params") {
            Some(p) => {
                let (path, _) = self.blob(&p.hex, Some(p.size)).map_err(|err| format!("{}: params {err}", e.name))?;
                match std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
                    Some(Value::Object(m)) => m,
                    _ => return Err(format!("{}: params are not a JSON object", e.name)),
                }
            }
            None => Map::new(),
        };
        Ok(Resolved { entry: e.clone(), model: model_path, model_hex: model.hex.clone(), projector, params, origin, size, draft: None })
    }

    fn aliases_path(&self) -> PathBuf {
        self.own.join("aliases.json")
    }

    pub fn aliases(&self) -> Map<String, Value> {
        match std::fs::read(self.aliases_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        }
    }

    fn write_aliases(&self, m: &Map<String, Value>) -> Result<(), String> {
        std::fs::create_dir_all(&self.own).map_err(|e| e.to_string())?;
        let tmp = self.own.join("aliases.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&Value::Object(m.clone())).unwrap()).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, self.aliases_path()).map_err(|e| e.to_string())
    }

    /// The catalog entry a caller's name stands for: an alias, else the catalog's own lookup.
    pub fn canonical<'a>(&self, name: &str, catalog: &'a Catalog) -> Option<&'a Entry> {
        let key = name.strip_suffix(":latest").unwrap_or(name);
        if let Some(target) = self.aliases().get(key).and_then(Value::as_str) {
            return catalog.find(target);
        }
        catalog.find(name)
    }

    pub fn copy(&self, source: &str, destination: &str, catalog: &Catalog) -> Result<(), String> {
        let e = self.canonical(source, catalog).ok_or_else(|| format!("model '{source}' not found"))?;
        let dst = destination.strip_suffix(":latest").unwrap_or(destination);
        if catalog.find(dst).is_some_and(|d| d.name == e.name) {
            return Ok(());
        }
        if catalog.find(dst).is_some() {
            return Err(format!("'{destination}' is another pinned model"));
        }
        let mut m = self.aliases();
        m.insert(dst.into(), Value::String(e.name.clone()));
        self.write_aliases(&m)
    }

    /// Removes an alias. A pinned model's own name is refused (the engine never deletes model
    /// files); its source name succeeds without effect, as after Ollama's copy-then-delete.
    pub fn delete(&self, name: &str, catalog: &Catalog) -> Result<(), String> {
        let key = name.strip_suffix(":latest").unwrap_or(name);
        let mut m = self.aliases();
        if m.remove(key).is_some() {
            return self.write_aliases(&m);
        }
        match catalog.find(key) {
            Some(e) if e.name == key => Err(format!("{key} is a pinned model: the embedded engine never deletes model files")),
            Some(_) => Ok(()),
            None => Err(format!("model '{name}' not found")),
        }
    }
}

/// `path` is on another disk than `reference` (the Mac's own, through the home folder): their devices
/// differ, or `path` is missing under /Volumes (an external disk that is unplugged).
pub fn on_other_disk(path: &Path, reference: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let device = |p: &Path| p.ancestors().find_map(|a| std::fs::metadata(a).ok().filter(|_| a != Path::new("/Volumes") && a != Path::new("/")).map(|m| m.dev()));
    match (device(path), device(reference)) {
        (Some(a), Some(b)) => a != b,
        _ => path.starts_with("/Volumes"),
    }
}
