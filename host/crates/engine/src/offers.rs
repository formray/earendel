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
    Offer { role: L, name: "Gemma 4 E4B", about: "Il modello di Arc Light: veloce, smista le richieste; usato a 32K con la sua testa MTP.", repo: "ggml-org/gemma-4-E4B-it-GGUF",
            origin: Origin::HuggingFace("8903cb408c7df39cde2ed15fac397e6d7be92951"), file: "gemma-4-E4B-it-Q8_0.gguf", size_bytes: 8_031_237_344,
            sha256: "49008e7cc7edadf154c8748904a89ee86eb6905d220aac568f6b7b92ca6aa0c6", mmproj: Some(("mmproj-gemma-4-E4B-it-Q8_0.gguf", 559_874_848, "9257f21a0f5358204b4a612cff83fad2e56412f4f607f0049331ce60c0cf9d34")),
            license: "apache-2.0", params: "7,5 miliardi", context: 32_768, recommended: true, arc: Some("qwen3.5:9b"), measured_gb: Some(6.0), ubatch: None, test_option: false },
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
            "role": self.role.as_str(), "name": self.name, "about": self.about, "repo": self.repo, "revision": self.origin.revision(),
            "file": self.file, "size_bytes": self.total_bytes(), "sha256": self.sha256, "license": self.license, "params": self.params,
            "context": self.context, "ubatch": self.ubatch, "vision": self.mmproj.is_some(), "recommended": self.recommended, "test_option": self.test_option, "need_gb": (need * 10.0).round() / 10.0,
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
    json!({"verified_on": VERIFIED_ON, "budget_gb": budget_gb, "offers": OFFERS.iter().map(|o| o.row_for(budget_gb, own(o.role), one_model)).collect::<Vec<_>>()})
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
