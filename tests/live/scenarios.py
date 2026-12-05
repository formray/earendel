"""The live scenarios: each drives the running app as a person would and asserts on what it did.

A scenario gets a Ctx: `ctx.d` is the driver (livekit.Driver), `ctx.check` records one assertion,
`Blocked` means the suite could not drive the app (no verdict), `Skipped` that it does not apply.
Sessions the suite opens carry «[prova]» in their first message and are renamed «[prova] …» and
deleted before the scenario ends; nothing here opens, renames or deletes any other session.
"""

from __future__ import annotations

import json
import os
import random
import subprocess
import time
from dataclasses import dataclass, field
from decimal import Decimal
from pathlib import Path

import known_answers as fixtures
import settings_pages
from livekit import (PersonBack, EGRESS, KEY_A, KEY_DELETE, KEY_ESCAPE, KEY_G, KEY_N, KEY_RETURN, SUPPORT,
                     TEST_PREFIX, TOOL, Blocked, Check, Driver, Result, Skipped, Tail, Turn, Unseen, EVENTS,
                     ENGINE_LOG, defaults_read, follow_request, unseen, http_ok, port_open, swap_used_mb)

WORK = "Earendel"  # the work window's title, the same in both languages


@dataclass
class Options:
    quick: bool = False
    dry: bool = False
    launch: str | None = None
    relaunch: bool = False
    hid_hotkey: bool = False
    no_pasteboard: bool = False
    foreground: bool = False
    idle_min_s: float = 600.0
    first_text_limit_s: float = 10.0
    start_limit_s: float = 60.0
    swap_tolerance_mb: float = 512.0
    longdoc_kb: int = 120


