use super::{analyze, cut, info};
use std::f64::consts::TAU;

fn riff(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = b"RIFF\0\0\0\0WAVE".to_vec();
    for &(id, payload) in chunks {
        bytes.extend_from_slice(id);
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            bytes.push(0);
        }
    }
    let size = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&size.to_le_bytes());
    bytes
}

fn format(rate: u32, bits: u16, channels: u16) -> Vec<u8> {
    let align = channels * (bits / 8);
    let mut bytes = vec![1, 0];
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
    bytes.extend_from_slice(&align.to_le_bytes());
    bytes.extend_from_slice(&bits.to_le_bytes());
    bytes
}

fn wav(rate: u32, bits: u16, channels: u16, data: &[u8]) -> Vec<u8> {
    riff(&[(b"fmt ", &format(rate, bits, channels)), (b"data", data)])
}

fn rejected(bytes: &[u8]) {
    assert!(info(bytes).is_err());
    assert!(analyze(bytes).is_err());
    assert!(cut(bytes, 0, 1).is_err());
}

#[test]
fn precise_cut_preserves_pcm_and_drops_stale_metadata() {
    for bits in [8, 16, 24, 32] {
        let fmt = format(44100, bits, 2);
        let stride = usize::from(bits / 8) * 2;
        let pcm: Vec<u8> = (0..100 * stride).map(|i| i as u8).collect();
        let data =
            riff(&[(b"JUNK", b"123"), (b"fmt ", &fmt), (b"LIST", b"INFO"), (b"data", &pcm), (b"cue ", b"stale")]);
        assert_eq!(info(&data), Ok((44100, 100)));
        assert_eq!(cut(&data, 7, 85).unwrap(), wav(44100, bits, 2, &pcm[7 * stride..92 * stride]));
        assert_eq!(cut(&data, 99, 1).unwrap(), wav(44100, bits, 2, &pcm[99 * stride..]));
        for (start, count) in [(0, 0), (0, 101), (99, 2), (100, 1), (u64::MAX, 1), (1, u64::MAX), (0, u64::MAX)] {
            assert!(cut(&data, start, count).is_err());
        }
    }
    assert_eq!(cut(&wav(8000, 8, 1, &[1, 2, 3, 4]), 1, 3).unwrap(), wav(8000, 8, 1, &[2, 3, 4]));
}

