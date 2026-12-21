---
name: earendel-music
description: Analyze a PCM WAV for peaks, tempo and possible keys, cut precise loops, compose or revise multitrack MIDI, and render offline WAV previews with aligned stems.
license: AGPL-3.0-only
---

# Music production

For a new score, use the [beat and note length reference](references/rhythm.md).

In Earendel chat use the [native guide](references/native.md) and the operations offered on this turn.

For the portable command line, use the local Python 3.9+ helper from this skill directory. Keep the scripts together.
Pass explicit paths to the requested files and choose new output names. A successful
command prints one JSON record. Check the exit status and reopen each resulting file.
If the helper is unavailable, state which operation could not run.

## Inspect a recording

```sh
python3 -B scripts/music.py analyze recording.wav --seconds 60
```

- Supply a nonempty integer PCM WAV, 8, 16, 24 or 32 bits, 1 to 8 channels.
  Decode compressed recordings to a separate WAV first if a decoder is available.
- Read `frames` and `sample_rate_hz` for the whole file. Report the measured span
  using `analyzed_frames`. The default is the first 60 seconds, configurable up to 300.
- `peak_dbfs` measures sample peaks and is null on digital silence. For spectral peaks
  the helper samples up to 24 windows and keeps the strongest channel in each.
- `tempo` estimates a steady pulse around 55 to 200 BPM by transient autocorrelation.
  Report plausible half-time and double-time interpretations where relevant.
  The pulse leaves the downbeat and meter unspecified.
- `key_candidates` ranks possible major and minor keys by pitch-class fit. Fit and
  periodicity are heuristic scores. Treat an empty result as insufficient evidence.
  Compare separately cut sections for modulations, changing tempo or a long intro.

## Optional frequency plots

If the local [Songsee](https://github.com/openclaw/songsee/releases/tag/v0.1.4) CLI is available,
use a new output name. The local analyzer above also works without this utility.

```sh
songsee preview.wav --viz spectrogram,chroma,loudness,tempogram --format png -o panels.png
```

For sparse bass, the full-band percentile scale can hide pitch changes. To compare
two bass stems, make separate low-rate copies for plotting only, using the same
parameters for both. Listen to the originals. Keep timing and levels unchanged.

```sh
ffmpeg -nostdin -n -i bass.wav -ar 2000 -c:a pcm_s24le display.wav
songsee display.wav --viz spectrogram --window 512 --hop 16 --min-freq 20 --max-freq 205 --style magma --format png -o bass.png
```

Read time from left to right and frequency from bottom to top. The colors are scaled
to the individual file. Use measured audio peaks for numeric level comparisons.

## Cut and mix

Calculate a range in frames. For a known tempo, multiply quarter notes by 60 and
the sample rate, then divide by BPM and round to the nearest frame. Align the start
with the intended downbeat. A frame includes all channels at that instant.

```sh
python3 -B scripts/music.py cut recording.wav loop.wav --start-frame 24000 --frames 96000
```

The range starts at zero-based frame 24000 and excludes frame 120000. The output
preserves interleaved samples and rebuilds the WAV header. Keep the original with its
ancillary metadata. Check the frame count and listen across the seam before calling
a loop seamless. Save any fades as a separate version.

For an optional audition mix of two aligned WAV stems with matching rates and channel
layouts, use local FFmpeg if available. The example uses linear gains with headroom.
Adjust levels to the brief. Verify the result for length and peaks and listen for balance.

```sh
ffmpeg -v error -nostdin -n -f wav -i bass.wav -f wav -i kit.wav -filter_complex "amix=inputs=2:duration=longest:weights='0.5 0.25':normalize=0" -c:a pcm_s16le mix.wav
python3 -B scripts/music.py analyze mix.wav
```

## Compose or revise MIDI

Write an original arrangement to an editable JSON score. Here is a short two-part example.

```json
{"bpm":120,"tracks":[
  {"name":"Bass","channel":1,"program":33,"notes":[[0,1,36,95],[1,1,43,87]]},
  {"name":"Kit","channel":10,"notes":[[0,0.25,36,108],[1,0.25,38,86]]}
]}
```

```sh
python3 -B scripts/music.py midi score.json song.mid
```

- Use one tempo of 20 to 400 BPM in 4/4. Each note is an array of start, duration,
  MIDI pitch (0 to 127) and velocity (1 to 127). Start and duration are in quarter
  notes, starting at zero, rounded to the nearest tick at 480 ticks per quarter.
- Use distinct channels 1 to 16. General MIDI drums use channel 10. Optional program
  numbers start at zero. Subtract one when reading a [numbered chart that starts at 1](https://www.cs.cmu.edu/~music/cmp/archives/cmsip/readings/GMSpecs_Patches.htm).
  Preserve explicitly supplied wire values. Avoid overlapping notes of identical pitch on one channel.
- Deliver the edited score alongside the type 1 MIDI. A tempo track precedes the
  instruments. Reopen in a sequencer to check duration and note events. For a revision,
  compare untouched tracks with the earlier version.

## Audition a score

Render from the same JSON used to export MIDI. The built-in synthesizer runs offline
without an audio device. Use it to check parts, timing and arrangement. An audition
uses a simple keyboard voice, a bass voice for programs 32 to 39, and basic kick,
snare and hat sounds on channel 10. Preserve the MIDI for production instruments.

```sh
python3 -B scripts/music.py render score.json preview.wav --bars 8 --stems parts
```

- The default preview ends at the last note. With `--bars` it pads to that length
  in 4/4 and rejects cuts through the score. Eight bars at 120 BPM produce 16 seconds,
  or 768000 frames at 48 kHz. Preview limits are 120 seconds and 600 summed note-seconds.
- Omit `--stems` for a mix alone. Otherwise choose a new directory. Each stereo
  16-bit WAV stem starts at frame zero and shares the mix length. Sum stems at unity
  to reproduce the preview exactly. Loud chords have soft limiting within their part.
- A render prints the track-to-file mapping. Reopen the files and check that only
  the intended instruments and time ranges changed before handing off a revision.

The MIDI encoder is a bundled Apache-2.0 component. See [source and license](scripts/pydaw/NOTICE.md).