@dataclass
class Ctx:
    d: Driver
    opts: Options
    run_dir: Path
    run_id: str
    rng: random.Random
    result: Result | None = None
    events: Tail = field(default_factory=lambda: Tail(EVENTS))
    engine: Tail = field(default_factory=lambda: Tail(ENGINE_LOG))
    egress: Tail = field(default_factory=lambda: Tail(EGRESS))
    typing_works: bool | None = None  # Unicode to the pid: fails after «Riavvia ora» or open -a
    swap_start_mb: float = 0.0
    started_at: float = field(default_factory=time.time)  # requests before this are not the run's
    claimed: set = field(default_factory=set)  # request ids already matched to a step of this run
    swap: list = field(default_factory=list)

    # recording

    def check(self, label: str, ok, detail: str = "") -> bool:
        status = "DRY" if self.d.dry else ("PASS" if ok else "FAIL")
        self.result.checks.append(Check(label, status, detail))
        if status == "FAIL":
            self.result.status = "FAIL"
        return bool(ok)

    def note(self, label: str, detail: str = "") -> None:
        self.result.checks.append(Check(label, "NOTE", detail))

    def evidence(self, name: str, content: str) -> Path:
        path = self.run_dir / f"{self.result.name}-{name}"
        path.write_text(content)
        self.result.evidence.append(path.name)
        return path

    def L(self, italian: str) -> str:
        return self.d.L(italian)

    # the work window

    def work_window(self) -> None:
        """The work window becomes the app's key window, so keys posted to the pid land there."""
        self.d.activate()
        if self.L("Impostazioni") in self.d.windows():
            self.d.press("AXButton", "=" + self.L("Chiudi le impostazioni"), window=self.L("Impostazioni"), required=False)
        self.d.raise_window(WORK)
        time.sleep(0.3)

    def selected_tab(self) -> str:
        rows = self.d.find("AXRadioButton", "*", window=WORK, within="=" + self.L("Sessioni aperte"))
        return next((r["desc"] for r in rows if r["value"] == "1"), "")

    def new_session(self) -> None:
        self.work_window()
        self.d.key(KEY_N, "cmd")
        fresh = self.d.wait(lambda: self.selected_tab() == self.L("Nuova sessione"), 8)
        if not fresh and not self.d.dry:
            raise Blocked(f"⌘N did not show a new session (selected tab: {self.selected_tab()!r})")
        time.sleep(1.0)
        level = os.environ.get("LIVE_THINKING", "")
        if level and not self.d.dry:
            # A fixed Ragionamento level for every new chat of the run, picked in the composer as a
            # person would (to compare a held level with Automatico, which chooses per message).
            from inventory_parts.common_cf import thinking_level
            if not thinking_level(self, level):
                raise Blocked(f"the Ragionamento menu did not take «{level}»")

    def composer_text(self) -> str:
        value = self.d.value("AXTextArea", "#chat-input", window=WORK, web=True)
        inner = " ".join(self.d.texts(window=WORK, web=True, within="#chat-input"))
        return value + " " + inner

    def enter(self, text: str, landed, focus) -> str:
        """Puts `text` where `focus()` put the keyboard focus: Unicode key events to the pid, checked
        with landed(); if they did not land, a paste (⌘V to the pid, the pasteboard put back).
        Returns how it went in; raises Blocked when neither did."""
        if self.d.foreground:
            # Earendel in front: a real click, checked by AXFocused, the text pasted with a HID ⌘V.
            self.close_open_panel()
            if focus() is False:
                raise Blocked("the click did not give the field the keyboard focus (AXFocused false)")
            self.d.type(text)
            if self.d.dry or self.d.wait(landed, 4):
                return "pasted (foreground)"
            raise Blocked("the text did not arrive by a click and a HID ⌘V in front")
        if self.typing_works is not False:
            focus()
            self.d.type(text)
            if self.d.dry or self.d.wait(landed, 4):
                self.typing_works = True
                return "typed"
            self.typing_works = False
            # The page may have taken the keys as its shortcuts: close what they opened, clear.
            self.d.key(KEY_ESCAPE)
            self.d.key(KEY_ESCAPE)
            focus()
            self.d.key(KEY_A, "cmd")
            self.d.key(KEY_DELETE)
        if self.opts.no_pasteboard:
            raise Blocked("typed text did not arrive and --no-pasteboard forbids the paste fallback")
        focus()
        self.d.paste(text=text, scratch=self.run_dir)
        if self.d.wait(landed, 4):
            return "pasted"
        raise Blocked("the text reached neither by key events nor by ⌘V to the pid")

    def type_in_composer(self, text: str) -> str:
        self.work_window()
        focus = lambda: self.d.focus("AXTextArea", "#chat-input", window=WORK, web=True)
        return self.enter(text, lambda: text[:30] in self.composer_text(), focus)

    def send(self, question: str, timeout: float = 240) -> Turn:
        """Types «[prova] question», sends it with Return, follows the host's events to the end."""
        text = f"{TEST_PREFIX} {question}"
        how = self.type_in_composer(text)
        since = self.events.mark()
        start = time.monotonic()
        self.submit(text, since, how)
        turn = follow_request(self.events, since, timeout, self.d, self.claimed)
        turn.question = text
        turn.wall_s = time.monotonic() - start
        if turn.outcome is None and not self.d.dry:
            self.check_unseen(since, turn)
        if turn.request_id is None and not self.d.dry:
            raise Blocked("the message was sent but the host recorded no request")
        time.sleep(1.5)
        turn.answer = self.answer_after(text)
        self.evidence(f"turn-{int(time.time())}.txt", f"{text}\n\n{turn.summary()}\n\n{turn.answer}\n")
        return turn

    def check_unseen(self, since: int, turn: Turn | None = None) -> None:
        """The suite gave up waiting: if events.jsonl, read whole again, has this step's request
        and its end, the app answered and the suite did not see it. Raised as Unseen (status
        UNSEEN), never counted as a failure of the app."""
        got = unseen(self.events, since, turn, self.claimed)
        if got:
            raise Unseen(f"the app answered but the suite did not see it: {got}")

    def submit(self, text: str, since: int, how: str) -> None:
        """Return once the text has settled, proven by the host's own «request» event; then Return
        again with the composer focused, then the page's send button. A composer that emptied
        means the page sent it: the request may come later (an attachment is processed first, live
        run 2026-11-03), so it gets 60 s before the step is BLOCKED."""
        sent = lambda: any(r.get("event") == "request" for r in self.events.records(since))
        focus = lambda: self.d.focus("AXTextArea", "#chat-input", window=WORK, web=True, required=False)
        tries = [("Return", lambda: self.d.key(KEY_RETURN)),
                 ("Return after refocus", lambda: (focus(), self.d.key(KEY_RETURN))),
                 ("send button", lambda: self.d.press("AXButton", "#send-message-button", window=WORK, web=True, required=False))]
        time.sleep(1.0 if how != "typed" else 0.4)
        previous = ""
        for label, act in tries:
            if self.d.dry or sent():
                break
            if previous and text[:30] not in self.composer_text():
                if self.d.wait(sent, 60):
                    break
                self.check_unseen(since)
                raise Blocked(f"the composer emptied after «{previous}» but the host recorded no request in 60 s")
            act()
            previous = label
            if self.d.dry or self.d.wait(sent, 10):
                break
        else:
            if not self.d.wait(sent, 60 if text[:30] not in self.composer_text() else 1):
                self.check_unseen(since)
                raise Blocked("Return did not send: no request reached the host (Return ×2 and the send button tried)")
        if previous and previous != "Return":
            self.note("sent", f"by {previous} (Return alone did not reach the page)")

    def open_settings(self, item: str) -> str:
        """Presses an Earendel menu item that opens Impostazioni and returns the window's title.
        Background: the window must show up in the accessibility tree (AXRaise if needed);
        --foreground: Earendel is activated first, so the window is ordered in."""
        W = self.L("Impostazioni")
        self.d.activate()
        self.d.menu(item, bar="Earendel")
        if self.d.wait(lambda: W in self.d.windows(), 6) or self.d.dry:
            return W
        self.d.raise_window(W)
        if self.d.wait(lambda: W in self.d.windows(), 3):
            return W
        code, out = self.d.run("cgwindows", quiet=True)
        if any(f"\t{W}\t" in l for l in out.splitlines()):
            raise Blocked(f"«{item}» made the {W} window, but it is not ordered in while Earendel is behind: run with --foreground")
        raise Blocked(f"«{item}» did not open the {W} window")

    def page_texts(self) -> list[str]:
        """The shown chat's messages (Open WebUI's #messages-container), not the whole web view."""
        return self.d.texts(window=WORK, web=True, within="#messages-container") or self.d.texts(window=WORK, web=True)

    def answer_after(self, question: str) -> str:
        """The page's text after the last copy of the question: the answer as a person reads it."""
        lines = self.page_texts()
        key = question[:40]
        idx = max((i for i, l in enumerate(lines) if key in l), default=-1)
        rest = lines[idx + 1:] if idx >= 0 else [l for l in lines if key not in l]
        return "\n".join(rest)

    def shows_own_session(self, marker: str) -> bool:
        """True only when the shown chat holds a message this run wrote (marker = its text)."""
        return self.d.dry or any(marker[:40] in l for l in self.page_texts())

    # rename, delete: only sessions this run made

    def rename_shown(self, name: str) -> bool:
        self.d.menu(self.L("Rinomina la sessione…"))
        if not self.d.wait(lambda: self.d.find("AXTextField", "*", window=WORK, sheet=True, limit=1), 5) and not self.d.dry:
            raise Blocked("the rename sheet did not appear")
        self.d.set("AXTextField", "*", name, window=WORK, sheet=True)
        self.d.press("AXButton", "=" + self.L("Rinomina"), window=WORK, sheet=True)
        return bool(self.d.wait(lambda: self.d.find("AXButton", "^" + name, window=WORK, limit=1), 10))

    def delete_shown(self) -> tuple[bool, str]:
        """Elimina la sessione… only if the sheet names a «[prova]» session; Annulla otherwise."""
        self.d.menu(self.L("Elimina la sessione…"))
        sheet = self.d.wait(lambda: " ".join(self.d.texts(window=WORK, sheet=True)), 5) or ""
        if TEST_PREFIX not in sheet and not self.d.dry:
            self.d.press("AXButton", "=" + self.L("Annulla"), window=WORK, sheet=True, required=False)
            return False, f"refused: the sheet named «{sheet[:120]}»"
        self.d.press("AXButton", "=" + self.L("Elimina"), window=WORK, sheet=True)
        return True, sheet[:160]

    def finish_session(self, marker: str, label: str) -> None:
        """Renames the shown session «[prova] label run» and deletes it, if it is this run's."""
        if not self.shows_own_session(marker):
            self.note("cleanup", "the shown chat is not this run's: left alone, the final sweep looks for it")
            return
        name = f"{TEST_PREFIX} {label} {self.run_id}"
        renamed = self.rename_shown(name)
        deleted, detail = self.delete_shown()
        gone = deleted and self.d.wait(lambda: not self.d.find("AXButton", "^" + name, window=WORK), 10)
        self.check(f"cleanup: «{name}» renamed and deleted", renamed and bool(gone) or self.d.dry, detail)

    # attachments

    def attach(self, path: Path) -> str:
        """Attaches a file and proves it twice: the composer's chip with its name, and Open WebUI's
        «POST /api/v1/files» in open-webui.log.

        --foreground (Earendel in front): real clicks on «+» and «Allega un file dal Mac», then in
        the open panel ⌘⇧G, the path pasted, Return, Return, all as HID events; the panel opens a file
        only when it shows this run's file name. Background: the file's URL pasted into the composer
        (⌘V to the pid, the person's pasteboard put back)."""
        name = path.name
        uploads = Tail(SUPPORT / "open-webui.log")
        uploads.mark()
        posts = lambda: [l for l in uploads.lines() if '"POST /api/v1/files' in l]
        # The chip carries the file's name; while a large file is processed it may show only
        # «… KB Rimuovi il file», which counts once Open WebUI has logged the upload.
        # A picture shows as a thumbnail without its name (0.4.0 b17, output/live/2026-12-05_031443):
        # it counts once Open WebUI has logged its upload.
        picture = path.suffix.lower() in {".png", ".jpg", ".jpeg", ".gif", ".webp", ".heic"}
        chip = lambda: self.d.find("*", "~" + name, window=WORK, web=True, limit=1) or \
            ((picture or self.d.find("*", "~" + self.L("Rimuovi il file"), window=WORK, web=True, limit=1)) and posts())
        self.work_window()
        how = ""
        if self.d.foreground and self._attach_menu():
            self.d.click_element("*", "~" + self.L("Allega un file"), window=WORK, web=True) or \
                self.d.press("*", "~" + self.L("Allega un file"), window=WORK, web=True, required=False)
            if self.d.wait(lambda: self.d.find("*", "*", window=WORK, sheet=True, limit=1), 8):
                how = self._open_in_panel(path, chip)
        if not how and not self.opts.no_pasteboard:
            self.d.focus("AXTextArea", "#chat-input", window=WORK, web=True)
            self.d.paste(file=path, scratch=self.run_dir)
            if self.d.dry or self.d.wait(chip, 10):
                how = "pasted file URL"
        if not how:
            raise Blocked(f"{name} not attached: " + ("neither the open panel nor the pasted URL gave a chip" if self.d.foreground
                                                      else "the paste of its URL gave no chip (try --foreground)"))
        posted = self.d.wait(posts, 20)
        self.check(f"{name} uploaded to the chat (POST /api/v1/files in open-webui.log)", posted,
                   short((posted or [""])[0], 160))
        return how

    def _open_in_panel(self, path: Path, chip) -> str:
        """In the open panel: ⌘⇧G, the path pasted, Return; then «Apri» once the panel shows this
        run's file. The panel is always closed before returning: left open, its sheet makes the
        window modal and every later step fails (run on final27y, 2026-11-03)."""
        name = path.name
        in_panel = lambda: self.d.find("*", "~" + name, window=WORK, sheet=True, limit=1) or \
            self.d.find("*", "v~" + name, window=WORK, sheet=True, limit=1)  # file rows are static texts
        self.d.key(KEY_G, "cmd,shift")
        time.sleep(0.8)
        self.d.type(str(path))
        self.d.key(KEY_RETURN)
        how = ""
        if self.d.wait(in_panel, 4):
            if not self.d.press("AXButton", "=Apri", window=WORK, sheet=True, required=False):
                self.d.key(KEY_RETURN)
            # A 120 KB text takes longer to upload and process than a small CSV.
            if self.d.wait(chip, 20):
                how = "open panel (foreground)"
        else:
            self.note("open panel", f"{name} not shown after ⌘⇧G and the path")
        self.close_open_panel()
        return how

    def close_open_panel(self) -> None:
        """Presses «Annulla» of an open panel still on Earendel's window (only a sheet with «Apri»:
        the suite's own; the confirmation sheets of rename and delete are left alone)."""
        if self.d.dry or not self.d.find("AXButton", "=Apri", window=WORK, sheet=True, limit=1):
            return
        if not self.d.press("AXButton", "=Annulla", window=WORK, sheet=True, required=False):
            self.d.key(KEY_ESCAPE)
        if not self.d.wait(lambda: not self.d.find("AXButton", "=Apri", window=WORK, sheet=True, limit=1), 4):
            raise Blocked("the open panel stays on Earendel's window (Annulla and Escape did not close it)")

    def _attach_menu(self) -> bool:
        """Opens Open WebUI's «+» menu (--foreground). Its trigger is the popup «Altro», whose
        accessibility frame is a 10-pt strip spanning the whole toolbar (run of 2026-11-03: a click
        on its middle landed between «+» and Integrazioni and opened nothing), so it is pressed
        through accessibility, as the model selector is; a real click is the fallback."""
        item = lambda: self.d.find("*", "~" + self.L("Allega un file"), window=WORK, web=True, limit=1)
        self.d.press("AXPopUpButton", "^" + self.L("Altro"), window=WORK, web=True, required=False)
        if self.d.wait(item, 4):
            return True
        self.d.key(KEY_ESCAPE)
        return bool(self.d.click_element("AXPopUpButton", "^" + self.L("Altro"), window=WORK, web=True) and self.d.wait(item, 4))

    # readiness

    def ready(self) -> bool:
        # The host writes the line in its own language (status_payload): «Arc pronto» / «Arc ready».
        status = self.d.find("AXStaticText", "v~Arc pronto", window=WORK, limit=1) or \
            self.d.find("AXStaticText", "v~Arc ready", window=WORK, limit=1)
        return port_open(47321) and http_ok("http://127.0.0.1:47322/health") and bool(status)


