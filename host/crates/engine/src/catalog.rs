//! The pinned models: the names callers use, their role, the registry source and the manifest
//! digest that pins every layer (weights, projector, params) by SHA-256.
//!
//! The digests are those of Ollama's registry manifests that `prepare_models` pulls today
//! (checked 2026-10-29 against `registry.ollama.ai` and the founder's `~/.ollama/models`), so the
//! files already on this Mac are reused as they are.

/// What a model is for. Light, Medium and Heavy are the chat models, each reading pictures itself with
/// its own projector (founder, 2026-12-11: no dedicated images model); Embedding serves documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Light,
    Medium,
    Heavy,
    Embedding,
}

/// Slots per chat model from `EARENDEL_ENGINE_SLOTS` (`heavy=2,light=3`): the measurement's and the
/// founder's override. Without it every model has one slot, until the memory measured on the Mac
/// for 256K per slot says more fit (docs/LEARNINGS.md).
pub fn slots_from(spec: &str, role: Role) -> Option<u32> {
    spec.split(',').filter_map(|pair| pair.split_once('=')).find(|(r, _)| r.trim() == role.as_str()).and_then(|(_, n)| n.trim().parse().ok()).filter(|n| (1..=4).contains(n))
}

/// GB (10^9) a model takes on the GPU at its context with a q8_0 KV cache (and its MTP head where it has
/// one), `slots` slots for Heavy: llama-server's own measure (its router's dry measure, weights, cache and
/// compute), M2 Max, llama.cpp b12649. Light Gemma 4 E4B Q8_0 + MTP at its [`LIGHT_CTX`] of 32K: 6.0 GB.
/// Medium Qwen3.8 27B Q8_0 at 256K: 38.0 GB (ubatch 512, ragionamento-2026-11-29 tiers). Heavy Inkling 2
/// Mini Q8_0 at 256K, ubatch 128: 38.82 GB, each more slot 4.7 GB of cache (two slots 43.5, measured
/// 2026-11-24; 58.6 against 53.9 at ubatch 512 on the 96 GB plan, output/ragionamento-2026-11-29/tiers).
/// Light with its projector ([`LIGHT_PROJECTOR_GB`]). Embedding: llama-server b11960's measure (2026-10-31).
pub fn memory_gb(role: Role, slots: u32) -> f64 {
    match role {
        // Arc Light's own entry, with its projector and its MTP head as the catalog records them.
        Role::Light => Catalog::pinned().entries.iter().find(|e| e.role == Role::Light).and_then(|e| e.memory_gb).map_or(6.0 + LIGHT_PROJECTOR_GB, |(one, _)| one),
        Role::Medium => 38.0,
        Role::Heavy => 38.82 + 4.7 * f64::from(slots.max(1) - 1),
        Role::Embedding => 3.77,
    }
}

/// GB a picture projector (mmproj) takes beside its model: llama.cpp b12977's own «estimated worst-case memory
/// usage of mmproj» (`llama-server -lv 4`, printed from the projector file before the weights load), with flash
/// attention as the model runs it. llama-server's router dry measure, where the models' costs come from, does
/// not count the projector at all (same totals with and without `mmproj`, 2026-12-11); so a projector's cost is
/// added to every measured window of its model ([`Entry::with_projector`]). docs/plans/rc20-native-vision.md.
pub const LIGHT_PROJECTOR_GB: f64 = 0.72;

/// GB `e` takes at `slots`: its own file's measure when it uses one («Usa per»), else the measure
/// of Arc's model for its role.
pub fn entry_memory_gb(e: &Entry, slots: u32) -> f64 {
    match e.memory_gb {
        Some((one, per_slot)) => one + per_slot * f64::from(slots.max(1) - 1),
        None => memory_gb(e.role, slots),
    }
}

/// What all the models loaded at the same time may take together: 60 % of the Mac's memory and
/// at least 16 GB left over, for macOS, Docker's VM (8 GB) and the person's apps. On 2026-10-31
/// Light beside Heavy with three slots (43.65 GB, 64 % of 64 GiB) swapped 39 GB with Docker and
/// Claude open, Heavy down to 8-19 tok/s.
pub fn models_budget_gb(memory_bytes: u64) -> f64 {
    crate::plan::budget_gb(memory_bytes, None)
}

/// Slots a model gets from the Mac's memory: Heavy as many as fit (at most three, each with the
/// full context) in [`models_budget_gb`] once Light, kept loaded beside it, is counted; at least
/// one. Other models keep one slot (Medium gained little: 7.9 tok/s aggregate for two at once
/// against 12.7 alone).
pub fn slots_for_memory(role: Role, memory_bytes: u64) -> u32 {
    if role != Role::Heavy {
        return 1;
    }
    let room = models_budget_gb(memory_bytes) - memory_gb(Role::Light, 1);
    (1..=3).rev().find(|n| memory_gb(Role::Heavy, *n) <= room).unwrap_or(1)
}

/// GB left free beside the extras of a load (Heavy's second slot, the documents model on the GPU) and
/// asked of every load while swap grows ([`crate::policy::load_margin_gb`]). Not part of which model a Mac
/// works on since 2026-12-11 (founder: memory adapts to the Mac): a model fits a Mac when its cost is
/// within the budget, the same rule a load applies ([`crate::policy::fit`]); what a load asks of the
/// memory free now is [`LOAD_HEADROOM_GB`].
pub const AVAILABLE_MARGIN_GB: f64 = 5.0;

/// GB a load asks macOS to have free beyond the model's own measured cost (policy.rs `fit`): what a load
/// really takes on top of llama-server's measure, the gap between the Mac's wired memory and that cost
/// measured on six loads at 256K, 0.3-1.5 GB ([`crate::plan::NEED_MARGIN_GB`]), plus 0.5 GB of safety.
/// Live use 2026-11-29: with the 5 GB planning margin at load time Inkling 2 Mini (38.82 GB) needed
/// 43.82 GB free, macOS had 43.78, and Arc Heavy waited ten minutes while Arc Light answered.
pub const LOAD_HEADROOM_GB: f64 = crate::plan::NEED_MARGIN_GB + 0.5;

