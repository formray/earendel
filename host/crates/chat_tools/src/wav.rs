//! Bounded integer PCM reads and lossless cuts for Earendel Music.
//! Frame numbers are zero-based. A frame includes all interleaved channels.
mod analysis;

use serde_json::{json, Value};

const INVALID: &str = "Expected a complete little-endian RIFF/WAVE PCM file.";
const UNSUPPORTED: &str = "Use integer PCM WAV with 1 to 8 channels, 8/16/24/32 bits and a 1 to 384 kHz sample rate.";
const LIMIT: usize = 32 * 1024 * 1024;
const INTERVAL: &str = "The cut must fit within the source and contain at least one frame.";

struct Pcm<'a> {
    format: &'a [u8],
    data: &'a [u8],
    channels: usize,
    rate: usize,
    width: usize,
}

fn u16le(x: &[u8]) -> usize {
    u16::from_le_bytes([x[0], x[1]]) as usize
}

fn u32le(x: &[u8]) -> usize {
    u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize
}

fn parse(bytes: &[u8]) -> Result<Pcm<'_>, &'static str> {
    if bytes.len() > LIMIT {
        return Err("WAV files must fit within 32 MiB.");
    }
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" || u32le(&bytes[4..]) != bytes.len() - 8 {
        return Err(INVALID);
    }
    let (mut fmt, mut audio) = (None, None);
    let mut rest = &bytes[12..];
    let mut chunks = 0;
    while !rest.is_empty() {
        chunks += 1;
        if rest.len() < 8 || chunks > 4096 {
            return Err(INVALID);
        }
        let id = &rest[..4];
        let n = u32le(&rest[4..]);
        let (payload, tail) = rest[8..].split_at_checked(n).ok_or(INVALID)?;
        match id {
            b"fmt " if fmt.is_none() && audio.is_none() => fmt = Some(payload),
            b"data" if fmt.is_some() && audio.is_none() => audio = Some(payload),
            b"fmt " | b"data" => return Err(INVALID),
            _ => {}
        }
        // Some encoders omit the optional final pad after an odd PCM payload.
        rest = if n % 2 == 0 || (id == b"data" && tail.is_empty()) { tail } else { tail.get(1..).ok_or(INVALID)? };
    }
    let format = fmt.ok_or(INVALID)?;
    let data = audio.ok_or(INVALID)?;
    if format.len() < 16 || data.is_empty() {
        return Err(INVALID);
    }
    let channels = u16le(&format[2..]);
    let rate = u32le(&format[4..]);
    let bits = u16le(&format[14..]);
    if !(1..=8).contains(&channels) || !(1000..=384000).contains(&rate) || !matches!(bits, 8 | 16 | 24 | 32) {
        return Err(UNSUPPORTED);
    }
    match (u16le(format), format.len()) {
        (1, 16) => {}
        (1, 18) if u16le(&format[16..]) == 0 => {}
        (0xfffe, 40)
            if u16le(&format[16..]) == 22
                && u16le(&format[18..]) == bits
                && format[24..] == [1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113] =>
        {
            let mask = u32le(&format[20..]);
            if mask != 0 && mask.count_ones() as usize != channels {
                return Err(INVALID);
            }
        }
        _ => return Err(UNSUPPORTED),
    }
    let width = bits / 8;
    let stride = channels * width;
    if u16le(&format[12..]) != stride || u32le(&format[8..]) != stride * rate || data.len() % stride != 0 {
        return Err(INVALID);
    }
    Ok(Pcm { format, data, channels, rate, width })
}

/// Validate the chunk layout and return (samples per second, complete frames).
/// Reads the headers only and never decodes sample values.
pub fn info(bytes: &[u8]) -> Result<(u32, u64), &'static str> {
    let pcm = parse(bytes)?;
    Ok((pcm.rate as u32, (pcm.data.len() / (pcm.width * pcm.channels)) as u64))
}

/// Keep the format (including an extensible channel mask) and the precise sample
/// bytes. Ancillary chunks can contain stale offsets, so leave them on the source.
pub fn cut(bytes: &[u8], start_frame: u64, frames: u64) -> Result<Vec<u8>, &'static str> {
    let pcm = parse(bytes)?;
    let stride = pcm.width * pcm.channels;
    let end = start_frame.checked_add(frames).ok_or(INTERVAL)?;
    if frames == 0 || end > (pcm.data.len() / stride) as u64 {
        return Err(INTERVAL);
    }
    let data = &pcm.data[start_frame as usize * stride..end as usize * stride];
    let size = 28 + pcm.format.len() + data.len() + data.len() % 2;
    if size > LIMIT {
        return Err("WAV cut exceeds 32 MiB.");
    }
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((size - 8) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&(pcm.format.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm.format);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out.resize(size, 0);
    Ok(out)
}

fn sample(x: &[u8]) -> i32 {
    match x {
        [a] => i32::from(*a) - 128,
        [a, b] => i16::from_le_bytes([*a, *b]) as i32,
        [a, b, c] => i32::from_le_bytes([0, *a, *b, *c]) >> 8,
        [a, b, c, d] => i32::from_le_bytes([*a, *b, *c, *d]),
        _ => unreachable!("checked integer PCM width"),
    }
}

fn round(value: f64, scale: f64) -> f64 {
    (value * scale).round_ties_even() / scale
}

/// Measure levels over the whole file. Bound spectral and pulse estimation
/// to the first minute. Full-scale samples can indicate clipping, but do
/// not establish that the source distorted.
pub fn analyze(bytes: &[u8]) -> Result<Value, &'static str> {
    let pcm = parse(bytes)?;
    let stride = pcm.width * pcm.channels;
    let frames = pcm.data.len() / stride;
    let analyzed = frames.min(pcm.rate * 60);
    let scale = 1u32 << (pcm.width * 8 - 1);
    let mut peak = 0;
    let mut full_scale_samples = 0;
    for raw in pcm.data.chunks_exact(pcm.width) {
        let v = sample(raw);
        peak = peak.max(v.unsigned_abs());
        if v == i32::MIN >> (32 - pcm.width * 8) || v == (scale - 1) as i32 {
            full_scale_samples += 1;
        }
    }
    let db = (peak != 0).then(|| round(20.0 * (peak as f64 / scale as f64).log10(), 1000.0));
    let excerpt = &pcm.data[..analyzed * stride];
    let (windows, frequencies, keys, tempo) = if peak == 0 {
        (0, Vec::new(), Vec::new(), Value::Null)
    } else {
        let (windows, frequencies, keys) = analysis::frequencies(&pcm, excerpt);
        (windows, frequencies, keys, analysis::tempo(&pcm, excerpt))
    };
    Ok(json!({
        "sample_rate_hz": pcm.rate, "channels": pcm.channels, "sample_bits": pcm.width * 8,
        "frames": frames, "duration_s": frames as f64 / pcm.rate as f64,
        "analyzed_frames": analyzed, "spectral_windows": windows, "peaks_hz": frequencies,
        "nearest_notes": frequencies.iter().map(analysis::nearest_note).collect::<Vec<_>>(),
        "peak_dbfs": db, "silent": peak == 0, "full_scale_samples": full_scale_samples,
        "tempo": tempo, "key_candidates": keys,
    }))
}

#[cfg(test)]
mod tests;