SCENARIOS: list[tuple[str, str, bool, callable]] = []


def scenario(name: str, title: str, quick: bool):
    def register(fn):
        SCENARIOS.append((name, title, quick, fn))
        return fn
    return register


def secs(ms) -> str:
    return "—" if ms is None else f"{ms / 1000:.2f} s"


def short(text: str, n: int = 240) -> str:
    return " ".join(text.split())[:n]


# --- scenarios ----------------------------------------------------------------------------------

@scenario("start", "Start: ready, no Ollama, one copy", quick=True)
def start(ctx: Ctx) -> None:
    d = ctx.d
    measured = None
    if ctx.opts.launch:
        if d.app_pids() and ctx.opts.relaunch and not d.dry:
            subprocess.run(["osascript", "-e", 'tell application id "com.formray.earendel" to quit'], timeout=60)
            gone = d.wait(lambda: not d.app_pids() and d.hosts() == (0, 0), 60)
            ctx.check("quit leaves no process", gone, f"Earendel {d.app_pids()}, hosts (serving, holds) {d.hosts()}")
            time.sleep(12)  # the engine's resident hold outlives the last window by ~10 s (esiti 18:27)
        if d.app_pids() and not d.dry:
            ctx.note("start time", "Earendel was already running: start not timed (use --relaunch)")
        else:
            t0 = time.monotonic()
            if not d.dry:
                d.mark_own()
                subprocess.run(["open", "-g", ctx.opts.launch])
            d.forget_pid()
            if d.wait(lambda: len(d.app_pids()) == 1 and ctx.ready(), 240):
                measured = time.monotonic() - t0
    ready = d.wait(ctx.ready, 240)
    ctx.check("ready: host on 47321, chat /health 200, status bar «Arc pronto»", ready)
    if measured is not None:
        ctx.check(f"start under {ctx.opts.start_limit_s:.0f} s", measured <= ctx.opts.start_limit_s, f"{measured:.1f} s")
    ollama = d.ollama_processes()
    ctx.check("no Ollama process", not ollama, "; ".join(ollama) or "none")
    pids, (serving, holds) = d.app_pids(), d.hosts()
    ctx.check("one copy of Earendel, one serving host, at most one resident hold",
              len(pids) == 1 and serving == 1 and holds <= 1, f"Earendel {pids}, hosts {serving} + holds {holds}")