/// Heavy's slots for the load about to happen, at most `cap` ([`slots_for_memory`]): as many as fit
/// in the memory macOS has available now ([`crate::memory`], beside the models already loaded),
/// less what kept models still to load need (`pending_gb`) and [`AVAILABLE_MARGIN_GB`]. At least
/// one, always with the full context: with one, helpers wait in turn instead of swapping.
pub fn heavy_slots_available(cap: u32, available_gb: f64, pending_gb: f64) -> u32 {
    heavy_slots_sized(|n| memory_gb(Role::Heavy, n), cap, available_gb, pending_gb)
}

/// [`heavy_slots_available`] for a Heavy of `gb_at(slots)` GB: a file «Usa per» has its own size
/// ([`entry_memory_gb`]). 2026-11-24: Inkling 2 Mini Q8_0 got two slots by Arc's Heavy's 29.0 GB,
/// then took 43.5 GB at two, past the 41.2 GB budget, and its preload waited for good.
pub fn heavy_slots_sized(gb_at: impl Fn(u32) -> f64, cap: u32, available_gb: f64, pending_gb: f64) -> u32 {
    let room = available_gb - pending_gb - AVAILABLE_MARGIN_GB;
    (1..=cap.max(1)).rev().find(|n| gb_at(*n) <= room).unwrap_or(1)
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Light => "light",
            Role::Medium => "medium",
            Role::Heavy => "heavy",
            Role::Embedding => "embedding",
        }
    }

    /// The name a person reads (the setup window's labels), in Earendel's language: «Immagini» and
    /// «Documenti» sat inside the engine's English notes in the English app (2026-11-29).
    pub fn label(self) -> &'static str {
        match self {
            Role::Light => "Arc Light",
            Role::Medium => "Arc Medium",
            Role::Heavy => "Arc Heavy",
            Role::Embedding => earendel_i18n::tr("Documenti"),
        }
    }

    pub fn chat(self) -> bool {
        matches!(self, Role::Light | Role::Medium | Role::Heavy)
    }
}

/// Native context of the chat GGUFs (`<arch>.context_length`); the brief serves them at it.
/// See docs/research/embedded-engine.md.
pub const NATIVE_CTX: u32 = 262_144;
/// The context qwen3-embedding:4b is served at (its native one is 40960). Its batch equals its
/// context (one input per batch), so 40960 took 18.35 GB; 4096 takes 3.77. The chat's chunks are
/// at most 1000 characters (Open WebUI's `CHUNK_SIZE`): 261 tokens at most on a real 68 KB
/// Italian report, 1000 even at one token per character (2026-10-31).
pub const EMBEDDING_CTX: u32 = 4_096;
/// Light's context (founder, 2026-11-25, kept on 2026-11-29): Light is the fast chat and the router, measured
/// at 32K (Gemma 4 E4B Q8_0 + MTP: 6.0 GB, 80 tok/s; it supports 131,072). The chat keeps its history under
/// 28K tokens (chat_context.rs `compact_cap`).
pub const LIGHT_CTX: u32 = 32_768;
/// The smallest window a working model gets: below it a job's brief, files and turns do not fit
/// (founder, 2026-11-29: the default working model is the most capable that fits with at least 64K).
pub const JOB_MIN_CTX: u32 = 65_536;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The name callers use (`qwen3.6:35b-coding`), also the router's preset section.
    pub name: String,
    pub role: Role,
    /// Registry repository and tag (`qwen3.6`, `35b-a3b-coding-mtp-q4_K_M`): the source name
    /// `prepare_models` pulls is `repo:tag`.
    pub repo: String,
    pub tag: String,
    /// SHA-256 (hex) of the registry manifest's bytes.
    pub manifest_digest: String,
    pub ctx: u32,
    /// Multi-token prediction from the model's own MTP head (Heavy: Ollama runs it with
    /// `--spec-type draft-mtp`, depth from the Modelfile's `draft_num_predict`).
    pub mtp: bool,
    /// The level's picture projector (mmproj) from the same repository and revision as [`Self::hf`]: downloaded
    /// with the model, loaded with it once on disk. Missing, the model still answers in words.
    pub mmproj: Option<HfFile>,
    pub embedding: bool,
    /// `--cache-type-k/v` (`q8_0`, …); `None` is llama-server's f16.
    pub kv_cache: Option<String>,
    /// Requests the model serves at the same time (`parallel`), each with the full `ctx`
    /// (builder subagents, 2026-10-30). 1 unless memory measured on the Mac allows more.
    pub slots: u32,
    /// Runs on the CPU (`n-gpu-layers = 0`): the documents model, whose short pieces it embeds in
    /// tenths of a second there (2026-11-01: 0.2-0.4 s per query warm). Its memory is pageable, so
    /// it stays out of the GPU budget and never makes another model unload.
    pub on_cpu: bool,
    /// A GGUF file on this Mac in place of Arc's own model («Usa per», role_files.rs).
    pub file: Option<crate::role_files::RoleFile>,
    /// With [`Self::file`]: GB at one slot and per more slot, from the file (role_files::check).
    pub memory_gb: Option<(f64, f64)>,
    /// Weights locked in memory (`load-mode = mmap+mlock`): Light, so macOS never pages it out.
    pub mlock: bool,
    /// `ubatch-size` when not the preset's 512: a file whose compute buffers at the full context need
    /// a smaller one to fit («Usa per», role_files::check_measured).
    pub ubatch: Option<u32>,
    /// A GGUF on Hugging Face in place of a registry manifest: kept in `<models>/offers/<repo>/`, as
    /// the offers' downloads are, with its `.sha256` marker.
    pub hf: Option<HfFile>,
    /// The separate MTP head (`spec-draft-model`) of [`Self::hf`], from the same repository.
    pub draft: Option<HfFile>,
    /// The further parts of a split GGUF whose first part is [`Self::hf`] (`-00002-of-00003.gguf`, …), kept
    /// beside it: llama.cpp, given the first part, loads the others. Empty for a single file.
    pub parts: Vec<HfFile>,
    /// The name a person reads, when the source names it otherwise («Gemma 4 26B-A4B»).
    pub display: Option<String>,
    /// Sampling defaults for a [`Self::hf`] level (a registry model has its Modelfile's params).
    pub defaults: Vec<(String, f64)>,
    /// Capability, higher first (founder, 2026-11-29: Inkling 2 Mini, Qwen3.8 27B, Qwen3.6 35B-A3B, Gemma 4
    /// 26B-A4B, Gemma 4 12B, Gemma 4 E4B); 0 for the images and documents models. The working model of a
    /// Mac is the highest that fits ([`Catalog::for_budget`]); speed never enters.
    pub rank: u8,
    /// llama-server's own measure at one slot: (window, GB, ubatch when not the preset's 512), largest
    /// window first. Only measured windows are offered: the plan never guesses a cost.
    pub costs: Vec<(u32, f64, Option<u32>)>,
    /// As the chat's classifier, this model was measured to route better when it reasons first: the
    /// host then confirms a quick choice with a thinking call (`/api/ps` says so). Off unless measured
    /// (output/ragionamento-2026-11-29/RAPPORTO.md, routing on 68 cases: Qwen3.5 4B 49 → 58 with 384
    /// tokens of thinking, but Gemma 4 E4B, Light since 2026-11-29, 65 → 62 and Gemma 4 E2B 64 → 65
    /// at ten times the time). A person's own file is not measured.
    pub router_thinks: bool,
    /// What the projector adds to every measured window ([`Entry::with_projector`]), with its source.
    pub projector_cost: Option<PartCost>,
    /// What the separate MTP head ([`Self::draft`]) adds to every measured window ([`Entry::with_head`]), with
    /// its source: llama-server's router measure leaves the head out (+0.007 GB with `model-draft` for Qwen4's
    /// 2.0 GB head, 2026-12-11).
    pub head_cost: Option<PartCost>,
    /// What the model's host part (the router's «Host» figure, outside MTL0) takes in real memory, where a real
    /// load showed it does: Gemma 4 E4B's per-layer table (3.7 GB by the router) was in the wired memory of its
    /// load, 10.0 GB against the 6.87 counted, and the 64 GB plan swapped 7.5 GB (2026-12-11). Qwen4 35B-A3B's
    /// 12.06 GB host table was not (44.5 GB real against 45.13 counted): measured per model, never assumed.
    pub host_cost: Option<PartCost>,
}

