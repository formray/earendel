//! «Trova altri modelli» and «Aggiungi file modello» (Impostazioni › Fornitori › Arc, final26 point
//! 46). The search asks Hugging Face's public API for GGUF repositories; a repository's files come
//! with the size and SHA-256 Hugging Face records for them at a commit, so a download from here is
//! checked like one from the catalog. These models are not tried by Earendel: the page says so.
//! A file already on the Mac is read as GGUF and measured for each level before it can be used.

use crate::catalog::Role;
use serde_json::{json, Value};

fn get(url: &str) -> Result<Value, String> {
    let request = earendel_setup::http::Request {
        url: url.to_string(),
        method: Some("GET".into()),
        data: None,
        headers: vec![("User-Agent".into(), format!("Earendel/{}", env!("CARGO_PKG_VERSION")))],
        timeout: Some(20.0),
    };
    let mut response = earendel_setup::http::urlopen(&request).map_err(|e| earendel_i18n::trf!("Hugging Face non ha risposto: {}", e.message))?;
    let body = response.read_all().map_err(|e| earendel_i18n::trf!("risposta interrotta: {}", e.message))?;
    serde_json::from_slice(&body).map_err(|_| earendel_i18n::tr("Hugging Face ha risposto qualcosa che non è JSON").into())
}

/// A query reaches Hugging Face as plain words only.
pub fn query_ok(q: &str) -> bool {
    !q.trim().is_empty() && q.len() <= 80 && q.chars().all(|c| c.is_alphanumeric() || " .-_".contains(c))
}

/// A repository name as Hugging Face writes it (`org/name`).
pub fn repo_ok(repo: &str) -> bool {
    let parts: Vec<&str> = repo.split('/').collect();
    parts.len() == 2 && parts.iter().all(|p| !p.is_empty() && p.len() <= 96 && p.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) && !p.starts_with('.'))
}

/// An explicit refresh, independent of the person's search words and Mac. Only return
/// counts and short identifiers, never templates from the Hub.
pub fn popular(base: &str) -> Result<Value, String> {
    let v = get(&format!("{base}/api/models?filter=gguf&sort=downloads&direction=-1&limit=100&expand%5B%5D=gguf&expand%5B%5D=downloads&expand%5B%5D=pipeline_tag"))?;
    Ok(json!({"repos": popular_rows(&v)}))
}

fn popular_rows(v: &Value) -> Vec<Value> {
    v.as_array().into_iter().flatten().take(100).filter_map(|m| {
        let repo = m["id"].as_str()?;
        let parameters = m["gguf"]["total"].as_u64()?;
        let downloads = m["downloads"].as_u64()?;
        let kind = m["pipeline_tag"].as_str()?;
        if !repo_ok(repo) || parameters == 0 || !matches!(kind, "text-generation" | "image-text-to-text")
            || m["gguf"]["chat_template"].as_str()?.trim().is_empty() {
            return None;
        }
        let mut row = json!({"repo": repo, "parameters": parameters, "downloads": downloads, "kind": kind});
        // A mixed repository's metadata can describe the projector or a separate head.
        // Omit that hint without rejecting the repository, and never infer local compatibility.
        if let Some(arch) = m["gguf"]["architecture"].as_str().filter(|s| {
            s.len() <= 64 && s.starts_with(|c: char| c.is_ascii_alphanumeric())
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                && !s.eq_ignore_ascii_case("clip") && !s.to_ascii_lowercase().ends_with("-assistant")
        }) {
            row["architecture"] = json!(arch);
        }
        Some(row)
    }).collect()
}

/// `GET /earendel/models/search?q=`: GGUF repositories for the words, most downloaded first.
pub fn search(base: &str, q: &str) -> Result<Value, String> {
    if !query_ok(q) {
        return Err("scrivi qualche parola, lettere e numeri".into());
    }
    let words: String = q.split_whitespace().collect::<Vec<_>>().join("%20");
    let v = get(&format!("{base}/api/models?search={words}&filter=gguf&sort=downloads&direction=-1&limit=20"))?;
    Ok(json!({"repos": rows_of_search(&v), "tried_by_earendel": false}))
}