@scenario("chat", "Chat: first text under the limit, exact answer", quick=True)
def chat(ctx: Ctx) -> None:
    ctx.new_session()
    question, product = fixtures.arithmetic(ctx.rng)
    turn = ctx.send(question, timeout=180)
    limit = ctx.opts.first_text_limit_s
    ctx.check(f"first text under {limit:.0f} s", turn.first_ms is not None and turn.first_ms <= limit * 1000, turn.summary())
    ctx.check("answer has the exact product", fixtures.has_number(turn.answer, product),
              f"expected {product}; answer «{short(turn.answer)}»")
    ctx.check("turn succeeded", turn.outcome == "succeeded", turn.outcome or "no terminal event")
    ctx.finish_session(turn.question, "chat")


@scenario("new-session", "⌘N opens a new session", quick=True)
def new_session(ctx: Ctx) -> None:
    ctx.work_window()
    before = ctx.selected_tab()
    t0 = time.monotonic()
    ctx.d.key(KEY_N, "cmd")
    fresh = ctx.d.wait(lambda: ctx.selected_tab() == ctx.L("Nuova sessione"), 8)
    took = time.monotonic() - t0
    ctx.check("⌘N selects a «Nuova sessione» tab", fresh, f"before «{short(before, 60)}», {took:.1f} s")
    empty = not ctx.composer_text().replace(ctx.L("Come posso aiutarti oggi?"), "").strip()
    ctx.check("its composer is empty", empty or ctx.d.dry, short(ctx.composer_text(), 80))