/// GB a part of a model (its projector, its MTP head) takes beside the measured model, where the figure comes
/// from, and whether it was measured on a real load or is an estimate (coordinator, 2026-12-11: per model, with
/// source and date; a model with no measure uses its estimate and says so).
#[derive(Debug, Clone, PartialEq)]
pub struct PartCost {
    pub gb: f64,
    pub measured: bool,
    pub source: String,
}

fn part_json(p: &PartCost) -> serde_json::Value {
    serde_json::json!({"gb": p.gb, "measured": p.measured, "source": p.source})
}

/// How much an MTP head takes per GB of its file when its own load was not measured: Qwen4 35B-A3B's head,
/// 2,720 MiB (2.85 GB) in a real load at 256K for a 2.007 GB file (rc20-native-vision, 2026-12-11), its weights
/// plus its own layer's cache and compute. Used for every head not measured, on the side of too much.
pub const HEAD_GB_PER_FILE_GB: f64 = 2.85 / 2.007;

impl PartCost {
    pub fn measured(gb: f64, source: &str) -> PartCost {
        PartCost { gb, measured: true, source: source.into() }
    }
    pub fn estimate(gb: f64, source: &str) -> PartCost {
        PartCost { gb, measured: false, source: source.into() }
    }
    /// A head not measured: its file's size times [`HEAD_GB_PER_FILE_GB`].
    pub fn head_estimate(file_bytes: u64) -> PartCost {
        let gb = (file_bytes as f64 / 1e9 * HEAD_GB_PER_FILE_GB * 100.0).ceil() / 100.0;
        PartCost::estimate(gb, "estimate: the head file's size × 1.42, the ratio of Qwen4 35B-A3B's head measured 2026-12-11")
    }
}

/// One pinned file of a Hugging Face repository at a commit.
#[derive(Debug, Clone, PartialEq)]
pub struct HfFile {
    pub repo: String,
    pub revision: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

impl HfFile {
    pub fn new(repo: &str, revision: &str, file: &str, size: u64, sha256: &str) -> HfFile {
        HfFile { repo: repo.into(), revision: revision.into(), file: file.into(), size, sha256: sha256.to_ascii_lowercase() }
    }

    /// The parts of a split GGUF (`(file, size, sha256)` in order, first part first), each pinned on its own.
    pub fn parts(repo: &str, revision: &str, parts: &[(&str, u64, &str)]) -> Vec<HfFile> {
        parts.iter().map(|(file, size, sha256)| HfFile::new(repo, revision, file, *size, sha256)).collect()
    }

    /// `<base>/<repo>/resolve/<revision>/<file>`.
    pub fn url(&self, base: &str) -> String {
        format!("{}/{}/resolve/{}/{}", base.trim_end_matches('/'), self.repo, self.revision, self.file)
    }

