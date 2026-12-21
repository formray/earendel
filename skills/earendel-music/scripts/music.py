"""Offline integer PCM inspection and lossless cuts, plus editable scores to MIDI and WAV."""

import argparse
import cmath
import json
import math
import random
import struct
import sys
import wave
from array import array
from contextlib import ExitStack, contextmanager
from pathlib import Path
from statistics import median

from pydaw import midi


@contextmanager
def new_file(path, suffix):
    if path.suffix.lower() != suffix:
        raise ValueError(f"Destination must end in {suffix}")
    stream = path.open("xb")
    try:
        with stream:
            yield stream
    except BaseException:
        path.unlink(missing_ok=True)
        raise


def read_pcm(src, count):
    data = src.readframes(count)
    if len(data) != count * src.getsampwidth() * src.getnchannels():
        raise ValueError("Truncated WAV data")
    return data


def samples(data, width):
    if width == 1:
        return [v - 128 for v in data]
    if width == 3:
        return [int.from_bytes(data[i:i+3], "little", signed=True) for i in range(0, len(data), 3)]
    result = array({2: "h", 4: "i"}[width])
    result.frombytes(data)
    if sys.byteorder == "big":
        result.byteswap()
    return result


def cut(src, start, count, destination):
    if start < 0 or count <= 0 or start + count > src.getnframes():
        raise ValueError("Cut must fit within the source and contain at least one frame")
    src.setpos(start)
    with new_file(destination, ".wav") as stream, wave.open(stream, "wb") as out:
        out.setparams((src.getnchannels(), src.getsampwidth(), src.getframerate(), count, "NONE", ""))
        for pos in range(0, count, 65536):
            out.writeframesraw(read_pcm(src, min(count - pos, 65536)))
    return {"start_frame": start, "frames": count, "sample_rate_hz": src.getframerate()}