def cloud_labels() -> list[str]:
    """Labels of the cloud models the person turned on (cloud.json); never its keys."""
    try:
        data = json.loads((SUPPORT / "cloud.json").read_text())
    except (OSError, ValueError):
        return []
    if not data.get("enabled"):
        return []
    labels = []
    for provider in ("anthropic", "openai", "xai", "custom"):
        p = data.get(provider) or {}
        if p.get("enabled"):
            labels += [m.get("label") for m in p.get("models", []) if m.get("label")]
    return labels


def budget_left_usd() -> float:
    """Today's cloud budget left, and never more than the suite's own 20 USD line."""
    try:
        usage = json.loads((SUPPORT / "cloud-usage.json").read_text())
        budget = json.loads((SUPPORT / "cloud.json").read_text()).get("daily_budget_usd", 0.0)
    except (OSError, ValueError):
        return 0.0
    spent = usage.get("spent_usd", 0.0) if usage.get("date") == time.strftime("%Y-%m-%d") else 0.0
    return min(budget, 20.0) - spent


# The list's rows read «Scegli il modello X» in Italian and «Select X model» in English (loader.js).
def _row_text(ctx: Ctx, item: str) -> str:
    return f"Select {item} model" if ctx.d.language == "en" else "Scegli il modello " + item


def _row_head(ctx: Ctx) -> str:
    return "Select " if ctx.d.language == "en" else "Scegli il modello "


def _row_item(ctx: Ctx, text: str) -> str:
    head = _row_head(ctx)
    item = text[len(head):] if text.startswith(head) else text
    return item[:-len(" model")] if ctx.d.language == "en" and item.endswith(" model") else item


def selector_choice(ctx: Ctx) -> str:
    rows = ctx.d.find("AXPopUpButton", "^" + ctx.L("Modello scelto:"), window=WORK, web=True, limit=1)
    return rows[0]["desc"].split(":", 1)[1].strip() if rows else ""


def selector_items(ctx: Ctx) -> list[str]:
    ctx.d.press("AXPopUpButton", "^" + ctx.L("Modello scelto:"), window=WORK, web=True)
    rows = ctx.d.wait(lambda: ctx.d.find("*", "^" + _row_head(ctx), window=WORK, web=True), 6) or []
    return [_row_item(ctx, r["desc"] or r["title"]) for r in rows if (r["desc"] or r["title"]).startswith(_row_head(ctx))]


def choose(ctx: Ctx, item: str) -> bool:
    """Picks a row of the open list (its model's name); True once it is the choice."""
    if not ctx.d.find("*", "^" + _row_head(ctx), window=WORK, web=True, limit=1):
        selector_items(ctx)
    ctx.d.press("*", "=" + _row_text(ctx, item), window=WORK, web=True)
    chosen = lambda: (c := selector_choice(ctx)) and (item.startswith(c) or c.startswith(item))
    return bool(ctx.d.wait(chosen, 6))