    /// Where it is kept under the models folder: the offers' folder of its repository.
    pub fn path(&self, models: &std::path::Path) -> std::path::PathBuf {
        models.join("offers").join(self.repo.replace('/', "--")).join(&self.file)
    }

    /// On disk with its size and its SHA-256 marker (written once the hash matched).
    pub fn present(&self, models: &std::path::Path) -> Option<std::path::PathBuf> {
        let path = self.path(models);
        let size_ok = std::fs::metadata(&path).is_ok_and(|m| m.len() == self.size);
        let marker = path.with_extension("gguf.sha256");
        // The marker starts with the hash (`<sha256>  <file>  <url>` on the offers' older copies).
        (size_ok && std::fs::read_to_string(marker).is_ok_and(|s| s.split_whitespace().next() == Some(self.sha256.as_str()))).then_some(path)
    }
}

impl Entry {
    pub fn new(name: &str, role: Role, repo: &str, tag: &str, manifest_digest: &str) -> Entry {
        Entry {
            name: name.into(),
            role,
            repo: repo.into(),
            tag: tag.into(),
            manifest_digest: manifest_digest.to_ascii_lowercase(),
            ctx: if role == Role::Embedding { EMBEDDING_CTX } else { NATIVE_CTX },
            mtp: role == Role::Heavy,
            mmproj: None,
            embedding: role == Role::Embedding,
            kv_cache: None,
            slots: 1,
            on_cpu: role == Role::Embedding,
            file: None,
            memory_gb: None,
            mlock: false,
            ubatch: None,
            hf: None,
            draft: None,
            parts: Vec::new(),
            display: None,
            defaults: Vec::new(),
            rank: 0,
            costs: Vec::new(),
            router_thinks: false,
            projector_cost: None,
            head_cost: None,
            host_cost: None,
        }
    }

    /// A level whose model is a Hugging Face GGUF with, optionally, its separate MTP head. `name` stays
    /// the level's name callers use; the source and the title come from the file.
    pub fn hugging_face(name: &str, role: Role, display: &str, model: HfFile, draft: Option<HfFile>) -> Entry {
        let mut e = Entry::new(name, role, &model.repo, &model.file, &model.sha256);
        e.mtp = draft.is_some();
        e.hf = Some(model);
        e.draft = draft;
        e.display = Some(display.into());
        // The producer's sampling as the measures used it (memoria-modelli/finestre/campagna.py,
        // ragionamento-2026-11-29/results.jsonl): Qwen temperature 0.6, top-k 20, top-p 0.95; Gemma
        // temperature 1, top-k 64, top-p 0.95; Inkling temperature 1, top-k off, top-p 1; min-p 0.
        let (t, k, p) = if display.starts_with("Gemma") {
            (1.0, 64.0, 0.95)
        } else if display.starts_with("Qwen4") {
            // The defaults Qwen4-35B-A3B's own GGUF declares (ggml-org 06c1bf24, read 2026-12-04).
            (1.0, 20.0, 0.95)
        } else if display.starts_with("Inkling") {
            (1.0, 0.0, 1.0)
        } else {
            (0.6, 20.0, 0.95)
        };
        e.defaults = vec![("temperature".into(), t), ("top_k".into(), k), ("top_p".into(), p), ("min_p".into(), 0.0)];
        // Memory measured at ubatch 128 (32.67, 38.82 GB): at 512 the compute buffers grow with the context.
        e.ubatch = Some(128);
        e
    }

    /// A level whose model is a split GGUF ([`HfFile::parts`], first part first): [`Self::hugging_face`] on the
    /// first part, the others in [`Entry::parts`].
    pub fn hugging_face_split(name: &str, role: Role, display: &str, mut parts: Vec<HfFile>, draft: Option<HfFile>) -> Entry {
        assert!(!parts.is_empty(), "a split GGUF has at least one part");
        let rest = parts.split_off(1);
        let mut e = Entry::hugging_face(name, role, display, parts.remove(0), draft);
        e.parts = rest;
        e
    }

    /// Every pinned file of a Hugging Face level, in download order: the model (each part of a split
    /// GGUF), its MTP head, then its picture projector.
    pub fn hf_files(&self) -> Vec<&HfFile> {
        self.hf.iter().chain(self.parts.iter()).chain(self.draft.iter()).chain(self.mmproj.iter()).collect()
    }

    /// The level with its picture projector `mmproj`, which takes `gb` beside the model ([`LIGHT_PROJECTOR_GB`]'s
    /// note): added to every measured window and to the one-slot figure, so every plan and every load counts it.
    pub fn with_projector(mut self, mmproj: HfFile, gb: f64) -> Entry {
        self.mmproj = Some(mmproj);
        self.projector_cost = Some(PartCost::estimate(gb, "llama.cpp b12977's mtmd estimate, 2026-12-11"));
        self.add_to_costs(gb)
    }

    /// The level with what its MTP head takes beside it, added to every measured window and to the one-slot
    /// figure as the projector is. The same figure at every window (the head's cache shrinks with it): on the
    /// side of too much.
    pub fn with_head(mut self, cost: PartCost) -> Entry {
        let gb = cost.gb;
        self.head_cost = Some(cost);
        self.add_to_costs(gb)
    }

    /// The level with what its host part takes in real memory ([`Self::host_cost`]), added to every measured
    /// window and to the one-slot figure as the projector is.
    pub fn with_host(mut self, cost: PartCost) -> Entry {
        let gb = cost.gb;
        self.host_cost = Some(cost);
        self.add_to_costs(gb)
    }

    /// [`Self::with_head`] with the estimate from its head file's size ([`PartCost::head_estimate`]).
    pub fn with_head_estimate(self) -> Entry {
        let bytes = self.draft.as_ref().map_or(0, |d| d.size);
        self.with_head(PartCost::head_estimate(bytes))
    }

