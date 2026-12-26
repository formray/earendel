//! Impostazioni › Fornitori › Arc: a curated catalog of open-weight models equivalent to Light,
//! Medium and Heavy, each verified on Hugging Face's official API on 2026-11-01 (Inkling 2 Mini on 2026-11-23) (repo, commit,
//! GGUF file, size and SHA-256 from `/api/models/<repo>/tree/main`, licence from its card, context
//! from the base model's config.json). Only Apache-2.0 and MIT, compatible with Earendel's
//! AGPL-3.0. Qwen3.6 MTP uses the Ollama registry manifest pinned below; the engine's
//! fixture preserves its exact bytes and layer digests.
//!
//! The badges come from the same memory budget the engine loads models with
//! ([`crate::catalog::models_budget_gb`], [`crate::catalog::memory_gb`]): a model «ci sta» when its
//! file, its image projector and the context cache fit beside what that level keeps loaded.

use crate::catalog::{memory_gb, Role};
use serde_json::{json, Value};

pub const QWEN36_MTP_MANIFEST: &str = "c61138a79add459de71c9227941af0a2aaa89597e4c1e81a611043d43cd6d023";

pub const VERIFIED_ON: &str = "2026-11-01";

#[derive(Clone, Copy)]
pub enum Origin {
    HuggingFace(&'static str),
    Ollama { manifest: &'static str, tag: &'static str, embedded_mtp: bool },
}

impl Origin {
    fn revision(self) -> &'static str {
        match self { Self::HuggingFace(commit) => commit, Self::Ollama { manifest, .. } => manifest }
    }
}

/// Each offered projector's memory in GB by its SHA-256: llama.cpp b12977's own estimate (`[mtmd] estimated
/// worst-case memory usage of mmproj`, `--image-min-tokens 1024`) on the M2 Max, 2026-12-11. Inkling's is with
/// flash attention off, as it runs. The same figures as the catalog's [`crate::catalog::Entry::with_projector`].
pub const PROJECTOR_GB: [(&str, f64); 9] = [
    ("9257f21a0f5358204b4a612cff83fad2e56412f4f607f0049331ce60c0cf9d34", crate::catalog::LIGHT_PROJECTOR_GB), // Gemma 4 E4B
    ("cbb841a9ee0636b2ec172f5bb8df2ea8dfeb01e90fe7c6126581d662a0b4e43e", 1.21), // Qwen3.8 27B, F16
    ("cc4e855736da450bf1e162d8cccfe0ad685727d0c9e04ef7dd8d884f3121039b", 0.97), // Gemma 4 26B-A4B
    ("91f086971e56d7a7d8d39e271873fccdb49541bd259d6e02c401a4f1cb7a219e", 0.35), // Gemma 4 12B, F16
    ("233287272ec5ac39b4168677aba54a4c024f202410f5629fac1830e1059f8abb", 1.51), // Inkling 2 Mini
    ("a62390d25b4b4a2d8afd7cc3c90021c11935c1fdd48d7cb0723ab71cd02a598e", 1.19), // Qwen3.6 35B-A3B (registry)
    ("e799380f596d152ff4026a72d409ecc89c96cd437676804bc3f2ab3bd6b486ec", 0.93), // Ministral 3 8B, BF16
    ("dd184a692287f0d7e8fa56c8744df20c46667818efc04e6d48996d18d9521a4e", 0.92), // Qwen3.6 27B
    ("e84f2f9abeec73dd876a5a4ed1e0181224df0f2343e37675aa302ccf2222955b", 1.16), // Ling-3.2-air, F16
];

pub struct Offer {
    pub role: Role,
    pub name: &'static str,
    pub about: &'static str,
    pub repo: &'static str,
    pub origin: Origin,
    pub file: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    /// The image projector (`mmproj`), when the model sees images.
    pub mmproj: Option<(&'static str, u64, &'static str)>,
    pub license: &'static str,
    pub params: &'static str,
    pub context: u64,
    pub recommended: bool,
    /// The catalog entry that is this model for its level (Arc's own file, another GGUF of it):
    /// on the Mac, the level already has it and the page offers no download.
    pub arc: Option<&'static str>,
    /// GB llama-server itself measured at `context` (weights, cache, compute; router dry measure on
    /// the M2 Max), for a model whose memory the shape estimate misses. `None`: the estimate.
    pub measured_gb: Option<f64>,
    /// llama-server's `ubatch-size` it needs to keep `context` in `measured_gb` (`None`: the preset's
    /// 512). «Usa per» finds it again by measuring the file (role_files::check_measured).
    pub ubatch: Option<u32>,
    /// A smaller quantisation of a level's own model, offered only so a person can measure it against
    /// the level's Q8_0 (founder, 2026-12-03: defaults stay Q8_0; Q4 builds are opt-in test options).
    /// Never recommended, never a level's own file, never in the catalog the plan chooses from
    /// ([`crate::catalog::Catalog::for_budget`]): a person downloads it here and picks it with «Usa per».
    pub test_option: bool,
}

use Role::{Heavy as H, Light as L, Medium as M};

