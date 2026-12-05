//! A reader for a GGUF file's metadata (the header only, never the tensors): the chat template
//! and the attention shape, for `/api/show` capabilities and the KV-cache estimate.

use serde_json::{json, Map, Value};
use std::io::{BufReader, Read};
use std::path::Path;

fn read<const N: usize>(r: &mut impl Read) -> std::io::Result<[u8; N]> {
    let mut b = [0u8; N];
    r.read_exact(&mut b)?;
    Ok(b)
}

fn u32_(r: &mut impl Read) -> std::io::Result<u32> {
    Ok(u32::from_le_bytes(read::<4>(r)?))
}

fn u64_(r: &mut impl Read) -> std::io::Result<u64> {
    Ok(u64::from_le_bytes(read::<8>(r)?))
}

fn string(r: &mut impl Read) -> std::io::Result<String> {
    let n = u64_(r)?;
    if n > 1 << 26 {
        return Err(std::io::Error::other("GGUF string too long"));
    }
    let mut b = vec![0u8; n as usize];
    r.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

/// One value; arrays are skipped (`Null`) except their length.
fn value(r: &mut impl Read, t: u32) -> std::io::Result<Value> {
    Ok(match t {
        0 => json!(read::<1>(r)?[0]),
        1 => json!(read::<1>(r)?[0] as i8),
        2 => json!(u16::from_le_bytes(read::<2>(r)?)),
        3 => json!(i16::from_le_bytes(read::<2>(r)?)),
        4 => json!(u32_(r)?),
        5 => json!(i32::from_le_bytes(read::<4>(r)?)),
        6 => json!(f32::from_le_bytes(read::<4>(r)?)),
        7 => json!(read::<1>(r)?[0] != 0),
        8 => json!(string(r)?),
        9 => {
            let et = u32_(r)?;
            let n = u64_(r)?;
            for _ in 0..n {
                value(r, et)?;
            }
            Value::Null
        }
        10 => json!(u64_(r)?),
        11 => json!(i64::from_le_bytes(read::<8>(r)?)),
        12 => json!(f64::from_le_bytes(read::<8>(r)?)),
        _ => return Err(std::io::Error::other(format!("unknown GGUF type {t}"))),
    })
}

/// The scalar metadata of a GGUF file.
pub fn metadata(path: &Path) -> std::io::Result<Map<String, Value>> {
    let mut r = BufReader::with_capacity(1 << 20, std::fs::File::open(path)?);
    header(&mut r).map(|(_, meta)| meta)
}

/// The tensor count and the scalar metadata; `r` is left at the first tensor's description.
fn header(r: &mut impl Read) -> std::io::Result<(u64, Map<String, Value>)> {
    if &read::<4>(r)? != b"GGUF" {
        return Err(std::io::Error::other("not a GGUF file"));
    }
    let _version = u32_(r)?;
    let tensors = u64_(r)?;
    let keys = u64_(r)?;
    let mut out = Map::new();
    for _ in 0..keys {
        let k = string(r)?;
        let t = u32_(r)?;
        let v = value(r, t)?;
        if !v.is_null() {
            out.insert(k, v);
        }
    }
    Ok((tensors, out))
}

/// Bytes of a model on disk: its file, or every part of a split GGUF (`split.count` > 1 and a name ending in
/// `-00001-of-0000N.gguf`; llama.cpp, given the first part, loads the others from the same folder). A missing
/// part is an error naming it.
pub fn model_bytes(path: &Path, meta: &Map<String, Value>) -> std::io::Result<u64> {
    let first = std::fs::metadata(path)?.len();
    let count = meta.get("split.count").and_then(Value::as_u64).unwrap_or(1);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let suffix = format!("-00001-of-{count:05}.gguf");
    let (true, Some(stem)) = (count > 1, name.strip_suffix(&suffix)) else { return Ok(first) };
    let mut total = first;
    for i in 2..=count {
        let part = path.with_file_name(format!("{stem}-{i:05}-of-{count:05}.gguf"));
        total += std::fs::metadata(&part)
            .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", part.display())))?
            .len();
    }
    Ok(total)
}

/// The tensors llama.cpp keeps on the host, mapped from the file and read a row at a time, never
/// copied to the GPU: the per-layer embedding table of Qwen4 and Gemma 4 (`per_layer_token_embd`,
/// «PLE»). Qwen4-35B-A3B Q8_0 at 256K, b12977's dry measure: 36.9 GB of weights on the GPU, 12.1 GB
/// on the host, 41.8 GB loaded (2026-12-05).
pub const HOST_TABLE_PREFIX: &str = "per_layer_token_embd.";

/// Bytes of [`HOST_TABLE_PREFIX`] tensors in the model at `path`, every part of a split GGUF
/// ([`model_bytes`]'s naming) included; 0 for a model without such a table. A tensor's size is the gap to
/// the next tensor's offset (or to the end of the file), so it needs no table of quantisation types.
pub fn host_table_bytes(path: &Path, meta: &Map<String, Value>) -> std::io::Result<u64> {
    let count = meta.get("split.count").and_then(Value::as_u64).unwrap_or(1);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let suffix = format!("-00001-of-{count:05}.gguf");
    let parts: Vec<std::path::PathBuf> = match (count > 1, name.strip_suffix(&suffix)) {
        (true, Some(stem)) => (1..=count).map(|i| path.with_file_name(format!("{stem}-{i:05}-of-{count:05}.gguf"))).collect(),
        _ => vec![path.to_path_buf()],
    };
    let mut total = 0;
    for part in parts {
        // A part that does not read as GGUF leaves the estimate whole, as before; a missing one is
        // [`model_bytes`]'s error.
        total += part_table_bytes(&part).unwrap_or(0);
    }
    Ok(total)
}

/// Counts the bytes read, for the data section's start.
struct Counted<R> {
    inner: R,
    n: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let k = self.inner.read(buf)?;
        self.n += k as u64;
        Ok(k)
    }
}