#[test]
fn rejects_truncated_and_inconsistent_headers() {
    let data = wav(8000, 16, 2, &[0; 16]);
    for n in 0..data.len() {
        rejected(&data[..n]);
    }
    for (offset, byte) in [
        (0, b'X'),
        (4, 0),
        (8, b'X'),
        (12, b'X'),
        (16, 255),
        (20, 3),
        (22, 0),
        (22, 9),
        (24, 0),
        (28, 1),
        (32, 1),
        (34, 20),
        (36, b'X'),
        (40, 255),
    ] {
        let mut bad = data.clone();
        bad[offset] = byte;
        rejected(&bad);
    }
    for offset in [16, 40] {
        let mut bad = data.clone();
        bad[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        rejected(&bad);
    }
    let f = format(8000, 16, 2);
    rejected(&riff(&[(b"fmt ", &f), (b"fmt ", &f), (b"data", &[0; 4])]));
    rejected(&riff(&[(b"fmt ", &f), (b"data", &[0; 4]), (b"data", &[0; 4])]));
    rejected(&riff(&[(b"data", &[0; 4]), (b"fmt ", &f)]));
    rejected(&riff(&[(b"fmt ", &f), (b"data", &[0; 5])]));
    rejected(&riff(&[(b"fmt ", &f), (b"data", &[])]));
    rejected(&wav(999, 16, 1, &[0; 4]));
    rejected(&wav(384001, 16, 1, &[0; 4]));
    let mut too_many = vec![(b"JUNK", &[][..]); 4095];
    too_many.push((b"fmt ", &f));
    too_many.push((b"data", &[0; 4]));
    rejected(&riff(&too_many));
    let large = vec![0u8; 32 * 1024 * 1024 + 1];
    assert!(info(&large).unwrap_err().contains("32 MiB"));
}

#[test]
fn handles_extensible_pcm_only_with_valid_format_and_mask() {
    let mut f = format(48000, 24, 2);
    f[..2].copy_from_slice(&0xfffeu16.to_le_bytes());
    f.extend_from_slice(&[22, 0, 24, 0, 3, 0, 0, 0, 1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]);
    let samples: Vec<u8> = (0..24).collect();
    let data = riff(&[(b"fmt ", &f), (b"data", &samples)]);
    assert_eq!(info(&data), Ok((48000, 4)));
    assert_eq!(cut(&data, 1, 2).unwrap(), riff(&[(b"fmt ", &f), (b"data", &samples[6..18])]));
    for (offset, value) in [(16, 21), (18, 16), (20, 1), (24, 3)] {
        let mut bad = f.clone();
        bad[offset] = value;
        rejected(&riff(&[(b"fmt ", &bad), (b"data", &samples)]));
    }
}

#[test]
fn silence_and_both_pcm_rails_including_i32_min() {
    for bits in [8, 16, 24, 32] {
        let width = usize::from(bits / 8);
        let zero = if bits == 8 { 128 } else { 0 };
        let mut data = vec![zero; width * 2000];
        let r = analyze(&wav(44100, bits, 1, &data)).unwrap();
        assert_eq!(r["silent"], true);
        assert!(r["peak_dbfs"].is_null());
        assert_eq!(r["full_scale_samples"], 0);
        assert!(r["peaks_hz"].as_array().unwrap().is_empty());
        assert!(r["key_candidates"].as_array().unwrap().is_empty());
        assert!(r["tempo"].is_null());
        data[width - 1] = 128 - zero;
        data[width..2 * width].fill(255);
        data[2 * width - 1] = 127 + zero;
        let r = analyze(&wav(44100, bits, 1, &data)).unwrap();
        assert_eq!(r["silent"], false);
        assert_eq!(r["peak_dbfs"], 0.0);
        assert_eq!(r["full_scale_samples"], 2);
    }
}

#[test]
fn first_minute_bounds_only_the_spectral_and_pulse_work() {
    let mut samples = vec![128; 61000];
    samples[60000] = 255;
    let r = analyze(&wav(1000, 8, 1, &samples)).unwrap();
    assert_eq!(r["duration_s"], 61.0);
    assert_eq!(r["analyzed_frames"], 60000);
    assert_eq!(r["full_scale_samples"], 1);
    assert_eq!(r["silent"], false);
    assert!(r["peaks_hz"].as_array().unwrap().is_empty());
    assert!(r["tempo"].is_null());
}

fn music(hz: &[f64], bpm: Option<f64>, seconds: usize) -> Vec<u8> {
    let period = bpm.map(|b| (48000.0 * 60.0 / b).round() as usize);
    let mut pcm = Vec::new();
    for i in 0..48000 * seconds {
        let x = (6500.0 * hz.iter().map(|f| (TAU * f * i as f64 / 48000.0).sin()).sum::<f64>()).round() as i16;
        let left = if period.is_some_and(|p| i % p < 96) { 30000 } else { x };
        pcm.extend_from_slice(&left.to_le_bytes());
        pcm.extend_from_slice(&(-x).to_le_bytes());
    }
    wav(48000, 16, 2, &pcm)
}

#[test]
fn followup_via_skill_labels_peaks_by_nearest_equal_tempered_pitch() {
    for (hz, expected) in [(440.0, "A4"), (261.63, "C4"), (466.16, "Bb4"), (220.0, "A3")] {
        let r = analyze(&music(&[hz], None, 2)).unwrap();
        assert_eq!(r["nearest_notes"][0], expected);
        assert_eq!(r["peaks_hz"].as_array().unwrap().len(), r["nearest_notes"].as_array().unwrap().len());
    }
}

#[test]
fn pure_antiphase_tone_has_no_key_or_tempo() {
    let r = analyze(&music(&[440.0], None, 2)).unwrap();
    assert!((r["peaks_hz"][0].as_f64().unwrap() - 440.0).abs() < 0.6, "{r}");
    assert!(r["tempo"].is_null());
    assert!(r["key_candidates"].as_array().unwrap().is_empty());
    assert!((r["peak_dbfs"].as_f64().unwrap() + 14.051).abs() < 0.002);
}

#[test]
fn identifies_beats_over_chords_and_gives_half_and_double_time() {
    for (notes, bpm, key) in [([261.63, 329.63, 392.0], 120.0, "C major"), ([220.0, 261.63, 329.63], 90.0, "A minor")] {
        let r = analyze(&music(&notes, Some(bpm), 8)).unwrap();
        assert!((r["tempo"]["bpm"].as_f64().unwrap() - bpm).abs() < 0.7, "{r}");
        let other = r["tempo"]["other_pulses_bpm"].as_array().unwrap();
        assert!((other[0].as_f64().unwrap() - bpm / 2.0).abs() < 0.4);
        assert!((other[1].as_f64().unwrap() - bpm * 2.0).abs() < 1.4);
        assert_eq!(r["key_candidates"][0]["key"], key, "{r}");
    }
}

#[test]
fn irregularly_aligned_clicks_have_a_pulse_without_a_tonal_center() {
    for (rate, bpm) in [(44100, 160.0_f64), (48000, 127.5)] {
        let period = (rate as f64 * 60.0 / bpm).round() as usize;
        let mut data = vec![128; rate * 12];
        for i in (0..data.len()).step_by(period) {
            data[i] = 231;
        }
        let result = analyze(&wav(rate as u32, 8, 1, &data)).unwrap();
        assert!((result["tempo"]["bpm"].as_f64().unwrap() - bpm).abs() <= 0.25, "{result}");
        assert_eq!(result["key_candidates"], serde_json::json!([]));
    }
}

#[test]
fn short_unpadded_python_wav_and_noise_have_no_spurious_key_or_tempo() {
    let mut tiny = wav(8000, 8, 1, &[74]);
    tiny.pop();
    tiny[4..8].copy_from_slice(&37u32.to_le_bytes());
    assert_eq!(info(&tiny), Ok((8000, 1)));
    assert_eq!(cut(&tiny, 0, 1).unwrap(), wav(8000, 8, 1, &[74]));
    let mut seed = 121u32;
    let noise: Vec<_> = (0..44100 * 3)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 24) as u8
        })
        .collect();
    for file in [tiny, wav(44100, 8, 1, &noise)] {
        let r = analyze(&file).unwrap();
        assert!(r["tempo"].is_null());
        assert_eq!(r["key_candidates"], serde_json::json!([]));
        assert_eq!(r["peaks_hz"], serde_json::json!([]));
    }
}

#[test]
fn native_preview_reopens_and_cuts_on_the_requested_bar() {
    // At 120 BPM one bar in 4/4 lasts 96000 frames. Reopen the result as
    // audio, using the original interleaved byte range as the reference.
    let score = r#"{"bpm":120,"tracks":[{"name":"Keys","channel":2,
        "notes":[[0,2,57,90],[16,4,69,105],[31,1,62,99]]}]}"#;
    let midi = crate::midi::render(score).unwrap();
    let preview = crate::midi::render_wav(&midi, None).unwrap();
    assert_eq!(info(&preview), Ok((48000, 768000)));
    let section = cut(&preview, 384000, 96000).unwrap();
    assert_eq!(&section[44..], &preview[44 + 384000 * 4..44 + 480000 * 4]);
    let result = analyze(&section).unwrap();
    assert_eq!(result["duration_s"], 2.0);
    assert_eq!(result["full_scale_samples"], 0);
    assert!((result["peaks_hz"][0].as_f64().unwrap() - 440.0).abs() < 0.6, "{result}");
}