@scenario("model-selector", "Model selector: Arc and cloud models, switching", quick=True)
def model_selector(ctx: Ctx) -> None:
    ctx.new_session()
    original = selector_choice(ctx)
    items = selector_items(ctx)
    ctx.evidence("items.txt", "\n".join(items))
    for arc in ("Arc Light", "Arc Medium", "Arc Heavy"):
        ctx.check(f"lists {arc}", any(i.startswith(arc) for i in items), f"{len(items)} items")
    expected = cloud_labels()
    listed = [l for l in expected if any(l in i for i in items)]
    if expected:
        ctx.check("lists the cloud models turned on", listed, f"turned on {expected}; listed {listed}")
    else:
        ctx.note("cloud models", "none turned on in cloud.json: not checked")
    ctx.check("no Ollama download row", not any("Scarica" in i or "Download" in i or "Ollama" in i for i in items), "")
    wanted = "Arc Light" if not original.startswith("Arc Light") else "Arc Heavy"
    target = next((i for i in items if i.startswith(wanted)), wanted)
    ctx.check(f"switch {original or '—'} → {target}", choose(ctx, target), selector_choice(ctx))
    sent = None
    if not ctx.opts.quick and listed:
        if budget_left_usd() < 0.10:
            ctx.note("cloud answer", f"skipped: {budget_left_usd():.2f} USD left of today's budget")
        else:
            label = next((l for l in listed if "Haiku" in l), listed[0])
            cloud = next(i for i in items if label in i)
            ctx.check(f"switch → {cloud}", choose(ctx, cloud), selector_choice(ctx))
            question, product = fixtures.arithmetic(ctx.rng)
            egress_since = ctx.egress.mark()
            sent = ctx.send(question, timeout=120)
            calls = [r for r in ctx.egress.records(egress_since) if r.get("outcome") == "ok"]
            ctx.check("the answer left the Mac through the cloud (cloud-egress.jsonl)", calls,
                      "; ".join(f"{r.get('provider')} {r.get('model')} {r.get('input_tokens')} tok "
                                f"{r.get('cost_usd')} $" for r in calls))
            ctx.check("cloud answer has the exact product", fixtures.has_number(sent.answer, product),
                      f"expected {product}; «{short(sent.answer)}»; {sent.summary()}")
    if original:
        back = next((i for i in items if i.startswith(original)), original)
        ctx.check(f"switch back → {original}", choose(ctx, back), selector_choice(ctx))
    ctx.d.key(KEY_ESCAPE)
    if sent:
        ctx.finish_session(sent.question, "selettore")


@scenario("csv", "Attached CSV: exact yearly totals", quick=False)
def csv_totals(ctx: Ctx) -> None:
    text, totals = fixtures.utility_csv(ctx.rng)
    path = ctx.run_dir / f"utenze-{ctx.run_id}.csv"
    path.write_text(text)
    ctx.result.evidence.append(path.name)
    ctx.new_session()
    how = ctx.attach(path)
    ctx.note("attached", how)
    turn = ctx.send(f"Dal file allegato {path.name}: quanto ho speso in totale per ogni anno? Dammi i tre totali.", 300)
    for year, total in totals.items():
        ctx.check(f"{year}: {fixtures.format_it(total)}", fixtures.has_number(turn.answer, total), f"«{short(turn.answer)}»")
    ctx.check("turn succeeded", turn.outcome == "succeeded", turn.summary())
    ctx.note("time", turn.summary())
    ctx.finish_session(turn.question, "csv")


@scenario("long-document", "Long attached text: planted facts, follow-up from the cache", quick=False)
def long_document(ctx: Ctx) -> None:
    text, facts = fixtures.long_document(ctx.rng, ctx.opts.longdoc_kb)
    path = ctx.run_dir / f"cronaca-{ctx.run_id}.txt"
    path.write_text(text)
    ctx.result.evidence.append(path.name)
    picked = ctx.rng.sample(facts, 5)
    first, second = picked[:3], picked[3:]
    ctx.new_session()
    ctx.note("attached", ctx.attach(path))
    q1 = f"Nel documento allegato {path.name}: " + " ".join(q for q, _ in first) + " Rispondi in tre righe."
    t1 = ctx.send(q1, timeout=480)
    for q, a in first:
        ctx.check(f"«{q}» → {a}", _says(t1.answer, a), f"«{short(t1.answer)}»")
    ctx.note("first question", t1.summary())
    engine_since = ctx.engine.mark()
    t2 = ctx.send(" ".join(q for q, _ in second) + " Rispondi in due righe.", timeout=300)
    for q, a in second:
        ctx.check(f"follow-up «{q}» → {a}", _says(t2.answer, a), f"«{short(t2.answer)}»")
    lines = ctx.engine.lines(engine_since)
    ctx.evidence("engine.log", "\n".join(lines))
    misses = [l for l in lines if "cache miss" in l and _read_again(l) >= 4096]
    broken = [l for l in lines if "Unable to restore" in l]
    ctx.check("follow-up reused the document's cache (no large miss in engine.log)", not misses,
              short(misses[0], 200) if misses else f"{len(lines)} engine lines, no miss ≥ 4096 tokens")
    ctx.check("no failed slot restore", not broken, short(broken[0], 200) if broken else "")
    fast = t1.first_ms and t2.first_ms is not None and t2.first_ms <= t1.first_ms / 2
    ctx.check("follow-up first text at most half the first one", fast, f"{secs(t1.first_ms)} → {secs(t2.first_ms)}")
    ctx.finish_session(t1.question, "documento")


def _says(answer: str, expected: str) -> bool:
    """A planted fact in the answer: a name as written, a number in any grouping («3081», «3.081»)."""
    return fixtures.has_text(answer, expected) or (expected.isdigit() and fixtures.has_number(answer, int(expected)))


def _read_again(line: str) -> int:
    import re
    m = re.search(r"\((\d+) read again\)", line)
    return int(m.group(1)) if m else 0