fn part_table_bytes(path: &Path) -> std::io::Result<u64> {
    let len = std::fs::metadata(path)?.len();
    let mut r = Counted { inner: BufReader::with_capacity(1 << 20, std::fs::File::open(path)?), n: 0 };
    let (tensors, meta) = header(&mut r)?;
    if tensors > 1 << 20 {
        return Err(std::io::Error::other("GGUF tensor count implausible"));
    }
    let mut all: Vec<(u64, bool)> = Vec::with_capacity(tensors as usize);
    for _ in 0..tensors {
        let name = string(&mut r)?;
        let dims = u32_(&mut r)?;
        if dims > 8 {
            return Err(std::io::Error::other("GGUF tensor with too many dimensions"));
        }
        for _ in 0..dims {
            u64_(&mut r)?;
        }
        let _type = u32_(&mut r)?;
        all.push((u64_(&mut r)?, name.starts_with(HOST_TABLE_PREFIX)));
    }
    if !all.iter().any(|t| t.1) {
        return Ok(0);
    }
    let align = meta.get("general.alignment").and_then(Value::as_u64).filter(|&a| a > 0).unwrap_or(32);
    let data = r.n.div_ceil(align) * align;
    let end = len.saturating_sub(data);
    all.sort_by_key(|t| t.0);
    Ok(all.iter().enumerate().filter(|(_, t)| t.1).map(|(i, t)| all.get(i + 1).map_or(end, |n| n.0).saturating_sub(t.0)).sum())
}

/// Whether the GGUF is a separate MTP head (ggml-org's `mtp-<model>.gguf`, run beside its model
/// with `spec-draft-model`), not a model: an `<arch>-assistant` architecture (Gemma 4's heads), or
/// a file that declares MTP layers (`<arch>.nextn_predict_layers`) and holds only those last blocks
/// (Qwen3.5's heads: block 32 of 33). A whole model with its own MTP layer holds every block.
/// llama.cpp b12649 builds a whole qwen35 graph from such a head and crashes on layer 0's missing
/// attention (SIGSEGV in `build_qkvz`, 2026-11-29), so a head is never started as a model.
pub fn is_mtp_head(path: &Path) -> std::io::Result<bool> {
    let mut r = BufReader::with_capacity(1 << 20, std::fs::File::open(path)?);
    let (tensors, meta) = header(&mut r)?;
    let Some(arch) = meta.get("general.architecture").and_then(Value::as_str) else { return Ok(false) };
    if arch.ends_with("-assistant") {
        return Ok(true);
    }
    let g = |k: &str| meta.get(&format!("{arch}.{k}")).and_then(Value::as_u64);
    let (Some(nextn), Some(blocks)) = (g("nextn_predict_layers").filter(|&n| n > 0), g("block_count")) else { return Ok(false) };
    if tensors > 1 << 20 {
        return Err(std::io::Error::other("GGUF tensor count implausible"));
    }
    let mut lowest: Option<u64> = None;
    for _ in 0..tensors {
        let name = string(&mut r)?;
        let dims = u32_(&mut r)?;
        if dims > 8 {
            return Err(std::io::Error::other("GGUF tensor with too many dimensions"));
        }
        for _ in 0..dims {
            u64_(&mut r)?;
        }
        let _type = u32_(&mut r)?;
        let _offset = u64_(&mut r)?;
        if let Some(i) = name.strip_prefix("blk.").and_then(|s| s.split('.').next()).and_then(|i| i.parse::<u64>().ok()) {
            lowest = Some(lowest.map_or(i, |l| l.min(i)));
        }
    }
    Ok(lowest.is_some_and(|l| l + nextn >= blocks))
}

/// KV cache bytes per token at f16, from the attention shape (hybrid models count only their
/// full-attention layers: one in `full_attention_interval`).
pub fn kv_bytes_per_token(meta: &Map<String, Value>) -> Option<u64> {
    let arch = meta.get("general.architecture")?.as_str()?;
    let g = |k: &str| meta.get(&format!("{arch}.{k}")).and_then(Value::as_u64);
    let layers = g("block_count")?;
    let heads = g("attention.head_count_kv")?;
    let k = g("attention.key_length")?;
    let v = g("attention.value_length").unwrap_or(k);
    let full = match g("full_attention_interval") {
        Some(i) if i > 0 => layers / i,
        _ => layers,
    };
    Some(full * heads * (k + v) * 2)
}

/// Bytes of one KV value of `cache_type` as a fraction (llama-server's `--cache-type-k/v`).
fn type_size(cache_type: &str) -> Option<(u64, u64)> {
    Some(match cache_type {
        "f32" => (4, 1),
        "f16" | "bf16" => (2, 1),
        "q8_0" => (34, 32),
        "q5_0" | "q5_1" => (if cache_type == "q5_0" { 22 } else { 24 }, 32),
        "q4_0" | "iq4_nl" => (18, 32),
        "q4_1" => (20, 32),
        _ => return None,
    })
}

/// The KV cache at `ctx` tokens with keys and values of `cache_type`.
pub fn kv_bytes(meta: &Map<String, Value>, ctx: u32, cache_type: &str) -> Option<u64> {
    let (num, den) = type_size(cache_type)?;
    Some(kv_bytes_per_token(meta)? / 2 * ctx as u64 * num / den)
}
