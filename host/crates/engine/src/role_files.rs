//! «Usa per Light/Medium/Heavy» (Impostazioni › Fornitori › Arc, final26 point 46): a GGUF file on
//! this Mac takes a level's place. `model-engine.json` keeps the choice (`"roles": {"heavy":
//! {"gguf": path, "mmproj": path?, "mtp": true?, "draft": path?}}`, `draft` a separate MTP head); the engine changes the level at once when it is free
//! (facade.rs `use_for`), and applies the saved choice again at each start: the level's name stays
//! (`qwen3.6:35b-coding`), so the chat, the jobs and the helpers reach it as before; its file, its
//! context and the memory it takes come from the file itself, not from the measures of Arc's own
//! models. A file that does not read as GGUF, or does not fit this Mac, is refused before it is saved.

use crate::catalog::{models_budget_gb, Entry, Role};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// A level's own file: the model and, for one that sees images, its projector.
#[derive(Debug, Clone, PartialEq)]
pub struct RoleFile {
    pub gguf: PathBuf,
    pub mmproj: Option<PathBuf>,
    /// `"mtp": true`: decode with the file's own MTP layer, when it declares one ([`Checked::mtp_layers`]).
    pub mtp: bool,
    /// `"draft": path`: a separate MTP head for the model (ggml-org's `mtp-<model>.gguf`, one `nextn`
    /// block), for the models whose own file has none (Light, Medium); checked by [`check_draft`].
    pub draft: Option<PathBuf>,
}

impl RoleFile {
    /// An offer's public name, or the chosen filename without its extension.
    pub(crate) fn file_title(&self) -> String {
        let filename = self.gguf.file_name().unwrap_or_default();
        crate::offers::file_title(filename).map_or_else(
            || self.gguf.file_stem().unwrap_or(filename).to_string_lossy().into_owned(),
            str::to_owned,
        )
    }
}

/// What the engine learns from a GGUF before using it.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub model_name: Option<String>,
    pub architecture: String,
    /// The context it is trained for (`<arch>.context_length`), at most Earendel's.
    pub ctx: u32,
    pub bytes: u64,
    /// GB it takes loaded with one slot at `ctx` with the level's KV cache type, and per more slot.
    pub gb: f64,
    pub gb_per_slot: f64,
    /// llama-server's `ubatch-size` for this file when it is not the preset's 512: a smaller one
    /// shrinks the compute buffers that grow with ubatch × context (Inkling 2 Mini at 256K: 27.3 GB
    /// at 512, 6.8 at 128).
    pub ubatch: Option<u32>,
    /// The MTP layers the file declares (`<arch>.nextn_predict_layers`), 0 when none.
    pub mtp_layers: u32,
}

/// GB of compute buffers beside the weights and the cache (llama-server, Metal), from the
/// measures in catalog.rs (Arc Light: 11.09 GB with a 5.7 GB file and 4.2 GB of q8_0 cache).
pub const BUFFERS_GB: f64 = 1.2;

/// A separate MTP head given as the model ([`crate::gguf::is_mtp_head`]) is refused before any
/// llama-server reads it: measuring `mtp-Qwen3.5-4B-Q8_0.gguf` as a model crashed llama-server (2026-11-29).
fn not_a_head(gguf: &Path) -> Result<(), String> {
    if crate::gguf::is_mtp_head(gguf).unwrap_or(false) {
        let name = gguf.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        return Err(earendel_i18n::trf!("{}: è la testa MTP di un modello, non un modello: si usa accanto al suo modello, mai da sola", name));
    }
    Ok(())
}

