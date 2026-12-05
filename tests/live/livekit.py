"""The live suite's harness: the Swift driver, the app's own logs, the report.

Everything here acts on one running Earendel.app through its pid (accessibility and key events
posted to that pid) and reads back what the app wrote. Nothing moves the pointer or types on the
person's keyboard; the one exception, a HID key for the Quick Entry hot key, exists only behind
--hid-hotkey (see README.md).
"""

from __future__ import annotations

import json
import math
import os
import re
import select
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOL = Path(__file__).resolve().parent / ".build" / "live"
SUPPORT = Path.home() / "Library" / "Application Support" / "Earendel"
EVENTS = SUPPORT / "RuntimeDiagnostics" / "events.jsonl"
ENGINE_LOG = SUPPORT / "engine.log"
EGRESS = SUPPORT / "cloud-egress.jsonl"
BUNDLE = "com.formray.earendel"
TEST_PREFIX = "[prova]"

KEY_RETURN, KEY_ESCAPE, KEY_DELETE, KEY_TAB = 36, 53, 51, 48
KEY_A, KEY_C, KEY_G, KEY_N, KEY_W = 0, 8, 5, 45, 13


class Blocked(Exception):
    """The suite could not drive the app here (an element missing, a sheet not shown): no verdict."""


class Unseen(Blocked):
    """The host recorded the request and its end in events.jsonl, but the suite did not see it in
    time: a fault of the suite's reading, not of the app."""


class PersonBack(Exception):
    """--foreground only: someone touched the keyboard or the mouse; the foreground part stops."""


class Skipped(Exception):
    """The scenario does not apply to this run (a flag not given, no cloud model, budget)."""


# --- English texts of the native windows ------------------------------------------------------

def _english_table() -> dict[str, str]:
    """The app's English texts: the native windows' (Localizable.strings) over the chat page's own
    (Loader.strings, loader.js t(): the reasoning menu, the composer's controls)."""
    table: dict[str, str] = {}
    # The chat page's Italian table (loader.js `IT`, English → Italian) read backwards: the English
    # labels Open WebUI shows when Earendel runs in English («Selected model: …», «Remove file»).
    # The first English key of an Italian text wins; the .strings files below override it.
    loader = ROOT / "packaging" / "loader.js"
    if loader.is_file():
        text = loader.read_text()
        start = text.find("  var IT = {")
        end = text.find("\n  };", start)
        if start >= 0 and end > start:
            for m in re.finditer(r'^\s*"((?:[^"\\]|\\.)*)":\s*"((?:[^"\\]|\\.)*)",?\s*$', text[start:end], re.M):
                english, italian = m.group(1), m.group(2)
                if english != italian and not re.search(r"[àèéìòù’]", english):
                    table.setdefault(italian, english)
    for name in ("Loader.strings", "Localizable.strings"):
        path = ROOT / "packaging" / "en.lproj" / name
        if path.is_file():
            for m in re.finditer(r'^"((?:[^"\\]|\\.)*)"\s*=\s*"((?:[^"\\]|\\.)*)";', path.read_text(), re.M):
                table[m.group(1).replace('\\"', '"')] = m.group(2).replace('\\"', '"')
    return table


ENGLISH = _english_table()


# --- the driver -------------------------------------------------------------------------------

@dataclass(frozen=True)
class Rect:
    """A frame in global screen points: origin at the top left of the main display, y negative on a
    display above it (accessibility and CGEvent share this space; AppKit's NSScreen does not)."""
    x: float
    y: float
    w: float
    h: float

    def point(self, fx: float = 0.5, fy: float = 0.5) -> tuple[float, float]:
        """A point inside by fractions of the size: (0.5, 0.5) is the middle."""
        return self.x + self.w * fx, self.y + self.h * fy

    @property
    def center(self) -> tuple[float, float]:
        return self.point()

    def contains(self, p: tuple[float, float]) -> bool:
        return self.x <= p[0] < self.x + self.w and self.y <= p[1] < self.y + self.h


def parse_rect(text: str) -> Rect | None:
    nums = text.split()
    try:
        return Rect(*map(float, nums)) if len(nums) == 4 else None
    except ValueError:
        return None


def on_displays(p: tuple[float, float], displays: list[Rect]) -> bool:
    return any(d.contains(p) for d in displays)