pub const OFFERS: &[Offer] = &[
    // 2026-11-25: Arc's own levels (catalog.rs) and the defaults they replaced, read again on Hugging Face's
    // API (commit, file size and LFS SHA-256 equal to output/memoria-modelli/finestre/catalogo.json and to
    // the test copies' hashes; licence apache-2.0 on each card).
    // 2026-11-29 (founder, output/ragionamento-2026-11-29/TABELLA.md): Gemma 4 E4B is Arc's Light and Inkling 2
    // Mini Arc's Heavy (Medium since 2026-12-05); Qwen3.5 4B and Qwen3.6 35B-A3B stay as choices. Files, revisions and SHA-256 as measured
    // that day (downloads.log, candidati/), licence apache-2.0.
    Offer { role: L, name: "Gemma 4 E4B", about: "Predefinito per Light. Supporta testo e immagini a 32K con MTP.", repo: "ggml-org/gemma-4-E4B-it-GGUF",
            origin: Origin::HuggingFace("8903cb408c7df39cde2ed15fac397e6d7be92951"), file: "gemma-4-E4B-it-Q8_0.gguf", size_bytes: 8_031_237_344,
            sha256: "49008e7cc7edadf154c8748904a89ee86eb6905d220aac568f6b7b92ca6aa0c6", mmproj: Some(("mmproj-gemma-4-E4B-it-Q8_0.gguf", 559_874_848, "9257f21a0f5358204b4a612cff83fad2e56412f4f607f0049331ce60c0cf9d34")),
            license: "apache-2.0", params: "7,5 miliardi", context: 32_768, recommended: true, arc: Some("qwen3.5:9b"), measured_gb: Some(6.0), ubatch: None, test_option: false },
    // 2026-12-21 estimates include Metal and Host (model, context, compute)
    // from the b12977 router on M2 Max at 32K with Q8_0 KV and ubatch 512.
    // IFM labels the file 4B and publishes the model as 3.7B.
    Offer { role: L, name: "Nanbeige 4.3 3B", about: "Modello di Nanbeige per il testo. Contesto di 32K in Light.", repo: "Nanbeige/Nanbeige4.3-3B-GGUF",
            origin: Origin::HuggingFace("fe50591c889c2beeb957f0bc39a9bec23783846f"), file: "Nanbeige4.3-3B-Q8_0.gguf", size_bytes: 4_434_786_912,
            sha256: "ce7e36fe9782fbe45d960d3dcca0fce46026b7cffdc7c209ddb8b10b75aad097", mmproj: None,
            license: "apache-2.0", params: "3 miliardi", context: 32_768, recommended: false, arc: None, measured_gb: Some(8.088), ubatch: None, test_option: false },
    Offer { role: L, name: "K2 Horizon 3.7B", about: "Modello di IFM per il testo. Contesto di 32K in Light.", repo: "IFM/K2-Horizon-3.7B-GGUF",
            origin: Origin::HuggingFace("74c97de35ddd0fbbd6f32dbfd8b39b18cf69e04b"), file: "K2-Horizon-4B-Q8_0.gguf", size_bytes: 5_386_404_224,
            sha256: "8203991019c36dd618145aa76246097252e45283a4f75c0991a0ce902a0ad7d3", mmproj: None,
            license: "apache-2.0", params: "3,7 miliardi", context: 32_768, recommended: false, arc: None, measured_gb: Some(8.627), ubatch: None, test_option: false },
    Offer { role: L, name: "Qwen3.5 4B", about: "Il Light fino al 29/11/2026: smista peggio di Gemma 4 E4B; usato a 32K.", repo: "ggml-org/Qwen3.5-4B-GGUF",
            origin: Origin::HuggingFace("8d43d974efc48399cb58957ad49c8b26bf5a109c"), file: "Qwen3.5-4B-Q8_0.gguf", size_bytes: 4_482_403_264,
            sha256: "1b19cef95f45262988c3a82319cc0018022ef4a930ee11182425023587cd2ca5", mmproj: None,
            license: "apache-2.0", params: "4 miliardi", context: 32_768, recommended: false, arc: None, measured_gb: Some(6.5), ubatch: Some(128), test_option: false },
    Offer { role: L, name: "Qwen3.5 9B", about: "Il Light di prima: più lento del 4B e quasi il doppio della memoria.", repo: "unsloth/Qwen3.5-9B-GGUF",
            origin: Origin::HuggingFace("3885219b6810b007914f3a7950a8d1b469d598a5"), file: "Qwen3.5-9B-Q4_K_M.gguf", size_bytes: 5_680_522_464,
            sha256: "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8", mmproj: None,
            license: "apache-2.0", params: "9 miliardi", context: 262_144, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "Ministral 3 8B", about: "Di Mistral: veloce, vede le immagini, contesto lungo.", repo: "mistralai/Ministral-3-8B-Instruct-2512-GGUF",
            origin: Origin::HuggingFace("0102285ad796bd99af90f58de616092e5630e970"), file: "Ministral-3-8B-Instruct-2512-Q4_K_M.gguf", size_bytes: 5_198_911_904,
            sha256: "33e7a72cf5e6e2cfc2f2847075acc013d68bba023e35310cef86b5cf8fdca761",
            mmproj: Some(("Ministral-3-8B-Instruct-2512-BF16-mmproj.gguf", 858_283_168, "e799380f596d152ff4026a72d409ecc89c96cd437676804bc3f2ab3bd6b486ec")),
            license: "apache-2.0", params: "8,9 miliardi", context: 262_144, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "Qwen3 8B", about: "Di Qwen: generazione precedente, testo soltanto.", repo: "Qwen/Qwen3-8B-GGUF",
            origin: Origin::HuggingFace("7c41481f57cb95916b40956ab2f0b139b296d974"), file: "Qwen3-8B-Q4_K_M.gguf", size_bytes: 5_027_783_488,
            sha256: "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785", mmproj: None,
            license: "apache-2.0", params: "8,2 miliardi", context: 40_960, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "Granite 4.2 8B", about: "Di IBM: testo soltanto, contesto fino a 128K.", repo: "ibm-granite/granite-4.2-8b-GGUF",
            origin: Origin::HuggingFace("93f3f6a8938ee922b784cf4e5b4203cd3428df8f"), file: "granite-4.2-8b-Q4_K_M.gguf", size_bytes: 5_347_917_952,
            sha256: "16a9369d0805f80b7377d25d87f937a90c05dc04ad79173a52001e42c9aab311", mmproj: None,
            license: "apache-2.0", params: "8,8 miliardi", context: 131_072, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    // 2026-11-29 (founder: capability first): Qwen3.8 27B is Arc's Medium (an alternative since 2026-12-05), unsloth's Q8_0 (no maker GGUF), as
    // measured that day; Gemma 4 26B-A4B and Gemma 4 12B stay, the faster choices.
    Offer { role: M, name: "Qwen3.8 27B", about: "Arc Medium fino al 5/12/2026: denso, ragiona a livelli (basso, medio, altissimo); lento, 10-12 parole al secondo.", repo: "unsloth/Qwen3.8-27B-GGUF",
            origin: Origin::HuggingFace("4af51b3542f775b0a8e4b310bfb3f17e01c306c9"), file: "Qwen3.8-27B-Q8_0.gguf", size_bytes: 29_047_086_048,
            sha256: "a680f44a06920e5d689774823782006aa3acc8db95750323373b24139b67e348", mmproj: Some(("mmproj-F16.gguf", 927_607_488, "cbb841a9ee0636b2ec172f5bb8df2ea8dfeb01e90fe7c6126581d662a0b4e43e")),
            license: "apache-2.0", params: "27 miliardi", context: 262_144, recommended: false, arc: Some("qwen3.8:27b"), measured_gb: Some(38.0), ubatch: None, test_option: false },
    Offer { role: M, name: "Gemma 4 26B-A4B", about: "Il Medium fino al 29/11/2026: esperti misti, la scelta veloce (61-72 parole al secondo), con la sua testa MTP.", repo: "ggml-org/gemma-4-26B-A4B-it-GGUF",
            origin: Origin::HuggingFace("1ca99aae748b4b01f609fa51eb23682ee5f00b85"), file: "gemma-4-26B-A4B-it-Q8_0.gguf", size_bytes: 26_859_860_992,
            sha256: "b5108fd13147d1c866bb595295bc9d56f5fe744d7209f18421031d0cc47009c6", mmproj: Some(("mmproj-gemma-4-26B-A4B-it-Q8_0.gguf", 806_408_320, "cc4e855736da450bf1e162d8cccfe0ad685727d0c9e04ef7dd8d884f3121039b")),
            license: "apache-2.0", params: "26 miliardi, 4 attivi", context: 262_144, recommended: false, arc: None, measured_gb: Some(32.67), ubatch: Some(128), test_option: false },
    Offer { role: M, name: "Gemma 4 12B", about: "Denso, per i Mac da 32 e 48 GB: entra con il contesto pieno; 44-46 parole al secondo.", repo: "unsloth/gemma-4-12b-it-GGUF",
            origin: Origin::HuggingFace("fc034cfff751157913579611efad8462ac1be606"), file: "gemma-4-12b-it-Q8_0.gguf", size_bytes: 12_669_647_680,
            sha256: "f20e7ff1be28c283eeeb18fc895733791c56a5851d5cd3fe9691b7f7d12afa72", mmproj: Some(("mmproj-F16.gguf", 175_115_840, "91f086971e56d7a7d8d39e271873fccdb49541bd259d6e02c401a4f1cb7a219e")),
            license: "apache-2.0", params: "12 miliardi", context: 262_144, recommended: false, arc: None, measured_gb: Some(16.1), ubatch: None, test_option: false },
    Offer { role: M, name: "Qwen3.6 27B", about: "Generazione precedente del Medium, stessa architettura.", repo: "ggml-org/Qwen3.6-27B-GGUF",
            origin: Origin::HuggingFace("1132d03976d88e30a09ab0ddbf1531d5e1b46e7c"), file: "Qwen3.6-27B-Q4_K_M.gguf", size_bytes: 19_095_766_304,
            sha256: "65b753ea835627f7b511143c6ceb976525c7f21f5df8c664bc0a9c23d1c49921",
            mmproj: Some(("mmproj-Qwen3.6-27B-Q8_0.gguf", 629_247_104, "dd184a692287f0d7e8fa56c8744df20c46667818efc04e6d48996d18d9521a4e")),
            license: "apache-2.0", params: "27,8 miliardi", context: 262_144, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: M, name: "Magistral Small 2509", about: "Di Mistral: ragionamento, testo soltanto in GGUF.", repo: "mistralai/Magistral-Small-2509-GGUF",
            origin: Origin::HuggingFace("429b90d8a8f0037241db6fab46a20b0f90859b03"), file: "Magistral-Small-2509-Q4_K_M.gguf", size_bytes: 14_334_432_256,
            sha256: "d3a024d29e0e8f35d9353f5d4f08fc3715406835c8ae1328ce2f3bd212a43434", mmproj: None,
            license: "apache-2.0", params: "24 miliardi", context: 131_072, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: H, name: "Qwen3.6 35B-A3B MTP", about: "Q8_0 · MTP", repo: "library/qwen3.6",
            origin: Origin::Ollama { manifest: QWEN36_MTP_MANIFEST, tag: "35b-a3b-mtp-q8_0", embedded_mtp: true },
            file: "Qwen3.6-35B-A3B-MTP-Q8_0.gguf", size_bytes: 37_802_973_248,
            sha256: "e143bcc4e3375b59b1cde199d897c54f2e4ca0c75eeee1c559d64b80b445570a",
            mmproj: Some(("mmproj-Qwen3.6-35B-A3B-MTP.gguf", 902_821_728, "a62390d25b4b4a2d8afd7cc3c90021c11935c1fdd48d7cb0723ab71cd02a598e")),
            license: "apache-2.0", params: "36 miliardi, 3 attivi", context: 262_144, recommended: false, arc: None, measured_gb: Some(42.11), ubatch: Some(128), test_option: false },
    // 2026-12-21, M2 Max, b12977 router (Metal + Host) at 256K with Q8_0 KV and ubatch 512.
    Offer { role: H, name: "Muse Glimmer 1.5 30B", about: "Modello di Meta per codice e strumenti. Questa versione supporta solo il testo.", repo: "unsloth/Muse-Glimmer-1.5-30B-GGUF",
            origin: Origin::HuggingFace("3fd47b689ebdc2e160b537717cae869a85e1811a"), file: "Muse-Glimmer-1.5-30B-Q8_0.gguf", size_bytes: 29_612_982_336,
            sha256: "3ecb6a111c87cd1ebf51898b2f5472d2d4faeb639ca9dfa058d34fac19a3e77f", mmproj: None,
            license: "apache-2.0", params: "30 miliardi", context: 262_144, recommended: false, arc: None, measured_gb: Some(32.903), ubatch: None, test_option: false },
    // Qwen3.6 35B-A3B, Arc's Heavy until 2026-11-29 as the registry's Q8_0 with its MTP layer (42.1 GB at 256K,
    // 55 tok/s, measured): here ggml-org's Q8_0 file without MTP (output/memoria-modelli/finestre/catalogo.json),
    // not measured itself; its memory is the estimate (file + HEAVY_OVERHEAD_256K_GB).
    Offer { role: H, name: "Qwen3.6 35B-A3B", about: "Il Heavy fino al 29/11/2026: esperti misti, veloce; testo soltanto.", repo: "ggml-org/Qwen3.6-35B-A3B-GGUF",
            origin: Origin::HuggingFace("52f9f9b8052fb9c8b69bba4a95eda0f319ac3d2a"), file: "Qwen3.6-35B-A3B-Q8_0.gguf", size_bytes: 36_903_139_616,
            sha256: "f189cedbe18dc524dd74014b23431081262bc9fcc57c18fec7a7a25149246570", mmproj: None,
            license: "apache-2.0", params: "36 miliardi, 3 attivi", context: 262_144, recommended: false, arc: None, measured_gb: None, ubatch: Some(128), test_option: false },
    Offer { role: H, name: "Qwen3-Coder 30B-A3B", about: "Di Qwen, fatto per il codice; testo soltanto.", repo: "ggml-org/Qwen3-Coder-30B-A3B-Instruct-GGUF",
            origin: Origin::HuggingFace("0ca51122012fe4a20dc82988ee58780b008ce4e3"), file: "Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf", size_bytes: 17_988_419_552,
            sha256: "f6050b4da22869aa3fb9d94bb3314e9fc5a027d4741c1f97761c387d6b2b2335", mmproj: None,
            license: "apache-2.0", params: "30,5 miliardi, 3 attivi", context: 262_144, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: H, name: "GLM-4.7-Flash", about: "Di Z.ai: esperti misti, testo soltanto, contesto fino a 198K.", repo: "ggml-org/GLM-4.7-Flash-GGUF",
            origin: Origin::HuggingFace("7559e96b7e324ab405897dc2b91492b0f376ad4a"), file: "GLM-4.7-Flash-Q4_K.gguf", size_bytes: 18_244_193_920,
            sha256: "b6019edc5fbe37d3660d2e994d16c839a7855a6f03362c5dcf8142ba479cd0d2", mmproj: None,
            license: "mit", params: "31,2 miliardi, esperti misti", context: 202_752, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: H, name: "Granite 4.2 30B", about: "Di IBM: denso, quindi più lento per parola delle versioni a esperti.", repo: "ibm-granite/granite-4.2-30b-GGUF",
            origin: Origin::HuggingFace("27b350a791e81d9a4d1ddca1c49282e9ec533768"), file: "granite-4.2-30b-Q4_K_M.gguf", size_bytes: 17_721_455_328,
            sha256: "f299dace85d77ee0e24ca0b6720bd211b1f4cd1f65b9c0a2111e79692e29c9be", mmproj: None,
            license: "apache-2.0", params: "29,3 miliardi", context: 131_072, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    // Verified 2026-11-23 (docs/research/inkling-2-mini.md): ggml-org's Q8_0. In IQ4_NL (17.6 GB) Inkling
    // reasoned in circles on 4 of 8 Arc Bench tasks until the output limit; in Q8_0 those 4 passed (memoria-
    // modelli session, 2026-11-23). Unsloth's «UD-Q4_K_M» keeps the experts in NVFP4, which b12649's Metal
    // does not run. Memory by llama-server's own measure at 256K: 53.9 GB with ubatch 512, 38.82 with 128
    // (compute buffers grow with ubatch × context): on 64 GB it fits the models' budget alone, not beside
    // Light (30.1 GB of room). Needs llama.cpp >= b12611. Licence: Apache-2.0 on thinkingmachines/Inkling-2-Mini.
    Offer { role: M, name: "Inkling 2 Mini", about: "Il modello di Arc Medium dal 5/12/2026 (prima Heavy): esperti misti a ciclo, 24 parole al secondo; vede le immagini.", repo: "ggml-org/Inkling-2-Mini-GGUF",
            origin: Origin::HuggingFace("0bdc580634ceac4c4d921f452777bf44228de9af"), file: "Inkling-2-Mini-Q8_0.gguf", size_bytes: 27_820_099_264,
            sha256: "d57542f8aea5d7639beba5fc4ae7f584754916f63ac5d5a69328c27f652f45da",
            mmproj: Some(("mmproj-Inkling-2-Mini-Q8_0.gguf", 345_910_944, "233287272ec5ac39b4168677aba54a4c024f202410f5629fac1830e1059f8abb")),
            license: "apache-2.0", params: "26 miliardi, 5,4 attivi", context: 262_144, recommended: true, arc: Some("qwen3.8:27b"), measured_gb: Some(38.82), ubatch: Some(128), test_option: false },
    // Optional on 128 GiB. Memory is estimated until an Earendel load has been measured.
    Offer { role: H, name: "Ling-3.2-air", about: "Q4_K_M per documenti e strumenti. Memoria stimata a 32K; esecuzione su Mac da verificare.", repo: "bloomer010/Ling-3.2-air-GGUF",
            origin: Origin::HuggingFace("b4d05e16a431f55094981ae4acd6ee5fa22c6c67"), file: "Ling-3.2-air-Q4_K_M.gguf", size_bytes: 77_010_147_616,
            sha256: "3c3ee37038b3368987f4364f4759494308ae3bae0ae62f3bbde4dec983597291",
            mmproj: Some(("mmproj-model-f16.gguf", 874_635_264, "e84f2f9abeec73dd876a5a4ed1e0181224df0f2343e37675aa302ccf2222955b")),
            license: "mit", params: "124 miliardi, 5,5 attivi", context: 32_768, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    // Upstream llama.cpp conversion of OpenAI's original MXFP4 weights; no auxiliary model required.
    Offer { role: H, name: "gpt-oss-120b", about: "MXFP4 per ragionamento e codice. Memoria stimata a 32K; esecuzione su Mac da verificare.", repo: "ggml-org/gpt-oss-120b-GGUF",
            origin: Origin::HuggingFace("f59990363fbbb67f01bce03e5e7bf0929e3e320b"), file: "gpt-oss-120b-MXFP4.gguf", size_bytes: 63_387_346_208,
            sha256: "582bd40f6886200101f4c4ed9f25f3fe80cc14c86e9e2b37746cd8904a0c622d", mmproj: None,
            license: "apache-2.0", params: "117 miliardi, 5,1 attivi", context: 32_768, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    // Flint 40B UD-Q6_K_XL: 5/8 Arc Bench, 40.64 GB with llama-server's measure at 256K (classifica 2026-11-25).
    Offer { role: H, name: "Flint 40B", about: "Di RecursiveSI: denso, testo soltanto; risolve meno compiti di Qwen3.6.", repo: "unsloth/flint-GGUF",
            origin: Origin::HuggingFace("20468edfc38ab43d6914cc88b08cbecb05d0fc62"), file: "flint-UD-Q6_K_XL.gguf", size_bytes: 36_319_999_424,
            sha256: "086231093581c67f8bf2964f8b49198889c4f0775b39857ba63b4c37041279c2", mmproj: None,
            license: "apache-2.0", params: "40 miliardi", context: 262_144, recommended: false, arc: None, measured_gb: Some(40.64), ubatch: None, test_option: false },
    // 2026-12-03 (0.5.0, session «measure»): Q4 test options of the three levels' own models, read on Hugging
    // Face's API that day (commit, size, LFS SHA-256) and their tensor types read from each file's GGUF header
    // (output: the session «measure» progress file, docs/0.5.0/measure-progress.md). Inkling 2 Mini has no Q4_K_M that Metal runs:
    // unsloth's UD-Q4_K_M (8078d149) still keeps its 40 expert tensors in NVFP4, which b12649's Metal runs on
    // the CPU (docs/research/inkling-2-mini.md); its Q4 option is ggml-org's IQ4_NL from the same commit as
    // the Q8_0 (experts IQ4_NL, the rest Q8_0), 28.6 GB at 256K with ubatch 128 by llama-server's own measure
    // (2026-11-23). Qwen3.8 27B and Gemma 4 E4B: unsloth's Q4_K_M (K and IQ4 tensors, all Metal-native).
    Offer { role: M, name: "Inkling 2 Mini IQ4_NL", about: "Prova a 4 bit del modello di Arc Medium, da misurare contro il suo Q8_0: più piccolo, forse più veloce, forse meno preciso.", repo: "ggml-org/Inkling-2-Mini-GGUF",
            origin: Origin::HuggingFace("0bdc580634ceac4c4d921f452777bf44228de9af"), file: "Inkling-2-Mini-IQ4_NL.gguf", size_bytes: 17_627_940_768,
            sha256: "cbdf3fa9dc50a4124977980f37da4f1fa764b0cfe800d275cd43d26ce2a81af4",
            mmproj: Some(("mmproj-Inkling-2-Mini-Q8_0.gguf", 345_910_944, "233287272ec5ac39b4168677aba54a4c024f202410f5629fac1830e1059f8abb")),
            license: "apache-2.0", params: "26 miliardi, 5,4 attivi", context: 262_144, recommended: false, arc: None, measured_gb: Some(28.6), ubatch: Some(128), test_option: true },
    Offer { role: M, name: "Qwen3.8 27B Q4_K_M", about: "Prova a 4 bit di Qwen3.8 27B, da misurare contro il suo Q8_0: più piccolo, forse più veloce, forse meno preciso.", repo: "unsloth/Qwen3.8-27B-GGUF",
            origin: Origin::HuggingFace("4af51b3542f775b0a8e4b310bfb3f17e01c306c9"), file: "Qwen3.8-27B-UD-Q4_K_M.gguf", size_bytes: 16_564_259_744,
            sha256: "1bce504dfecd84153666928a41d8a66706f0158d3a317bc5196b72819d7dc529", mmproj: None,
            license: "apache-2.0", params: "27 miliardi", context: 262_144, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: true },
    Offer { role: L, name: "Gemma 4 E4B Q4_K_M", about: "Prova a 4 bit del modello di Arc Light, da misurare contro il suo Q8_0; senza testa MTP.", repo: "unsloth/gemma-4-E4B-it-GGUF",
            origin: Origin::HuggingFace("bfc15c382204943c3a8fff0c750b94ae2364d7a3"), file: "gemma-4-E4B-it-Q4_K_M.gguf", size_bytes: 4_977_171_584,
            sha256: "85a896a047553e842f25297ee5b031d64ff30147d9c4af17b1e4b394cd1fab87", mmproj: None,
            license: "apache-2.0", params: "7,5 miliardi", context: 32_768, recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: true },
];

// These references are for the opt-in Hugging Face picker only. The publisher's
// licence is shown before download. Never install them through the catalog path,
// preselect them for a role or include model weights in an Earendel distribution.
// Existing measured Q4 references include Host as above, especially Bolt's 3.93 GB.
const PUBLISHER_MODELS: &[Offer] = &[
    // Optional publisher file. Measured 2,264,543,264 bytes in the app at 32K on 2026-12-25.
    Offer { role: L, name: "LFM2.5 2.6B", about: "Modello di testo di Liquid AI. Leggi la licenza del produttore prima di scaricarlo.", repo: "LiquidAI/LFM2.5-2.6B-GGUF",
            origin: Origin::HuggingFace("e7caca5d835a3901a8e0d63e94009429bafafdfc"), file: "LFM2.5-2.6B-Q4_K_M.gguf", size_bytes: 1_674_455_040,
            sha256: "02a8b7e17487d326e46d68ce0ba24211e1b80a14c4cd0597fa73c1cd697f52ed", mmproj: None, license: "LFM 1.0", params: "2.6B", context: 32_768,
            recommended: false, arc: None, measured_gb: Some(2.265), ubatch: None, test_option: false },
    Offer { role: L, name: "Nemotron 3 Nano 4B", about: "Modello di testo di NVIDIA. Leggi la licenza del produttore prima di scaricarlo.", repo: "nvidia/NVIDIA-Nemotron-3-Nano-4B-GGUF",
            origin: Origin::HuggingFace("ba223d14e45525f7fae81db77ea8cabeb2fc6c25"), file: "NVIDIA-Nemotron3-Nano-4B-Q4_K_M.gguf", size_bytes: 2_837_072_864,
            sha256: "be5d9a656a51922f24f1f09a759cebb694e1f5d9728bf0ef9f8c972c5a0b5ef2", mmproj: None, license: "NVIDIA Nemotron Open Model License", params: "4 miliardi", context: 32_768,
            recommended: false, arc: None, measured_gb: Some(3.646), ubatch: None, test_option: false },
    Offer { role: L, name: "Nemotron 3.5 Bolt E4B", about: "Modello di testo di NVIDIA. Leggi la licenza del produttore prima di scaricarlo.", repo: "nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-4GB",
            origin: Origin::HuggingFace("f42033d1f1cbbb6c01610ee05d33644e7a611f49"), file: "Nemotron-3.5-Bolt-E4B-Q4_K_M.gguf", size_bytes: 6_180_446_624,
            sha256: "813360d24b7a366bd376f6ad479d4064d33c00568a9ca69eee514832f31f6514", mmproj: None, license: "OpenMDW 1.1", params: "8 miliardi, 4 effettivi", context: 32_768,
            recommended: false, arc: None, measured_gb: Some(8.069), ubatch: None, test_option: false },
    // Light chat, 2026-12-25. The trial used the model file alone, including for
    // vision-capable families. Process RSS is not the router's 32K memory measure.
    // These are estimates until the person downloads and inspects the exact file.
    Offer { role: L, name: "Granite 4.2 3B", about: "Solo testo. Leggi la licenza prima di scaricare il file.", repo: "ibm-granite/granite-4.2-3b-GGUF",
            origin: Origin::HuggingFace("c40945d71cd90f249a56985e8155551a9188dc30"), file: "granite-4.2-3b-Q4_K_M.gguf", size_bytes: 2_244_011_552,
            sha256: "e0406663965846ae22a403456eb826ccce5f450840491f71952f18a7cb78e7d5", mmproj: None, license: "Apache 2.0", params: "3B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "Granite 4.2 3B", about: "Solo testo. Leggi la licenza prima di scaricare il file.", repo: "ibm-granite/granite-4.2-3b-GGUF",
            origin: Origin::HuggingFace("c40945d71cd90f249a56985e8155551a9188dc30"), file: "granite-4.2-3b-Q8_0.gguf", size_bytes: 3_892_651_552,
            sha256: "fbe986738041418e26de9e123ba740cb654931f85bf572a71bd01f9e6b85e53d", mmproj: None, license: "Apache 2.0", params: "3B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "K2 Horizon 3.7B", about: "Solo testo. Leggi la licenza prima di scaricare il file.", repo: "IFM/K2-Horizon-3.7B-GGUF",
            origin: Origin::HuggingFace("74c97de35ddd0fbbd6f32dbfd8b39b18cf69e04b"), file: "K2-Horizon-4B-Q4_K_M.gguf", size_bytes: 3_156_598_144,
            sha256: "07773aed93890d4f5d08b421430000d5c8d73cefc74fbdc32e67d820f23207b2", mmproj: None, license: "Apache 2.0", params: "3.7B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "LFM2.5 2.6B", about: "Solo testo. Leggi la licenza prima di scaricare il file.", repo: "LiquidAI/LFM2.5-2.6B-GGUF",
            origin: Origin::HuggingFace("e7caca5d835a3901a8e0d63e94009429bafafdfc"), file: "LFM2.5-2.6B-Q8_0.gguf", size_bytes: 2_874_779_648,
            sha256: "1e22128dfa128bdfb684da167e74e072d0a056baa7d06d9f280291e2839b0fc9", mmproj: None, license: "LFM 1.0", params: "2.6B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "LFM3 1.7B", about: "Solo testo. Leggi la licenza prima di scaricare il file.", repo: "LiquidAI/LFM3-1.7B-GGUF",
            origin: Origin::HuggingFace("cd0c74c575b5c416f3011b5b4c298077f26ca8c2"), file: "LFM3-1.7B-Q4_K_M.gguf", size_bytes: 1_099_627_808,
            sha256: "3793e1e6e2266919d6e015287221b41100175a98eddaba92e111aed3b05c93c4", mmproj: None, license: "LFM 1.0", params: "1.7B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "LFM3 1.7B", about: "Solo testo. Leggi la licenza prima di scaricare il file.", repo: "LiquidAI/LFM3-1.7B-GGUF",
            origin: Origin::HuggingFace("cd0c74c575b5c416f3011b5b4c298077f26ca8c2"), file: "LFM3-1.7B-Q8_0.gguf", size_bytes: 1_846_238_496,
            sha256: "8f6b24182258205e9e01e21f1f24a1f208c1e8115578825d202ce39976af20b6", mmproj: None, license: "LFM 1.0", params: "1.7B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "LFM3 VL 2B", about: "In questa prova il modello è stato usato solo per il testo, senza proiettore per immagini.", repo: "LiquidAI/LFM3-VL-2B-GGUF",
            origin: Origin::HuggingFace("1add221a5ea6c047fcf1eaaf2d247939d7cf8849"), file: "LFM3-VL-2B-Q4_K_M.gguf", size_bytes: 1_099_627_808,
            sha256: "56dac2e192ff0d9ab8507f4f1aeb4aed0463449bbbefaac79497f041c95f21eb", mmproj: None, license: "LFM 1.0", params: "2B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "LFM3 VL 2B", about: "In questa prova il modello è stato usato solo per il testo, senza proiettore per immagini.", repo: "LiquidAI/LFM3-VL-2B-GGUF",
            origin: Origin::HuggingFace("1add221a5ea6c047fcf1eaaf2d247939d7cf8849"), file: "LFM3-VL-2B-Q8_0.gguf", size_bytes: 1_846_238_496,
            sha256: "e138e54189a751d90ea8c0b236360490613ecd465d28d68fa6094d3db7fa6727", mmproj: None, license: "LFM 1.0", params: "2B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "Ministral 3 3B", about: "Solo testo. Alcuni tentativi in Arc non erano compatibili con il modello.", repo: "mistralai/Ministral-3-3B-Instruct-2512-GGUF",
            origin: Origin::HuggingFace("eb599d408350ea2bb60452cb86be7c7b2fc28227"), file: "Ministral-3-3B-Instruct-2512-Q4_K_M.gguf", size_bytes: 2_147_023_008,
            sha256: "9ed150d4367e68df0ac8e1540f6ddc65b42d0ee26378329d1ecbca60f93fc5f8", mmproj: None, license: "Apache 2.0", params: "3B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "Ministral 3 3B", about: "Solo testo. Alcuni tentativi in Arc non erano compatibili con il modello.", repo: "ggml-org/Ministral-3-3B-Instruct-2512-GGUF",
            origin: Origin::HuggingFace("742ab8db17d5c8ee5dc8f5afb5acfc2da1c33b26"), file: "Ministral-3-3B-Instruct-2512-Q8_0.gguf", size_bytes: 3_651_679_744,
            sha256: "70c6e5b77435062a46bfa3f0b9fa21744a10161ed23eabe9fdc47b3fb6711ad3", mmproj: None, license: "Apache 2.0", params: "3B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "Nanbeige 4.3 3B", about: "Solo testo. Leggi la licenza prima di scaricare il file.", repo: "Nanbeige/Nanbeige4.3-3B-GGUF",
            origin: Origin::HuggingFace("fe50591c889c2beeb957f0bc39a9bec23783846f"), file: "Nanbeige4.3-3B-Q4_K_M.gguf", size_bytes: 2_793_675_360,
            sha256: "13e6af49c47760a4f05cb438ca6d0828ff351f937e9f3fd78ae87a54b23c67d8", mmproj: None, license: "Apache 2.0", params: "3B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    Offer { role: L, name: "Nemotron 3.5 Bolt E4B", about: "Solo testo. Leggi la licenza prima di scaricare il file.", repo: "ggml-org/NVIDIA-Nemotron-3.5-Bolt-E4B-GGUF",
            origin: Origin::HuggingFace("7d73a6d3071674a4600b03ba49cfb975e13bd820"), file: "NVIDIA-Nemotron-3.5-Bolt-E4B-Q8_0.gguf", size_bytes: 8_003_720_576,
            sha256: "0c0a29a1660ce33bb26e41c7967448682776121c6ab149bfc64398a6cb7a972e", mmproj: None, license: "OpenMDW 1.1 (NVIDIA) · Apache 2.0 (ggml-org)", params: "8 miliardi, 4 effettivi", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
    // Nano Q8 is available for inspection but has no corresponding Arc chat trial.
    Offer { role: L, name: "Nemotron 3 Nano 4B", about: "Solo testo. Leggi la licenza prima di scaricare il file.", repo: "unsloth/NVIDIA-Nemotron-3-Nano-4B-GGUF",
            origin: Origin::HuggingFace("8e81be55c5aa3d63bb82b6ceec62d50805d9e1bb"), file: "NVIDIA-Nemotron-3-Nano-4B-Q8_0.gguf", size_bytes: 4_233_679_008,
            sha256: "81d4c5931c42f34789267445139dbdb196073760b99e11fbc7067fa2d2d7d629", mmproj: None, license: "NVIDIA Nemotron Open Model License", params: "4B", context: 32_768,
            recommended: false, arc: None, measured_gb: None, ubatch: None, test_option: false },
];

/// Repeated short text and function-call checks, with each GGUF identified by
/// digest. A new quantization or revision needs its own measurements.
/// See docs/plans/light-comparison-2026-12-21.md for scope and limitations.
fn light_sample(sha: &str) -> Option<Value> {
    // This file only ran the 20-task suite. Never synthesize a legacy score for it.
    if sha == "02a8b7e17487d326e46d68ce0ba24211e1b80a14c4cd0597fa73c1cd697f52ed" {
        return Some(json!({"passed": 15, "total": 20, "median_ms": 3205, "suite": "2026-12-25"}));
    }
    // Chat measurements are separate from the older 12- and 20-case checks.
    // Match exact files, never a family or quantization alone.
    let chat = match sha {
        "e0406663965846ae22a403456eb826ccce5f450840491f71952f18a7cb78e7d5" => Some((9, 602.0)), // Granite 4.2 3B Q4_K_M
        "fbe986738041418e26de9e123ba740cb654931f85bf572a71bd01f9e6b85e53d" => Some((9, 490.5)), // Granite 4.2 3B Q8_0
        "07773aed93890d4f5d08b421430000d5c8d73cefc74fbdc32e67d820f23207b2" => Some((10, 1157.0)), // K2 Horizon 3.7B Q4_K_M
        "1e22128dfa128bdfb684da167e74e072d0a056baa7d06d9f280291e2839b0fc9" => Some((20, 3936.0)), // LFM2.5 2.6B Q8_0
        "3793e1e6e2266919d6e015287221b41100175a98eddaba92e111aed3b05c93c4" => Some((2, 1225.0)), // LFM3 1.7B Q4_K_M
        "8f6b24182258205e9e01e21f1f24a1f208c1e8115578825d202ce39976af20b6" => Some((4, 1381.5)), // LFM3 1.7B Q8_0
        "56dac2e192ff0d9ab8507f4f1aeb4aed0463449bbbefaac79497f041c95f21eb" => Some((9, 609.5)), // LFM3 VL 2B Q4_K_M
        "e138e54189a751d90ea8c0b236360490613ecd465d28d68fa6094d3db7fa6727" => Some((10, 640.5)), // LFM3 VL 2B Q8_0
        "9ed150d4367e68df0ac8e1540f6ddc65b42d0ee26378329d1ecbca60f93fc5f8" => Some((7, 647.0)), // Ministral 3 3B Q4_K_M
        "70c6e5b77435062a46bfa3f0b9fa21744a10161ed23eabe9fdc47b3fb6711ad3" => Some((13, 637.0)), // Ministral 3 3B Q8_0
        "13e6af49c47760a4f05cb438ca6d0828ff351f937e9f3fd78ae87a54b23c67d8" => Some((1, 3347.5)), // Nanbeige 4.3 3B Q4_K_M
        "0c0a29a1660ce33bb26e41c7967448682776121c6ab149bfc64398a6cb7a972e" => Some((25, 1121.5)), // Nemotron 3.5 Bolt E4B Q8_0
        _ => None,
    };
    if let Some((passed, median_ms)) = chat {
        return Some(json!({"passed": passed, "total": 30, "median_ms": median_ms, "suite": "2026-12-25"}));
    }
    let (passed, median_ms) = match sha {
        "1b19cef95f45262988c3a82319cc0018022ef4a930ee11182425023587cd2ca5" => (9, 186), // Qwen3.5 4B
        "be5d9a656a51922f24f1f09a759cebb694e1f5d9728bf0ef9f8c972c5a0b5ef2" => (8, 405), // Nemotron 3 Nano 4B
        "85a896a047553e842f25297ee5b031d64ff30147d9c4af17b1e4b394cd1fab87" => (7, 166), // Gemma 4 E4B Q4_K_M
        "16a9369d0805f80b7377d25d87f937a90c05dc04ad79173a52001e42c9aab311" => (7, 254), // Granite 4.2 8B
        "813360d24b7a366bd376f6ad479d4064d33c00568a9ca69eee514832f31f6514" => (7, 261), // Nemotron 3.5 Bolt E4B
        "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8" => (7, 340), // Qwen3.5 9B
        "49008e7cc7edadf154c8748904a89ee86eb6905d220aac568f6b7b92ca6aa0c6" => (6, 361), // Gemma 4 E4B + MTP
        "33e7a72cf5e6e2cfc2f2847075acc013d68bba023e35310cef86b5cf8fdca761" => (5, 344), // Ministral 3 8B
        "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785" => (4, 486), // Qwen3 8B
        "8203991019c36dd618145aa76246097252e45283a4f75c0991a0ce902a0ad7d3" => (4, 504), // K2 Horizon 3.7B
        "ce7e36fe9782fbe45d960d3dcca0fce46026b7cffdc7c209ddb8b10b75aad097" => (3, 2392), // Nanbeige 4.3 3B
        _ => return None,
    };
    Some(json!({"passed": passed, "total": 12, "median_ms": median_ms}))
}

/// Include publisher-hosted files when looking up a label, without offering them by default.
pub(crate) fn file_title(filename: &std::ffi::OsStr) -> Option<&'static str> {
    OFFERS.iter().chain(PUBLISHER_MODELS)
        .find(|offer| filename == std::ffi::OsStr::new(offer.file))
        .map(|offer| offer.name)
}

/// Bytes of Arc's own files for a level (catalog.rs, 2026-11-29): Gemma 4 E4B Q8_0 and its MTP head,
/// Inkling 2 Mini Q8_0 (Medium since 2026-12-05), Qwen4 35B-A3B Q8_0's three parts and its MTP head (Heavy since then).
pub fn arc_file_bytes(role: Role) -> Option<u64> {
    match role {
        Role::Light => Some(8_031_237_344 + 98_653_280),
        Role::Medium => Some(27_820_099_264),
        Role::Heavy => Some(10_948_032 + 42_619_392_576 + 6_373_625_248 + 2_006_806_176),
        _ => None,
    }
}

/// GB beside its file a Light model takes at 256K: Arc's earlier Light, Qwen3.5 9B Q4_K_M, measured 11.09
/// GB with a 5.63 GB file (llama-server b11960, 2026-10-31). Arc's own Light runs at 32K since 2026-11-25,
/// so its measure would make every 256K Light offer look about 4 GB smaller than it is.
pub const LIGHT_OVERHEAD_256K_GB: f64 = 11.09 - 5.629;

/// GB beside its file a Heavy model takes at 256K, for an offer without its own measure: Qwen3.6 35B-A3B
/// Q8_0 + MTP, 42.11 GB measured with a 37.80 GB file and a 0.90 GB projector (ubatch 128, 2026-11-25).
/// Arc's own Heavy since 2026-11-29, Inkling 2 Mini, carries 11 GB of compute buffers of its own
/// architecture beside its 27.8 GB file; with its measure every other Heavy offer would look about 7.6 GB larger.
pub const HEAVY_OVERHEAD_256K_GB: f64 = 42.11 - (37.802_973_248 + 0.902_821_728);

/// GB beside its file a Medium model takes at 256K, for an offer without its own measure: Gemma 4 26B-A4B
/// Q8_0 and its head, 32.67 GB measured with 27.32 GB of files (ubatch 128, 2026-11-25). Arc's Medium since
/// 2026-11-29, Qwen3.8 27B, is dense with a full cache (38.0 GB, 9.0 beside its file).
pub const MEDIUM_OVERHEAD_256K_GB: f64 = 32.67 - (26.859_860_992 + 0.461_766_784);

/// GB beside the file a level's model takes at the full context: the engine's measure of Arc's own
/// model for that level ([`memory_gb`]) less its file on this Mac (`own_bytes`, from the store), or
/// the catalog's file when it is not on disk; for Light [`LIGHT_OVERHEAD_256K_GB`], for Heavy
/// [`HEAVY_OVERHEAD_256K_GB`].
pub fn overhead_gb(role: Role, own_bytes: Option<u64>) -> f64 {
    if role == Role::Light {
        return LIGHT_OVERHEAD_256K_GB;
    }
    if role == Role::Heavy {
        return HEAVY_OVERHEAD_256K_GB;
    }
    if role == Role::Medium {
        return MEDIUM_OVERHEAD_256K_GB;
    }
    let file = own_bytes.or_else(|| arc_file_bytes(role)).unwrap_or_else(|| OFFERS.iter().filter(|o| o.role == role).map(|o| o.size_bytes).min().unwrap_or(0));
    (memory_gb(role, 1) - file as f64 / 1e9).max(0.0)
}

impl Offer {
    /// Whether this offer is the model `e` runs for its level: the level the offer names ([`Offer::arc`])
    /// and the same model (the entry's title). A level that took another model under the same name
    /// (Heavy: Qwen4 35B-A3B in Inkling 2 Mini's place, 2026-12-05) leaves the offer a choice to download.
    pub fn is_model_of(&self, e: &crate::catalog::Entry) -> bool {
        self.arc == Some(e.name.as_str()) && self.role == e.role && e.title() == self.name
    }

    pub fn total_bytes(&self) -> u64 {
        self.size_bytes + self.mmproj.map_or(0, |m| m.1)
    }

    /// GB it takes loaded at its context, at most Earendel's 256K.
    pub fn need_gb(&self, own_bytes: Option<u64>) -> f64 {
        let share = (self.context.min(262_144) as f64 / 262_144.0).min(1.0);
        let model = self.measured_gb.unwrap_or_else(|| self.total_bytes() as f64 / 1e9 + overhead_gb(self.role, own_bytes) * share);
        model + self.projector_gb()
    }

    /// The memory of the picture projector loaded with the model (0 without one): llama.cpp's own estimate
    /// ([`PROJECTOR_GB`]), which llama-server's dry measure (`measured_gb`) leaves out.
    pub fn projector_gb(&self) -> f64 {
        self.mmproj.map_or(0.0, |(file, _, sha)| PROJECTOR_GB.iter().find(|(s, _)| *s == sha).map_or_else(|| panic!("{file}: no measured projector memory"), |(_, gb)| *gb))
    }

    /// The room this level has: the models' budget, less Light kept loaded beside Medium or Heavy.
    pub fn room_gb(role: Role, budget_gb: f64) -> f64 {
        Self::room_gb_for(role, budget_gb, false)
    }

    /// [`Offer::room_gb`]; with one model in memory the level has the whole budget.
    pub fn room_gb_for(role: Role, budget_gb: f64, one_model: bool) -> f64 {
        if role == Role::Light || one_model { budget_gb } else { budget_gb - memory_gb(Role::Light, 1) }
    }

    /// The row the page shows, with its badges.
    pub fn row(&self, budget_gb: Option<f64>, own_bytes: Option<u64>) -> Value {
        self.row_for(budget_gb, own_bytes, false)
    }

    /// [`Offer::row`] for the memory mode in use.
    pub fn row_for(&self, budget_gb: Option<f64>, own_bytes: Option<u64>, one_model: bool) -> Value {
        let need = self.need_gb(own_bytes);
        let fits = budget_gb.map(|b| need <= Self::room_gb_for(self.role, b, one_model));
        let mut badges: Vec<String> = Vec::new();
        match fits {
            Some(true) => badges.push("Ci sta sul tuo Mac".into()),
            Some(false) => badges.push("Troppo grande per questo Mac".into()),
            None => {}
        }
        badges.push(if self.context >= 262_144 { "Contesto 256K pieno".into() } else { format!("Contesto fino a {}K", self.context / 1024) });
        if self.mmproj.is_some() {
            badges.push("Vede le immagini".into());
        }
        if self.recommended {
            badges.push("Consigliato".into());
        }
        if self.test_option {
            badges.push("Prova Q4".into());
        }
        let mut row = json!({
            "light_sample": light_sample(self.sha256),
            "role": self.role.as_str(), "name": self.name, "about": self.about, "repo": self.repo, "revision": self.origin.revision(),
            "file": self.file, "size_bytes": self.total_bytes(), "sha256": self.sha256, "license": self.license, "params": self.params,
            "quant": crate::facade::quantization(self.file), "context": self.context, "ubatch": self.ubatch, "vision": self.mmproj.is_some(), "recommended": self.recommended, "test_option": self.test_option, "need_gb": (need * 10.0).round() / 10.0,
            "fits": fits, "badges": badges,
            "source": match self.origin {
                Origin::HuggingFace(commit) => format!("https://huggingface.co/{}/blob/{}/{}", self.repo, commit, self.file),
                Origin::Ollama { tag, .. } => format!("https://ollama.com/{}:{}", self.repo, tag),
            },
        });
        if matches!(self.origin, Origin::Ollama { embedded_mtp: true, .. }) {
            row["mtp"] = json!(true);
        }
        row
    }
}

/// `GET /earendel/models/catalog`: every offer with its badges for this Mac's budget; `own` is
/// the size of Arc's own file for each level, when on disk.
pub fn catalog(budget_gb: Option<f64>, own: &dyn Fn(Role) -> Option<u64>) -> Value {
    catalog_for(budget_gb, own, false)
}

/// [`catalog`] for the memory mode in use.
pub fn catalog_for(budget_gb: Option<f64>, own: &dyn Fn(Role) -> Option<u64>, one_model: bool) -> Value {
    let rows = |source: &[Offer]| source.iter().map(|o| o.row_for(budget_gb, own(o.role), one_model)).collect::<Vec<_>>();
    json!({"verified_on": VERIFIED_ON, "budget_gb": budget_gb, "offers": rows(OFFERS), "publisher_models": rows(PUBLISHER_MODELS)})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_is_verified_licenced_and_complete() {
        for o in OFFERS {
            assert!(o.sha256.len() == 64 && o.sha256.chars().all(|c| c.is_ascii_hexdigit()), "{}", o.name);
            let revision = o.origin.revision();
            let digits = match o.origin { Origin::HuggingFace(_) => 40, Origin::Ollama { .. } => 64 };
            assert!(revision.len() == digits && revision.bytes().all(|b| b.is_ascii_hexdigit()), "{}", o.name);
            assert!(o.file.ends_with(".gguf") && o.size_bytes > 1_000_000_000, "{}", o.name);
            assert!(["apache-2.0", "mit"].contains(&o.license), "{}: only licences compatible with AGPL-3.0", o.name);
            if let Some((file, size, sha)) = o.mmproj {
                assert!(file.ends_with(".gguf") && size > 0 && sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()), "{}", o.name);
            }
        }
        // The recommended offer of a level is the model the level runs (on 64 GB). Heavy's Qwen4 35B-A3B is in
        // several files, which an offer cannot download yet (ROADMAP follow-up, 2026-12-05): Heavy has none.
        let levels = crate::catalog::Catalog::pinned().for_budget(crate::catalog::models_budget_gb(64 << 30));
        for role in [Role::Light, Role::Medium, Role::Heavy] {
            let level = levels.entries.iter().find(|e| e.role == role).unwrap();
            let recommended: Vec<&str> = OFFERS.iter().filter(|o| o.role == role && o.recommended).map(|o| o.name).collect();
            let own: Vec<&str> = OFFERS.iter().filter(|o| o.is_model_of(level)).map(|o| o.name).collect();
            assert_eq!(recommended, own, "{role:?}: the recommended offer is the level's own model");
            assert_eq!(own.len(), if role == Role::Heavy { 0 } else { 1 }, "{role:?}");
            assert!(OFFERS.iter().filter(|o| o.role == role).count() >= 3, "{role:?}: at least three to choose from");
        }
    }

    #[test]
    fn every_offered_file_has_specs_and_only_tested_light_files_have_results() {
        let catalog = catalog_for(None, &|_| None, true);
        for list in ["offers", "publisher_models"] {
            for row in catalog[list].as_array().unwrap() {
                let name = &row["name"];
                let untested = row["sha256"] == "81d4c5931c42f34789267445139dbdb196073760b99e11fbc7067fa2d2d7d629";
                assert_eq!(row["light_sample"].is_object(), row["role"] == "light" && !untested, "{name} needs a matching comparison");
                assert!(row["need_gb"].as_f64().is_some_and(|gb| gb.is_finite() && gb > 0.0), "{name}");
                assert!(row["size_bytes"].as_u64().is_some_and(|n| n > 0), "{name}");
                assert!(row["context"].as_u64().is_some_and(|n| n > 0), "{name}");
                assert!(row["quant"].as_str().is_some_and(|q| !q.trim().is_empty()), "{name}");
            }
        }
    }

    #[test]
    fn new_estimates_include_host_memory_on_unified_memory_macs() {
        // At 32K the Metal allocation alone misses Bolt's 3.93 GB host buffers.
        let catalog = catalog_for(Some(7.0), &arc_file_bytes, true);
        let rows = catalog["publisher_models"].as_array().unwrap();
        let bolt = rows.iter().find(|row| row["name"] == "Nemotron 3.5 Bolt E4B" && row["quant"] == "Q4_K_M").unwrap();
        assert_eq!(bolt["need_gb"], 8.1);
        assert_eq!(bolt["fits"], false);
        let nano = rows.iter().find(|row| row["name"] == "Nemotron 3 Nano 4B" && row["quant"] == "Q4_K_M").unwrap();
        assert_eq!(nano["need_gb"], 3.6);
        assert_eq!(nano["fits"], true);
    }

    #[test]
    fn publisher_licensed_models_require_the_separate_hugging_face_flow() {
        let catalog = catalog_for(Some(16.0), &arc_file_bytes, true);
        let rows = catalog["publisher_models"].as_array().unwrap();
        assert_eq!(rows.len(), 16);
        assert_eq!(rows.iter().filter(|row| row["repo"].as_str().unwrap().starts_with("nvidia/")).count(), 2);
        let liquid = rows.iter().filter(|row| row["repo"] == "LiquidAI/LFM2.5-2.6B-GGUF" && row["quant"] == "Q4_K_M").collect::<Vec<_>>();
        assert_eq!(liquid.len(), 1);
        let lfm = liquid[0];
        assert_eq!(lfm["name"], "LFM2.5 2.6B");
        assert_eq!(lfm["file"], "LFM2.5-2.6B-Q4_K_M.gguf");
        assert_eq!(lfm["need_gb"], 2.3);
        assert_eq!(lfm["context"], 32_768);
        assert_eq!(lfm["license"], "LFM 1.0");
        assert_eq!(lfm["light_sample"], json!({"passed":15, "total":20, "median_ms":3205, "suite":"2026-12-25"}));
        for row in rows {
            assert_eq!(row["role"], "light");
            assert_eq!(row["recommended"], false);
            if row["repo"].as_str().unwrap().starts_with("nvidia/") {
                assert_eq!(row["quant"], "Q4_K_M");
                assert_eq!(row["light_sample"]["total"], 12);
            }
            assert_eq!(row["sha256"].as_str().unwrap().len(), 64);
            assert_eq!(row["revision"].as_str().unwrap().len(), 40);
            assert!(row["license"].as_str().is_some_and(|s| !s.is_empty()));
            assert!(!OFFERS.iter().any(|o| row["file"] == o.file));
        }
    }

    #[test]
    fn every_light_chat_trial_resolves_to_one_exact_library_file() {
        // The released UI embeds its evidence as a JSON array with a trailing comma.
        // Read it directly so an added, removed or re-quantized file cannot drift unnoticed.
        let source = include_str!("../../../../chat-ui/src/settings/lightChat30.ts");
        let (_, declaration) = source.split_once("export const lightChat30:").unwrap();
        let (_, array) = declaration.split_once('=').unwrap();
        let body = array.trim().strip_prefix('[').unwrap().strip_suffix("];").unwrap();
        let trials: Vec<Value> = serde_json::from_str(&format!("[{}]", body.trim_end().trim_end_matches(','))).unwrap();
        assert_eq!(trials.len(), 21);

        let response = catalog_for(Some(crate::catalog::models_budget_gb(64 << 30)), &arc_file_bytes, true);
        let catalog: Value = serde_json::from_slice(&serde_json::to_vec(&response).unwrap()).unwrap();
        let rows: Vec<_> = ["offers", "publisher_models"].iter()
            .flat_map(|list| catalog[*list].as_array().unwrap()).collect();
        let mut digests = std::collections::HashSet::new();
        let mut files = std::collections::HashSet::new();
        for trial in &trials {
            let sha = trial["sha256"].as_str().unwrap();
            assert!(digests.insert(sha), "duplicate trial for {sha}");
            let matches: Vec<_> = rows.iter().filter(|row| row["sha256"] == sha).collect();
            assert_eq!(matches.len(), 1, "expected one library entry for {sha}");
            let row = matches[0];
            assert_eq!(row["role"], "light");
            assert_eq!(row["quant"], trial["quant"]);
            let name = row["name"].as_str().unwrap();
            let suffix = format!(" {}", row["quant"].as_str().unwrap());
            assert_eq!(name.strip_suffix(&suffix).unwrap_or(name), trial["name"]);
            let file = row["file"].as_str().unwrap();
            assert!(files.insert(file.to_ascii_lowercase()), "duplicate library ID {file}");
            assert!(row["source"].as_str().unwrap().ends_with(file), "no file URL for {file}");
            // Older library records also carry their own 12- or 20-case results.
            if row["light_sample"]["total"] == 30 {
                assert_eq!(row["light_sample"]["passed"], trial["matches"], "{file}");
                assert_eq!(row["light_sample"]["median_ms"], trial["allMedianMs"], "{file}");
            }
        }
    }

    #[test]
    fn light_chat_files_are_distinct_text_only_references_with_estimated_memory() {
        let catalog = catalog_for(Some(16.0), &arc_file_bytes, true);
        let rows = catalog["publisher_models"].as_array().unwrap();
        let checks = rows.iter().filter(|r| r["light_sample"]["total"] == 30).collect::<Vec<_>>();
        assert_eq!(checks.len(), 12);
        for row in checks {
            let offer = PUBLISHER_MODELS.iter().find(|o| row["sha256"] == o.sha256).unwrap();
            assert_eq!(offer.measured_gb, None);
            assert_eq!(offer.arc, None);
            assert_eq!(offer.mmproj, None);
            assert_eq!(row["context"], 32_768);
            assert_eq!(row["light_sample"]["suite"], "2026-12-25");
            let matches = OFFERS.iter().chain(PUBLISHER_MODELS).filter(|o| {
                o.sha256 == offer.sha256 || o.file == offer.file
            }).count();
            assert_eq!(matches, 1, "{}", offer.file);
        }
        let liquid = rows.iter().find(|r| r["file"] == "LFM2.5-2.6B-Q8_0.gguf").unwrap();
        assert_eq!(liquid["sha256"], "1e22128dfa128bdfb684da167e74e072d0a056baa7d06d9f280291e2839b0fc9");
        assert_eq!(liquid["light_sample"]["total"], 30);
    }

    #[test]
    fn nemotron_q8_downloads_require_review_and_do_not_borrow_q4_measurements() {
        let catalog = catalog_for(Some(16.0), &arc_file_bytes, true);
        let rows = catalog["publisher_models"].as_array().unwrap();
        for (name, repo, revision, file, bytes, sha, license, tested) in [
            ("Nemotron 3.5 Bolt E4B", "ggml-org/NVIDIA-Nemotron-3.5-Bolt-E4B-GGUF", "7d73a6d3071674a4600b03ba49cfb975e13bd820",
             "NVIDIA-Nemotron-3.5-Bolt-E4B-Q8_0.gguf", 8_003_720_576_u64, "0c0a29a1660ce33bb26e41c7967448682776121c6ab149bfc64398a6cb7a972e",
             "OpenMDW 1.1 (NVIDIA) · Apache 2.0 (ggml-org)", true),
            ("Nemotron 3 Nano 4B", "unsloth/NVIDIA-Nemotron-3-Nano-4B-GGUF", "8e81be55c5aa3d63bb82b6ceec62d50805d9e1bb",
             "NVIDIA-Nemotron-3-Nano-4B-Q8_0.gguf", 4_233_679_008, "81d4c5931c42f34789267445139dbdb196073760b99e11fbc7067fa2d2d7d629",
             "NVIDIA Nemotron Open Model License", false),
        ] {
            let row = rows.iter().find(|r| r["file"] == file).expect("manual review for this Q8 file");
            let original = rows.iter().find(|r| r["name"] == name && r["quant"] == "Q4_K_M").unwrap();
            assert_ne!(row["sha256"], original["sha256"]);
            assert_eq!(row["name"], name);
            assert_eq!(row["repo"], repo);
            assert_eq!(row["revision"], revision);
            assert_eq!(row["sha256"], sha);
            assert_eq!(row["size_bytes"], bytes);
            assert_eq!(row["license"], license);
            assert_eq!(row["quant"], "Q8_0");
            assert_eq!(row["context"], 32_768);
            assert_eq!(row["vision"], false);
            assert_eq!(row["light_sample"].is_null(), !tested);
            assert_eq!(row["source"], format!("https://huggingface.co/{repo}/blob/{revision}/{file}"));
            let reference = PUBLISHER_MODELS.iter().find(|o| o.file == file).unwrap();
            assert_eq!(reference.arc, None);
            assert_eq!(reference.measured_gb, None);
            assert_eq!(file_title(std::ffi::OsStr::new(file)), Some(name));
        }
    }

    #[test]
    fn optional_q8_models_are_in_the_right_level_without_replacing_defaults() {
        let catalog = catalog_for(Some(crate::catalog::models_budget_gb(64 << 30)), &arc_file_bytes, true);
        let rows = catalog["offers"].as_array().unwrap();
        for (role, name, bytes) in [
            (L, "Nanbeige 4.3 3B", 4_434_786_912_u64),
            (L, "K2 Horizon 3.7B", 5_386_404_224),
            (H, "Muse Glimmer 1.5 30B", 29_612_982_336),
        ] {
            let matches: Vec<_> = rows.iter().filter(|row| row["name"] == name).collect();
            assert_eq!(matches.len(), 1, "{name}");
            let row = matches[0];
            assert_eq!(row["role"], role.as_str());
            assert_eq!(row["light_sample"].is_object(), role == L);
            assert_eq!(row["size_bytes"], bytes);
            assert_eq!(row["vision"], false);
            assert_eq!(row["quant"], "Q8_0");
            assert_eq!(row["recommended"], false);
            assert_eq!(row["fits"], true, "{name}");
            assert_eq!(crate::facade::quantization(row["file"].as_str().unwrap()), "Q8_0");
            assert!(row["source"].as_str().unwrap().contains(row["revision"].as_str().unwrap()));
        }
    }

    #[test]
    fn optional_large_models_keep_the_defaults_and_fit_the_128_gib_plan() {
        for (name, bytes, quant) in [("Ling-3.2-air", 77_884_782_880, "Q4_K_M"), ("gpt-oss-120b", 63_387_346_208, "MXFP4")] {
            let offer = OFFERS.iter().find(|offer| offer.name == name).unwrap();
            assert_eq!(offer.total_bytes(), bytes);
            assert_eq!(crate::facade::quantization(offer.file), quant);
            assert_eq!(offer.context, 32_768);
            assert!(offer.measured_gb.is_none() && offer.arc.is_none() && !offer.recommended);
            for (gib, fits) in [(64, false), (128, true)] {
                let budget = crate::catalog::models_budget_gb(gib << 30);
                for one_model in [false, true] {
                    assert_eq!(offer.row_for(Some(budget), None, one_model)["fits"], fits, "{name} on {gib} GiB");
                }
            }
        }
    }

    #[test]
    fn badges_follow_this_macs_budget() {
        let heavy = OFFERS.iter().find(|o| o.name == "Qwen3.6 35B-A3B").unwrap();
        // 64 GiB: 53.5 GB for the models since 2026-12-11 (what macOS gives the GPU less the router's margin; 46.4
        // with the 32.5 % reserve before); this Q8_0 Heavy (36.9 GB file, about 40.3 GB at 256K) fits alone and beside
        // Light (6.72, 47.0 in all). On 48 GiB (36.5, a fixture) it does not fit at all.
        let b64 = Some(crate::catalog::models_budget_gb(64 * 1024 * 1024 * 1024));
        assert_eq!(heavy.row(b64, None)["fits"], json!(true), "beside Light");
        let big = heavy.row_for(b64, None, true);
        assert_eq!(big["fits"], json!(true));
        assert_eq!(big["badges"], json!(["Ci sta sul tuo Mac", "Contesto 256K pieno"]));
        assert_eq!(heavy.row(Some(crate::catalog::models_budget_gb(48 * 1024 * 1024 * 1024)), None)["badges"][0], "Troppo grande per questo Mac");
        assert!((heavy.need_gb(None) - 40.31).abs() < 0.01, "{}", heavy.need_gb(None));
        assert_eq!(heavy.row(Some(crate::catalog::models_budget_gb(96 * 1024 * 1024 * 1024)), None)["fits"], json!(true));
        assert!(heavy.row(b64, None)["badges"].as_array().unwrap().iter().all(|b| b != "Vede le immagini"), "this file has no projector");
        // 32 GiB: 23.6 GB for the models (a fixture); Heavy is too big, Light still fits.
        let small = crate::catalog::models_budget_gb(32 * 1024 * 1024 * 1024);
        assert_eq!(heavy.row(Some(small), None)["badges"][0], "Troppo grande per questo Mac");
        let light = OFFERS.iter().find(|o| o.name == "Qwen3 8B").unwrap();
        assert_eq!(light.row(Some(small), None)["fits"], json!(true));
        assert_eq!(light.row(Some(small), None)["badges"][1], "Contesto fino a 40K");
        assert_eq!(light.row(None, None)["fits"], Value::Null, "no budget known: no fit badge");
        // A 256K Light offer counts the margin Light takes at 256K, not Arc's own Light at 32K:
        // Ministral 3 8B needs about 11.5 GB and its projector 0.93, too big for a 16 GiB Mac (10.7 GB budget, a fixture).
        let ministral = OFFERS.iter().find(|o| o.name == "Ministral 3 8B").unwrap();
        assert!((ministral.need_gb(None) - (11.52 + 0.93)).abs() < 0.1, "{}", ministral.need_gb(None));
        assert_eq!(ministral.row(Some(crate::catalog::models_budget_gb(16 * 1024 * 1024 * 1024)), None)["fits"], json!(false));
        assert!((OFFERS.iter().find(|o| o.name == "Gemma 4 E4B").unwrap().need_gb(None) - 6.72).abs() < 1e-9, "Arc's own Light, measured, with its projector");
        assert!(catalog(Some(small), &|_| None)["offers"].as_array().unwrap().len() == OFFERS.len());
        // Medium's margin for an unmeasured offer: Gemma 4 26B-A4B's 32,67 GB measured less its 27,3 GB of
        // files, on disk or not.
        assert!((overhead_gb(Role::Medium, None) - 5.35).abs() < 0.01, "{}", overhead_gb(Role::Medium, None));
        assert_eq!(overhead_gb(Role::Medium, None), overhead_gb(Role::Medium, arc_file_bytes(Role::Medium)));
        // Inkling 2 Mini: llama-server's own measure, not the estimate; its context is what fits here.
        let inkling = OFFERS.iter().find(|o| o.name == "Inkling 2 Mini").unwrap();
        assert!((inkling.need_gb(None) - (38.82 + 1.51)).abs() < 1e-9, "{}", inkling.need_gb(None));
        let row = inkling.row_for(Some(crate::catalog::models_budget_gb(64 * 1024 * 1024 * 1024)), None, true);
        assert_eq!(row["badges"], json!(["Ci sta sul tuo Mac", "Contesto 256K pieno", "Vede le immagini", "Consigliato"]),
                   "Q8 at 256K: 38.82 GB and its projector 1.51, alone on 64 GiB (one model, 53.5 GB)");
        assert_eq!(row["ubatch"], json!(128));
        assert_eq!(inkling.row(Some(small), None)["fits"], json!(false), "32 GiB: too big");
    }
    /// Every offered projector has its measured memory, and an offer that is a catalog model downloads the catalog's
    /// projector (same repository, revision and file), so a copy chosen with «Usa per» reads pictures as the level does.
    #[test]
    fn offered_projectors_are_measured_and_match_the_catalogs() {
        for o in OFFERS.iter().filter(|o| o.mmproj.is_some()) {
            assert!(o.projector_gb() > 0.3, "{}", o.name);
        }
        let c = crate::catalog::Catalog::pinned();
        for e in c.entries.iter().chain(c.alternatives.iter()).filter(|e| e.hf.is_some() && e.role.chat()) {
            let h = e.hf.as_ref().unwrap();
            for o in OFFERS.iter().filter(|o| o.repo == h.repo && o.file == h.file && o.origin.revision() == h.revision) {
                let p = e.mmproj.as_ref().unwrap();
                let (file, size, sha) = o.mmproj.unwrap_or_else(|| panic!("{}: no projector", o.name));
                assert_eq!((file, size, sha), (p.file.as_str(), p.size, p.sha256.as_str()), "{}", o.name);
            }
        }
    }

    /// 2026-12-05: a level may run another model under the same name (Qwen4 35B-A3B in Heavy, Inkling 2 Mini
    /// moved to Medium, Gemma 4 12B in Medium on 24 to 36 GB), so an offer's `arc` (the level's name) does not say by
    /// itself that the level runs that model: the title must match too.
    #[test]
    fn an_offer_is_a_levels_own_model_only_when_the_level_runs_it() {
        let c = crate::catalog::Catalog::pinned().for_budget(crate::catalog::models_budget_gb(64 << 30));
        let level = |r: Role| c.entries.iter().find(|e| e.role == r).unwrap();
        let offer = |n: &str| OFFERS.iter().find(|o| o.name == n).unwrap();
        assert_eq!(level(Role::Heavy).title(), "Qwen4 35B-A3B");
        assert!(!offer("Inkling 2 Mini").is_model_of(level(Role::Heavy)));
        assert!(offer("Inkling 2 Mini").is_model_of(level(Role::Medium)));
        assert!(offer("Gemma 4 E4B").is_model_of(level(Role::Light)));
        assert!(!offer("Qwen3.8 27B").is_model_of(level(Role::Medium)), "Medium's model until 2026-12-05, now a choice");
        // 32 GB (a fixture): Medium runs Gemma 4 12B (on 48 GB, since 2026-12-11, Inkling 2 Mini at 128K).
        let at32 = crate::catalog::Catalog::pinned().for_budget(crate::catalog::models_budget_gb(32 << 30));
        let medium32 = at32.entries.iter().find(|e| e.role == Role::Medium).unwrap();
        assert_eq!(medium32.title(), "Gemma 4 12B");
        assert!(!offer("Inkling 2 Mini").is_model_of(medium32), "where Medium runs another model");
        assert!(!offer("Gemma 4 E4B").is_model_of(level(Role::Heavy)), "another level");
    }

    /// 2026-12-03 (founder: defaults stay Q8_0, Q4 builds only as opt-in test options): each Q4 test option is
    /// a quantisation of a catalog model, never recommended, never a level's file, and no Mac size makes the
    /// plan choose it or Settings › Models call it a default. Since 2026-12-05 Medium has two (Inkling 2 Mini,
    /// its model, and Qwen3.8 27B, its model until then) and Heavy none (Qwen4 35B-A3B has no offer yet).
    #[test]
    fn q4_test_options_are_offered_but_never_chosen() {
        let options: Vec<&Offer> = OFFERS.iter().filter(|o| o.test_option).collect();
        let levels = crate::catalog::Catalog::pinned().for_budget(crate::catalog::models_budget_gb(64 << 30));
        for role in [Role::Light, Role::Medium] {
            let level = levels.entries.iter().find(|e| e.role == role).unwrap();
            let own = OFFERS.iter().find(|o| o.is_model_of(level)).unwrap();
            assert!(options.iter().any(|o| o.role == role && o.name.starts_with(own.name)), "{role:?}: a Q4 test option of {}", own.name);
        }
        for o in &options {
            let own = OFFERS.iter().find(|c| !c.test_option && c.role == o.role && c.arc.is_some() && o.name.starts_with(c.name)).unwrap_or_else(|| panic!("{}: a quantisation of a catalog model", o.name));
            assert!(["Q4_K_M", "IQ4_NL"].contains(&crate::facade::quantization(o.file).as_str()), "{}", o.file);
            assert_eq!(crate::facade::quantization(own.file), "Q8_0");
            assert!(!o.recommended && o.arc.is_none(), "{}", o.name);
            assert_eq!(o.context, own.context, "{}: the level's own context", o.name);
            let row = o.row_for(Some(crate::catalog::models_budget_gb(64 << 30)), None, true);
            assert_eq!(row["test_option"], json!(true));
            assert!(row["badges"].as_array().unwrap().contains(&json!("Prova Q4")), "{row}");
            assert!(!row["badges"].as_array().unwrap().contains(&json!("Consigliato")), "{row}");
        }
        let pinned = crate::catalog::Catalog::pinned();
        let shas: Vec<&str> = options.iter().map(|o| o.sha256).collect();
        let is_test = |e: &crate::catalog::Entry| e.hf.as_ref().is_some_and(|f| shas.contains(&f.sha256.as_str())) || shas.contains(&e.manifest_digest.as_str());
        assert!(!pinned.entries.iter().chain(pinned.alternatives.iter()).any(is_test), "a test option is never in the plan's catalog");
        for gb in (4..=400).step_by(2) {
            let budget = gb as f64;
            assert!(!pinned.for_budget(budget).entries.iter().any(is_test), "{gb} GB: the plan chose a test option");
            for choice in pinned.choices(Some(budget)) {
                assert!(!shas.iter().any(|sha| choice["file"].as_str().is_some_and(|f| options.iter().any(|o| o.sha256 == *sha && o.file == f))),
                        "{gb} GB: Settings › Models lists a test option as a level choice: {choice}");
            }
        }
    }
}