    fn add_to_costs(mut self, gb: f64) -> Entry {
        for c in &mut self.costs {
            c.1 += gb;
        }
        if let Some((one, per_slot)) = self.memory_gb {
            self.memory_gb = Some((one + gb, per_slot));
        }
        self
    }

    /// `repo:tag`, the name `prepare_models` pulls before copying it to [`Entry::name`].
    pub fn source(&self) -> String {
        format!("{}:{}", self.repo, self.tag)
    }

    /// The name a person reads on Impostazioni › Arc's cards, from the registry source:
    /// `qwen3.6` + `35b-a3b-coding-mtp-q4_K_M` → «Qwen3.6 35B-A3B coding». Sizes (`35b`, `a3b`)
    /// join with a hyphen, words follow; the quantization and `mtp` (how it decodes) stay out.
    pub fn title(&self) -> String {
        if let Some(d) = &self.display {
            return d.clone();
        }
        let mut family = self.repo.clone();
        if let Some(first) = family.get(..1) {
            family = first.to_ascii_uppercase() + &family[1..];
        }
        let quant = crate::facade::quantization(&self.tag).to_ascii_lowercase();
        let parts: Vec<&str> = self.tag.split('-').filter(|p| *p != "mtp" && (quant.is_empty() || p.to_ascii_lowercase() != quant)).collect();
        let size = |p: &str| {
            let core = p.strip_prefix('a').unwrap_or(p);
            core.len() > 1 && core.ends_with('b') && core[..core.len() - 1].chars().all(|c| c.is_ascii_digit() || c == '.')
        };
        let sizes: Vec<String> = parts.iter().filter(|p| size(p)).map(|p| p.to_ascii_uppercase()).collect();
        let words: Vec<&str> = parts.iter().copied().filter(|p| !size(p)).collect();
        [family, sizes.join("-"), words.join(" ")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
    }

    /// The router's preset section and model id. llama.cpp canonicalizes the tag after the last
    /// colon of a preset name (`qwen3.5:9b` becomes `qwen3.5:9B`, `…:35b-coding` becomes
    /// `…:CODING`; common/preset.cpp `canonical_tag`), so the id has no colon.
    pub fn router_id(&self) -> String {
        self.name.replace(':', "-")
    }
}

/// A model with its rank and its measured costs: memory at one slot comes from its largest window.
fn ranked(mut e: Entry, rank: u8, costs: &[(u32, f64, Option<u32>)], per_slot: f64) -> Entry {
    e.rank = rank;
    e.costs = costs.to_vec();
    if let Some(&(ctx, gb, ubatch)) = costs.first() {
        e.ctx = ctx;
        e.memory_gb = Some((gb, per_slot));
        e.ubatch = ubatch;
    }
    e
}

#[derive(Debug, Clone)]
pub struct Catalog {
    /// One model per level, then the images and documents models.
    pub entries: Vec<Entry>,
    /// Models a level may take instead of its own, under that level's name (`qwen3.8:27b` for Medium):
    /// the plan's choice where one of them is the most capable that fits, or the person's.
    pub alternatives: Vec<Entry>,
}

impl Catalog {
    pub fn new(entries: Vec<Entry>) -> Catalog {
        Catalog { entries, alternatives: Vec::new() }
    }

    /// The catalog for a Mac whose models may take `budget_gb`: the most capable chat model (by
    /// [`Entry::rank`]) whose cost at a measured window of at least [`JOB_MIN_CTX`] is within the budget
    /// (the rule a load applies, [`crate::policy::fit`]) takes its level, at the largest such window. None
    /// fits: unchanged, and Light works (plan.rs). Light keeps its own model and window.
    pub fn for_budget(&self, budget_gb: f64) -> Catalog {
        let mut out = self.clone();
        let mut candidates: Vec<&Entry> = self.entries.iter().chain(self.alternatives.iter()).filter(|e| e.rank > 0 && e.role.chat() && e.role != Role::Light).collect();
        candidates.sort_by_key(|e| std::cmp::Reverse(e.rank));
        let fits = |e: &Entry| e.costs.iter().copied().find(|(ctx, gb, _)| *ctx >= JOB_MIN_CTX && *gb <= budget_gb + 1e-9);
        let Some((best, (ctx, gb, ubatch))) = candidates.into_iter().find_map(|e| fits(e).map(|c| (e, c))) else { return out };
        let mut chosen = best.clone();
        let per_slot = chosen.memory_gb.map_or(0.0, |(_, p)| p);
        chosen.ctx = ctx;
        chosen.memory_gb = Some((gb, per_slot));
        chosen.ubatch = ubatch;
        if let Some(slot) = out.entries.iter_mut().find(|e| e.role == chosen.role) {
            chosen.name = slot.name.clone();
            *slot = chosen;
        }
        out
    }

    /// The chat models of the catalog (levels and alternatives), most capable first: the rows of [`Catalog::choices`],
    /// in its order.
    pub fn chat_models(&self) -> Vec<&Entry> {
        let mut all: Vec<&Entry> = self.entries.iter().chain(self.alternatives.iter()).filter(|e| e.rank > 0 && e.role.chat()).collect();
        all.sort_by_key(|e| std::cmp::Reverse(e.rank));
        all
    }