@scenario("terminal", "Terminal: echo, Stop, exit", quick=True)
def terminal(ctx: Ctx) -> None:
    d, L = ctx.d, ctx.L
    ctx.work_window()
    if not d.find("AXButton", "=" + L("Nuovo terminale"), window=WORK):
        d.menu(L("Mostra il terminale"))
    tabs = lambda: [r["desc"] for r in d.find("AXRadioButton", "*", window=WORK, within="=" + L("Terminali"))]
    before = tabs()
    d.press("AXButton", "=" + L("Nuovo terminale"), window=WORK)
    added = d.wait(lambda: [t for t in tabs() if t not in before], 8)
    ctx.check("Nuovo terminale opens a tab", added, ", ".join(added or []))
    tab = (added or ["zsh"])[0]
    screen = lambda: d.value("AXTextArea", "=" + L("Terminale"), window=WORK)
    nonce = f"{ctx.rng.randint(1000, 9999)}"

    focus = lambda: d.focus("AXTextArea", "=" + L("Terminale"), window=WORK)
    entered = []

    def run(command: str) -> None:
        # The command line shows on the screen before Return: that proves the keys (or the paste) landed.
        entered.append(ctx.enter(command, lambda: command in screen(), focus))
        d.key(KEY_RETURN)

    a, b = ctx.rng.randint(11, 49), ctx.rng.randint(11, 49)
    run(f"echo prova-{nonce}-$(({a}*{b}))")
    ctx.check("echo runs in the shell", d.wait(lambda: f"prova-{nonce}-{a * b}" in screen(), 8), f"expects prova-{nonce}-{a * b}")
    run("sleep 100")
    time.sleep(1.5)
    t0 = time.monotonic()
    d.press("AXButton", "=" + L("Interrompi il comando del terminale"), window=WORK)
    run(f"echo dopo-stop-{nonce}-$(({a}+{b}))")
    stopped = d.wait(lambda: f"dopo-stop-{nonce}-{a + b}" in screen(), 8)
    ctx.check("Stop interrupts sleep 100", stopped, f"shell back in {time.monotonic() - t0:.1f} s")
    run("exit")
    ended = d.wait(lambda: L("[Shell terminata.") in screen() and any("terminata" in t or "ended" in t for t in tabs()), 8)
    ctx.check("exit ends the shell and marks the tab", ended, ", ".join(tabs()))
    closing = next((t for t in tabs() if t.startswith(tab)), tab)
    d.press("AXButton", "=" + L("Chiudi la tab"), window=WORK, within="=" + closing, required=False)
    ctx.check("its tab closes", d.wait(lambda: not any(t.startswith(tab) for t in tabs()), 6), ", ".join(tabs()))
    ctx.note("text entry", ", ".join(entered))


@scenario("rename-delete", "Rename and delete a test session", quick=True)
def rename_delete(ctx: Ctx) -> None:
    ctx.new_session()
    turn = ctx.send("Rispondi soltanto con la parola: pronto.", timeout=180)
    if not ctx.shows_own_session(turn.question):
        raise Blocked("the shown chat is not the one just sent")
    name = f"{TEST_PREFIX} rinomina {ctx.run_id}"
    ctx.check(f"renamed «{name}» in the sidebar", ctx.rename_shown(name), "")
    ctx.check("and in the tab", ctx.d.wait(lambda: ctx.selected_tab().startswith(name), 6), ctx.selected_tab())
    deleted, detail = ctx.delete_shown()
    ctx.check("the delete sheet names it", deleted, detail)
    ctx.check("it leaves the sidebar", ctx.d.wait(lambda: not ctx.d.find("AXButton", "^" + name, window=WORK), 10), "")


@scenario("quick-entry", "Quick Entry: the global shortcut, an answer in a new session", quick=False)
def quick_entry(ctx: Ctx) -> None:
    if not ctx.opts.hid_hotkey:
        raise Skipped("a global hot key is reachable only through the HID stream: run with --hid-hotkey (README)")
    if defaults_read("EarendelQuickEntryEnabled") == "0":
        raise Skipped("Quick Entry is turned off in Impostazioni › Generale")
    stored = defaults_read("EarendelQuickEntryShortcut") or "control+option+49"
    names = {"control": "ctrl", "option": "opt", "command": "cmd", "shift": "shift"}
    *mods, code = stored.split("+")
    before = set(ctx.d.windows())
    ctx.d.hidkey(int(code), ",".join(names[m] for m in mods))
    send = lambda: [r["window"] for r in ctx.d.find("AXButton", "=" + ctx.L("Invia")) if r["window"] not in before]
    panel = ctx.d.wait(send, 6)
    ctx.check(f"{stored} opens the panel", panel, ", ".join(panel or []))
    if not panel and not ctx.d.dry:
        return
    window = (panel or [""])[0]
    question, product = fixtures.arithmetic(ctx.rng)
    text = f"{TEST_PREFIX} {question}"
    if not (ctx.d.set("AXTextField", "*", text, window=window, required=False)
            or ctx.d.set("AXTextArea", "*", text, window=window, required=False)):
        ctx.d.type(text)
    since = ctx.events.mark()
    ctx.d.press("AXButton", "=" + ctx.L("Invia"), window=window)
    turn = follow_request(ctx.events, since, 180, ctx.d, ctx.claimed)
    if turn.outcome is None and not ctx.d.dry:
        ctx.check_unseen(since, turn)
    ctx.check("the host answers", turn.first_ms is not None, turn.summary())
    time.sleep(2)
    ctx.work_window()
    turn.answer = ctx.answer_after(text)
    ctx.check("answer has the exact product", fixtures.has_number(turn.answer, product), f"expected {product}; «{short(turn.answer)}»")
    ctx.d.key(KEY_ESCAPE)
    ctx.finish_session(text, "quick-entry")


