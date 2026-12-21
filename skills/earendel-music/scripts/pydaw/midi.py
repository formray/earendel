import struct

NOTE_OFF = 0x80
NOTE_ON = 0x90
CONTROL_CHANGE = 0xB0
PROGRAM_CHANGE = 0xC0

META_EVENT = 0xFF
META_TRACK_NAME = 0x03
META_TEMPO = 0x51
META_TIME_SIGNATURE = 0x58
META_END_OF_TRACK = 0x2F


def write_vlq(value: int) -> bytes:
    """Encode an int as an SMF variable-length quantity."""
    if value < 0:
        raise ValueError(f"VLQ cannot encode negative value: {value}")
    groups = [value & 0x7F]
    value >>= 7
    while value:
        groups.append((value & 0x7F) | 0x80)
        value >>= 7
    return bytes(reversed(groups))


def note_on(channel: int, note: int, velocity: int) -> bytes:
    return bytes([NOTE_ON | channel, note, velocity])


def note_off(channel: int, note: int, velocity: int = 64) -> bytes:
    return bytes([NOTE_OFF | channel, note, velocity])


def program_change(channel: int, program: int) -> bytes:
    return bytes([PROGRAM_CHANGE | channel, program])


def control_change(channel: int, controller: int, value: int) -> bytes:
    return bytes([CONTROL_CHANGE | channel, controller, value])


def track_name_meta(name: str) -> bytes:
    name_bytes = name.encode("utf-8")
    return bytes([META_EVENT, META_TRACK_NAME]) + write_vlq(len(name_bytes)) + name_bytes


def set_tempo_meta(bpm: float) -> bytes:
    microseconds_per_quarter = round(60_000_000 / bpm)
    return bytes([META_EVENT, META_TEMPO, 0x03]) + microseconds_per_quarter.to_bytes(3, "big")


def time_signature_meta(numerator: int = 4, denominator: int = 4,
                         clocks_per_click: int = 24, notated_32nds: int = 8) -> bytes:
    denominator_power = denominator.bit_length() - 1
    return bytes([META_EVENT, META_TIME_SIGNATURE, 0x04,
                  numerator, denominator_power, clocks_per_click, notated_32nds])


def end_of_track_meta() -> bytes:
    return bytes([META_EVENT, META_END_OF_TRACK, 0x00])


class MidiTrack:
    def __init__(self, name: str):
        self.name = name
        self._events: list[tuple[int, int, bytes]] = []

    def add_event(self, abs_tick: int, data: bytes, priority: int = 0) -> None:
        self._events.append((abs_tick, priority, data))

    def to_bytes(self) -> bytes:
        events = [(0, 0, track_name_meta(self.name))] + self._events
        events.sort(key=lambda e: (e[0], e[1]))

        body = bytearray()
        last_tick = 0
        for abs_tick, _priority, data in events:
            body += write_vlq(abs_tick - last_tick)
            body += data
            last_tick = abs_tick
        body += write_vlq(0)
        body += end_of_track_meta()

        return b"MTrk" + struct.pack(">I", len(body)) + bytes(body)


def write_smf(path: str, ppq: int, tracks: list[MidiTrack], format_type: int = 1) -> None:
    header = b"MThd" + struct.pack(">IHHH", 6, format_type, len(tracks), ppq)
    with open(path, "wb") as f:
        f.write(header)
        for track in tracks:
            f.write(track.to_bytes())