def tempo(envelope, steps_per_second):
    """Estimate a steady pulse from transient strength at roughly 10 ms resolution."""
    attacks = [max(0, b - a) for a, b in zip([0] + envelope, envelope)]
    floor = max(max(attacks) * 0.1, median(envelope) * 0.75)
    attacks = [a if a > floor else 0 for a in attacks]
    energy = sum(a * a for a in attacks)
    if energy == 0 or sum(a > 0 for a in attacks) < 4:
        return None
    # Prefer the first pronounced repeat over multiples. Return the strength as a
    # measure of periodicity, not a probability that the pulse is a quarter note.
    low = round(60 * steps_per_second / 200)
    high = min(round(60 * steps_per_second / 55), len(attacks) // 3)
    scores = {k: sum(a*b for a, b in zip(attacks, attacks[k:])) / energy
              for k in range(low - 1, high + 2)}
    # Intervals rarely span an integer number of blocks. Average the neighboring
    # lags of a peak so that quantization cannot favor an exact half-time match.
    candidates = []
    for k in range(low, high + 1):
        a, b, c = scores[k-1], scores[k], scores[k+1]
        if a < b >= c and b >= 0.32:
            shift = (c - a) / (a + b + c)
            candidates.append((a + b + c, k + shift, b))
    if not candidates:
        return None
    best = max(s for s, _, _ in candidates)
    lag, strength = min((k, b) for s, k, b in candidates if s >= 0.95 * best)
    bpm = round(60 * steps_per_second / lag, 1)
    return {"bpm": bpm, "periodicity": round(strength, 3),
            "other_pulses_bpm": [round(bpm / 2, 1), round(bpm * 2, 1)]}


def spectrum(signal, rate):
    """Hann-windowed radix-2 FFT and parabolic interpolation of local maxima."""
    n = len(signal)
    mean = sum(signal) / n
    bins = [(v - mean) * (1 - math.cos(math.tau * i / n)) for i, v in enumerate(signal)]
    j = 0
    for i in range(1, n):
        bit = n // 2
        while j & bit:
            j ^= bit
            bit >>= 1
        j ^= bit
        if i < j:
            bins[i], bins[j] = bins[j], bins[i]
    size = 2
    while size <= n:
        half = size // 2
        step = cmath.exp(-1j * math.tau / size)
        w = 1
        for offset in range(half):
            for i in range(offset, n, size):
                a, b = bins[i], w * bins[i + half]
                bins[i], bins[i + half] = a + b, a - b
            w *= step
        size *= 2
    mag = [abs(z) for z in bins[:n//2 + 1]]
    if max(mag) < 8 * sum(mag) / len(mag):
        return  # Broadband transients and noise have no stable spectral peaks.
    for i in range(1, n // 2):
        a, b, c = mag[i-1:i+2]
        if a < b >= c:
            freq = (i + 0.5 * (c - a) / (2*b - a - c)) * rate / n
            if freq >= 20:
                yield b, freq


def key_candidates(chroma):
    """Rank major and minor hypotheses by tonic, third, fifth and scale coverage."""
    total = sum(chroma)
    if total == 0 or sum(v > 0.06 * total for v in chroma) < 3:
        return []
    names = "C C# D Eb E F F# G Ab A Bb B".split()
    ranked = []
    for i, name in enumerate(names):
        p = chroma[i:] + chroma[:i]
        for mode, third, sixth, seventh in [("major", 4, 9, 11), ("minor", 3, 8, 10)]:
            if min(p[0], p[third], p[7]) < 0.03 * total:
                continue
            score = (p[0] + 0.8*p[third] + 0.9*p[7] + 0.4*(p[2]+p[5]+p[sixth]+p[seventh])) / total
            if score >= 0.5:
                ranked.append((score, name + " " + mode))
    return [{"key": k, "fit": round(s, 3)} for s, k in sorted(ranked, reverse=True)[:2]]


def analyze(src, seconds):
    rate, channels, width = src.getframerate(), src.getnchannels(), src.getsampwidth()
    if not 1 <= seconds <= 300:
        raise ValueError("Use an analysis duration between 1 and 300 seconds")
    frames = min(seconds * rate, src.getnframes())
    hop = round(rate / 100)
    peak, envelope = 0, []
    previous = [0] * channels
    for pos in range(0, frames, hop):
        block = samples(read_pcm(src, min(frames - pos, hop)), width)
        peak = max(peak, max(block), -min(block))
        # A click over a sustained chord can disappear in the RMS envelope.
        # Compare adjacent samples within each channel to isolate sharp attacks.
        edge = max(abs(a - b) for a, b in zip(previous, block))
        inner = max((abs(a - b) for a, b in zip(block, block[channels:])), default=0)
        envelope.append(max(edge, inner))
        previous = block[-channels:]
    # Bound spectral work on long recordings. Keep the loudest channel of each
    # sampled window so that stereo signals in opposite phase do not cancel.
    size = min(32768, 2 ** int(math.log2(min(frames, rate / 3))))
    bins, chroma = {}, [0.0] * 12
    windows = min(24, frames // size) if peak and size >= 256 else 0
    for j in range(windows):
        src.setpos(j * (frames - size) // max(1, windows - 1))
        block = samples(read_pcm(src, size), width)
        signal = max((block[c::channels] for c in range(channels)), key=lambda xs: sum(x*x for x in xs))
        peaks = sorted(spectrum(signal, rate), reverse=True)[:8]
        for weight, freq in peaks:
            if weight < 0.08 * peaks[0][0]:
                continue
            slot = round(freq * size / rate)
            energy, hz = bins.get(slot, (0, 0))
            bins[slot] = energy + weight, hz + freq * weight
            if 65 <= freq <= 1800:
                note = round(69 + 12 * math.log2(freq / 440))
                chroma[note % 12] += weight
    return {
        "sample_rate_hz": rate, "channels": channels, "sample_bits": width * 8,
        "frames": src.getnframes(), "duration_s": src.getnframes() / rate,
        "analyzed_frames": frames, "spectral_windows": windows,
        "peak_dbfs": round(20 * math.log10(peak / (1 << (width * 8 - 1))), 3) if peak else None,
        "peaks_hz": [round(hz / weight, 2) for weight, hz in sorted(bins.values(), reverse=True)[:8]],
        "tempo": tempo(envelope, rate / hop), "key_candidates": key_candidates(chroma),
    }


PPQ = 480


def integer(value, low, high, field):
    if type(value) is not int or not low <= value <= high:
        raise ValueError(f"{field} must be an integer from {low} through {high}")
    return value


def ticks(value):
    if type(value) not in (int, float) or not 0 <= value <= 500000:
        raise ValueError("Note times must be nonnegative quarter-note counts")
    return round(value * PPQ)


def read_score(source):
    if source.stat().st_size > 2_000_000:
        raise ValueError("Score exceeds 2 MB")
    score = json.loads(source.read_text(encoding="utf-8"))
    if not isinstance(score, dict) or set(score) != {"bpm", "tracks"}:
        raise ValueError("Expected bpm and tracks")
    bpm = score["bpm"]
    if type(bpm) not in (int, float) or not 20 <= bpm <= 400:
        raise ValueError("Use a tempo of 20 to 400 BPM")
    if not isinstance(score["tracks"], list) or not 1 <= len(score["tracks"]) <= 16:
        raise ValueError("Supply 1 to 16 tracks")
    parts, channels, end = [], set(), 0
    for part in score["tracks"]:
        if not isinstance(part, dict) or set(part) - {"name", "channel", "program", "notes"}:
            raise ValueError("Use name, channel, optional program and notes for every track")
        name, notes = part.get("name"), part.get("notes")
        if not isinstance(name, str) or not name.strip() or len(name) > 120 or not isinstance(notes, list) or not notes:
            raise ValueError("Every track needs a name and a nonempty notes array")
        channel = integer(part.get("channel"), 1, 16, "channel") - 1
        if channel in channels:
            raise ValueError("Use a distinct channel per track")
        channels.add(channel)
        program = integer(part["program"], 0, 127, "program") if "program" in part else None
        events = []
        for note in notes:
            if not isinstance(note, list) or len(note) != 4:
                raise ValueError("Each note requires start, duration, pitch and velocity")
            start, length = ticks(note[0]), ticks(note[1])
            if not length or start + length > 0x0FFFFFFF:
                raise ValueError("Note duration must occupy at least one tick and fit the MIDI timeline")
            events.append((start, length, integer(note[2], 0, 127, "pitch"), integer(note[3], 1, 127, "velocity")))
        active_until = {}
        events.sort()
        for start, length, pitch, velocity in events:
            if start < active_until.get(pitch, 0):
                raise ValueError("Overlapping notes at the same pitch and channel")
            active_until[pitch] = start + length
            end = max(end, start + length)
        parts.append((name, channel, program, events))
    return bpm, parts, end


def write_midi(source, destination):
    bpm, parts, end = read_score(source)
    conductor = midi.MidiTrack("Tempo")
    conductor.add_event(0, midi.set_tempo_meta(bpm))
    conductor.add_event(0, midi.time_signature_meta())
    tracks, count = [conductor], 0
    for name, channel, program, events in parts:
        track = midi.MidiTrack(name)
        if program is not None:
            track.add_event(0, midi.program_change(channel, program))
        for start, length, pitch, velocity in events:
            track.add_event(start, midi.note_on(channel, pitch, velocity), priority=2)
            track.add_event(start + length, midi.note_off(channel, pitch), priority=1)
            count += 1
        tracks.append(track)
    # Use the upstream encoder with exclusive output creation for every artifact.
    data = b"MThd" + struct.pack(">IHHH", 6, 1, len(tracks), PPQ) + b"".join(track.to_bytes() for track in tracks)
    with new_file(destination, ".mid") as stream:
        stream.write(data)
    return {"bpm": bpm, "tracks": len(parts), "notes": count, "end_tick": end, "ppq": PPQ}


RATE = 48000


def voice(pitch, channel, program, size, seed):
    """Simple audition voices. Channel ten uses deterministic percussion."""
    if channel == 9:
        noise = random.Random(seed).random
        last = 0.0
        for i in range(size):
            t = i / RATE
            if pitch in (35, 36):
                phase = math.tau * (52*t + 2.8*(1-math.exp(-45*t)))
                yield math.sin(phase) * math.exp(-12*t)
            elif pitch in (38, 40):
                yield (0.55*math.sin(math.tau*186*t) + 0.45*(2*noise()-1)) * math.exp(-19*t)
            else:
                value = noise()
                yield (value - last) * math.exp(-(11 if pitch == 46 else 45)*t)
                last = value
        return
    hz = 440 * 2 ** ((pitch - 69) / 12)
    step = math.tau * hz / RATE
    bass = 32 <= (program or 0) <= 39
    second = (0.22 if bass else 0.15) if 2*hz < RATE/2 else 0
    third = (0.08 if bass else 0.12) if 3*hz < RATE/2 else 0
    for i in range(size):
        phase = step * i
        tone = math.sin(phase) + second*math.sin(2*phase) + third*math.sin(3*phase)
        yield tone * (0.38 + 0.62*math.exp(-i/(RATE*(0.6 if bass else 0.32)))) / (1 + second + third)


def stereo_pcm(mono, pan, track_count):
    # Independent headroom per part keeps every other stem bit-identical when
    # one instrument changes. Sum the quantized stems so a dry remix is exact.
    gain = 28672 // track_count
    left = gain * min(1.0, 1-pan)
    right = gain * min(1.0, 1+pan)
    pcm = array("h", [0]) * (2 * len(mono))
    for i, sample in enumerate(mono):
        if sample:
            # Keep loud chords bounded locally. A gain computed from the
            # whole track would also alter bars outside an edited phrase.
            if abs(sample) > 0.75:
                sample = math.copysign(0.75 + 0.25*math.tanh(4*(abs(sample)-0.75)), sample)
            pcm[2*i] = round(sample*left)
            pcm[2*i+1] = round(sample*right)
    return pcm


def write_wav(stream, pcm):
    if sys.byteorder == "big":
        pcm.byteswap()
    with wave.open(stream, "wb") as out:
        out.setparams((2, 2, RATE, len(pcm)//2, "NONE", ""))
        out.writeframes(pcm.tobytes())


@contextmanager
def new_folder(folder):
    folder.mkdir(mode=0o700)
    try:
        yield
    except BaseException:
        folder.rmdir()
        raise


def render(source, destination, bars, stems):
    bpm, parts, end = read_score(source)
    if bars is not None:
        if bars <= 0 or bars*4*PPQ < end:
            raise ValueError("The bar count must be positive and include every note")
        end = bars*4*PPQ
    # Use the same integer microseconds per quarter as the MIDI encoder. Map
    # absolute positions so fractional frames never accumulate across notes.
    micros = round(60_000_000 / bpm)

    def frame(tick):
        return round(tick * micros * RATE / (PPQ * 1_000_000))

    duration = sum(n for _, _, _, events in parts for _, n, _, _ in events)
    if end * micros > 120_000_000 * PPQ or duration * micros > 600_000_000 * PPQ:
        raise ValueError("Preview limit is 120 seconds and 600 summed note-seconds")
    frames = frame(end)
    files = []
    with ExitStack() as stack:
        output = stack.enter_context(new_file(destination, ".wav"))
        if stems:
            stack.enter_context(new_folder(stems))
        mix = array("h", [0]) * (2 * frames)
        for name, channel, program, events in parts:
            mono = array("f", [0.0]) * frames
            for tick, length, pitch, velocity in events:
                start = frame(tick)
                n = frame(tick + length) - start
                attack = min(36 if channel == 9 else 192, n//3)
                release = min(720, n//3)
                sound = voice(pitch, channel, program, n, tick * 128 + pitch)
                for i, value in enumerate(sound):
                    env = min(1.0, i / attack, (n-i-1) / release)
                    mono[start+i] += value * env * velocity / 127
            pan = 0 if channel == 9 or 32 <= (program or 0) <= 39 else (0.16 if channel % 2 else -0.16)
            pcm = stereo_pcm(mono, pan, len(parts))
            for i, value in enumerate(pcm):
                if value:
                    mix[i] += value
            if stems:
                path = stems / f"ch-{channel+1:02d}.wav"
                write_wav(stack.enter_context(new_file(path, ".wav")), pcm)
                files.append({"track": name, "file": path.name})
        write_wav(output, mix)
    return {"frames": frames, "sample_rate_hz": RATE, "channels": 2, "stems": files}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    for name in ("analyze", "cut", "midi", "render"):
        sub = commands.add_parser(name)
        sub.add_argument("source", type=Path)
        if name == "analyze":
            sub.add_argument("--seconds", type=int, default=60)
        else:
            sub.add_argument("destination", type=Path)
        if name == "cut":
            sub.add_argument("--start-frame", type=int, required=True)
            sub.add_argument("--frames", type=int, required=True)
        if name == "render":
            sub.add_argument("--bars", type=int, help="length in complete 4/4 bars")
            sub.add_argument("--stems", type=Path, help="new directory for aligned WAV parts")
    args = parser.parse_args()
    if args.action == "render":
        return render(args.source, args.destination, args.bars, args.stems)
    if args.action == "midi":
        return write_midi(args.source, args.destination)
    with wave.open(str(args.source), "rb") as src:
        rate, frames = src.getframerate(), src.getnframes()
        if not 1000 <= rate <= 384000 or not 1 <= src.getnchannels() <= 8 or not frames:
            raise ValueError("Expected nonempty PCM WAV with 1 to 8 channels and 1 to 384 kHz sample rate")
        src.setpos(frames - 1)
        read_pcm(src, 1)
        src.rewind()
        if args.action == "cut":
            return cut(src, args.start_frame, args.frames, args.destination)
        return analyze(src, args.seconds)


if __name__ == "__main__":
    try:
        print(json.dumps(main(), allow_nan=False))
    except (OSError, EOFError, ValueError, wave.Error, struct.error, RecursionError) as error:
        print(json.dumps({"error": str(error) or "Incomplete input"}), file=sys.stderr)
        sys.exit(1)
