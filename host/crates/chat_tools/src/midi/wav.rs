//! Offline audition voices from skills/earendel-music/scripts/music.py.
//! Programs 32–39 use a bass envelope. Channel ten uses deterministic percussion.
//! Other programs share a pitched voice. This is a preview without sampled instruments.
use super::{inspect, native, Event, Meta, Note, PPQ, UNSUPPORTED};
use std::f64::consts::TAU;

const RATE: u32 = 48_000;
const LIMIT: &str =
    "Preview limit is 512 KiB of MIDI, 32768 notes, 120 seconds and 600 summed note-seconds.";
const UNKNOWN: &str = "Choose a MIDI channel present in this score, from 1 to 16.";

/// Render a stereo PCM16 WAV at 48 kHz, from frame zero to the last release.
/// None mixes all channels. A one-based channel selects a full-length, aligned stem.
pub fn render_wav(bytes: &[u8], channel: Option<u8>) -> Result<Vec<u8>, &'static str> {
    if bytes.len() > 512 * 1024 {
        return Err(LIMIT);
    }
    let mut smf = native(bytes)?;
    let Some(Event::Meta(Meta::Tempo(tempo))) = smf.tracks[0].get(1).map(|ev| ev.kind) else {
        return Err(UNSUPPORTED);
    };
    let micros = u64::from(tempo.as_int());
    let count = smf.tracks.len() - 1;
    let mut notes = Vec::new();
    let mut end = 0;
    let mut work = 0u64;
    let mut total = 0;
    inspect(
        &mut smf,
        |_, _| 0,
        |note| {
            total += 1;
            end = end.max(note.end);
            work += u64::from(note.end - note.start) * micros;
            if total > 32_768
                || u64::from(end) * micros > 120_000_000 * u64::from(PPQ)
                || work > 600_000_000 * u64::from(PPQ)
            {
                return Err(LIMIT);
            }
            if channel.is_none_or(|n| n == note.channel) {
                notes.push(note);
            }
            Ok(())
        },
    )?;
    if notes.is_empty() {
        return Err(UNKNOWN);
    }
    drop(smf);
    notes.sort_unstable_by_key(|n| (n.channel, n.start, n.end, n.pitch));

    // Absolute tick positions keep fractional frames from accumulating.
    let frame = |tick: u32| {
        ((u64::from(tick) * micros * u64::from(RATE)) as f64 / f64::from(PPQ) / 1_000_000.0)
            .round_ties_even() as usize
    };
    let frames = frame(end);
    let mut wav = empty_wav(frames);
    let gain = (28_672 / count) as f64;
    for part in notes.chunk_by(|a, b| a.channel == b.channel) {
        let first = &part[0];
        let offset = frame(first.start);
        let last = frame(part.iter().map(|n| n.end).max().unwrap());
        // Only a single mono track and the output are resident during synthesis.
        let mut mono = vec![0f32; last - offset];
        for note in part {
            synth(
                note,
                &mut mono[frame(note.start) - offset..frame(note.end) - offset],
            );
        }
        let pan = if first.channel == 10 || (32..=39).contains(&first.program) {
            0.0
        } else if first.channel % 2 == 0 {
            0.16
        } else {
            -0.16
        };
        let left = gain * f64::min(1.0, 1.0 - pan);
        let right = gain * f64::min(1.0, 1.0 + pan);
        for (frame, sample) in wav[44 + offset * 4..].chunks_exact_mut(4).zip(mono) {
            if sample == 0.0 {
                continue;
            }
            let mut value = f64::from(sample);
            if value.abs() > 0.75 {
                value = (0.75 + 0.25 * (4.0 * (value.abs() - 0.75)).tanh()).copysign(value);
            }
            // Sum quantized stems with independent headroom. Even a coherent
            // peak across all tracks stays within ±28672 without normalization.
            for (dst, volume) in frame.chunks_exact_mut(2).zip([left, right]) {
                let prior = i16::from_le_bytes([dst[0], dst[1]]);
                let pcm = prior + (volume * value).round_ties_even() as i16;
                dst.copy_from_slice(&pcm.to_le_bytes());
            }
        }
    }
    Ok(wav)
}