/// Reads `file` as GGUF and works out its context and memory for `slots` at most `max_ctx`.
pub fn check(file: &RoleFile, kv_cache: &str, slots: u32, max_ctx: u32) -> Result<Checked, String> {
    not_a_head(&file.gguf)?;
    let meta = crate::gguf::metadata(&file.gguf).map_err(|e| earendel_i18n::trf!("{}: non si legge come GGUF ({})", file.gguf.display(), e))?;
    let architecture = meta.get("general.architecture").and_then(Value::as_str).ok_or(earendel_i18n::tr("il file GGUF non dice la sua architettura"))?.to_string();
    let trained = meta.get(&format!("{architecture}.context_length")).and_then(Value::as_u64).unwrap_or(u64::from(max_ctx));
    let ctx = u32::try_from(trained.min(u64::from(max_ctx))).unwrap_or(max_ctx);
    let mut bytes = crate::gguf::model_bytes(&file.gguf, &meta).map_err(|e| e.to_string())?;
    if let Some(p) = &file.mmproj {
        let projector = crate::gguf::metadata(p).map_err(|e| earendel_i18n::trf!("{}: il proiettore delle immagini non si legge ({})", p.display(), e))?;
        if projector.get("general.architecture").and_then(Value::as_str) != Some("clip") {
            return Err(earendel_i18n::tr("il file delle immagini non è un proiettore (mmproj)").into());
        }
        bytes += std::fs::metadata(p).map_err(|e| e.to_string())?.len();
    }
    bytes += check_draft(file, &architecture)?;
    let kv = crate::gguf::kv_bytes(&meta, ctx, kv_cache).ok_or(earendel_i18n::tr("il file GGUF non dice la forma della sua attenzione"))?;
    let _ = slots;
    let gb_per_slot = kv as f64 / 1e9;
    // A per-layer embedding table stays on the host, read as needed ([`crate::gguf::HOST_TABLE_PREFIX`]).
    let host = crate::gguf::host_table_bytes(&file.gguf, &meta).map_err(|e| e.to_string())?;
    let gb = bytes.saturating_sub(host) as f64 / 1e9 + gb_per_slot + BUFFERS_GB;
    let mtp_layers = meta.get(&format!("{architecture}.nextn_predict_layers")).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    Ok(Checked { model_name: declared_name(&meta), architecture, ctx, bytes, gb, gb_per_slot, ubatch: None, mtp_layers })
}

/// The separate MTP head of `file`, when it names one: a GGUF of the model's own `architecture` (or
/// `<architecture>-assistant`) that declares its MTP layers (`<its arch>.nextn_predict_layers`). Its size, 0 without a head.
pub fn check_draft(file: &RoleFile, architecture: &str) -> Result<u64, String> {
    let Some(head) = &file.draft else { return Ok(0) };
    let meta = crate::gguf::metadata(head).map_err(|e| earendel_i18n::trf!("{}: la testa MTP non si legge come GGUF ({})", head.display(), e))?;
    let own = meta.get("general.architecture").and_then(Value::as_str).unwrap_or("");
    // ggml-org's heads: Qwen3.5's say the model's own architecture (`qwen35`), Gemma 4's say
    // `gemma4-assistant` for a `gemma4` model (both ran with accepted drafts, MTP-AB 2026-11-24).
    if own != architecture && own != format!("{architecture}-assistant") {
        return Err(earendel_i18n::trf!("la testa MTP è per l'architettura «{}», il modello è «{}»", own, architecture));
    }
    if meta.get(&format!("{own}.nextn_predict_layers")).and_then(Value::as_u64).unwrap_or(0) == 0 {
        return Err(earendel_i18n::trf!("{}: il file non dichiara uno strato MTP (nextn_predict_layers)", head.display()));
    }
    std::fs::metadata(head).map(|m| m.len()).map_err(|e| e.to_string())
}

/// Whether `need_gb` fits a level beside what it keeps loaded on a Mac of `memory_bytes`.
pub fn fits(role: Role, need_gb: f64, memory_bytes: u64) -> bool {
    fits_for(role, need_gb, memory_bytes, false)
}

/// [`fits`] with `one_model` ([`crate::plan::MemoryMode`]): no Light beside the level.
pub fn fits_for(role: Role, need_gb: f64, memory_bytes: u64, one_model: bool) -> bool {
    need_gb <= room_gb_for(role, memory_bytes, one_model)
}

/// GB a level may take on a Mac of `memory_bytes`: the models' budget, less Light kept loaded beside
/// Medium or Heavy.
pub fn room_gb(role: Role, memory_bytes: u64) -> f64 {
    room_gb_for(role, memory_bytes, false)
}

