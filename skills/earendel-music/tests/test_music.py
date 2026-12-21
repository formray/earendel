"""Black-box checks with hand-packed RIFF fixtures and an independent SMF parser."""
from array import array
import json
import math
from pathlib import Path
import random
import struct
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "music.py"


def pcm_file(path, data, channels=1, rate=48000, width=2):
    align = channels * width
    header = struct.pack("<4sI4s4sIHHIIHH4sI", b"RIFF", 36+len(data), b"WAVE", b"fmt ", 16, 1, channels,
                         rate, align*rate, align, width*8, b"data", len(data))
    path.write_bytes(header + data)


def stereo_fixture(hz, bpm=None):
    """16 s of opposite-phase channels plus optional left transient pulses."""
    unit = bytearray()
    for i in range(48000):
        x = round(6500 * sum(math.sin(math.tau*f*i/48000) for f in hz))
        unit.extend(struct.pack("<hh", x, -x))
    data = unit * 16
    if bpm:
        for i in range(0, 48000*16, round(60*48000/bpm)):
            for frame in range(i, i+96):
                struct.pack_into("<h", data, frame*4, 30000)
    return data


def decode_midi(data):
    def variable():
        nonlocal pos
        value = 0
        for _ in range(4):
            byte = data[pos]
            pos += 1
            value = (value << 7) + (byte & 127)
            if byte < 128:
                return value
        raise AssertionError("Invalid variable length")

    assert data[:10] == b"MThd\0\0\0\6\0\1"
    count, ppq = struct.unpack_from(">HH", data, 10)
    tracks = []
    pos = 14
    for _ in range(count):
        assert data[pos:pos+4] == b"MTrk"
        end = pos + 8 + struct.unpack_from(">I", data, pos+4)[0]
        pos += 8
        events = []
        time = 0
        while pos < end:
            time += variable()
            if data[pos] == 255:
                kind = data[pos+1]
                pos += 2
                n = variable()
                events.append((time, "meta", kind, data[pos:pos+n]))
            else:
                n = 2 if data[pos] >> 4 == 12 else 3
                events.append((time, *data[pos:pos+n]))
            pos += n
        assert pos == end and events[-1][1:] == ("meta", 47, b"")
        tracks.append(events)
    assert pos == len(data)
    return ppq, tracks