    /// Settings › Models: every chat model of the catalog (levels and alternatives), most capable first, with
    /// what it would get on a Mac whose models may take `budget_gb`: its quantisation, the largest measured
    /// window it fits at (a working model at least at [`JOB_MIN_CTX`]; Light at its own window), the memory and
    /// disk it costs, whether Light fits beside it, and whether it is the default (the first that fits:
    /// [`Catalog::for_budget`]'s rule). Without a budget nothing «fits». The same rule as a load's budget
    /// ([`crate::policy::fit`]): Settings never refuses what a load would accept.
    pub fn choices(&self, budget_gb: Option<f64>) -> Vec<serde_json::Value> {
        let all = self.chat_models();
        let light_gb = self.entries.iter().find(|e| e.role == Role::Light).map_or(0.0, |e| entry_memory_gb(e, 1));
        let mut default_taken = false;
        all.iter().map(|e| {
            let light = e.role == Role::Light;
            let fit = budget_gb.and_then(|b| e.costs.iter().copied().find(|(ctx, gb, _)| {
                *gb <= b + 1e-9 && (light || *ctx >= JOB_MIN_CTX)
            }));
            let (window, gb) = fit.map_or_else(|| e.costs.first().map_or((e.ctx, entry_memory_gb(e, 1)), |c| (c.0, c.1)), |c| (c.0, c.1));
            let fits = fit.is_some();
            let beside = !light && fits && budget_gb.is_some_and(|b| gb + light_gb <= b + 1e-9);
            let default = fits && !default_taken;
            default_taken |= default;
            let registry_offer = crate::offers::OFFERS.iter().find(|o| matches!(o.origin,
                crate::offers::Origin::Ollama { manifest, .. } if manifest == e.manifest_digest));
            let file = e.hf.as_ref().map(|f| f.file.clone()).or_else(|| registry_offer.map(|o| o.file.to_owned()));
            let disk = e.hf.as_ref().map(|_| e.hf_files().iter().map(|f| f.size).sum::<u64>()).or_else(|| registry_offer.map(|o| o.total_bytes()));
            serde_json::json!({
                "title": e.title(), "role": e.role.as_str(), "rank": e.rank, "quant": crate::facade::quantization(&e.tag),
                "window": window, "gb": (gb * 10.0).round() / 10.0, "disk_bytes": disk, "file": file,
                "fits": fits, "light_beside": beside, "default": default, "gb_exact": gb,
                // Coordinator, 2026-12-11: what the projector and the MTP head add, and whether measured or estimated.
                "projector_cost": e.projector_cost.as_ref().map(part_json), "head_cost": e.head_cost.as_ref().map(part_json), "host_cost": e.host_cost.as_ref().map(part_json),
            })
        }).collect()
    }