/// [`room_gb`]; with `one_model` the level has the whole budget. The default reserve: a caller that
/// knows `memory_reserve_gb` uses [`room_gb_in`].
pub fn room_gb_for(role: Role, memory_bytes: u64, one_model: bool) -> f64 {
    room_gb_in(role, models_budget_gb(memory_bytes), one_model)
}

/// GB a level may take within the models' budget `budget_gb` (the engine's, with this Mac's
/// `memory_reserve_gb`: 2026-11-24, a 45 GB budget refused a 42.1 GB Heavy file by the default 41.2).
pub fn room_gb_in(role: Role, budget_gb: f64, one_model: bool) -> f64 {
    if role == Role::Light || one_model { budget_gb } else { budget_gb - crate::catalog::memory_gb(Role::Light, 1) }
}

/// [`fits_for`] within the models' budget `budget_gb` ([`room_gb_in`]).
pub fn fits_in(role: Role, need_gb: f64, budget_gb: f64, one_model: bool) -> bool {
    need_gb <= room_gb_in(role, budget_gb, one_model)
}

/// llama-server's own measure of a file at one context (its router's dry measure, no weights
/// loaded): GB on the GPU for weights, cache and compute buffers together, and the cache alone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measured {
    pub ctx: u32,
    pub ubatch: u32,
    pub gb: f64,
    pub context_gb: f64,
}

/// Measures `file` with KV cache `kv` at each (context, ubatch) of the list.
pub type Measure<'a> = dyn Fn(&RoleFile, &str, &[(u32, u32)]) -> Result<Vec<Measured>, String> + 'a;

/// The contexts a measured file is tried at, largest first: 256K, then less when it does not fit.
pub const CONTEXTS: [u32; 6] = [262_144, 196_608, 131_072, 98_304, 65_536, 32_768];

/// The ubatch sizes tried at each context, the preset's first: a smaller one keeps the context and
/// costs reading speed, so it comes before a smaller context.
pub const UBATCHES: [u32; 3] = [512, 256, 128];

/// [`check`] with llama-server's own measure when there is one: the formula there counts weights,
/// cache and a fixed 1.2 GB of buffers, and misses what a new architecture adds (Inkling 2 Mini,
/// 2026-11-23: 27.3 GB of compute buffers at 256K, 49 GB in all where the formula said about 23).
/// The file gets the largest of [`CONTEXTS`], at most what it was trained for and `max_ctx`, whose
/// measure fits `room_gb` (`None`: the largest); when none fits, the smallest, which the level's own
/// [`fits`] then refuses.
pub fn check_measured(file: &RoleFile, kv_cache: &str, max_ctx: u32, room_gb: Option<f64>, measure: Option<&Measure>) -> Result<Checked, String> {
    not_a_head(&file.gguf)?;
    let Some(measure) = measure else { return check(file, kv_cache, 1, max_ctx) };
    let meta = crate::gguf::metadata(&file.gguf).map_err(|e| earendel_i18n::trf!("{}: non si legge come GGUF ({})", file.gguf.display(), e))?;
    let architecture = meta.get("general.architecture").and_then(Value::as_str).ok_or(earendel_i18n::tr("il file GGUF non dice la sua architettura"))?.to_string();
    let trained = meta.get(&format!("{architecture}.context_length")).and_then(Value::as_u64).unwrap_or(u64::from(max_ctx));
    let top = u32::try_from(trained.min(u64::from(max_ctx))).unwrap_or(max_ctx);
    let mtp_layers = meta.get(&format!("{architecture}.nextn_predict_layers")).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    let mut contexts: Vec<u32> = vec![top];
    contexts.extend(CONTEXTS.iter().copied().filter(|&c| c < top));
    let mut bytes = crate::gguf::model_bytes(&file.gguf, &meta).map_err(|e| e.to_string())?;
    if let Some(p) = &file.mmproj {
        bytes += std::fs::metadata(p).map_err(|e| e.to_string())?.len();
    }
    bytes += check_draft(file, &architecture)?;
    // One context at a time, largest first, each at every ubatch: the first that fits is taken, so
    // a model that fits at 256K with the preset's ubatch is measured once per ubatch and no more.
    let mut smallest: Option<Measured> = None;
    for ctx in contexts {
        let tried: Vec<(u32, u32)> = UBATCHES.iter().map(|&u| (ctx, u)).collect();
        let measured = measure(file, kv_cache, &tried)?;
        if let Some(m) = UBATCHES.iter().find_map(|&u| measured.iter().find(|m| m.ubatch == u && room_gb.is_none_or(|r| m.gb <= r))) {
            return Ok(Checked { model_name: declared_name(&meta), architecture, ctx: m.ctx, bytes, gb: m.gb, gb_per_slot: m.context_gb, ubatch: (m.ubatch != 512).then_some(m.ubatch), mtp_layers });
        }
        smallest = measured.iter().min_by(|a, b| a.gb.total_cmp(&b.gb)).copied().or(smallest);
    }
    let m = smallest.ok_or(earendel_i18n::tr("llama-server non ha misurato il file"))?;
    Ok(Checked { model_name: declared_name(&meta), architecture, ctx: m.ctx, bytes, gb: m.gb, gb_per_slot: m.context_gb, ubatch: (m.ubatch != 512).then_some(m.ubatch), mtp_layers })
}

