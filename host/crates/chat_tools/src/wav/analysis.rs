//! Estimates for a single steady section. Fit and periodicity are relative
//! scores, not calibrated probabilities. Do not assign a key to a lone tone.
use super::{round, sample, Pcm};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::f64::consts::TAU;

pub(super) fn tempo(pcm: &Pcm<'_>, data: &[u8]) -> Value {
    // At roughly 10 ms per block, measure sharp attacks in each channel. An
    // RMS envelope alone loses drum hits behind sustained chords.
    let hop = (pcm.rate as f64 / 100.0).round_ties_even() as usize;
    let stride = pcm.channels * pcm.width;
    let mut previous = [0i32; 8];
    let mut envelope = Vec::new();
    for block in data.chunks(hop * stride) {
        let mut edge = 0;
        for frame in block.chunks_exact(stride) {
            for (p, raw) in previous.iter_mut().zip(frame.chunks_exact(pcm.width)) {
                let v = sample(raw);
                edge = edge.max(v.abs_diff(*p));
                *p = v;
            }
        }
        envelope.push(f64::from(edge));
    }
    let per_minute = 60.0 * pcm.rate as f64 / hop as f64;
    let low = (per_minute / 200.0).round() as usize;
    let high = (envelope.len() / 3).min((per_minute / 55.0).round() as usize);
    if high < low {
        return Value::Null;
    }
    let mut sorted = envelope.clone();
    sorted.sort_unstable_by(f64::total_cmp);
    let median = 0.5 * (sorted[(sorted.len() - 1) / 2] + sorted[sorted.len() / 2]);
    let mut last = 0.0;
    for x in &mut envelope {
        let current = *x;
        *x = (current - last).max(0.0);
        last = current;
    }
    let floor = (median * 0.75).max(0.1 * envelope.iter().copied().fold(0.0, f64::max));
    let mut energy = 0.0;
    let mut count = 0;
    for x in &mut envelope {
        if *x <= floor {
            *x = 0.0;
        } else {
            energy += *x * *x;
            count += 1;
        }
    }
    if count < 4 {
        return Value::Null;
    }
    let correlation: Vec<_> = (low - 1..=high + 1)
        .map(|lag| envelope.iter().zip(&envelope[lag..]).map(|(a, b)| a * b).sum::<f64>() / energy)
        .collect();
    // Interpolate across adjacent bins. Prefer the shortest strong repeat over
    // its integer multiples, but retain plausible half and double time.
    let mut candidates = Vec::new();
    for (i, triple) in correlation.windows(3).enumerate() {
        let (a, b, c) = (triple[0], triple[1], triple[2]);
        if a < b && b >= c && b >= 0.32 {
            candidates.push((a + b + c, (low + i) as f64 + (c - a) / (a + b + c), b));
        }
    }
    let best = candidates.iter().map(|p| p.0).fold(0.0, f64::max);
    let Some((_, lag, strength)) = candidates.into_iter().find(|p| p.0 >= 0.95 * best) else {
        return Value::Null;
    };
    let bpm = round(per_minute / lag, 10.0);
    json!({"bpm": bpm, "periodicity": round(strength, 1000.0),
           "other_pulses_bpm": [round(bpm/2.0, 10.0), round(bpm*2.0, 10.0)]})
}

/// Hann window, then an in-place radix-2 FFT. Input lengths are powers of
/// two in 256..=32768, independent of the total length of the recording.
fn spectrum(signal: &[f64]) -> Vec<f64> {
    let n = signal.len();
    let mean = signal.iter().sum::<f64>() / n as f64;
    let mut bins = vec![(0.0, 0.0); n];
    for (i, &v) in signal.iter().enumerate() {
        let j = i.reverse_bits() >> (usize::BITS - n.trailing_zeros());
        bins[j].0 = (v - mean) * (1.0 - (TAU * i as f64 / n as f64).cos());
    }
    let mut width = 2;
    while width <= n {
        let (sin, cos) = (-TAU / width as f64).sin_cos();
        for group in bins.chunks_exact_mut(width) {
            let (left, right) = group.split_at_mut(width / 2);
            let (mut x, mut y) = (1.0, 0.0);
            for (a, b) in left.iter_mut().zip(right) {
                let (re, im) = (b.0 * x - b.1 * y, b.0 * y + b.1 * x);
                *b = (a.0 - re, a.1 - im);
                *a = (a.0 + re, a.1 + im);
                (x, y) = (x * cos - y * sin, y * cos + x * sin);
            }
        }
        width *= 2;
    }
    bins[..=n / 2].iter().map(|(re, im)| (re * re + im * im).sqrt()).collect()
}