    /// The levels (founder, 2026-11-29, from output/ragionamento-2026-11-29/TABELLA.md; capability first,
    /// speed never decides): three distinct models, each Q8_0, and the alternatives a level may take. The
    /// names callers use stay the levels' (`qwen3.5:9b` is Light, `qwen3.8:27b` Medium, `qwen3.6:35b-coding`
    /// Heavy), so every caller, stored chat and setting keeps working; titles name the models. Sources
    /// pinned by commit and SHA-256 (the files measured that day, output/ragionamento-2026-11-29/
    /// downloads.log and candidati/); costs are llama-server's measure there (tiers/). Since 2026-12-05
    /// (founder) Medium is Inkling 2 Mini and Heavy Qwen4 35B-A3B; Qwen3.8 27B is an alternative.
    pub fn pinned() -> Catalog {
        let gemma26 = |name: &str| Entry::hugging_face(name, Role::Medium, "Gemma 4 26B-A4B",
            HfFile::new("ggml-org/gemma-4-26B-A4B-it-GGUF", "1ca99aae748b4b01f609fa51eb23682ee5f00b85", "gemma-4-26B-A4B-it-Q8_0.gguf", 26_859_860_992, "b5108fd13147d1c866bb595295bc9d56f5fe744d7209f18421031d0cc47009c6"),
            Some(HfFile::new("ggml-org/gemma-4-26B-A4B-it-GGUF", "1ca99aae748b4b01f609fa51eb23682ee5f00b85", "mtp-gemma-4-26B-A4B-it-Q8_0.gguf", 461_766_784, "ea4f772ffb70e02127c5f142f9ed9af97add7ca0f2bcc7b277244a9771b436bd")));
        // The picture projectors (mmproj) of each chat model, from the repository and revision of its weights (sizes and
        // SHA-256 from Hugging Face's tree API, 2026-12-11); Q8_0 where the repository has one, else F16. Their memory:
        // llama.cpp's own estimate ([`LIGHT_PROJECTOR_GB`]'s note).
        let projector = |repo: &str, revision: &str, file: &str, size: u64, sha256: &str| HfFile::new(repo, revision, file, size, sha256);
        let mut c = Catalog::new(vec![
            // Gemma 4 E4B Q8_0 + its MTP head: routes 65/68 with thinking off in 0.32 s (Qwen3.5 4B: 49/68
            // off, 58/68 with 384 tokens of thinking in 3.1 s). At 32K ([`LIGHT_CTX`]), where it was
            // measured; at the preset's ubatch (6.0 GB at 512).
            ranked(Entry::hugging_face("qwen3.5:9b", Role::Light, "Gemma 4 E4B",
                HfFile::new("ggml-org/gemma-4-E4B-it-GGUF", "8903cb408c7df39cde2ed15fac397e6d7be92951", "gemma-4-E4B-it-Q8_0.gguf", 8_031_237_344, "49008e7cc7edadf154c8748904a89ee86eb6905d220aac568f6b7b92ca6aa0c6"),
                Some(HfFile::new("ggml-org/gemma-4-E4B-it-GGUF", "8903cb408c7df39cde2ed15fac397e6d7be92951", "mtp-gemma-4-E4B-it-Q8_0.gguf", 98_653_280, "f38ae62962657c7a6303c49bbb147e9ae23634e911cfa532fac0818c2e18b665"))),
                1, &[(LIGHT_CTX, 6.0, None)], 0.0)
                .with_projector(projector("ggml-org/gemma-4-E4B-it-GGUF", "8903cb408c7df39cde2ed15fac397e6d7be92951", "mmproj-gemma-4-E4B-it-Q8_0.gguf", 559_874_848, "9257f21a0f5358204b4a612cff83fad2e56412f4f607f0049331ce60c0cf9d34"), LIGHT_PROJECTOR_GB)
                // Its head failed the router's measure («Gemma4Assistant requires ctx_other», 2026-12-11): estimate.
                .with_head_estimate()
                .with_host(PartCost::measured(3.13, "real load, llama.cpp b12977, 2026-12-11 (rc20-dynamic-memory): macOS wired memory rose 10.0 GB with it alone at 32K after a picture read, 3.13 over the 6.87 counted; the router's Host figure, its per-layer table, is 3.71 GB")),
            // Medium since 2026-12-05 (founder), Heavy from 2026-11-29 to then, under the Medium caller name: its file
            // (offers/ggml-org--Inkling-2-Mini-GGUF/…) is found by repository and file, so an install that has it
            // downloads nothing. Inkling 2 Mini Q8_0 (MoE 26B, 5.4B active; Apache-2.0, thinkingmachines; ggml-org's
            // GGUF, no MTP head): one-shot 3/3 at its default effort and 7/8 on 2026-11-24, about 24 tok/s here. Without
            // flash attention (its architecture, [`crate::preset::flash_attention_on_cpu`], bug 060), llama-server b12977's
            // own load, K q8_0 and V f16, ubatch 64: 39.05 GB at 256K, 33.28 at 128K (the 48 GB plan); its dry measure at
            // 192K, 96K and 64K (36.17, 31.84, 30.40; rc20-dynamic-memory, 2026-12-11); 6.74 GB of cache
            // per more slot (its KV buffers, not a two-slot load). 25.9 / 20.2 / 12.6 tok/s at 1K / 16K / 64K (2026-12-09).
            ranked(Entry::hugging_face("qwen3.8:27b", Role::Medium, "Inkling 2 Mini",
                HfFile::new("ggml-org/Inkling-2-Mini-GGUF", "0bdc580634ceac4c4d921f452777bf44228de9af", "Inkling-2-Mini-Q8_0.gguf", 27_820_099_264, "d57542f8aea5d7639beba5fc4ae7f584754916f63ac5d5a69328c27f652f45da"),
                None),
                6, &[(262_144, 39.05, Some(64)), (196_608, 36.17, Some(64)), (131_072, 33.28, Some(64)), (98_304, 31.84, Some(64)), (65_536, 30.40, Some(64))], 6.74)
                // 1.51 GB without flash attention, as Inkling runs (451.82 MiB with it).
                .with_projector(projector("ggml-org/Inkling-2-Mini-GGUF", "0bdc580634ceac4c4d921f452777bf44228de9af", "mmproj-Inkling-2-Mini-Q8_0.gguf", 345_910_944, "233287272ec5ac39b4168677aba54a4c024f202410f5629fac1830e1059f8abb"), 1.51),
            // Qwen4-35B-A3B Q8_0 (MoE 35B, 3B active; Apache-2.0; ggml-org's GGUF in three parts, its MTP head apart;
            // founder 2026-12-05). llama-server b12977's dry measure, ubatch 128, of the model alone (the head is
            // not in it: 41.377 with `model-draft`, 41.370 without, 2026-12-11): 41.38 GB at 256K,
            // 40.29 at 192K, 39.21 at 128K, 38.66 at 96K and 38.12 at 64K (the last two 2026-12-11, rc20-dynamic-memory;
            // its 12.06 GB per-layer table stays on the host, read by row), 3.64 per
            // more slot; 57-58 tok/s from the external SSD. Quick test 2026-12-05: 6/6 at its default and at «low»
            // in 1.2-4.9 min (Inkling 2 Mini 4.5-25), so it ranks above Inkling and is
            // Arc's Heavy (founder, 2026-12-05).
            ranked(Entry::hugging_face_split("qwen3.6:35b-coding", Role::Heavy, "Qwen4 35B-A3B",
                HfFile::parts("ggml-org/Qwen4-35B-A3B-GGUF", "06c1bf24df22f0045948928730f4ac8169a81f30", &[
                    ("Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf", 10_948_032, "b03df4acf9c15005f646f0fe5800e08f6612d8e91542037c5efec740752afe97"),
                    ("Qwen4-35B-A3B-Q8_0-00002-of-00003.gguf", 42_619_392_576, "3c4409015f3c39342f41797094ba5d0789c4001c8cf5ad0162292f9737146ff7"),
                    ("Qwen4-35B-A3B-Q8_0-00003-of-00003.gguf", 6_373_625_248, "1711040e2f336c3772a028c25efd184327278ee07461ae4f2e913da883f15a8d")]),
                Some(HfFile::new("ggml-org/Qwen4-35B-A3B-GGUF", "06c1bf24df22f0045948928730f4ac8169a81f30", "mtp-Qwen4-35B-A3B-Q8_0.gguf", 2_006_806_176, "665a2bdff3350c3fece326cb27c93d181ef1a24eeaf7490cc07b9127714ab0e4"))),
                7, &[(262_144, 41.38, Some(128)), (196_608, 40.29, Some(128)), (131_072, 39.21, Some(128)), (98_304, 38.66, Some(128)), (65_536, 38.12, Some(128))], 3.64)
                .with_projector(projector("ggml-org/Qwen4-35B-A3B-GGUF", "06c1bf24df22f0045948928730f4ac8169a81f30", "mmproj-Qwen4-35B-A3B-Q8_0.gguf", 614_194_208, "a9a7a9f782a7865bf7df063814d0c7914d4c726979c397f9bcad7bd8a79cc491"), 0.90)
                .with_head(PartCost::measured(2.85, "real load at 256K, llama.cpp b12977: 2,720 MiB (rc20-native-vision, 2026-12-11)")),
            // No images model since 2026-12-11 (founder): qwen3-vl:8b, the images model until then, is neither
            // downloaded nor loaded; an install that has it keeps its files.
            Entry::new("qwen3-embedding:4b", Role::Embedding, "qwen3-embedding", "4b", "df5bd2e3c74cd8d069d21dc038f1b359fcdc9458fce1c99bd43c9eb1518ff907"),
        ]);
        c.alternatives = vec![
            // Medium from 2026-11-29 to 2026-12-05, then an alternative (founder). Qwen3.8 27B Q8_0 (dense 27B,
            // Apache-2.0; unsloth's file, no maker GGUF, its MTP head only in Q4): levels low/medium/xhigh. 38.0 GB at 256K, 32.7 at 128K; 10-12 tok/s here.
            ranked(Entry::hugging_face("qwen3.8:27b", Role::Medium, "Qwen3.8 27B",
                HfFile::new("unsloth/Qwen3.8-27B-GGUF", "4af51b3542f775b0a8e4b310bfb3f17e01c306c9", "Qwen3.8-27B-Q8_0.gguf", 29_047_086_048, "a680f44a06920e5d689774823782006aa3acc8db95750323373b24139b67e348"),
                None),
                5, &[(262_144, 38.0, None), (131_072, 32.7, None)], 0.0)
                .with_projector(projector("unsloth/Qwen3.8-27B-GGUF", "4af51b3542f775b0a8e4b310bfb3f17e01c306c9", "mmproj-F16.gguf", 927_607_488, "cbb841a9ee0636b2ec172f5bb8df2ea8dfeb01e90fe7c6126581d662a0b4e43e"), 1.21),
            // Qwen3.6 35B-A3B Q8_0 with its MTP layer (the registry's manifest, model layer e143bcc4…), Heavy
            // until 2026-11-29: 42.11 GB at 256K with ubatch 128, 2.85 per more slot; about 55 tok/s, the fast choice.
            {
                let mut q36 = Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b-mtp-q8_0", crate::offers::QWEN36_MTP_MANIFEST);
                q36.display = Some("Qwen3.6 35B-A3B MTP".into());
                // Its manifest's projector (0.90 GB file) loads with it: 1134.00 MiB = 1.19 GB by llama.cpp's estimate.
                ranked(q36, 4, &[(262_144, 42.11 + 1.19, Some(128))], 2.85)
            },
            // Gemma 4 26B-A4B Q8_0 + its MTP head, Medium until 2026-11-29: 32.67 GB at 256K, ubatch 128;
            // 61-72 tok/s, the fast choice. Smaller windows are not measured.
            ranked(gemma26("qwen3.8:27b"), 3, &[(262_144, 32.67, Some(128))], 0.0)
                .with_projector(projector("ggml-org/gemma-4-26B-A4B-it-GGUF", "1ca99aae748b4b01f609fa51eb23682ee5f00b85", "mmproj-gemma-4-26B-A4B-it-Q8_0.gguf", 806_408_320, "cc4e855736da450bf1e162d8cccfe0ad685727d0c9e04ef7dd8d884f3121039b"), 0.97)
                .with_head_estimate(),
            // Gemma 4 12B Q8_0 + its MTP head (unsloth; Google ships only a Q4 QAT): 16.1 GB at 256K.
            ranked(Entry::hugging_face("qwen3.8:27b", Role::Medium, "Gemma 4 12B",
                HfFile::new("unsloth/gemma-4-12b-it-GGUF", "fc034cfff751157913579611efad8462ac1be606", "gemma-4-12b-it-Q8_0.gguf", 12_669_647_680, "f20e7ff1be28c283eeeb18fc895733791c56a5851d5cd3fe9691b7f7d12afa72"),
                Some(HfFile::new("unsloth/gemma-4-12b-it-GGUF", "fc034cfff751157913579611efad8462ac1be606", "mtp-gemma-4-12b-it.gguf", 465_109_248, "145db9094bc0f85f1701e255a2ed216dcc9800fc8bc8631ad00905b456bd451b"))),
                2, &[(262_144, 16.1, None)], 0.0)
                .with_projector(projector("unsloth/gemma-4-12b-it-GGUF", "fc034cfff751157913579611efad8462ac1be606", "mmproj-F16.gguf", 175_115_840, "91f086971e56d7a7d8d39e271873fccdb49541bd259d6e02c401a4f1cb7a219e"), 0.35)
                .with_head_estimate(),
        ];
        c
    }