def drag_path(x1: float, y1: float, x2: float, y2: float, step: float = 8) -> list[tuple[float, float]]:
    """The points of a drag: the start, steps of at most `step` points on the straight line, the
    end exactly; at least four moves, so a view that tracks leftMouseDragged sees the motion."""
    n = max(4, int(math.ceil(math.hypot(x2 - x1, y2 - y1) / step)))
    return [(x1 + (x2 - x1) * i / n, y1 + (y2 - y1) * i / n) for i in range(n + 1)]


MODIFIERS = {"shift": "shift", "cmd": "cmd", "command": "cmd", "alt": "opt", "opt": "opt", "option": "opt", "ctrl": "ctrl"}


def mods_arg(modifiers: str) -> str:
    """"shift|cmd|alt" (or commas) → the driver's "shift,cmd,opt"."""
    parts = [m for m in re.split(r"[|,+ ]+", modifiers.lower()) if m]
    bad = [m for m in parts if m not in MODIFIERS]
    if bad:
        raise ValueError(f"unknown modifier {bad[0]!r}")
    return ",".join(dict.fromkeys(MODIFIERS[m] for m in parts))


@dataclass
class Driver:
    dry: bool = False
    trace: list[str] = field(default_factory=list)
    language: str = "it"
    foreground: bool = False  # --foreground: Earendel may come to the front (nobody at the Mac)
    _pid: int | None = None
    clock: object = time.monotonic  # injectable for tests
    own_input: list = field(default_factory=list)  # clock times of the suite's own posted events
    GRACE_S = 3.0  # an input this soon after one of the suite's own events is taken as its echo
    lookups: list = field(default_factory=list)  # (command, ms, exit code) since the last reset()
    _displays: list | None = None  # the displays' bounds, read once
    _proc: object = None  # the `live serve` process: one for the run, its element cache inside

    def L(self, italian: str) -> str:
        """The text the app shows now (packaging/en.lproj and the chat's table when Earendel runs in
        English). A beginning of a longer text («[Shell terminata.», «Modello scelto:») becomes the
        same beginning of its English text: the part up to the same word count."""
        if self.language != "en":
            return italian
        if italian in ENGLISH:
            return ENGLISH[italian]
        bare = lambda t: t.replace("\\r", "").replace("\\n", "").strip()
        head = bare(italian)
        if len(head) >= 4:
            for key, english in ENGLISH.items():
                if bare(key).startswith(head):
                    return " ".join(bare(english).split(" ")[:len(head.split(" "))])
        return italian

    # processes

    @staticmethod
    def app_pids() -> list[int]:
        out = subprocess.run(["pgrep", "-x", "Earendel"], capture_output=True, text=True).stdout
        return [int(p) for p in out.split()]

    @staticmethod
    def count(process: str) -> int:
        out = subprocess.run(["pgrep", "-x", process], capture_output=True, text=True).stdout
        return len(out.split())

    @staticmethod
    def hosts() -> tuple[int, int]:
        """earendel-host processes: (serving, resident holds). One of each is normal."""
        out = subprocess.run(["ps", "-axo", "command="], capture_output=True, text=True).stdout
        rows = [l for l in out.splitlines() if re.search(r"/earendel-host( |$)", l)]
        holds = sum("resident hold" in l for l in rows)
        return len(rows) - holds, holds

    @staticmethod
    def ollama_processes() -> list[str]:
        out = subprocess.run(["ps", "-axo", "pid=,comm="], capture_output=True, text=True).stdout
        return [l.strip() for l in out.splitlines() if re.search(r"(^|/)ollama( |$)|Ollama\.app", l, re.I)]

    @property
    def pid(self) -> int:
        if self.dry:
            return self._pid or 0
        pids = self.app_pids()
        if self._pid not in pids:
            self._pid = pids[0] if len(pids) == 1 else None
        if self._pid is None:
            raise Blocked(f"Earendel is not running as one copy (pids: {pids})")
        return self._pid

    def forget_pid(self) -> None:
        self._pid = None

    # the Swift tool

    def run(self, *args: str, pid: bool = True, quiet: bool = False) -> tuple[int, str]:
        if args[0] in ("key", "type", "hidkey", "hidchord", "click", "dclick", "rclick", "mclick", "drag", "activate", "press", "focus",
                       "set", "raise", "menu"):
            self.own_input.append(self.clock())
        argv = [args[0]] + ([str(self.pid)] if pid else []) + [str(a) for a in args[1:]]
        shown = " ".join(argv)
        if not quiet:
            self.trace.append(shown)
        if self.dry:
            return 0, ""
        if self._proc is None or self._proc.poll() is not None:
            self._proc = subprocess.Popen([str(TOOL), "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                          text=True, bufsize=1)
        self._proc.stdin.write(json.dumps(argv) + "\n")
        self._proc.stdin.flush()
        ready, _, _ = select.select([self._proc.stdout], [], [], 60)
        if not ready:
            self._proc.kill()
            self._proc = None
            self.lookups.append((shown, 60000.0, 4))
            return 4, f"no answer in 60 s: {shown}"
        reply = json.loads(self._proc.stdout.readline() or '{"code": 4, "out": "the driver exited", "ms": 0}')
        self.lookups.append((shown, reply["ms"], reply["code"]))
        named = "--window" in args or (args and args[0] in ("winattr", "winbutton") and len(args) > 1)
        if reply["code"] == 3 and named and str(reply["out"]).startswith("no window"):
            # The work window names its session first («[prova] … / Earendel», since 0.4.0) and the tool
            # matches titles exactly: «Earendel» alone found no window, and every chat read came back
            # empty (gate runs on b17 and 0.5.0, 2026-12-05). Asked again with the real title.
            # «winattr» and «winbutton» take the window as their first argument.
            at = args.index("--window") + 1 if "--window" in args else 1
            real = self._title(str(args[at]))
            if real != args[at]:
                return self.run(*args[:at], real, *args[at + 1:], pid=pid, quiet=quiet)
        return reply["code"], reply["out"].strip()

    def _title(self, window: str) -> str:
        """The open window whose title is `window` or ends with « / `window`»; else `window`."""
        titles = self.windows()
        return next((t for t in titles if t == window or t.endswith(" / " + window)), window)

    def reset(self) -> None:
        """A new scenario: the driver forgets its cached elements, the lookup log starts again."""
        if not self.dry and self._proc is not None:
            self.run("reset", pid=False, quiet=True)
        self.lookups = []

    def close(self) -> None:
        if self._proc is not None:
            self._proc.stdin.close()
            self._proc.wait(timeout=10)
            self._proc.stdout.close()
            self._proc = None

    def _opts(self, window, sheet, web, within, nth) -> list[str]:
        o: list[str] = []
        if window is not None:
            o += ["--window", window]
        if sheet:
            o.append("--sheet")
        if web:
            o.append("--web")
        if within:
            o += ["--within", within]
        if nth != 1:
            o += ["--nth", str(nth)]
        return o

    def find(self, role: str, match: str, window=None, sheet=False, web=False, within=None, limit=None) -> list[dict]:
        """Matching elements as dicts: window, role, title, desc, value, help, dom, sheet, web."""
        extra = ["--limit", str(limit)] if limit else []
        code, out = self.run("find", role, match, "--json", *extra, *self._opts(window, sheet, web, within, 1), quiet=True)
        rows = []
        for l in out.splitlines() if code == 0 else []:
            try:
                rows.append(json.loads(l))
            except ValueError:
                pass
        return rows

    def exists(self, role: str, match: str, **kw) -> bool:
        return self.dry or bool(self.find(role, match, limit=1, **kw))

    def act(self, verb: str, role: str, match: str, *extra: str, window=None, sheet=False, web=False,
            within=None, nth=1, required: bool = True) -> bool:
        code, out = self.run(verb, role, match, *extra, *self._opts(window, sheet, web, within, nth))
        if code != 0 and required:
            raise Blocked(f"{verb} {role} {match!r}: {out}")
        return code == 0

    def press(self, role, match, **kw) -> bool:
        return self.act("press", role, match, **kw)

    def focus(self, role, match, **kw) -> bool:
        """Accessibility focus; in --foreground first a real click on the element, which is what
        Open WebUI's composer and the terminal answer to reliably (live run 2026-11-03)."""
        if self.foreground:
            where = {k: v for k, v in kw.items() if k != "required"}
            self.click_element(role, match, **where)
            if self.dry or self.focused(role, match, **where):
                return True
            # The click did not give it the focus (it landed elsewhere): accessibility, then check again.
            self.act("focus", role, match, **kw)
            return self.focused(role, match, **where)
        return self.act("focus", role, match, **kw)

    def focused(self, role, match, window=None, sheet=False, web=False, within=None, nth=1) -> bool:
        code, out = self.run("focused", role, match, *self._opts(window, sheet, web, within, nth), quiet=True)
        return code == 0 and out.strip() == "yes"

    # real pointer actions (--foreground only, the person away)

    def displays(self) -> list[Rect]:
        """The active displays' bounds in global points (cached: a run does not rearrange them)."""
        if self._displays is None:
            code, out = self.run("displays", pid=False, quiet=True)
            self._displays = [r for r in map(parse_rect, out.splitlines()) if r] if code == 0 else []
        return self._displays

    def frame(self, role, match, window=None, sheet=False, web=False, within=None, nth=1) -> Rect | None:
        """The element's frame in global points (AXPosition/AXSize); a stand-in frame when dry."""
        code, out = self.run("frame", role, match, *self._opts(window, sheet, web, within, nth), quiet=True)
        if self.dry:
            return Rect(100, 100, 200, 40)
        return parse_rect(out) if code == 0 else None

    def _pointer(self, command: str, *numbers: float, mods: str = "") -> bool:
        """One HID pointer action. Allowed only in --foreground, only while the person is away
        (checked before), and the person is checked again after it: an input the suite did not
        send stops the run (PersonBack). Points off every display are refused before anything moves."""
        if not self.foreground:
            raise Blocked(f"a pointer action ({command}) outside --foreground")
        self.front()
        self.watch()
        points = list(zip(numbers[::2], numbers[1::2]))
        if not self.dry:
            screens = self.displays()
            off = [p for p in points if screens and not on_displays(p, screens)]
            if off:
                raise Blocked(f"{command}: {off[0][0]:.0f} {off[0][1]:.0f} is on no display ({screens})")
        code, out = self.run(command, *[f"{n:.0f}" for n in numbers], *([mods] if mods else []), pid=False)
        self.mark_own()  # a drag lasts longer than the grace after its start
        time.sleep(0.3)
        self.watch()
        if code != 0 and not self.dry:
            raise Blocked(f"{command}: {out}")
        return True

    def click(self, x: float, y: float, modifiers: str = "") -> bool:
        """A left click at global points, with modifiers like "shift", "cmd|alt"."""
        return self._pointer("click", x, y, mods=mods_arg(modifiers))

    def double_click(self, x: float, y: float) -> bool:
        return self._pointer("dclick", x, y)

    def right_click(self, x: float, y: float) -> bool:
        return self._pointer("rclick", x, y)

    def middle_click(self, x: float, y: float) -> bool:
        return self._pointer("mclick", x, y)

    def scroll(self, x: float, y: float, lines: int) -> bool:
        """One scroll-wheel event at (x, y): positive lines scroll up (older text)."""
        return self._pointer("scroll", x, y, float(lines))

    def drag(self, x1: float, y1: float, x2: float, y2: float, step: float = 8) -> bool:
        """Button down at (x1, y1), moved in steps of at most `step` points, up at (x2, y2)."""
        return self._pointer("drag", *[n for p in drag_path(x1, y1, x2, y2, step) for n in p])

    def _at(self, role, match, fx=0.5, fy=0.5, **where) -> tuple[float, float] | None:
        f = self.frame(role, match, **where)
        return f.point(fx, fy) if f else None

    def click_element(self, role, match, window=None, sheet=False, web=False, within=None, nth=1,
                      modifiers: str = "", fx: float = 0.5, fy: float = 0.5) -> bool:
        """--foreground only: a real pointer click on the element (its middle unless fx/fy say);
        False when the element has no frame."""
        if not self.foreground:
            raise Blocked("a pointer click outside --foreground")
        at = self._at(role, match, fx, fy, window=window, sheet=sheet, web=web, within=within, nth=nth)
        return bool(at) and self.click(*at, modifiers=modifiers)

    def double_click_element(self, role, match, fx=0.5, fy=0.5, **where) -> bool:
        at = self._at(role, match, fx, fy, **where)
        return bool(at) and self.double_click(*at)

    def right_click_element(self, role, match, fx=0.5, fy=0.5, **where) -> bool:
        at = self._at(role, match, fx, fy, **where)
        return bool(at) and self.right_click(*at)

    def middle_click_element(self, role, match, fx=0.5, fy=0.5, **where) -> bool:
        at = self._at(role, match, fx, fy, **where)
        return bool(at) and self.middle_click(*at)

    def scroll_element(self, role, match, lines: int, fx=0.5, fy=0.5, **where) -> bool:
        at = self._at(role, match, fx, fy, **where)
        return bool(at) and self.scroll(*at, lines)

    def drag_element(self, role, match, dx: float, dy: float, fx=0.5, fy=0.5, **where) -> bool:
        """Drags from a point of the element (its middle by default) by (dx, dy) points."""
        at = self._at(role, match, fx, fy, **where)
        return bool(at) and self.drag(at[0], at[1], at[0] + dx, at[1] + dy)

    def front(self) -> None:
        """--foreground: Earendel in front before any HID event, so it lands in Earendel."""
        if self.foreground and not self.dry and not self.frontmost():
            self.activate()

    def set(self, role, match, value, **kw) -> bool:
        return self.act("set", role, match, value, **kw)

    def value(self, role, match, window=None, sheet=False, web=False, within=None) -> str:
        code, out = self.run("value", role, match, *self._opts(window, sheet, web, within, 1), quiet=True)
        return out if code == 0 else ""

    def texts(self, window=None, web=False, sheet=False, within=None) -> list[str]:
        code, out = self.run("texts", *self._opts(window, sheet, web, within, 1), quiet=True)
        return out.splitlines() if code == 0 else []

    def tree(self, window=None, web=False, sheet=False, within=None) -> str:
        return self.run("tree", *self._opts(window, sheet, web, within, 1), quiet=True)[1]

    def windows(self) -> list[str]:
        code, out = self.run("windows", quiet=True)
        return [l.split("\t")[0] for l in out.splitlines()] if code == 0 else []

    def raise_window(self, title: str) -> None:
        self.run("raise", title)

    def key(self, code: int, mods: str = "") -> None:
        """A key to Earendel: posted to its pid in background, a HID event in --foreground (Earendel
        in front), which is what reliably reaches the web view there (live run 2026-11-03)."""
        if self.foreground:
            self.front()
            self.run("hidkey", str(code), mods, pid=False)
        else:
            self.run("key", str(code), *([mods] if mods else []))
        time.sleep(0.15)

    def type(self, text: str) -> None:
        """Text to Earendel: Unicode key events to the pid in background; in --foreground the text on
        the pasteboard and a HID ⌘V (the pasteboard put back)."""
        if self.foreground:
            self.paste(text=text)
        else:
            self.run("type", text)
        time.sleep(0.3)

    def menu_bars(self) -> list[str]:
        code, out = self.run("menuitems", "*", quiet=True)
        return out.splitlines() if code == 0 else []

    def menu_items(self, bar: str) -> dict[str, bool]:
        code, out = self.run("menuitems", bar, quiet=True)
        items = {}
        for l in out.splitlines() if code == 0 else []:
            title, _, enabled = l.partition("\tenabled=")
            items[title] = enabled != "0"
        return items

    def menu(self, item: str, bar: str | None = None) -> None:
        """Presses a menu item by its title as the menu shows it now: exact first, then the same
        words with or without a trailing «…», in `bar` or in whichever menu holds it."""
        if self.dry:
            self.run("menu", bar or "?", item)
            return
        bars = self.menu_bars()
        if not bars:
            raise Blocked("Earendel's menu bar is not readable (the app is not answering accessibility)")
        bare = item.rstrip("…").strip()
        for exact in (True, False):
            for b in ([bar] if bar else []) + [x for x in bars if x != bar]:
                items = self.menu_items(b)
                title = item if exact and item in items else \
                    next((t for t in items if not exact and t.rstrip("…").strip() == bare), None)
                if title:
                    code, out = self.run("menu", b, title)
                    if code != 0:
                        raise Blocked(out)
                    time.sleep(0.6)
                    return
        raise Blocked(f"no menu item {item!r} (menus: {', '.join(bars)})")

    def paste(self, text: str | None = None, file: Path | None = None, scratch: Path | None = None) -> None:
        """⌘V to the pid with `text` or `file` on the pasteboard; the person's pasteboard is saved
        first (every item and type) and put back after, unless they copied something meanwhile.

        The saved copy may hold whatever the person copied (a password included), so it lives in a
        folder of its own, readable by this account only, never in the report folder or a shared
        /tmp name, and goes with the folder (security review 2026-11-02, S3). `scratch` is kept for
        the callers and not used."""
        private = Path(tempfile.mkdtemp(prefix="earendel-live-pasteboard-"))
        saved = private / "pasteboard.plist"
        change = ""
        try:
            self.run("pasteboard-save", str(saved), pid=False)
            what = ("pasteboard-file", str(file)) if file else ("pasteboard-text", text or "")
            code, change = self.run(*what, pid=False, quiet=True)
            self.key(9, "cmd")  # ⌘V
            time.sleep(0.6)
        finally:
            if not self.dry and saved.exists():
                self.run("pasteboard-restore", str(saved), change.strip() or "-1", pid=False)
            shutil.rmtree(private, ignore_errors=True)

    def frontmost(self) -> bool:
        """True when Earendel is the app in front (the open panel shows only then)."""
        return not self.dry and self.run("frontmost", pid=False, quiet=True)[1] == str(self.pid)

    def hidkey(self, code: int, mods: str) -> None:
        self.run("hidkey", str(code), mods, pid=False)

    def hidchord(self, code: int, mods: str) -> None:
        """A key with its modifier keys held down first (live.swift `hidchord`): what a Carbon hot
        key such as Quick Entry's answers to."""
        self.run("hidchord", str(code), mods, pid=False)

    def idle_seconds(self) -> float:
        """Seconds since the last real input event (posted-to-pid events do not count)."""
        if self.dry:
            return 1e9
        try:
            return float(self.run("idle", pid=False, quiet=True)[1])
        except ValueError:
            return 0.0

    def mark_own(self) -> None:
        """Something the suite did that may count as input (an app launch, a window to the front)."""
        self.own_input.append(self.clock())

    def person_input_at(self) -> float | None:
        """The clock time of the last input the suite did not cause, or None.

        HID idle says when the last input happened; one within GRACE_S after any of the suite's own
        events (a key it posted, an activation, a launch) is taken as that event's echo.
        """
        now = self.clock()
        last = now - self.idle_seconds()
        start = self.own_input[0] if self.own_input else now
        if last < start - self.GRACE_S:
            return None  # before the foreground part began: the preflight already judged it
        if any(own - 0.5 <= last <= own + self.GRACE_S for own in self.own_input):
            return None
        return last

    def watch(self) -> None:
        """--foreground: raises PersonBack once an input arrives that the suite did not send."""
        if not self.foreground or self.dry:
            return
        if not self.own_input:
            self.mark_own()  # the foreground part starts now
        last = self.person_input_at()
        if last is not None:
            raise PersonBack(f"a keyboard or mouse event the suite did not send, {self.clock() - last:.0f} s ago: someone is at the Mac")

    def activate(self) -> None:
        if self.foreground:
            self.watch()
            self.run("activate")
            time.sleep(0.5)

    def responsive(self) -> tuple[bool, float]:
        """Whether the app answers accessibility now, and how long one window listing took."""
        t0 = time.monotonic()
        wins = self.windows()
        took = time.monotonic() - t0
        return bool(wins) and took < 3, took

    def sample(self, path: Path) -> bool:
        """macOS `sample` of the app for 3 s: where its main thread is when it does not answer."""
        if self.dry:
            return False
        return subprocess.run(["sample", str(self.pid), "3", "-file", str(path)], capture_output=True, timeout=60).returncode == 0

    def screenshot(self, path: Path) -> bool:
        """The app's windows only (screencapture -l), never the person's screen."""
        if self.dry:
            return False
        code, out = self.run("cgwindows", quiet=True)
        ok = False
        for i, l in enumerate(out.splitlines()):
            wid, name, _, onscreen = (l.split("\t") + ["", "", "", ""])[:4]
            if onscreen == "onscreen=true":
                target = path.with_name(f"{path.stem}-{i}.png")
                ok |= subprocess.run(["screencapture", "-x", "-o", "-l", wid, str(target)]).returncode == 0
        return ok

    def wait(self, check, timeout: float, every: float = 0.5):
        """check() until it returns something truthy, or None after timeout (at once when dry)."""
        if self.dry:
            return None
        end = time.monotonic() + timeout
        while True:
            self.watch()
            got = check()
            if got:
                return got
            if time.monotonic() > end:
                return None
            time.sleep(every)


# --- the app's logs ---------------------------------------------------------------------------

class Mark(int):
    """A byte offset into a log, plus what it needs to survive the log being rewritten: the file's
    inode and the clock time of the mark. The host rewrites events.jsonl every 60 s once it holds
    events older than 24 h (runtime_diagnostics.rs, emit_inner → rewrite: a new file renamed over
    the old one), so an offset into the old file points past the new records (live run rd213)."""

    def __new__(cls, offset: int, inode: int | None, at: float):
        m = super().__new__(cls, offset)
        m.inode, m.at = inode, at
        return m


class Tail:
    """New lines of a log since mark(): the app's own record of what happened."""

    def __init__(self, path: Path):
        self.path = path
        self.offset: int = 0

    def mark(self) -> Mark:
        st = self.path.stat() if self.path.exists() else None
        self.offset = Mark(st.st_size if st else 0, st.st_ino if st else None, time.time())
        return self.offset

    def replaced(self, since: int) -> bool:
        """The file was rewritten (another inode, or shorter than the mark) since `since`."""
        if not self.path.exists():
            return False
        st = self.path.stat()
        inode = getattr(since, "inode", None)
        return (inode is not None and st.st_ino != inode) or st.st_size < since

    def lines(self, since: int | None = None) -> list[str]:
        if not self.path.exists():
            return []
        since = self.offset if since is None else since
        with self.path.open("rb") as f:
            f.seek(0 if self.replaced(since) else since)
            return f.read().decode("utf-8", "replace").split("\n")

    def records(self, since: int | None = None) -> list[dict]:
        """JSON records since the mark. After a rewrite the whole file is read and the records are
        kept by their own timestamp, never later than the mark's clock time."""
        since = self.offset if since is None else since
        at = getattr(since, "at", None)
        whole = self.replaced(since)
        out = []
        for l in self.lines(since):
            try:
                r = json.loads(l)
            except ValueError:
                continue
            if whole and at is not None and not (isinstance(r, dict) and r.get("timestamp", 0) >= at):
                continue
            out.append(r)
        return out

    def all_records(self) -> list[dict]:
        return self.records(Mark(0, None, 0.0))


@dataclass
class Turn:
    """One message as the host recorded it, plus the answer as the chat shows it."""
    question: str
    request_id: str | None = None
    route: str | None = None
    route_source: str | None = None
    route_ms: float | None = None
    first_ms: float | None = None
    total_ms: float | None = None
    outcome: str | None = None
    answer: str = ""
    wall_s: float | None = None

    def summary(self) -> str:
        s = lambda ms: "—" if ms is None else f"{ms / 1000:.2f} s"
        return (f"route {self.route or '—'}/{self.route_source or '—'} {s(self.route_ms)}, "
                f"first text {s(self.first_ms)}, end {s(self.total_ms)}, outcome {self.outcome or '—'}")


def follow_request(events: Tail, since: int, timeout: float, driver: Driver, claimed: set | None = None) -> Turn:
    """The first request after `since` that no earlier step claimed, followed to its terminal event
    by its request id."""
    turn = Turn(question="")
    claimed = set() if claimed is None else claimed

    def step():
        recs = events.records(since)
        if turn.request_id is None:
            req = next((r for r in recs if r.get("event") == "request" and r.get("request_id") not in claimed), None)
            if not req:
                return None
            turn.request_id = req.get("request_id")
            claimed.add(turn.request_id)
        return read_turn(turn, recs)

    driver.wait(step, timeout)
    return turn


def read_turn(turn: Turn, recs: list[dict]) -> bool | None:
    """Fills `turn` from the records of its request id; True once its terminal event is there."""
    for r in recs:
        if r.get("request_id") != turn.request_id:
            continue
        ev = r.get("event")
        if ev == "route" and turn.route is None:
            turn.route, turn.route_source, turn.route_ms = r.get("route"), r.get("route_source"), r.get("elapsed_ms")
        elif ev == "first_content" and turn.first_ms is None:
            turn.first_ms = r.get("elapsed_ms")
        elif ev == "terminal":
            turn.outcome, turn.total_ms = r.get("outcome"), r.get("elapsed_ms")
            return True
    return None


def unseen(events: Tail, since: int, turn: Turn | None = None, claimed: set | None = None) -> str | None:
    """After the suite gave up on a turn: reads the whole of events.jsonl again. If the host has the
    turn's request (by id, or the first unclaimed one after the mark) and its terminal event, the
    app answered and only the suite's reading missed it; returns what the host recorded."""
    recs = events.all_records()
    at = getattr(since, "at", 0.0)
    rid = turn.request_id if turn else None
    if rid is None:
        req = next((r for r in recs if r.get("event") == "request" and r.get("timestamp", 0) >= at
                    and r.get("request_id") not in (claimed or set())), None)
        if not req:
            return None
        rid = req.get("request_id")
    found = Turn(question="", request_id=rid)
    if not read_turn(found, recs):
        return None
    if claimed is not None:
        claimed.add(rid)
    if turn is not None:
        turn.request_id = rid
        read_turn(turn, recs)
    end = next((r.get("timestamp") for r in recs if r.get("request_id") == rid and r.get("event") == "terminal"), None)
    when = time.strftime("%H:%M:%S", time.localtime(end)) if end else "?"
    return f"request {rid[:8]} ended {when}: {found.summary()}"


# --- the Mac ----------------------------------------------------------------------------------

def swap_used_mb() -> float:
    out = subprocess.run(["sysctl", "-n", "vm.swapusage"], capture_output=True, text=True).stdout
    m = re.search(r"used = ([\d.]+)M", out)
    return float(m.group(1)) if m else 0.0


def port_open(port: int) -> bool:
    with socket.socket() as s:
        s.settimeout(1)
        return s.connect_ex(("127.0.0.1", port)) == 0


def http_ok(url: str) -> bool:
    try:
        with urllib.request.urlopen(url, timeout=3) as r:
            return r.status == 200
    except Exception:
        return False


def other_model_jobs() -> list[str]:
    """Bench, developer or review evaluations of another session (AGENTS.md §1.4)."""
    out = subprocess.run(["ps", "-axo", "pid=,command="], capture_output=True, text=True).stdout
    me = str(os.getpid())
    return [l.strip() for l in out.splitlines()
            if re.search(r"bench/run|developer_evaluation|review_evaluation", l) and not l.strip().startswith(me)
            and "grep" not in l]


def open_requests(events: Tail, window_s: float = 180, after: float = 0.0) -> list[str]:
    """Requests of the last minutes (and not before `after`) with no terminal event: someone, or an
    earlier step of the suite, is using Arc right now."""
    if not events.path.exists():
        return []
    size = events.path.stat().st_size
    recs = events.records(max(0, size - 400_000))
    now = time.time()
    started = {r["request_id"]: r for r in recs if r.get("event") == "request"
               and now - r.get("timestamp", 0) < window_s and r.get("timestamp", 0) >= after}
    ended = {r.get("request_id") for r in recs if r.get("event") == "terminal"}
    return [rid for rid in started if rid not in ended]


def defaults_read(key: str) -> str | None:
    p = subprocess.run(["defaults", "read", BUNDLE, key], capture_output=True, text=True)
    return p.stdout.strip() if p.returncode == 0 else None


# --- the report -------------------------------------------------------------------------------

@dataclass
class Check:
    label: str
    status: str  # PASS, FAIL, DRY, NOTE
    detail: str = ""


@dataclass
class Result:
    name: str
    title: str
    status: str = "PASS"
    seconds: float = 0.0
    checks: list[Check] = field(default_factory=list)
    evidence: list[str] = field(default_factory=list)
    reason: str = ""


STATUS_ORDER = {"FAIL": 0, "BLOCKED": 1, "UNSEEN": 2, "STOPPED": 3, "PASS": 4, "DRY": 5, "SKIP": 6}


def write_report(path: Path, header: dict, results: list[Result], swap: list[tuple[str, float]]) -> None:
    lines = [f"# Earendel live suite — {header['started']}", ""]
    for k, v in header.items():
        lines.append(f"- {k}: {v}")
    counts = {s: sum(r.status == s for r in results) for s in STATUS_ORDER}
    lines += ["", "**" + " · ".join(f"{s} {n}" for s, n in counts.items() if n) + "**", "",
              "| Scenario | Result | Time | Key evidence |", "|---|---|---|---|"]
    for r in results:
        key = r.reason or next((c.detail for c in r.checks if c.status == "FAIL"), "") or \
            "; ".join(c.detail for c in r.checks if c.status in ("PASS", "NOTE") and c.detail)[:220]
        lines.append(f"| {r.title} | {r.status} | {r.seconds:.1f} s | {key.replace('|', '/')} |")
    lines += ["", "## Swap during the run", "", "| After | Swap used |", "|---|---|"]
    lines += [f"| {label} | {mb / 1024:.2f} GB |" for label, mb in swap]
    for r in results:
        lines += ["", f"## {r.title} — {r.status}", ""]
        if r.reason:
            lines += [r.reason, ""]
        for c in r.checks:
            lines.append(f"- {c.status} {c.label}" + (f": {c.detail}" if c.detail else ""))
        for e in r.evidence:
            lines.append(f"- evidence: {e}")
    path.write_text("\n".join(lines) + "\n")