class Music(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.source = self.root / "source.wav"

    def cli(self, *args, error=False):
        result = subprocess.run([sys.executable, "-B", str(SCRIPT), *map(str, args)], cwd=self.root,
                                text=True, capture_output=True, timeout=25)
        if error:
            self.assertEqual(result.returncode, 1, result.stdout)
            self.assertIn("error", json.loads(result.stderr))
        else:
            self.assertEqual(result.returncode, 0, result.stderr)
            return json.loads(result.stdout)

    def test_tone_without_beat_or_key(self):
        pcm_file(self.source, stereo_fixture([440]), channels=2)
        r = self.cli("analyze", self.source, "--seconds", 3)
        self.assertEqual((r["frames"], r["analyzed_frames"], r["channels"]), (768000, 144000, 2))
        self.assertAlmostEqual(r["peaks_hz"][0], 440, delta=0.5)
        self.assertIsNone(r["tempo"])
        self.assertFalse(r["key_candidates"])

    def test_click_track_and_tonality(self):
        for hz, bpm, key in [([], 120, None), ([261.63, 329.63, 392], 120, "C major"), ([220, 261.63, 329.63], 90, "A minor")]:
            with self.subTest(bpm=bpm, key=key):
                pcm_file(self.source, stereo_fixture(hz, bpm), channels=2)
                r = self.cli("analyze", self.source)
                self.assertAlmostEqual(r["tempo"]["bpm"], bpm, delta=0.7)
                self.assertEqual(next((c["key"] for c in r["key_candidates"]), None), key)

    def test_fractional_beat_spacing_and_broadband_noise(self):
        for rate, bpm in [(44100, 160), (48000, 127.5)]:
            # Single-frame clicks are independent of the block boundaries.
            pcm = bytearray(12 * rate * 2)
            for i in range(0, len(pcm)//2, round(60*rate/bpm)):
                struct.pack_into("<h", pcm, i*2, 20000)
            pcm_file(self.source, pcm, rate=rate)
            r = self.cli("analyze", self.source)
            self.assertAlmostEqual(r["tempo"]["bpm"], bpm, delta=0.25)
            self.assertEqual(r["key_candidates"], [])
        pcm_file(self.source, random.Random(822).randbytes(48000 * 6))
        noise = self.cli("analyze", self.source)
        self.assertIsNone(noise["tempo"])
        self.assertEqual(noise["key_candidates"], [])

    def test_silence(self):
        for width in range(1, 5):
            pcm_file(self.source, (b"\x80" if width == 1 else bytes(width)) * 48000, width=width)
            r = self.cli("analyze", self.source)
            for key in ["peaks_hz", "key_candidates", "peak_dbfs", "tempo"]:
                self.assertFalse(r[key], key)

    def test_sample_range_keeps_both_channels_and_bit_depth(self):
        for width in range(1, 5):
            with self.subTest(width=width):
                pcm = bytes(range(256)) * 1024 * width
                pcm_file(self.source, pcm, channels=2, rate=44100, width=width)
                original = self.source.read_bytes()
                out = self.root / f"{width}.wav"
                self.cli("cut", self.source, out, "--start-frame", 183, "--frames", 81027)
                self.assertEqual(self.source.read_bytes(), original)
                raw = out.read_bytes()
                self.assertEqual(raw[:4], b"RIFF")
                self.assertEqual(raw[8:40], original[8:40])
                self.assertEqual(raw[44:], pcm[183*width*2:(183+81027)*width*2])

    def test_reject_bad_inputs_and_overwriting(self):
        pcm_file(self.source, b"\x01\x02" * 100)
        original = self.source.read_bytes()
        dest = self.root / "dest.wav"
        for start, n in [(-1, 2), (0, 0), (95, 10)]:
            self.cli("cut", self.source, dest, "--start-frame", start, "--frames", n, error=True)
            self.assertFalse(dest.exists())
        self.cli("cut", self.source, self.source, "--start-frame", 0, "--frames", 1, error=True)
        self.assertEqual(self.source.read_bytes(), original)
        self.source.write_bytes(original[:-4])
        self.cli("analyze", self.source, error=True)
        self.cli("cut", self.source, dest, "--start-frame", 0, "--frames", 1, error=True)
        self.assertFalse(dest.exists())

    def test_midi_edit_only_changes_requested_track(self):
        bass = {"name":"Bass", "channel":1, "program":33, "notes":[[1, 0.5, 36, 90], [0, 1, 36, 80]]}
        kit = {"name":"Drums", "channel":10, "notes":[[0, 0.125, 36, 110], [31, 1, 38, 99]]}
        score = self.root / "score.json"
        def render(name):
            score.write_text(json.dumps({"bpm":120, "tracks":[bass, kit]}))
            path = self.root / name
            result = self.cli("midi", score, path)
            self.assertEqual(result["end_tick"], 32*480)
            return decode_midi(path.read_bytes())
        ppq, before = render("before.mid")
        self.assertEqual((ppq, len(before)), (480, 3))
        self.assertIn((0, "meta", 81, (500000).to_bytes(3, "big")), before[0])
        self.assertEqual(before[1][1:-1], [(0, 192, 33), (0, 144, 36, 80), (480, 128, 36, 64),
                                          (480, 144, 36, 90), (720, 128, 36, 64)])
        self.assertEqual(before[2][1:-1], [(0, 153, 36, 110), (60, 137, 36, 64),
                                          (14880, 153, 38, 99), (15360, 137, 38, 64)])
        bass["notes"][0][2] = 42
        _, after = render("after.mid")
        self.assertEqual(before[0], after[0])
        self.assertEqual(before[2], after[2])
        self.assertIn((480, 144, 42, 90), after[1])
        self.cli("midi", score, self.root / "before.mid", error=True)
        self.assertEqual(decode_midi((self.root / "before.mid").read_bytes())[1], before)

    def test_eight_bar_preview_and_aligned_stems(self):
        score = self.root / "parts.json"
        keys = {"name":"Keys", "channel":1, "program":4, "notes":[[0, 1, 69, 92], [1, 1, 64, 81]]}
        kit = {"name":"Drums", "channel":10, "notes":[[4, 0.5, 36, 112], [31, 0.25, 42, 87]]}
        def render(name):
            score.write_text(json.dumps({"bpm":120, "tracks":[keys, kit]}))
            path = self.root / (name + ".wav")
            folder = self.root / name
            result = self.cli("render", score, path, "--bars", 8, "--stems", folder)
            self.assertEqual(result["frames"], 768000)
            def pcm(wav):
                data = wav.read_bytes()
                self.assertEqual(data[:4], b"RIFF")
                self.assertEqual(struct.unpack_from("<HHIIHH", data, 20), (1, 2, 48000, 192000, 4, 16))
                self.assertEqual(data[36:40], b"data")
                self.assertEqual(len(data), 44 + 768000 * 4)
                frames = array("h", data[44:])
                if sys.byteorder == "big":
                    frames.byteswap()
                return frames
            return pcm(path), pcm(folder / "ch-01.wav"), pcm(folder / "ch-10.wav")

        mix, a, b = render("original")
        self.assertGreater(max(a), 0)
        self.assertGreater(max(b), 0)
        self.assertLess(max(map(abs, mix)), 32767)
        self.assertTrue(all(x+y == z for x,y,z in zip(a,b,mix)))
        self.assertFalse(any(b[:96000*2]))
        self.assertTrue(any(b[96000*2:96100*2]))
        self.assertFalse(any(mix[750000*2:]))
        left = a[:24000*2:2]
        crossings = sum(x <= 0 < y for x,y in zip(left, left[1:]))
        self.assertAlmostEqual(crossings / 0.5, 440, delta=2)
        keys["notes"][0][2] = 67
        revised, a2, b2 = render("revised")
        self.assertNotEqual(a, a2)
        self.assertEqual(b, b2)
        self.assertEqual(mix[24000*2:], revised[24000*2:])

    def test_edit_loud_chord_preserves_other_bars(self):
        score = self.root / "volume.json"
        def excerpt(volume):
            path = self.root / f"{volume}.wav"
            events = [[0, 0.5, 48, 77]] + [[4, 1, n, volume] for n in (48, 52, 55, 60, 64, 67)]
            part = {"name":"Keys", "channel":5, "notes":events}
            score.write_text(json.dumps({"bpm":120, "tracks":[part]}))
            self.cli("render", score, path)
            return path.read_bytes()[44:]
        loud, soft = excerpt(125), excerpt(49)
        offset = 96000 * 4
        self.assertTrue(loud[:offset] == soft[:offset])
        self.assertTrue(loud[offset:] != soft[offset:])

    def test_preview_rejects_truncation_and_output_collisions(self):
        score = self.root / "chord.json"
        part = {"name":"../escape", "channel":3, "notes":[[4, 1, 48, 80]]}
        score.write_text(json.dumps({"bpm":120, "tracks":[part]}))
        out = self.root / "new.wav"
        stems = self.root / "stems"
        self.cli("render", score, out, "--bars", 1, "--stems", stems, error=True)
        self.assertFalse(stems.exists() or out.exists())
        self.cli("render", score, out, "--bars", 1000000, error=True)
        self.assertFalse(out.exists())
        stems.mkdir()
        (stems / "ch-03.wav").write_bytes(b"untouched")
        self.cli("render", score, out, "--stems", stems, error=True)
        self.assertEqual((stems / "ch-03.wav").read_bytes(), b"untouched")
        self.assertFalse(out.exists())
        out.write_bytes(b"untouched")
        self.cli("render", score, out, "--stems", self.root / "other", error=True)
        self.assertEqual(out.read_bytes(), b"untouched")
        self.assertFalse((self.root / "other").exists())

    def test_midi_invalid_notes_or_channel_collisions_never_create_output(self):
        good = {"name":"Part", "channel":1, "notes":[[0, 1, 60, 90]]}
        score = self.root / "score.json"
        dest = self.root / "bad.mid"
        for tracks in [[good,good], [dict(good, notes=[[0, 1, 60, 90], [0.5, 1, 60, 72]])],
                       [dict(good, notes=[[0, 1, 96, 0]])], [dict(good, notes=[[0, 0, 52, 90]])],
                       [dict(good, channel=17)], [dict(good, notes=[[0, 1, 128, 90]])]]:
            score.write_text(json.dumps({"bpm":120, "tracks":tracks}))
            self.cli("midi", score, dest, error=True)
            self.assertFalse(dest.exists())


if __name__ == "__main__":
    unittest.main()