    /// The entry for a caller's name: its own name, its source name, or the name without
    /// `:latest`.
    pub fn find(&self, name: &str) -> Option<&Entry> {
        let name = name.strip_suffix(":latest").unwrap_or(name);
        // The levels' Q4_K_M sources before 2026-11-25: a copy or a chat that names one is that level.
        let name = LEGACY_SOURCES.iter().find(|(old, _)| *old == name).map_or(name, |(_, level)| *level);
        self.entries.iter().find(|e| e.name == name).or_else(|| self.entries.iter().find(|e| e.source() == name))
    }
}

/// The registry sources the levels pulled before their Hugging Face files, and the level each stands for:
/// the setup still pulls these names (earendel-setup prepare_models `source`). Heavy's Qwen3.6 35B-A3B Q8_0
/// with MTP was the registry's until 2026-11-29, when Inkling 2 Mini took its place.
pub const LEGACY_SOURCES: [(&str, &str); 4] = [
    ("qwen3.5:9b-q4_K_M", "qwen3.5:9b"),
    ("qwen3.8:27b-q4_K_M", "qwen3.8:27b"),
    ("qwen3.6:35b-a3b-coding-mtp-q4_K_M", "qwen3.6:35b-coding"),
    ("qwen3.6:35b-a3b-mtp-q8_0", "qwen3.6:35b-coding"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_name_the_model_not_its_file() {
        let titles: Vec<String> = Catalog::pinned().entries.iter().map(Entry::title).collect();
        assert_eq!(titles, ["Gemma 4 E4B", "Inkling 2 Mini", "Qwen4 35B-A3B", "Qwen3-embedding 4B"]);
    }
}