/// [`Measure`] by llama-server itself: a router on a free loopback port with one preset section per
/// context, whose dry measure (no weights loaded, seconds per model) is read from `GET /models`;
/// then stopped. The sum of the GPU's weights, cache and compute is the figure the catalog's own
/// models use ([`crate::catalog::memory_gb`]: Light 5.05 + 4.62 + 1.43 = 11.09 GB).
pub fn measure_with_server(server: &Path, file: &RoleFile, kv_cache: &str, contexts: &[(u32, u32)]) -> Result<Vec<Measured>, String> {
    use std::fmt::Write;
    let path_ok = |p: &Path| {
        let s = p.display().to_string();
        (!s.contains('\n') && !s.contains(" ;") && !s.contains(" #")).then_some(s)
    };
    let model = path_ok(&file.gguf).ok_or(earendel_i18n::tr("percorso non utilizzabile"))?;
    let dir = std::env::temp_dir().join(format!("earendel-measure-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut ini = String::from("version = 1\n\n[*]\nparallel = 1\nbatch-size = 512\nubatch-size = 512\nflash-attn = auto\nload-on-startup = false\n");
    for (ctx, ub) in contexts {
        let _ = write!(ini, "\n[m-{ctx}-{ub}]\nmodel = {model}\nctx-size = {ctx}\nbatch-size = {ub}\nubatch-size = {ub}\n");
        if let Some(p) = file.mmproj.as_deref().and_then(path_ok) {
            let _ = writeln!(ini, "mmproj = {p}");
        }
        // As the preset will load it, so the measure is of what runs.
        ini.push_str(&crate::preset::attention_lines(Some(kv_cache), crate::preset::flash_attention_on_cpu(&file.gguf)));
        // With its head, as it will run: the dry measure then counts the draft's context too.
        if let Some(p) = file.draft.as_deref().and_then(path_ok) {
            let _ = writeln!(ini, "spec-type = draft-mtp\nspec-draft-model = {p}");
        }
    }
    let preset = dir.join("measure.ini");
    std::fs::write(&preset, ini).map_err(|e| e.to_string())?;
    let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
    let mut child = {
        use std::os::unix::process::CommandExt;
        std::process::Command::new(server)
            // The router measures only with a memory margin set (b12649); its value does not change the measure.
            .args(["--host", "127.0.0.1", "--port", &port.to_string(), "--models-max", "0", "--models-memory-margin", "1024", "--no-webui", "--offline", "--models-preset"])
            .arg(&preset)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|e| earendel_i18n::trf!("llama-server non parte: {}", e))?
    };
    let started = std::time::Instant::now();
    let mut out: Vec<Measured> = Vec::new();
    let mut failed = None;
    let shown = file.gguf.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    while started.elapsed() < std::time::Duration::from_secs(120) && out.len() < contexts.len() && failed.is_none() {
        std::thread::sleep(std::time::Duration::from_millis(300));
        // A server that died is said at once, with the file it was measuring, not after the 120 s.
        if let Ok(Some(status)) = child.try_wait() {
            use std::os::unix::process::ExitStatusExt;
            let how = status.signal().map_or_else(|| format!("exit {}", status.code().unwrap_or(-1)), |s| format!("signal {s}"));
            failed = Some(earendel_i18n::trf!("llama-server si è chiuso ({}) mentre misurava {}", how, shown));
            break;
        }
        let Some(listed) = crate::http::call(port, "GET", "/models", None, Some(std::time::Duration::from_secs(2)))
            .ok()
            .filter(|r| r.status == 200)
            .and_then(|r| r.read_all().ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        else {
            continue;
        };
        out.clear();
        for m in listed["data"].as_array().into_iter().flatten() {
            let Some((ctx, ubatch)) = m["id"].as_str().and_then(|id| id.strip_prefix("m-")).and_then(|c| c.split_once('-')).and_then(|(c, u)| Some((c.parse::<u32>().ok()?, u.parse::<u32>().ok()?))) else { continue };
            match m["memory"]["status"].as_str() {
                Some("measured") => {
                    let gpu: Vec<&Value> = m["memory"]["max"]["devices"].as_array().into_iter().flatten().filter(|d| d["kind"] == "device").collect();
                    let sum = |k: &str| gpu.iter().filter_map(|d| d[k].as_f64()).sum::<f64>() / 1e9;
                    out.push(Measured { ctx, ubatch, gb: sum("model") + sum("context") + sum("compute"), context_gb: sum("context") });
                }
                Some(s) if s.contains("fail") || s.contains("error") => failed = Some(earendel_i18n::trf!("llama-server non ha misurato {} ({})", shown, s)),
                _ => {}
            }
        }
        if child.try_wait().ok().flatten().is_some() {
            failed.get_or_insert_with(|| earendel_i18n::tr("llama-server si è fermato durante la misura").into());
        }
    }
    let pgid = child.id() as i32;
    unsafe { libc::kill(-pgid, libc::SIGTERM) };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while child.try_wait().ok().flatten().is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    unsafe { libc::kill(-pgid, libc::SIGKILL) };
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
    if let Some(why) = failed {
        return Err(why);
    }
    if out.len() < contexts.len() {
        return Err(earendel_i18n::tr("llama-server non ha misurato il file in tempo").into());
    }
    out.sort_by_key(|m| (std::cmp::Reverse(m.ctx), std::cmp::Reverse(m.ubatch)));
    Ok(out)
}

/// The choices in `model-engine.json` (`roles`), level by level.
pub fn read(settings: &Value) -> Vec<(Role, RoleFile)> {
    let Some(roles) = settings["roles"].as_object() else { return vec![] };
    [Role::Light, Role::Medium, Role::Heavy]
        .into_iter()
        .filter_map(|r| {
            let v = roles.get(r.as_str())?;
            let gguf = v["gguf"].as_str().filter(|p| p.ends_with(".gguf") && Path::new(p).is_absolute())?;
            let mmproj = v["mmproj"].as_str().filter(|p| p.ends_with(".gguf") && Path::new(p).is_absolute()).map(PathBuf::from);
            let draft = v["draft"].as_str().filter(|p| p.ends_with(".gguf") && Path::new(p).is_absolute()).map(PathBuf::from);
            Some((r, RoleFile { gguf: PathBuf::from(gguf), mmproj, mtp: v["mtp"] == json!(true), draft }))
        })
        .collect()
}

fn declared_name(meta: &Map<String, Value>) -> Option<String> {
    // Exporters sometimes store an exporter, revision or training step in
    // place of a model name. Only discard whole placeholders, so e.g. a
    // named model with a checkpoint suffix keeps its declared title.
    let name = meta.get("general.name")?.as_str()?.trim();
    let revision = matches!(name.len(), 40 | 64) && name.bytes().all(|b| b.is_ascii_hexdigit());
    let checkpoint = name.split_at_checked("checkpoint".len()).is_some_and(|(prefix, suffix)| {
        let step = suffix.strip_prefix(['_', '-', ' ']).unwrap_or(suffix);
        prefix.eq_ignore_ascii_case("checkpoint") && !step.is_empty() && step.bytes().all(|b| b.is_ascii_digit())
    });
    (!name.is_empty() && !name.eq_ignore_ascii_case("hf") && !revision && !checkpoint).then(|| name.to_owned())
}

/// Gives `e` its own file: MTP when the choice names a separate head ([`check_draft`] checked it), or
/// asks for the file's own layer and the file declares one (Arc's own model has it, another may not);
/// its context and its memory from the file; a projector only when one is given.
pub fn apply(e: &mut Entry, file: &RoleFile, checked: &Checked) {
    e.file = Some(file.clone());
    e.display = Some(checked.model_name.clone().unwrap_or_else(|| file.file_title()));
    e.mtp = file.draft.is_some() || (file.mtp && checked.mtp_layers > 0);
    // The file's own projector (RoleFile::mmproj) replaces the catalog's, which belongs to Arc's model.
    e.mmproj = None;
    e.ctx = checked.ctx;
    e.memory_gb = Some((checked.gb, checked.gb_per_slot));
    e.ubatch = checked.ubatch;
}

/// Writes the choice for `role` into `model-engine.json` (`file`), keeping every other key; `None`
/// goes back to Arc's own model. A running engine changes the level itself; this is for its next start.
pub fn save(path: &Path, role: Role, file: Option<&RoleFile>) -> std::io::Result<()> {
    let mut value: Value = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    let mut roles: Map<String, Value> = value["roles"].as_object().cloned().unwrap_or_default();
    match file {
        Some(f) => {
            let mut choice = json!({"gguf": f.gguf, "mmproj": f.mmproj});
            if f.mtp {
                choice["mtp"] = json!(true);
            }
            if let Some(head) = &f.draft {
                choice["draft"] = json!(head);
            }
            roles.insert(role.as_str().into(), choice);
        }
        None => {
            roles.remove(role.as_str());
        }
    }
    value["roles"] = Value::Object(roles);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, serde_json::to_vec_pretty(&value).unwrap_or_default())?;
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod role_label_tests {
    use super::*;

    fn title_for(file: &str, name: &str) -> String {
        let file = RoleFile {
            gguf: file.into(), mmproj: None, mtp: false, draft: None,
        };
        let metadata = json!({"general.name": name});
        declared_name(metadata.as_object().unwrap()).unwrap_or_else(|| file.file_title())
    }

    #[test]
    fn export_hashes_fall_back_to_the_selected_filename() {
        let file = "/models/Local-Model-Q4_K_M.gguf";
        for hash in ["Ab00687315Bc1298E9D54E9C4B611Dde9867Ccc2", &"f".repeat(64)] {
            assert_eq!(title_for(file, hash), "Local-Model-Q4_K_M");
        }
        for name in ["abc123", &"f".repeat(41), &"z".repeat(40)] {
            assert_eq!(title_for(file, name), name);
        }
    }

    #[test]
    fn publisher_export_hash_uses_the_exact_catalog_entry() {
        let file = "/models/LFM2.5-2.6B-Q4_K_M.gguf";
        let hash = "Ab00687315Bc1298E9D54E9C4B611Dde9867Ccc2";
        assert_eq!(title_for(file, hash), "LFM2.5 2.6B");
    }

    #[test]
    fn numbered_checkpoints_use_the_exact_catalog_entry() {
        let file = "/models/K2-Horizon-4B-Q8_0.gguf";
        for name in ["Checkpoint_0010000", "checkpoint-42", " CHECKPOINT 123 ", "Checkpoint123"] {
            assert_eq!(title_for(file, name), "K2 Horizon 3.7B");
        }
        for name in ["Checkpoint", "Checkpoint_42 Beta", "K2 Checkpoint_0010000"] {
            assert_eq!(title_for(file, name), name);
        }
        assert_eq!(title_for("/models/K2-Horizon-4B-Q4.gguf", "checkpoint_2"), "K2-Horizon-4B-Q4");
    }

    #[test]
    fn generic_exporter_name_falls_back_to_the_catalog_but_real_names_survive() {
        let title = |name| title_for("/models/NVIDIA-Nemotron3-Nano-4B-Q4_K_M.gguf", name);
        assert_eq!(title("Hf"), "Nemotron 3 Nano 4B");
        assert_eq!(title("  HF  "), "Nemotron 3 Nano 4B");
        assert_eq!(title("  Hf Research  "), "Hf Research");
        assert_eq!(title(""), "Nemotron 3 Nano 4B");
    }
}