pub fn rows_of_search(v: &Value) -> Vec<Value> {
    v.as_array().map(|a| a.iter().filter_map(|m| {
        let repo = m["id"].as_str().or_else(|| m["modelId"].as_str())?;
        if !repo_ok(repo) {
            return None;
        }
        let license = m["tags"].as_array().and_then(|t| t.iter().filter_map(Value::as_str).find_map(|t| t.strip_prefix("license:"))).unwrap_or("").to_string();
        let license_ok = ["apache-2.0", "mit"].contains(&license.as_str());
        Some(json!({"repo": repo, "downloads": m["downloads"], "license": license, "license_ok": license_ok}))
    }).collect()).unwrap_or_default()
}

/// `GET /earendel/models/files?repo=`: the repository's GGUF files at its current commit, each with
/// the size and SHA-256 Hugging Face records (Git LFS), and its projectors apart.
pub fn files(base: &str, repo: &str) -> Result<Value, String> {
    if !repo_ok(repo) {
        return Err(earendel_i18n::tr("nome di repository non valido").into());
    }
    let info = get(&format!("{base}/api/models/{repo}"))?;
    let revision = info["sha"].as_str().filter(|s| s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())).ok_or(earendel_i18n::tr("Hugging Face non ha detto il commit"))?.to_string();
    let tree = get(&format!("{base}/api/models/{repo}/tree/{revision}?recursive=1"))?;
    let mut result = files_of_tree(repo, &revision, &tree);
    // Only show a single declared upstream ID, never the card body or remote HTML.
    let base = &info["cardData"]["base_model"];
    if let Some(id) = base.as_str().or_else(|| base.as_array().filter(|a| a.len() == 1)?.first()?.as_str()).filter(|s| repo_ok(s)) {
        result["base_model"] = json!(id);
    }
    if let Some(license) = info["cardData"]["license"].as_str().filter(|s| s.len() <= 64 &&
        s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))) {
        result["license"] = json!(license);
    }
    Ok(result)
}

// DSpark and DFlash can also follow the model name (e.g. LFM2.5-VL-3B-DSpark-F16).
// For MTP only a leading marker or a dedicated directory indicates a separate draft. Keep complete
// models with an integrated head such as Qwen3.6-35B-A3B-MTP-Q8_0. Local inspection
// checks the actual GGUF structure independently of this filename heuristic.
pub(crate) fn auxiliary(lower_path: &str) -> bool {
    let mut parts = lower_path.rsplit('/');
    let file = parts.next().unwrap_or_default();
    // imatrix can also be a quantization suffix and a merged LoRA can be a
    // complete model. Only filter explicit standalone accessory names.
    matches!(file.split(['-', '_', '.']).next(), Some("mtp" | "draft" | "imatrix"))
        || matches!(file, "adapter_model.gguf" | "adapter.gguf" | "lora.gguf" | "lora-adapter.gguf" | "lora_adapter.gguf")
        || parts.any(|dir| matches!(dir, "mtp" | "draft" | "dspark"))
        || file.split(['-', '_', '.']).any(|s| matches!(s, "dflash" | "dflash2" | "dspark"))
}

pub fn files_of_tree(repo: &str, revision: &str, tree: &Value) -> Value {
    let mut models = Vec::new();
    let mut projectors = Vec::new();
    for f in tree.as_array().into_iter().flatten() {
        let (Some(path), Some(size), Some(sha)) = (f["path"].as_str(), f["lfs"]["size"].as_u64().or_else(|| f["size"].as_u64()), f["lfs"]["oid"].as_str()) else { continue };
        if !path.ends_with(".gguf") || path.contains("..") || path.starts_with('/')
            || size == 0 || sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let lower = path.to_ascii_lowercase();
        if auxiliary(&lower) {
            continue;
        }
        let row = json!({"file": path, "size_bytes": size, "sha256": sha});
        if lower.contains("mmproj") { projectors.push(row) } else { models.push(row) }
    }
    json!({"repo": repo, "revision": revision, "files": models, "projectors": projectors, "supports_split": true, "tried_by_earendel": false})
}