# Read from packaging/SettingsSections.swift at each run: the app's own names, never a copy.
SETTINGS_PAGES = settings_pages.pages()
MENU_PAGES = settings_pages.menu_pages()


@scenario("settings", "Settings pages open", quick=True)
def settings(ctx: Ctx) -> None:
    d, L = ctx.d, ctx.L
    W = L("Impostazioni")
    crumb = lambda: d.value("AXGroup", "=" + L("Percorso"), window=W)

    def at(parts: list[str]) -> bool:
        want = " › ".join([L("Impostazioni")] + [L(p) for p in parts])
        return bool(d.wait(lambda: crumb() == want, 4))

    ctx.open_settings(L("Impostazioni…"))
    try:
        for section, subs in SETTINGS_PAGES:
            paged = len(subs) > 1  # an unpaged section is one page: «Impostazioni › Scorciatoie»
            d.press("AXButton", "=" + L(section), window=W, required=False)
            ctx.check(f"{section}", at([section]) or (paged and at([section, subs[0]])), crumb())
            for sub in ([] if ctx.opts.quick or not paged else subs):
                d.press("AXButton", "=" + L(sub), window=W, required=False)
                ctx.check(f"{section} › {sub}", at([section, sub]), crumb())
        for item, parts in MENU_PAGES:
            d.activate()
            d.menu(L(item), bar="Earendel")
            ctx.check(f"menu «{item}» → {' › '.join(parts)}", at(parts), crumb())
    finally:
        d.press("AXButton", "=" + L("Chiudi le impostazioni"), window=W, required=False)
    ctx.check("Chiudi le impostazioni closes the window", d.wait(lambda: W not in d.windows(), 4), "")


def _switch_language(ctx: Ctx, title: str, language: str) -> None:
    d = ctx.d
    # The menu item that lands on Generale › Lingua, as the app's source names it now.
    item = next((i for i, parts in MENU_PAGES if parts == ["Generale", "Lingua"]), "Lingua")
    W = ctx.open_settings(d.L(item))
    current = "English" if d.language == "en" else "Italiano"
    d.press("AXPopUpButton", "v=" + current, window=W)
    d.wait(lambda: d.find("AXMenuItem", "=" + title, window=W), 4)
    d.press("AXMenuItem", "=" + title, window=W)
    if not d.wait(lambda: d.find("AXButton", "=" + d.L("Riavvia ora"), window=W), 6) and not d.dry:
        raise Blocked(f"«{d.L('Riavvia ora')}» did not appear after choosing {title}")
    old = d.pid
    d.mark_own()  # the restart brings a new copy's windows up
    t0 = time.monotonic()
    d.press("AXButton", "=" + d.L("Riavvia ora"), window=W)
    swapped = d.wait(lambda: old not in d.app_pids() and len(d.app_pids()) == 1, 120)
    took = time.monotonic() - t0
    d.forget_pid()
    d.language = language
    copies = []
    for _ in range(10 if not d.dry else 0):
        copies.append((len(d.app_pids()), *d.hosts()))
        time.sleep(1)
    ctx.check(f"«Riavvia ora» → {title}: the old copy quits, one new copy", swapped, f"{took:.1f} s")
    ctx.check("one copy of Earendel and one host for 10 s after", all(a == 1 and h <= 1 and r <= 1 for a, h, r in copies),
              f"(app, host, hold) per second: {copies}")
    ctx.check("ready again", d.wait(ctx.ready, 120), "")
    menu = d.menu_items("Earendel")
    ctx.check(f"menus in {title}", d.L("Impostazioni…") in menu, ", ".join(list(menu)[:4]))


@scenario("language", "English and back, «Riavvia ora» leaves one copy", quick=False)
def language(ctx: Ctx) -> None:
    if ctx.d.language != "it":
        raise Skipped("Earendel runs in English: the round trip starts from Italian")
    try:
        _switch_language(ctx, "English", "en")
    finally:
        if ctx.d.language == "en":
            _switch_language(ctx, "Italiano", "it")


# --- run-wide steps -------------------------------------------------------------------------

def sweep(ctx: Ctx) -> None:
    """Deletes any «[prova]» session still in the sidebar (a scenario stopped before its cleanup)."""
    deleted = 0
    for _ in range(20):
        ctx.work_window()
        rows = [r for r in ctx.d.find("AXButton", "^" + TEST_PREFIX, window=WORK) if r.get("web") == "0"]
        if not rows:
            break
        ctx.d.press("AXButton", "=" + rows[0]["desc"], window=WORK)
        time.sleep(2)
        ok, detail = ctx.delete_shown()
        if not ok:
            ctx.check("sweep", False, detail)
            break
        deleted += 1
        time.sleep(1.5)
    left = [r["desc"] for r in ctx.d.find("AXButton", "^" + TEST_PREFIX, window=WORK) if r.get("web") == "0"]
    ctx.check("no «[prova]» session left", not left, f"deleted {deleted}; left {left}")


def memory(ctx: Ctx) -> None:
    now = swap_used_mb()
    growth = now - ctx.swap_start_mb
    ctx.check(f"swap grew at most {ctx.opts.swap_tolerance_mb:.0f} MB during the suite",
              growth <= ctx.opts.swap_tolerance_mb,
              f"{ctx.swap_start_mb / 1024:.2f} → {now / 1024:.2f} GB ({growth:+.0f} MB)")