fn empty_wav(frames: usize) -> Vec<u8> {
    let len = (frames * 4) as u32;
    let mut wav = Vec::with_capacity(44 + len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(len + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(4 * RATE).to_le_bytes());
    wav.extend_from_slice(b"\x04\0\x10\0data");
    wav.extend_from_slice(&len.to_le_bytes());
    wav.resize(44 + len as usize, 0);
    wav
}

fn synth(note: &Note, out: &mut [f32]) {
    let drum = note.channel == 10;
    let bass = (32..=39).contains(&note.program);
    let hz = 440.0 * 2f64.powf((f64::from(note.pitch) - 69.0) / 12.0);
    let step = TAU * hz / f64::from(RATE);
    let harmonic = |n, gain| if n * hz < f64::from(RATE) / 2.0 { gain } else { 0.0 };
    let second = harmonic(2.0, if bass { 0.22 } else { 0.15 });
    let third = harmonic(3.0, if bass { 0.08 } else { 0.12 });
    // Stable per-note xorshift noise keeps edits local, including percussion.
    let mut seed = note.start * 128 + u32::from(note.pitch) + 1;
    let mut noise = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        f64::from(seed) / f64::from(u32::MAX)
    };
    let mut prior = 0.0;
    let size = out.len();
    let attack = (size / 3).min(if drum { 36 } else { 192 });
    let release = (size / 3).min(720);
    for (i, sample) in out.iter_mut().enumerate() {
        let t = i as f64 / f64::from(RATE);
        let tone = if drum {
            match note.pitch {
                35 | 36 => (TAU * (52.0 * t + 2.8 * (1.0 - (-45.0 * t).exp()))).sin() * (-12.0 * t).exp(),
                38 | 40 => {
                    (0.55 * (TAU * 186.0 * t).sin() + 0.45 * (2.0 * noise() - 1.0)) * (-19.0 * t).exp()
                }
                _ => {
                    let value = noise();
                    let decay = if note.pitch == 46 { 11.0 } else { 45.0 };
                    let hat = (value - prior) * (-decay * t).exp();
                    prior = value;
                    hat
                }
            }
        } else {
            let phase = step * i as f64;
            let tone = phase.sin() + second * (2.0 * phase).sin() + third * (3.0 * phase).sin();
            let decay = if bass { 0.6 } else { 0.32 };
            tone * (0.38 + 0.62 * (-t / decay).exp()) / (1.0 + second + third)
        };
        let env = (i as f64 / attack as f64)
            .min(1.0)
            .min((size - i - 1) as f64 / release as f64);
        *sample = (f64::from(*sample) + tone * env * f64::from(note.velocity) / 127.0) as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::render_wav;
    use crate::midi::{render, transpose};

    const SCORE: &str = r#"{"bpm":120,"tracks":[{"name":"Keys","channel":2,"program":4,"notes":[[0,1,69,92],[4,1,64,81]]},{"name":"Drums","channel":10,"notes":[[1,0.5,36,112],[1,0.25,38,87],[2,0.25,42,87]]},{"name":"Bass","channel":1,"program":33,"notes":[[1,1,44,110],[1,1,48,127],[1,1,55,127],[2,2,43,84]]}]}"#;

    fn samples(wav: &[u8]) -> Vec<i32> {
        wav[44..]
            .chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]]) as i32)
            .collect()
    }

    #[test]
    fn followup_via_skill_measures_actual_release_instead_of_rounding_up_to_bars() {
        let midi = render(SCORE).unwrap();
        let info = crate::midi::describe(&midi).unwrap();
        assert!(info.contains("2.500 s"), "{info}");
    }

    #[test]
    fn header_timing_pitch_and_stems_match_the_mix_exactly() {
        let midi = render(SCORE).unwrap();
        let wav = render_wav(&midi, None).unwrap();
        assert_eq!(wav.len(), 44 + 120_000 * 4);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[4..8], &480_036_u32.to_le_bytes());
        assert_eq!(&wav[8..24], b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        assert_eq!(&wav[24..28], &48_000_u32.to_le_bytes());
        assert_eq!(&wav[28..32], &192_000_u32.to_le_bytes());
        assert_eq!(&wav[32..40], b"\x04\0\x10\0data");
        assert_eq!(&wav[40..44], &480_000_u32.to_le_bytes());

        let mix = samples(&wav);
        let [bass, keys, kit] = [1, 2, 10].map(|c| samples(&render_wav(&midi, Some(c)).unwrap()));
        assert!(bass.iter().any(|&v| v != 0));
        assert!(kit[..48_000].iter().all(|&v| v == 0));
        assert!(kit[48_000..48_200].iter().any(|&v| v != 0));
        assert!(kit[108_000..].iter().all(|&v| v == 0));
        assert!(keys.chunks_exact(2).any(|s| s[0] != s[1]));
        let crossings = keys[..48_000]
            .windows(3)
            .step_by(2)
            .filter(|s| s[0] <= 0 && s[2] > 0)
            .count();
        assert_eq!(crossings, 220); // A4 at 440 Hz, half a second.
        assert!([&bass, &keys, &kit].iter().all(|s| s.len() == mix.len()));
        for (i, sample) in mix.into_iter().enumerate() {
            assert!(sample.abs() <= 28_672);
            assert_eq!(sample, bass[i] + keys[i] + kit[i]);
        }
    }

    #[test]
    fn scoped_revision_preserves_outside_audio_and_unrelated_stems() {
        let midi = render(SCORE).unwrap();
        let edited = transpose(&midi, 2, 2, 2, 12).unwrap();
        let before = render_wav(&midi, None).unwrap();
        let after = render_wav(&edited, None).unwrap();
        let split = 44 + 96_000 * 4;
        assert!(before[..split] == after[..split]);
        assert!(before[split..] != after[split..]);
        for channel in [1, 10] {
            assert!(
                render_wav(&midi, Some(channel)).unwrap() == render_wav(&edited, Some(channel)).unwrap()
            );
        }
    }

    #[test]
    fn absolute_frame_positions_do_not_drift_with_fractional_tempo() {
        let score = r#"{"bpm":137,"tracks":[{"name":"Keys","channel":3,"notes":[[34,0.002,72,100]]}]}"#;
        let midi = render(score).unwrap();
        let wav = render_wav(&midi, None).unwrap();
        // 437956 us/quarter at 480 PPQ. Final note lasts one tick.
        let start = 714_744;
        let end = 714_788;
        assert_eq!(wav.len(), 44 + end * 4);
        assert!(wav[44..44 + start * 4].iter().all(|&x| x == 0));
        assert!(wav[44 + start * 4..].iter().any(|&x| x != 0));
    }

    #[test]
    fn bounded_input_and_note_count_fail_before_audio_allocation() {
        let oversized = vec![0; 512 * 1024 + 1];
        assert_eq!(render_wav(&oversized, None).unwrap_err(), super::LIMIT);

        // Many one-tick notes, still within both the byte and duration limits.
        let notes = (0..32_769)
            .map(|tick| format!("[{:.6},0.002,60,90]", tick as f64 / 480.0))
            .collect::<Vec<_>>()
            .join(",");
        let midi = render(&format!(
            r#"{{"bpm":120,"tracks":[{{"name":"Keys","channel":4,"notes":[{notes}]}}]}}"#
        ))
        .unwrap();
        assert!(midi.len() < 512 * 1024);
        assert_eq!(render_wav(&midi, None).unwrap_err(), super::LIMIT);
    }

    #[test]
    fn invalid_source_or_channel_and_excessive_duration_or_work_are_rejected() {
        let midi = render(SCORE).unwrap();
        for channel in [0, 3, 17] {
            assert!(render_wav(&midi, Some(channel)).is_err());
        }
        assert!(render_wav(&midi[1..], None).is_err());
        assert!(render_wav(&midi[..midi.len() - 1], None).is_err());
        let long = render(&SCORE.replace("4,1,64", "240,1,64")).unwrap();
        assert!(render_wav(&long, Some(1)).is_err());
        let dense = render(&SCORE.replace(
            "1,1,44,110",
            "0,240,41,95],[0,240,42,95],[0,240,45,95],[0,240,46,95],[0,240,47,95],[1,1,44,110",
        ))
        .unwrap();
        assert!(render_wav(&dense, None).is_err());
    }
}