/// `POST /earendel/models/inspect {gguf, mmproj?}`: a GGUF on this Mac, measured for each level.
/// With llama-server's measure, the context is the largest that fits Medium and Heavy's room.
pub fn inspect(body: &Value, kv_cache: &str, memory_bytes: Option<u64>, measure: Option<&crate::role_files::Measure>) -> Result<Value, String> {
    inspect_for(body, kv_cache, memory_bytes.map(crate::catalog::models_budget_gb), false, measure)
}

/// [`inspect`] within the engine's models' budget (`budget_gb`, with `memory_reserve_gb`) and the memory
/// mode in use: with one model, Medium and Heavy have the whole budget.
pub fn inspect_for(body: &Value, kv_cache: &str, budget_gb: Option<f64>, one_model: bool, measure: Option<&crate::role_files::Measure>) -> Result<Value, String> {
    let file = crate::role_files::read(&json!({"roles": {"heavy": {"gguf": body["gguf"], "mmproj": body["mmproj"]}}}))
        .into_iter().next().map(|(_, f)| f).ok_or("serve il percorso completo di un file .gguf")?;
    let room = budget_gb.map(|b| crate::role_files::room_gb_in(Role::Heavy, b, one_model));
    let checked = crate::role_files::check_measured(&file, kv_cache, crate::catalog::NATIVE_CTX, room, measure)?;
    let fit = |r: Role| budget_gb.map(|b| crate::role_files::fits_in(r, checked.gb, b, one_model));
    Ok(json!({"gguf": file.gguf, "mmproj": file.mmproj, "architecture": checked.architecture, "ctx": checked.ctx, "gb": (checked.gb * 10.0).round() / 10.0,
              "fits": {"light": fit(Role::Light), "medium": fit(Role::Medium), "heavy": fit(Role::Heavy)}}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_words_and_repository_names_reach_hugging_face() {
        assert!(query_ok("qwen coder 30b") && !query_ok("") && !query_ok("a&b=c") && !query_ok("../x"));
        assert!(repo_ok("ggml-org/Qwen3.6-27B-GGUF") && !repo_ok("a/b/c") && !repo_ok("../x") && !repo_ok("a/.hidden") && !repo_ok("a b/c"));
    }

    #[test]
    fn ranking_requires_chat_metadata_and_never_forwards_templates() {
        let row = json!({"id":"org/name","pipeline_tag":"image-text-to-text","downloads":12,
                         "gguf":{"total":12345,"totalFileSize":999,"chat_template":"template"}});
        assert_eq!(popular_rows(&json!([row])), vec![json!({"repo":"org/name","downloads":12,"parameters":12345,"kind":"image-text-to-text"})]);
        for (key, bad) in [("id", json!("../bad")), ("downloads", json!(-1)), ("pipeline_tag", json!("text-to-speech")),
                           ("gguf", json!({"total":12345})), ("gguf", json!({"chat_template":"template"}))] {
            let mut other = row.clone();
            other[key] = bad;
            assert!(popular_rows(&json!([other])).is_empty());
        }
    }

    #[test]
    fn ranking_only_exposes_short_architecture_identifiers_and_keeps_mixed_repos() {
        let mut row = json!({"id":"org/name","pipeline_tag":"text-generation","downloads":12,
                             "gguf":{"total":12345,"architecture":"qwen35moe","chat_template":"template"}});
        let rows = popular_rows(&json!([row]));
        assert_eq!(rows, vec![json!({"repo":"org/name","downloads":12,"parameters":12345,
                                     "kind":"text-generation","architecture":"qwen35moe"})]);
        for bad in ["", "-bad", "a\nb", "a/b", "<b>", "clip", "gemma4-assistant", &"a".repeat(65)] {
            row["gguf"]["architecture"] = json!(bad);
            let rows = popular_rows(&json!([row]));
            assert_eq!(rows.len(), 1);
            assert!(rows[0].get("architecture").is_none());
        }
    }

    #[test]
    fn separate_heads_are_not_models_but_integrated_mtp_is() {
        let tree: Vec<_> = ["mtp-gemma.gguf", "MTP_qwen.gguf", "draft/model.gguf", "other/Draft-model.gguf",
                            "model-DFlash2-Q8_0.gguf", "dflash-Demo-Q4.gguf",
                            "Qwen3.6-35B-A3B-MTP-Q8_0.gguf", "drafting.gguf", "mmproj-Qwen-MTP.gguf"]
            .into_iter().map(|path| json!({"path":path,"lfs":{"oid":"a".repeat(64),"size":5000}})).collect();
        let v = files_of_tree("org/m", &"d".repeat(40), &json!(tree));
        let files: Vec<_> = v["files"].as_array().unwrap().iter().map(|m| m["file"].as_str().unwrap()).collect();
        assert_eq!(files, ["Qwen3.6-35B-A3B-MTP-Q8_0.gguf", "drafting.gguf"]);
        assert_eq!(v["projectors"][0]["file"], "mmproj-Qwen-MTP.gguf");
    }

    #[test]
    fn dspark_drafters_are_not_downloadable_model_variants() {
        let tree: Vec<_> = [
            "dspark-Inkling-2-Mini-Q8_0.gguf", "dspark-Inkling-2-Mini-Q8_0_Old.gguf",
            "dspark/dspark-Inkling-2-Mini-BF16.gguf", "other/DSpark/old/head.gguf",
            "LFM2.5-VL-3B-DSpark-F16.gguf", "other/DSpark_head.gguf",
            "imatrix.gguf", "imatrix-Q4.gguf", "adapter_model.gguf", "lora-adapter.gguf",
            "Inkling-2-Mini-UD-Q4_K_M.gguf", "MindSpark-Q8_0.gguf", "mmproj-F16.gguf",
            "Big-Q4_K_M-imatrix.gguf", "Merged-LoRA-Q8_0.gguf",
        ].into_iter().map(|path| json!({"path":path,"lfs":{"oid":"a".repeat(64),"size":5000}})).collect();
        let v = files_of_tree("org/m", &"d".repeat(40), &json!(tree));
        let files: Vec<_> = v["files"].as_array().unwrap().iter().map(|m| m["file"].as_str().unwrap()).collect();
        assert_eq!(files, ["Inkling-2-Mini-UD-Q4_K_M.gguf", "MindSpark-Q8_0.gguf",
                           "Big-Q4_K_M-imatrix.gguf", "Merged-LoRA-Q8_0.gguf"]);
        assert_eq!(v["supports_split"], true);
        assert_eq!(v["projectors"][0]["file"], "mmproj-F16.gguf");
    }

    #[test]
    fn search_rows_carry_the_licence_and_say_whether_it_fits_ours() {
        let rows = rows_of_search(&json!([{"id": "org/m-GGUF", "downloads": 10, "tags": ["gguf", "license:apache-2.0"]},
                                          {"id": "org/other-GGUF", "tags": ["license:llama3"]}, {"id": "bad name"}]));
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0]["license"].clone(), rows[0]["license_ok"].clone()), (json!("apache-2.0"), json!(true)));
        assert_eq!(rows[1]["license_ok"], json!(false));
    }

    #[test]
    fn a_repositorys_files_come_with_size_and_sha256_and_projectors_apart() {
        let tree = json!([{"path": "m-Q4_K_M.gguf", "size": 1, "lfs": {"oid": "a".repeat(64), "size": 5_000}},
                          {"path": "mmproj-m-f16.gguf", "lfs": {"oid": "b".repeat(64), "size": 700}},
                          {"path": "README.md", "size": 10}, {"path": "../evil.gguf", "lfs": {"oid": "c".repeat(64), "size": 1}},
                          {"path": "nosha.gguf", "size": 9}, {"path": "/absolute.gguf", "size": 9, "lfs": {"oid": "c".repeat(64)}},
                          {"path": "bad.gguf", "size": 9, "lfs": {"oid": "g".repeat(64)}},
                          {"path": "empty.gguf", "size": 0, "lfs": {"oid": "c".repeat(64)}}]);
        let v = files_of_tree("org/m", &"d".repeat(40), &tree);
        assert_eq!(v["files"], json!([{"file": "m-Q4_K_M.gguf", "size_bytes": 5000, "sha256": "a".repeat(64)}]));
        assert_eq!(v["projectors"][0]["file"], "mmproj-m-f16.gguf");
    }
}