const NAMES: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

// Spectral peaks include harmonics. The nearest pitch describes a frequency,
// not necessarily an instrument or a note played in the score.
fn pitch(hz: f64) -> usize {
    (69.0 + 12.0 * (hz / 440.0).log2()).round() as usize
}

pub(super) fn nearest_note(hz: &f64) -> String {
    let n = pitch(*hz);
    format!("{}{}", NAMES[n % 12], n as i32 / 12 - 1)
}

fn keys(chroma: &[f64; 12]) -> Vec<Value> {
    let total = chroma.iter().sum::<f64>();
    if total == 0.0 || chroma.iter().filter(|&&w| w > 0.06 * total).count() < 3 {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    for (root, name) in NAMES.iter().enumerate() {
        let p = |step: usize| chroma[(root + step) % 12] / total;
        for (mode, third, sixth, seventh) in [("major", 4, 9, 11), ("minor", 3, 8, 10)] {
            if p(0).min(p(third)).min(p(7)) < 0.03 {
                continue;
            }
            let fit = p(0) + 0.8 * p(third) + 0.9 * p(7) + 0.4 * (p(2) + p(5) + p(sixth) + p(seventh));
            if fit >= 0.5 {
                candidates.push((fit, format!("{name} {mode}")));
            }
        }
    }
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    candidates.into_iter().take(2).map(|(fit, key)| json!({"key": key, "fit": round(fit, 1000.0)})).collect()
}

pub(super) fn frequencies(pcm: &Pcm<'_>, data: &[u8]) -> (usize, Vec<f64>, Vec<Value>) {
    let stride = pcm.width * pcm.channels;
    let frames = data.len() / stride;
    let cap = frames.min(pcm.rate / 3).min(32768);
    if cap < 256 {
        return (0, Vec::new(), Vec::new());
    }
    let n = 1 << cap.ilog2();
    let windows = 24.min(frames / n);
    let resolution = pcm.rate as f64 / n as f64;
    let mut chroma = [0.0; 12];
    let mut by_bin = BTreeMap::<usize, (f64, f64)>::new();
    for j in 0..windows {
        let start = j * (frames - n) / (windows - 1).max(1) * stride;
        let block = &data[start..start + n * stride];
        // Inspect one channel with strong content per window. Averaging the
        // samples would erase any signal in opposite stereo phase.
        let mut energy = [0.0; 8];
        for frame in block.chunks_exact(stride) {
            for (e, raw) in energy.iter_mut().zip(frame.chunks_exact(pcm.width)) {
                let x = f64::from(sample(raw));
                *e += x * x;
            }
        }
        let mut channel = 0;
        for i in 1..pcm.channels {
            if energy[i] > energy[channel] {
                channel = i;
            }
        }
        if energy[channel] == 0.0 {
            continue;
        }
        let offset = channel * pcm.width;
        let signal: Vec<_> =
            block.chunks_exact(stride).map(|frame| f64::from(sample(&frame[offset..offset + pcm.width]))).collect();
        let mag = spectrum(&signal);
        let max = mag.iter().copied().fold(0.0, f64::max);
        if max <= 8.0 * mag.iter().sum::<f64>() / mag.len() as f64 {
            continue;
        }
        let mut peaks = Vec::new();
        for (i, row) in mag.windows(3).enumerate() {
            let (a, b, c) = (row[0], row[1], row[2]);
            if a < b && b >= c && b >= 0.08 * max {
                let hz = (i as f64 + 1.0 + 0.5 * (c - a) / ((b - a) + (b - c))) * resolution;
                if hz >= 20.0 {
                    peaks.push((b, hz, i + 1));
                }
            }
        }
        peaks.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (strength, hz, bin) in peaks.into_iter().take(8) {
            let sums = by_bin.entry(bin).or_default();
            sums.0 += strength;
            sums.1 += hz * strength;
            if (65.0..=1800.0).contains(&hz) {
                let note = pitch(hz);
                chroma[note % 12] += strength;
            }
        }
    }
    let mut bins: Vec<_> = by_bin.into_values().collect();
    bins.sort_by(|a, b| b.0.total_cmp(&a.0));
    let peaks = bins.into_iter().take(8).map(|(weight, hz)| round(hz / weight, 100.0)).collect();
    (windows, peaks, keys(&chroma))
}
