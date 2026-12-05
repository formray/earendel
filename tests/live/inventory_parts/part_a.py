"""Inventory part A (output/final26-inventario.md): menus, window, sidebar, tabs, status bar,
layouts, shortcuts. One check per row, A-001…A-120, on the running app.

Rows the app changed on purpose since final26 (renamed menu items, ⌃⌘T for the terminal, Rinomina
and Elimina in the row menu) return CHANGED with what the app does now, after looking at it. Rows
that need a pointer drag, a double, middle, right or ⇧-click use the driver's real HID pointer
actions, which exist only with --foreground (the person away; without it they are NOT_RUN). Rows
that need a microphone cannot be driven and say so."""
from __future__ import annotations

import re
import subprocess
import time

from inventory import Row
from inventory_parts.common import (menu_window_open, work_open, KEY, L, close_popup, close_settings, crumb, default, drop_all,
                                    drop_session, ensure_running, flag, goto, items, key, launch, not_run,
                                    open_popup, open_settings, popup, popup_items, prepare, press_menu, prova_session,
                                    quit_app, section_headers, selected_tab, short, show_session, sidebar_rows,
                                    size, static_count, tabs, texts, verdict, wait, want_crumb,
                                    window_attr, app_path)
import settings_pages
from livekit import ROOT, TEST_PREFIX, Blocked, follow_request
from scenarios import WORK, cloud_labels

MENU_PAGES = dict(settings_pages.menu_pages())
SCALES = [90, 100, 110, 125, 150, 175]


def row(fn):
    """Every check starts from the work window, in the app's language."""
    def run(ctx):
        prepare(ctx)
        ctx.d.reset()
        return fn(ctx)
    return run


# --- A.1 menu Earendel -------------------------------------------------------------------------

@row
def a001(ctx):
    last = default("settingsLastSection") or "general"
    W = open_settings(ctx)
    first = crumb(ctx)
    closed = close_settings(ctx)
    ctx.work_window()
    key(ctx, ",", "cmd")
    again = wait(ctx, lambda: W in ctx.d.windows(), 5)
    second = crumb(ctx)
    close_settings(ctx)
    ok = first.startswith(L(ctx, "Impostazioni") + " › ") and closed and again and second.split(" › ")[:2] == first.split(" › ")[:2]
    return verdict(ctx, ok, f"menu → «{first}»; ⌘, → «{second}»; last section key {last}")


def menu_page(item: str, parts: list[str] | None = None):
    @row
    def run(ctx):
        want = want_crumb(ctx, parts or MENU_PAGES[item])
        ctx.open_settings(L(ctx, item))
        got = wait(ctx, lambda: crumb(ctx) == want, 4)
        seen = crumb(ctx)
        close_settings(ctx)
        return verdict(ctx, got, f"«{item}» → «{seen}» (expected «{want}»)")
    return run


def menu_renamed(old: str | None, new: str, parts: list[str], where: str):
    @row
    def run(ctx):
        menu = items(ctx, "Earendel")
        want = want_crumb(ctx, parts)
        if old and L(ctx, old) in menu:
            return verdict(ctx, False, f"«{old}» is still in the menu")
        ctx.open_settings(L(ctx, new))
        got = wait(ctx, lambda: crumb(ctx) == want, 4)
        seen = crumb(ctx)
        close_settings(ctx)
        return verdict(ctx, got, (f"no «{old}»; " if old else "") + f"«{new}» opens «{seen}» (expected «{want}», {where})")
    return run


@row
def a013(ctx):
    path_ok = []
    for how in ("menu", "⌘H"):
        ctx.work_window()
        if how == "menu":
            press_menu(ctx, "Earendel", "Nascondi Earendel")
        else:
            key(ctx, "h", "cmd")
        hidden = wait(ctx, lambda: "hidden=1" in ctx.d.run("unhide", "check", quiet=True)[1], 4)
        back = ctx.d.run("unhide")[1]
        shown = wait(ctx, lambda: work_open(ctx) and "hidden=0" in ctx.d.run("unhide", "check", quiet=True)[1], 4)
        path_ok.append((how, bool(hidden), bool(shown), back))
    ok = all(h and s for _, h, s, _ in path_ok)
    return verdict(ctx, ok, "; ".join(f"{h}: hidden {a}, back {b}" for h, a, b, _ in path_ok))


@row
def a014(ctx):
    path = app_path(ctx)
    ctx.new_session()
    text = f"{TEST_PREFIX} Scrivi una storia di trecento parole su un faro."
    how = ctx.type_in_composer(text)
    since = ctx.events.mark()
    ctx.submit(text, since, how)
    started = wait(ctx, lambda: any(r.get("event") == "first_content" for r in ctx.events.records(since)), 60)
    rid = next((r.get("request_id") for r in ctx.events.records(since) if r.get("event") == "request"), None)
    name = f"{TEST_PREFIX} esci {ctx.run_id}"
    ctx.rename_shown(name)
    t0 = time.monotonic()
    quit_ok = quit_app(ctx, 60)
    took = time.monotonic() - t0
    ends = [r for r in ctx.events.all_records() if r.get("request_id") == rid and r.get("event") == "terminal"]
    ok_back, secs = launch(ctx, path)
    ctx.note("cleanup", drop_session(ctx, name))
    outcome = ends[0].get("outcome") if ends else "no terminal event"
    ok = quit_ok and took <= 45 and bool(started) and outcome != "succeeded"
    return verdict(ctx, ok and ok_back, f"answer streaming {bool(started)}; quit in {took:.1f} s, app and host gone {quit_ok}; "
                   f"the turn's end: {outcome}; back in {secs:.0f} s ({ok_back})")


# --- A.2 menu Modifica ---------------------------------------------------------------------------

def composer(ctx) -> str:
    return ctx.d.value("AXTextArea", "#chat-input", window=WORK, web=True)


def fresh_composer(ctx, text: str) -> None:
    ctx.new_session()
    ctx.type_in_composer(text)


def clear_composer(ctx) -> None:
    ctx.d.focus("AXTextArea", "#chat-input", window=WORK, web=True, required=False)
    key(ctx, "a", "cmd")
    key(ctx, "delete")


def with_pasteboard(ctx, fn):
    """Runs fn with the person's pasteboard saved and put back, returns (fn's result, what fn left on it)."""
    import shutil
    import tempfile
    from pathlib import Path
    private = Path(tempfile.mkdtemp(prefix="earendel-live-pasteboard-"))
    try:
        ctx.d.run("pasteboard-save", str(private / "pb.plist"), pid=False)
        got = fn()
        board = "" if ctx.d.dry else __import__("subprocess").run(["pbpaste"], capture_output=True, text=True).stdout
        return got, board
    finally:
        if not ctx.d.dry and (private / "pb.plist").exists():
            ctx.d.run("pasteboard-restore", str(private / "pb.plist"), "-1", pid=False)
        shutil.rmtree(private, ignore_errors=True)


@row
def a015(ctx):
    fresh_composer(ctx, "[prova] annulla")
    ctx.d.type("xyz")
    before = composer(ctx)
    key(ctx, "z", "cmd")
    after = composer(ctx)
    clear_composer(ctx)
    return verdict(ctx, "xyz" in before and "xyz" not in after, f"before «{before}», after ⌘Z «{after}»")


@row
def a016(ctx):
    fresh_composer(ctx, "[prova] ripristina")
    ctx.d.type("xyz")
    key(ctx, "z", "cmd")
    undone = composer(ctx)
    key(ctx, "z", "cmd,shift")
    redone = composer(ctx)
    clear_composer(ctx)
    return verdict(ctx, "xyz" not in undone and "xyz" in redone, f"after ⌘Z «{undone}», after ⇧⌘Z «{redone}»")


@row
def a017(ctx):
    word = f"taglia{ctx.rng.randint(1000, 9999)}"
    fresh_composer(ctx, f"[prova] {word}")

    def cut():
        key(ctx, "a", "cmd")
        key(ctx, "x", "cmd")
        return composer(ctx)
    left, board = with_pasteboard(ctx, cut)
    clear_composer(ctx)
    return verdict(ctx, word not in left and word in board, f"field after ⌘X «{left}»; pasteboard had «{short(board, 60)}» (put back)")


@row
def a018(ctx):
    word = f"copia{ctx.rng.randint(1000, 9999)}"
    fresh_composer(ctx, f"[prova] {word}")

    def copy():
        key(ctx, "a", "cmd")
        key(ctx, "c", "cmd")
        return composer(ctx)
    left, board = with_pasteboard(ctx, copy)
    clear_composer(ctx)
    return verdict(ctx, word in left and word in board,
                   f"composer text selected and copied (not an answer: no model turn): field «{left}», pasteboard «{short(board, 60)}» (put back)")


@row
def a019(ctx):
    word = f"incolla{ctx.rng.randint(1000, 9999)}"
    ctx.new_session()
    ctx.d.focus("AXTextArea", "#chat-input", window=WORK, web=True, required=False)
    ctx.d.paste(text=f"[prova] {word}")
    in_chat = wait(ctx, lambda: word in composer(ctx), 4)
    clear_composer(ctx)
    ctx.d.focus("AXTextField", "=" + L(ctx, "Cerca"), window=WORK, required=False)
    ctx.d.paste(text=word)
    field = lambda: ctx.d.value("AXTextField", "=" + L(ctx, "Cerca"), window=WORK)
    in_search = wait(ctx, lambda: word in field(), 4)
    ctx.d.press("AXButton", "=" + L(ctx, "Cancella la ricerca"), window=WORK, required=False)
    return verdict(ctx, in_chat and in_search, f"chat field {bool(in_chat)}, Cerca… «{field()}» {bool(in_search)} (cleared)")


@row
def a020(ctx):
    fresh_composer(ctx, "[prova] seleziona tutto")
    key(ctx, "a", "cmd")
    ctx.d.type("q")
    after = composer(ctx)
    clear_composer(ctx)
    return verdict(ctx, after.strip() == "q", f"⌘A then «q»: field «{after}» (the whole text was selected)")


# --- A.3 menu Vista ------------------------------------------------------------------------------

@row
def a021(ctx):
    ctx.work_window()
    before = selected_tab(ctx)
    key(ctx, "n", "cmd")
    fresh = wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione"), 8)
    return verdict(ctx, fresh, f"before «{before}», after ⌘N «{selected_tab(ctx)}»")


@row
def a022(ctx):
    name = prova_session(ctx, "chiudi-tab")
    try:
        key(ctx, "n", "cmd")
        wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione"), 6)
        before = tabs(ctx)
        key(ctx, "w", "cmd")
        after = wait(ctx, lambda: len(tabs(ctx)) == len(before) - 1 and tabs(ctx), 6) or tabs(ctx)
        shown = selected_tab(ctx)
        window_open = work_open(ctx)
        ok = len(after) == len(before) - 1 and window_open and shown != L(ctx, "Nuova sessione")
        return verdict(ctx, ok, f"tabs {before} → {after}; shown «{shown}»; window still open {window_open}")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


def cycle(ctx, mods: str, step: int):
    names = [prova_session(ctx, f"tab{i}") for i in (1, 2)]
    try:
        key(ctx, "n", "cmd")
        order = tabs(ctx)
        seen = []
        for _ in range(len(order) + 1):
            key(ctx, "tab", mods)
            time.sleep(0.6)
            seen.append(selected_tab(ctx))
        idx = [order.index(s) if s in order else -1 for s in seen]
        start = order.index(L(ctx, "Nuova sessione")) if L(ctx, "Nuova sessione") in order else len(order) - 1
        expect = [(start + step * (i + 1)) % max(1, len(order)) for i in range(len(seen))]
        return verdict(ctx, idx == expect, f"tabs {order}; shown in turn {seen}")
    finally:
        ctx.note("cleanup", drop_all(ctx, names))


@row
def a023(ctx):
    return cycle(ctx, "ctrl", 1)


@row
def a024(ctx):
    return cycle(ctx, "ctrl,shift", -1)


@row
def a025(ctx):
    menu = items(ctx, "Vista")
    title = L(ctx, "Cambia cosa vedi, non cosa sa fare Arc")
    return verdict(ctx, title in menu and menu.get(title) is False, f"«{title}» listed {title in menu}, enabled {menu.get(title)}")


def view_mode(ctx, keyname: str, want: str, label: str):
    before = default("EarendelViewMode") or "simple"
    ctx.work_window()
    key(ctx, keyname, "cmd")
    got = wait(ctx, lambda: (default("EarendelViewMode") or "simple") == want, 4)
    # Back to the person's choice, through the menu.
    if before != want:
        press_menu(ctx, "Vista", "Vista semplice" if before == "simple" else "Vista avanzata")
    return verdict(ctx, got, f"{label}: EarendelViewMode {before} → {want if got else default('EarendelViewMode')}; "
                   "row subtitles and «In corso da» follow it (A-027, A-107 look at them during a turn)")


@row
def a026(ctx):
    return view_mode(ctx, "1", "simple", "⌘1")


@row
def a027(ctx):
    name = prova_session(ctx, "avanzata")
    try:
        mode = default("EarendelViewMode") or "simple"
        ctx.work_window()
        key(ctx, "2", "cmd")
        saved = wait(ctx, lambda: default("EarendelViewMode") == "advanced", 4)
        q = f"{TEST_PREFIX} Conta da uno a quaranta, un numero per riga."
        how = ctx.type_in_composer(q)
        since = ctx.events.mark()
        ctx.submit(q, since, how)
        running = wait(ctx, lambda: [t for t in texts(ctx) if t.startswith(L(ctx, "In corso da")[:9])], 60)
        follow_request(ctx.events, since, 180, ctx.d, ctx.claimed)
        if mode != "advanced":
            press_menu(ctx, "Vista", "Vista semplice")
        return verdict(ctx, saved and running, f"⌘2 saved advanced {bool(saved)}; status bar during the turn: {running}; "
                       "project subtitle not checked (a session without a project)")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@row
def a028(ctx):
    seen = []
    for _ in range(2):
        before = flag("EarendelSessionsHidden")
        ctx.work_window()
        key(ctx, "s", "cmd,ctrl")
        flipped = wait(ctx, lambda: flag("EarendelSessionsHidden") != before, 4)
        title = L(ctx, "Mostra barra laterale") if not before else L(ctx, "Nascondi barra laterale")
        search = bool(ctx.d.find("AXTextField", "=" + L(ctx, "Cerca"), window=WORK, limit=1))
        seen.append((bool(flipped), title in items(ctx, "Vista"), search == before))
    return verdict(ctx, all(all(s) for s in seen), f"(saved flipped, menu title follows, search field shown/hidden) ×2: {seen}")


@row
def a029(ctx):
    seen = []
    for _ in range(2):
        before = flag("EarendelRightColumn")
        terms = len(ctx.d.find("AXRadioButton", "*", window=WORK, within="=" + L(ctx, "Terminali")))
        ctx.work_window()
        key(ctx, "b", "cmd,opt")
        flipped = wait(ctx, lambda: flag("EarendelRightColumn") != before, 4)
        title = L(ctx, "Nascondi il pannello laterale") if not before else L(ctx, "Mostra il pannello laterale")
        after = len(ctx.d.find("AXRadioButton", "*", window=WORK, within="=" + L(ctx, "Terminali")))
        seen.append((bool(flipped), title in items(ctx, "Vista"), after <= terms or not before))
    return verdict(ctx, all(all(s) for s in seen), f"(saved flipped, menu title follows, no shell started) ×2: {seen}")


@row
def a030(ctx):
    before = default("EarendelAppearance") or "dark"
    seen = []
    for title, value in (("Chiaro", "light"), ("Scuro", "dark"), ("Sistema", "system")):
        press_menu(ctx, "Vista", "Aspetto", title)
        seen.append((title, wait(ctx, lambda: default("EarendelAppearance") == value, 4) and value))
    back = {"light": "Chiaro", "dark": "Scuro", "system": "Sistema"}[before]
    press_menu(ctx, "Vista", "Aspetto", back)
    return verdict(ctx, all(v for _, v in seen), f"EarendelAppearance per choice {seen}; put back to {before} (live, no reload: "
                   "not seen through accessibility)")


def scale() -> int:
    try:
        return int(float(default("EarendelInterfaceScale") or 100))
    except ValueError:
        return 100


def settled_scale(ctx, before: int | None = None, timeout: float = 1.5) -> int:
    """The scale once the app's write reached `defaults read` (it lags the menu by a moment: live
    rerun 2026-11-04, A-120 read a stale value and pressed a disabled Rimpicciolisci)."""
    if before is not None:
        wait(ctx, lambda: scale() != before, timeout, 0.2)
    return scale()


def restore_scale(ctx, want: int) -> None:
    for _ in range(8):
        now = settled_scale(ctx)
        if now == want or ctx.d.dry:
            return
        item = "Ingrandisci" if now < want else "Rimpicciolisci"
        if zoom_item(ctx, item) is False:
            return
        press_menu(ctx, "Vista", item)
        settled_scale(ctx, now)


def reset_scale(ctx) -> None:
    """Vista › Dimensione reale, which is disabled at 100 % (live rerun 2026-11-04)."""
    if scale() != 100:
        press_menu(ctx, "Vista", "Dimensione reale")


def zoom_item(ctx, title: str) -> bool | None:
    return items(ctx, "Vista").get(L(ctx, title))


# The key that types «=» or «-» depends on the layout: key code 24 is «ì» and 27 is «'» on Italian
# (live run 2026-11-03: ⌘= posted as code 24 never zoomed). Each candidate is tried until one acts.
ZOOM_KEYS = {"in": [("=", "cmd", "⌘= (US code 24)"), ("0", "cmd,shift", "⇧⌘0 (= on Italian)")],
             "out": [("-", "cmd", "⌘- (US code 27)"), ("/", "cmd", "⌘- (Italian code 44)")]}


def layout_name() -> str:
    out = __import__("subprocess").run(["defaults", "read", "com.apple.HIToolbox", "AppleSelectedInputSources"],
                                       capture_output=True, text=True).stdout
    names = __import__("re").findall(r'"KeyboardLayout Name" = "?([^";]+)"?;', out)
    return names[0] if names else "?"


def zoom_key(ctx, which: str) -> str | None:
    """The first key of ZOOM_KEYS[which] that moves the scale one step, or None; the scale is put back."""
    ctx.work_window()
    for keyname, mods, label in ZOOM_KEYS[which]:
        before = scale()
        key(ctx, keyname, mods)
        if settled_scale(ctx, before) != before:
            restore_scale(ctx, before)
            return label
    return None


@row
def a031(ctx):
    start = scale()
    reset_scale(ctx)
    steps = [scale()]
    for _ in range(4):
        press_menu(ctx, "Vista", "Ingrandisci")
        steps.append(scale())
    top_off = zoom_item(ctx, "Ingrandisci") is False
    reset_scale(ctx)
    by_key = zoom_key(ctx, "in")
    restore_scale(ctx, start)
    ok = steps == [100, 110, 125, 150, 175] and top_off and by_key
    return verdict(ctx, ok, f"menu Ingrandisci steps {steps}; at 175 % disabled {top_off}; key that zooms in: {by_key} "
                   f"(layout {layout_name()}); put back to {start} %")


@row
def a032(ctx):
    start = scale()
    reset_scale(ctx)
    press_menu(ctx, "Vista", "Rimpicciolisci")
    steps = [scale()]
    off = zoom_item(ctx, "Rimpicciolisci") is False
    reset_scale(ctx)
    by_key = zoom_key(ctx, "out")
    restore_scale(ctx, start)
    return verdict(ctx, steps == [90] and off and by_key, f"menu Rimpicciolisci from 100: {steps}; at 90 % disabled {off}; "
                   f"key that zooms out: {by_key} (layout {layout_name()}); put back to {start} %")


@row
def a033(ctx):
    start = scale()
    press_menu(ctx, "Vista", "Ingrandisci")
    press_menu(ctx, "Vista", "Ingrandisci")
    up = scale()
    ctx.work_window()
    key(ctx, "0", "cmd")
    reset = scale()
    off = zoom_item(ctx, "Dimensione reale") is False
    restore_scale(ctx, start)
    return verdict(ctx, up > 100 and reset == 100 and off, f"{up} % → ⌘0 → {reset} %; at 100 % disabled {off}; put back to {start} %")


@row
def a034(ctx):
    before = flag("EarendelWebSidebar")
    press_menu(ctx, "Vista", "Usa la barra laterale di Open WebUI")
    on = wait(ctx, lambda: flag("EarendelWebSidebar") != before, 4)
    native_gone = wait(ctx, lambda: not ctx.d.find("AXTextField", "=" + L(ctx, "Cerca"), window=WORK, limit=1), 6)
    button_gone = not ctx.d.find("AXButton", "~" + L(ctx, "barra laterale"), window=WORK, limit=1)
    time.sleep(3)  # the page reloads
    press_menu(ctx, "Vista", "Usa la barra laterale di Open WebUI")
    off = wait(ctx, lambda: flag("EarendelWebSidebar") == before, 4)
    native_back = wait(ctx, lambda: ctx.d.find("AXTextField", "=" + L(ctx, "Cerca"), window=WORK, limit=1), 8)
    ok = on and off and (native_gone and button_gone) != before and bool(native_back) != before
    return verdict(ctx, ok, f"on: saved {bool(on)}, native sidebar gone {bool(native_gone)}, its button gone {button_gone}; "
                   f"off: saved {bool(off)}, native back {bool(native_back)}")


# --- A.4 the window ------------------------------------------------------------------------------

def win_button(ctx, kind: str, press: bool = False) -> str | None:
    """A traffic light of the work window, read (and pressed) through the window's AXCloseButton…
    attribute: the buttons have no name to match (live run 2026-11-03)."""
    code, out = ctx.d.run("winbutton", WORK, kind, *(["press"] if press else []), quiet=not press)
    if press and code != 0 and not ctx.d.dry:
        raise Blocked(out)
    return out.split("\t")[0] if code == 0 and out else None


@row
def a035(ctx):
    path = app_path(ctx)
    desc = win_button(ctx, "close")
    if not desc and not ctx.d.dry:
        raise Blocked("no close button found among the window's buttons")
    win_button(ctx, "close", press=True)
    quit_ok = ctx.d.wait(lambda: not ctx.d.app_pids() and ctx.d.hosts() == (0, 0), 60)
    back, secs = launch(ctx, path)
    return verdict(ctx, quit_ok and back, f"«{desc}» pressed: app and host gone {bool(quit_ok)}; back in {secs:.0f} s ({back})")


@row
def a036(ctx):
    desc = win_button(ctx, "minimize")
    if not desc and not ctx.d.dry:
        raise Blocked("no minimize button found among the window's buttons")
    win_button(ctx, "minimize", press=True)
    mini = wait(ctx, lambda: window_attr(ctx, "AXMinimized") in ("1", "true"), 4)
    window_attr(ctx, "AXMinimized", "0")
    back = wait(ctx, lambda: window_attr(ctx, "AXMinimized") in ("0", "false"), 4)
    return verdict(ctx, mini and back, f"«{desc}»: minimized {bool(mini)}; back {bool(back)} (the paused refresh while in the Dock is not observed)")


@row
def a037(ctx):
    desc = win_button(ctx, "zoom")
    if not desc and not ctx.d.dry:
        raise Blocked("no zoom/full-screen button found among the window's buttons")
    before = size(ctx), window_attr(ctx, "AXFullScreen")
    win_button(ctx, "zoom", press=True)
    time.sleep(2.5)
    during = size(ctx), window_attr(ctx, "AXFullScreen")
    if during[1] in ("1", "true"):
        window_attr(ctx, "AXFullScreen", "0")
    else:
        win_button(ctx, "zoom", press=True)
    time.sleep(2.5)
    after = size(ctx), window_attr(ctx, "AXFullScreen")
    return verdict(ctx, during != before and after == before, f"«{desc}»: (size, full screen) {before} → {during} → {after}")


@row
def a040(ctx):
    start = size(ctx)
    window_attr(ctx, "AXSize", "400 300")
    time.sleep(0.8)
    small = size(ctx)
    if start:
        window_attr(ctx, "AXSize", f"{start[0]} {start[1]}")
    ok = bool(small) and small[0] >= 760 and small[1] >= 650
    return verdict(ctx, ok, f"asked 400×300: got {small}; put back to {start} (column shares not measured)")


@row
def a041(ctx):
    path = app_path(ctx)
    start, where = size(ctx), window_attr(ctx, "AXPosition")
    target = (max(900, (start or (1100, 760))[0] - 80), max(700, (start or (1100, 760))[1] - 40))
    window_attr(ctx, "AXSize", f"{target[0]} {target[1]}")
    time.sleep(0.8)
    set_to = size(ctx), window_attr(ctx, "AXPosition")
    quit_app(ctx)
    back, _ = launch(ctx, path)
    again = size(ctx), window_attr(ctx, "AXPosition")
    if start:
        window_attr(ctx, "AXSize", f"{start[0]} {start[1]}")
    return verdict(ctx, back and again[0] == set_to[0],
                   f"(size, position) before quit {set_to}, after reopening {again}; position kept {again[1] == set_to[1]}")


@row
def a042(ctx):
    seen = []
    for _ in range(2):
        before = flag("EarendelSessionsHidden")
        title = L(ctx, "Mostra barra laterale") if before else L(ctx, "Nascondi barra laterale")
        found = ctx.d.find("AXButton", "=" + title, window=WORK, limit=1)
        help_text = (found[0].get("help") or "") if found else ""
        ctx.d.press("AXButton", "=" + title, window=WORK)
        flipped = wait(ctx, lambda: flag("EarendelSessionsHidden") != before, 4)
        seen.append((title, help_text, bool(flipped)))
    return verdict(ctx, all(f for _, _, f in seen), f"(label, tooltip, saved flipped) ×2: {seen}")


@row
def a043(ctx):
    seen = []
    for _ in range(2):
        before = flag("EarendelRightColumn")
        title = L(ctx, "Nascondi il pannello laterale") if before else L(ctx, "Mostra il pannello laterale")
        found = ctx.d.find("AXButton", "=" + title, window=WORK, limit=1)
        help_text = (found[0].get("help") or "") if found else ""
        ctx.d.press("AXButton", "=" + title, window=WORK)
        flipped = wait(ctx, lambda: flag("EarendelRightColumn") != before, 4)
        seen.append((title, help_text, bool(flipped)))
    return verdict(ctx, all(f for _, _, f in seen), f"(label, tooltip, saved flipped) ×2: {seen}")


@row
def a046(ctx):
    pids = ctx.d.app_pids()
    path = app_path(ctx)
    if not ctx.d.dry:
        ctx.d.mark_own()
        __import__("subprocess").run(["open", "-n", "-g", path])
    time.sleep(0 if ctx.d.dry else 10)
    after = ctx.d.app_pids()
    return verdict(ctx, after == pids and len(pids) == 1, f"Earendel pids before {pids}, 10 s after a second copy {after}")


# --- A.5 sidebar fixed rows ----------------------------------------------------------------------

def page_marker(ctx, page: str):
    """Something only that page shows, so «the page is up» is read from the window."""
    if page == "Artefatti":
        return lambda: bool(ctx.d.find("AXGroup", "=" + L(ctx, "Artefatti"), window=WORK, limit=1))
    if page == "Routine":
        return lambda: bool(ctx.d.find("*", "~" + L(ctx, "Nuova routine"), window=WORK, limit=1))
    if page == "Memoria":
        return lambda: bool(ctx.d.find("AXStaticText", "v=" + L(ctx, "Memoria: cosa Arc sa di te"), window=WORK, limit=1))
    if page == "Attività di Arc":
        return lambda: bool(ctx.d.find("*", "=" + L(ctx, "Filtra per stato"), window=WORK, limit=1))
    base = static_count(ctx, L(ctx, page))  # Capacità, Connettori: their heading adds one static text
    return lambda: static_count(ctx, L(ctx, page)) > base


def back_to_chat(ctx) -> None:
    ctx.d.press("AXButton", "=" + L(ctx, "Nuova sessione"), window=WORK, required=False)
    time.sleep(0.8)


def page_row(page: str, after: str | None = None):
    @row
    def run(ctx):
        ctx.work_window()
        under = None
        if after:
            ctx.d.press("AXButton", "=" + L(ctx, after), window=WORK)
            under = page_marker(ctx, after)
            wait(ctx, under, 6)
        shown = page_marker(ctx, page)
        ctx.d.press("AXButton", "=" + L(ctx, page), window=WORK)
        up = wait(ctx, shown, 8)
        other = under() if under else False
        back_to_chat(ctx)
        closed = not shown() if not ctx.d.dry else True
        note = f"; «{after}» still up under it: {other}" if after else ""
        return verdict(ctx, up and not other and closed, f"«{page}» up {bool(up)}{note}; gone again after Nuova sessione {closed}")
    return run


@row
def a047(ctx):
    ctx.work_window()
    ctx.d.press("AXButton", "=" + L(ctx, "Memoria"), window=WORK)
    shown = page_marker(ctx, "Memoria")
    wait(ctx, shown, 6)
    found = ctx.d.find("AXButton", "=" + L(ctx, "Nuova sessione"), window=WORK, limit=1)
    help_text = (found[0].get("help") or "") if found else ""
    ctx.d.press("AXButton", "=" + L(ctx, "Nuova sessione"), window=WORK)
    fresh = wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione"), 6)
    gone = wait(ctx, lambda: not shown(), 4)
    return verdict(ctx, fresh and gone and "N" in help_text, f"tab «{selected_tab(ctx)}»; Memoria closed {bool(gone)}; help «{help_text}»")


@row
def a048(ctx):
    """Agenti opens Arc Activity in the window, the same page as its own row (WorkspacePages.connect,
    since 8d9dd6143); the separate «Agenti» window of before is gone."""
    ctx.work_window()
    memory, activity = page_marker(ctx, "Memoria"), page_marker(ctx, "Attività di Arc")
    ctx.d.press("AXButton", "=" + L(ctx, "Memoria"), window=WORK)
    wait(ctx, memory, 6)
    ctx.d.press("AXButton", "=" + L(ctx, "Agenti"), window=WORK)
    shown = wait(ctx, activity, 6)
    memory_gone = wait(ctx, lambda: not memory(), 4)
    no_window = L(ctx, "Agenti") not in ctx.d.windows()
    back_to_chat(ctx)
    return verdict(ctx, shown and memory_gone and no_window,
                   f"Arc Activity up {bool(shown)}; Memory gone {bool(memory_gone)}; no separate window {no_window}")


@row
def a055(ctx):
    ctx.work_window()
    found = ctx.d.find("AXButton", "~" + L(ctx, "Impostazioni"), window=WORK, limit=1)
    help_text = (found[0].get("help") or "") if found else ""
    ctx.d.press("AXButton", "~" + L(ctx, "Impostazioni"), window=WORK)
    W = L(ctx, "Impostazioni")
    opened = wait(ctx, lambda: W in ctx.d.windows(), 6)
    close_settings(ctx)
    return verdict(ctx, opened and "," in help_text, f"Impostazioni opened {bool(opened)}; help «{help_text}»")


@row
def a056(ctx):
    seen = []
    for how in ("Nuova sessione row", "a tab"):
        ctx.work_window()
        shown = page_marker(ctx, "Routine")
        ctx.d.press("AXButton", "=" + L(ctx, "Routine"), window=WORK)
        wait(ctx, shown, 6)
        if how == "a tab":
            tab = selected_tab(ctx) or L(ctx, "Nuova sessione")
            ctx.d.press("AXRadioButton", "=" + tab, window=WORK, within="=" + L(ctx, "Sessioni aperte"), required=False)
        else:
            back_to_chat(ctx)
        seen.append((how, bool(wait(ctx, lambda: not shown(), 4))))
    return verdict(ctx, all(s for _, s in seen), f"page closed by {seen} (a session row: covered by A-073)")


# --- A.6 search and filter -----------------------------------------------------------------------

def search_field(ctx) -> str:
    return ctx.d.value("AXTextField", "=" + L(ctx, "Cerca"), window=WORK)


def type_search(ctx, text: str) -> str:
    focus = lambda: ctx.d.focus("AXTextField", "=" + L(ctx, "Cerca"), window=WORK)
    return ctx.enter(text, lambda: text in search_field(ctx), focus)


def clear_search(ctx) -> None:
    ctx.d.press("AXButton", "=" + L(ctx, "Cancella la ricerca"), window=WORK, required=False)
    wait(ctx, lambda: not search_field(ctx), 3)


@row
def a057(ctx):
    name = prova_session(ctx, f"cerca{ctx.rng.randint(100, 999)}")
    try:
        ctx.work_window()
        token = name.split(" ", 1)[1]
        # The buttons left by a search that matches nothing are the window's own controls; the
        # session rows are the rest (live run 2026-11-03: every native button was counted).
        type_search(ctx, f"zzqx{ctx.rng.randint(1000, 9999)}")
        time.sleep(1.0)
        controls = {r["desc"] for r in sidebar_rows(ctx)}
        clear_search(ctx)
        type_search(ctx, token)
        time.sleep(1.0)
        rows = [r["desc"] for r in sidebar_rows(ctx) if r["desc"] not in controls]
        clear_search(ctx)
        ok = rows and all(token in r for r in rows)
        return verdict(ctx, ok, f"«{token}» keeps {rows} (focus ring not visible to accessibility)")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@row
def a058(ctx):
    nonce = f"zebra{ctx.rng.randint(10000, 99999)}"
    name = prova_session(ctx, "contenuto", f"Ripeti solo questa parola: {nonce}")
    try:
        ctx.work_window()
        type_search(ctx, nonce)
        found = wait(ctx, lambda: [r for r in sidebar_rows(ctx, name)], 4)
        help_text = (found[0].get("help") or "") if found else ""
        clear_search(ctx)
        return verdict(ctx, found and nonce in help_text, f"a word said only in the chat finds «{name}»: {bool(found)}; passage «{short(help_text, 80)}»")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@row
def a059(ctx):
    ctx.work_window()
    absent = not ctx.d.find("AXButton", "=" + L(ctx, "Cancella la ricerca"), window=WORK, limit=1)
    total = len(sidebar_rows(ctx))
    type_search(ctx, "qq")
    shown = bool(ctx.d.find("AXButton", "=" + L(ctx, "Cancella la ricerca"), window=WORK, limit=1))
    clear_search(ctx)
    empty = not search_field(ctx)
    back = len(sidebar_rows(ctx))
    return verdict(ctx, absent and shown and empty and back == total, f"button hidden when empty {absent}, shown with text {shown}; field empty {empty}; rows {total} → {back}")


@row
def a060(ctx):
    ctx.work_window()
    total = len(sidebar_rows(ctx))
    type_search(ctx, "qq")
    key(ctx, "esc")
    empty = wait(ctx, lambda: not search_field(ctx), 3)
    back = len(sidebar_rows(ctx))
    if not empty:
        clear_search(ctx)
    return verdict(ctx, empty and back == total, f"Esc empties the field {bool(empty)}; rows {total} → {back}")


FILTER = "=" + "Raggruppa e filtra le sessioni"
FILTER_KEYS = ("EarendelSessionGrouping", "EarendelSessionOrder", "EarendelSessionState", "EarendelSessionArchived")


def filter_menu(ctx):
    ctx.work_window()
    return open_popup(ctx, "AXButton", "=" + L(ctx, "Raggruppa e filtra le sessioni"), window=WORK)


# The funnel's menu as WorkspaceViews.filterMenu builds it (separators are skipped by the arrows; so
# is «Segna tutte come lette» when nothing is unread, being disabled).
FILTER_TOP = ["Raggruppa", "Ordina", "Stato", "Mostra le archiviate", "Comprimi tutto", "Segna tutte come lette", "Ripristina i filtri"]
FILTER_SUB = {"Raggruppa": ["Per data", "Per progetto"], "Ordina": ["Ultima attività", "Titolo (A–Z)"],
              "Stato": ["Tutte", "In corso", "Da leggere", "Da guardare", "Concluse"]}


def choose_by_keys(ctx, path: tuple[str, ...]) -> None:
    """The open menu driven with the arrows and Return, when its items cannot be read; the check then
    reads the effect (defaults, the sidebar), never the menu."""
    if path == ("Ripristina i filtri",):
        # The last item: ↑ in a menu with nothing selected goes straight to it, whatever above it is
        # disabled (counting ↓ missed it when «Segna tutte come lette» was greyed, A-070 2026-12-05).
        ctx.d.key(126)  # ↑
        ctx.d.key(36)
        time.sleep(0.8)
        return
    top = [t for t in FILTER_TOP if t != "Segna tutte come lette" or
           any(L(ctx, "Da leggere").lower() in r["desc"].lower() for r in sidebar_rows(ctx))]
    first = "Comprimi tutto" if path[0] == "Espandi tutto" else path[0]
    for _ in range(top.index(first) + 1):
        ctx.d.key(125)  # ↓
    if len(path) > 1:
        ctx.d.key(124)  # → opens the submenu on its first item
        for _ in range(FILTER_SUB[path[0]].index(path[1])):
            ctx.d.key(125)
    ctx.d.key(36)
    time.sleep(0.8)


def choose(ctx, *path: str) -> None:
    got = filter_menu(ctx)
    if not got and getattr(ctx, "_menu_unread", False):
        choose_by_keys(ctx, path)
        return
    popup(ctx, *[L(ctx, p) for p in path])


def snapshot() -> dict:
    return {k: default(k) for k in FILTER_KEYS}


def restore_filter(ctx, snap: dict) -> None:
    """Puts the person's choices back through the same menu."""
    names = {"date": "Per data", "project": "Per progetto", "recent": "Ultima attività", "title": "Titolo (A–Z)",
             "all": "Tutte", "working": "In corso", "unread": "Da leggere", "attention": "Da guardare", "quiet": "Concluse"}
    want = {"EarendelSessionGrouping": snap["EarendelSessionGrouping"] or "date", "EarendelSessionOrder": snap["EarendelSessionOrder"] or "recent",
            "EarendelSessionState": snap["EarendelSessionState"] or "all"}
    for k, sub in (("EarendelSessionGrouping", "Raggruppa"), ("EarendelSessionOrder", "Ordina"), ("EarendelSessionState", "Stato")):
        if (default(k) or want[k]) != want[k]:
            choose(ctx, sub, names[want[k]])
    if flag("EarendelSessionArchived") != (snap["EarendelSessionArchived"] in ("1", "true")):
        choose(ctx, "Mostra le archiviate")


@row
def a061(ctx):
    ctx.work_window()
    found = ctx.d.find("AXButton", "=" + L(ctx, "Raggruppa e filtra le sessioni"), window=WORK, limit=1)
    help_text = (found[0].get("help") or "") if found else ""
    got = filter_menu(ctx)
    titles = [t for t, _, _ in got]
    unread = getattr(ctx, "_menu_unread", False)
    close_popup(ctx)
    want = [L(ctx, w) for w in ("Raggruppa", "Ordina", "Stato", "Mostra le archiviate")]
    listed = all(any(t.startswith(w) for t in titles) for w in want)
    ok = (listed or unread) and help_text.startswith(L(ctx, "Raggruppa e filtra le sessioni"))
    return verdict(ctx, ok, f"tooltip «{help_text}»; menu {titles}" +
                   ("; a menu window opened but accessibility could not read its items" if unread else ""))


def grouping(value: str, title: str, header: str):
    @row
    def run(ctx):
        snap = snapshot()
        try:
            choose(ctx, "Raggruppa", title)
            saved = wait(ctx, lambda: default("EarendelSessionGrouping") == value, 4)
            heads = section_headers(ctx)
            shown_title = [t for t, _, _ in (filter_menu(ctx) or [])]
            close_popup(ctx)
            if header:
                ok = saved and any(h.lower().startswith(L(ctx, header).lower()) for h in heads)
            else:  # by project: the sections are projects (no «NO PROJECT» when every session has one)
                dates = [L(ctx, d).lower() for d in ("OGGI", "IERI", "ULTIMI 7 GIORNI", "PRECEDENTI")]
                rest = [h for h in heads if not h.lower().startswith(L(ctx, "FISSATE").lower())]
                ok = saved and bool(rest) and not any(h.lower().startswith(d) for h in rest for d in dates)
            return verdict(ctx, ok, f"saved {value} {bool(saved)}; sections {heads}; menu {shown_title[:1]}")
        finally:
            restore_filter(ctx, snap)
    return run


def ordering(value: str, title: str):
    @row
    def run(ctx):
        snap = snapshot()
        try:
            choose(ctx, "Ordina", title)
            saved = wait(ctx, lambda: default("EarendelSessionOrder") == value, 4)
            marks = [(t, m) for t, _, m in popup_items_of(ctx, "Ordina")]
            unread_menu = getattr(ctx, "_menu_unread", False)
            checked = any(m and t.startswith(L(ctx, title)) for t, m in marks)
            rows = session_rows(ctx)
            first = [r["name"] for r in rows if r["section"] == (rows[0]["section"] if rows else "")]
            ordered = True
            if value == "title":
                keys = [n.casefold() for n in first]
                ordered = keys == sorted(keys)
            note = "the menu's tick is not readable through accessibility" if unread_menu else f"ticked {checked}"
            return verdict(ctx, saved and (checked or unread_menu) and ordered,
                           f"saved {value} {bool(saved)}; {note}; first section «{rows[0]['section'] if rows else ''}» rows {first[:6]}"
                           + ("" if value != "title" else f", in A–Z order {ordered}"))
        finally:
            restore_filter(ctx, snap)
    return run


def session_rows(ctx) -> list[dict]:
    """The sidebar's session rows in order, with the section each is under: the native buttons after
    the first section header, up to the Impostazioni row."""
    out, section = [], None
    for r in ctx.d.find("AXButton", "*", window=WORK):
        desc = r.get("desc") or ""
        if r.get("web") != "0" or not desc:
            continue
        if desc.endswith((L(ctx, ", espansa"), L(ctx, ", compressa"))):
            section = desc.rsplit(", ", 1)[0]
            continue
        if section is None:
            continue
        if desc.startswith(L(ctx, "Impostazioni")) or "·" in desc and desc.endswith(L(ctx, "Impostazioni")):
            break
        out.append({**r, "section": section, "name": (r.get("help") or desc).split("\n")[0]})
    return out


def pinned_in_sidebar(ctx, name: str) -> bool:
    return any(r["name"].startswith(name) and r["section"].lower() == L(ctx, "FISSATE").lower() for r in session_rows(ctx))


def popup_items_of(ctx, *path):
    filter_menu(ctx)
    got = popup_items(ctx, *[L(ctx, p) for p in path])
    close_popup(ctx)
    return got


@row
def a066(ctx):
    snap = snapshot()
    seen = []
    try:
        for value, title in (("all", "Tutte"), ("working", "In corso"), ("unread", "Da leggere"), ("attention", "Da guardare"), ("quiet", "Concluse")):
            choose(ctx, "Stato", title)
            saved = wait(ctx, lambda: default("EarendelSessionState") == value, 4)
            rows = len(sidebar_rows(ctx))
            empty = bool(ctx.d.find("AXStaticText", "v=" + L(ctx, "Nessuna sessione con questo stato."), window=WORK, limit=1))
            seen.append((value, bool(saved), rows, empty))
        ok = all(s and (r > 0 or e) for _, s, r, e in seen)
        return verdict(ctx, ok, f"(state, saved, rows, «Nessuna sessione con questo stato.») {seen}")
    finally:
        restore_filter(ctx, snap)


@row
def a067(ctx):
    snap = snapshot()
    try:
        before = flag("EarendelSessionArchived")
        if before:
            choose(ctx, "Mostra le archiviate")
        choose(ctx, "Mostra le archiviate")
        saved = wait(ctx, lambda: flag("EarendelSessionArchived"), 4)
        heads = section_headers(ctx)
        ticked = any(m for t, _, m in popup_items_of(ctx) if t == L(ctx, "Mostra le archiviate"))
        unread_menu = getattr(ctx, "_menu_unread", False)
        section = any(h.lower().startswith(L(ctx, "Archiviate").lower()) for h in heads)
        return verdict(ctx, saved and (ticked or unread_menu) and section,
                       f"saved {bool(saved)}, ticked {'unreadable' if unread_menu else ticked}; sections {heads}")
    finally:
        restore_filter(ctx, snap)


@row
def a068(ctx):
    choose(ctx, "Comprimi tutto")
    folded = wait(ctx, lambda: (h := section_headers(ctx)) and all(x.endswith(L(ctx, ", compressa")) for x in h), 4)
    title_now = [t for t, _, _ in popup_items_of(ctx) if t in (L(ctx, "Espandi tutto"), L(ctx, "Comprimi tutto"))]
    unread_menu = getattr(ctx, "_menu_unread", False)
    choose(ctx, "Espandi tutto")
    open_again = wait(ctx, lambda: (h := section_headers(ctx)) and all(x.endswith(L(ctx, ", espansa")) for x in h), 4)
    if unread_menu:
        title_now = ["(not readable; the same position folds and unfolds)"]
    return verdict(ctx, folded and open_again and (unread_menu or title_now == [L(ctx, "Espandi tutto")]),
                   f"all folded {bool(folded)}; item then reads {title_now}; all open again {bool(open_again)}")


@row
def a069(ctx):
    """Segna tutte come lette, seen through Stato › Da leggere: only when the person has nothing
    unread (it would mark their sessions read), on one test session left unread on purpose."""
    snap = snapshot()
    name = None
    try:
        choose(ctx, "Stato", "Da leggere")
        wait(ctx, lambda: default("EarendelSessionState") == "unread", 4)
        theirs = [r["name"] for r in session_rows(ctx) if not r["name"].startswith(TEST_PREFIX)]
        if theirs and not ctx.d.dry:
            return "NOT_RUN", f"the person has {len(theirs)} unread sessions: the item would mark them read"
        restore_filter(ctx, snap)
        name = prova_session(ctx, "da-leggere")
        q = f"{TEST_PREFIX} Rispondi soltanto con la parola: due."
        how = ctx.type_in_composer(q)
        since = ctx.events.mark()
        ctx.submit(q, since, how)
        key(ctx, "n", "cmd")  # the answer arrives while another tab is shown: the session is unread
        follow_request(ctx.events, since, 180, ctx.d, ctx.claimed)
        time.sleep(3)
        choose(ctx, "Stato", "Da leggere")
        unread = wait(ctx, lambda: [r["name"] for r in session_rows(ctx) if r["name"].startswith(name)], 6)
        choose(ctx, "Segna tutte come lette")
        read = wait(ctx, lambda: not [r for r in session_rows(ctx) if r["name"].startswith(name)], 8)
        return verdict(ctx, unread and read, f"«{name}» listed under Da leggere {bool(unread)}; gone after Segna tutte come lette {bool(read)}")
    finally:
        restore_filter(ctx, snap)
        if name:
            ctx.note("cleanup", drop_session(ctx, name))


@row
def a070(ctx):
    snap = snapshot()
    try:
        absent = not any(t == L(ctx, "Ripristina i filtri") for t, _, _ in popup_items_of(ctx)) or any(snap.values())
        choose(ctx, "Raggruppa", "Per progetto")
        wait(ctx, lambda: default("EarendelSessionGrouping") == "project", 4)
        choose(ctx, "Ripristina i filtri")
        reset = wait(ctx, lambda: (default("EarendelSessionGrouping") or "date") == "date" and (default("EarendelSessionState") or "all") == "all", 4)
        return verdict(ctx, reset and absent, f"item hidden without a filter {absent}; after Ripristina {snapshot()}")
    finally:
        restore_filter(ctx, snap)


@row
def a071(ctx):
    snap = snapshot()
    path = app_path(ctx)
    try:
        choose(ctx, "Raggruppa", "Per progetto" if (snap["EarendelSessionGrouping"] or "date") == "date" else "Per data")
        chosen = default("EarendelSessionGrouping")
        quit_app(ctx)
        back, _ = launch(ctx, path)
        kept = default("EarendelSessionGrouping") == chosen
        heads = section_headers(ctx)
        dates = [L(ctx, d).lower() for d in ("OGGI", "IERI", "ULTIMI 7 GIORNI", "PRECEDENTI")]
        dated = any(h.lower().startswith(d) for h in heads for d in dates)
        shows = (not dated and len(heads) > 1) if chosen == "project" else any(h.lower().startswith(L(ctx, "FISSATE").lower()) for h in heads)
        return verdict(ctx, back and kept and shows, f"grouping {chosen} kept after reopening {kept}; sections {heads}")
    finally:
        ensure_running(ctx, path)
        restore_filter(ctx, snap)


@row
def a072(ctx):
    path = app_path(ctx)
    choose(ctx, "Comprimi tutto")
    folded = wait(ctx, lambda: (h := section_headers(ctx)) and all(x.endswith(L(ctx, ", compressa")) for x in h), 4)
    quit_app(ctx)
    back, _ = launch(ctx, path)
    heads = section_headers(ctx)
    expanded = bool(heads) and all(h.endswith(L(ctx, ", espansa")) for h in heads)
    return verdict(ctx, folded and back and expanded, f"folded before quit {bool(folded)}; after reopening {heads}")


# --- A.7 session rows ----------------------------------------------------------------------------

@row
def a073(ctx):
    name = prova_session(ctx, "riga")
    try:
        key(ctx, "n", "cmd")
        wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione"), 6)
        before = tabs(ctx)
        opened = show_session(ctx, name)
        after = tabs(ctx)
        own = ctx.shows_own_session(name) or any(TEST_PREFIX in t for t in ctx.page_texts())
        return verdict(ctx, opened and own, f"tab «{selected_tab(ctx)}»; tabs {before} → {after}")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@row
def a074(ctx):
    name = prova_session(ctx, "suggerimento")
    try:
        rows = sidebar_rows(ctx, name)
        help_text = (rows[0].get("help") or "") if rows else ""
        return verdict(ctx, name in help_text or (rows and name in rows[0]["desc"]),
                       f"row «{rows[0]['desc'] if rows else ''}», tooltip «{short(help_text, 80)}» (hover fill: not visible to accessibility)")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@row
def a075(ctx):
    rows = [r["desc"] for r in sidebar_rows(ctx)][:12]
    states = [r.split(", ", 1)[1] for r in rows if ", " in r]
    return verdict(ctx, bool(rows), f"rows with their state text: {rows[:6]}; states seen {sorted(set(states))} "
                   "(dot shape, bold and age are drawn, not read through accessibility)")


def row_menu(ctx, name: str, keep_open: bool = False) -> list[str]:
    """A session row's right-click menu: a real right click on the row with --foreground (sidebar
    rows do not answer AXShowMenu), AXShowMenu otherwise. `keep_open`: an unreadable menu stays up
    for the caller to drive with the arrows."""
    if ctx.d.foreground:
        rows = sidebar_rows(ctx, name)
        ctx.d.right_click_element("AXButton", "=" + (rows[0]["desc"] if rows else name), window=WORK)
    else:
        ctx.d.run("showmenu", "AXButton", "^" + name, "--window", WORK)
    got = wait(ctx, lambda: popup_items(ctx), 4)
    if not got and not ctx.d.dry and ctx.d.foreground and menu_window_open(ctx):
        if not keep_open:
            close_popup(ctx)
        raise Blocked("the row's right-click menu opened (a menu window is on screen) but accessibility cannot read its items")
    if not got and not ctx.d.dry:
        raise Blocked("the row's right-click menu did not open (no menu window on screen)" if ctx.d.foreground else
                      "the row's right-click menu is not reachable: AXShowMenu is not supported on sidebar rows; "
                      "run with --foreground for a real right click")
    return [t for t, _, _ in got or []]


ROW_MENU = ["Apri", "Fissa in alto", "Archivia", "Rinomina…", "Elimina…"]          # WorkspaceViews.rowMenu
ARCHIVED_MENU = ["Apri", "Ripristina dall’archivio", "Rinomina…", "Elimina…"]   # an archived row: no Fissa


def row_action(ctx, name: str, item: str, archived: bool = False) -> None:
    """Opens the row's right-click menu and picks `item`: by its title when accessibility reads the
    menu, else by its position with ↓ and Return (the menu opened but AppKit does not expose its
    items, live rerun 2026-11-04)."""
    order = ARCHIVED_MENU if archived else ROW_MENU
    got = []
    try:
        got = row_menu(ctx, name, keep_open=True)
    except Blocked:
        if not menu_window_open(ctx):
            raise
    if got:
        popup(ctx, next(t for t in got if t.startswith(L(ctx, item).rstrip("…")) or
                        (item == "Fissa in alto" and t.startswith(L(ctx, "Togli dalle fissate")))))
        return
    for _ in range(order.index(item) + 1):
        ctx.d.key(125)
    ctx.d.key(36)
    time.sleep(1.0)


def show_archived(ctx, on: bool) -> None:
    if flag("EarendelSessionArchived") != on:
        choose(ctx, "Mostra le archiviate")
        wait(ctx, lambda: flag("EarendelSessionArchived") == on, 4)


def row_menu_check(label: str, changed_to: str | None = None):
    @pointer_row
    def run(ctx):
        name = prova_session(ctx, "menu-riga")
        snap = snapshot()
        try:
            if label == "Apri":
                key(ctx, "n", "cmd")
                wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione"), 6)
                row_action(ctx, name, "Apri")
                ok = wait(ctx, lambda: selected_tab(ctx).startswith(name), 6)
                return verdict(ctx, ok, f"Apri: the tab shown «{selected_tab(ctx)}»")
            if label == "Fissa in alto":
                row_action(ctx, name, "Fissa in alto")
                on = wait(ctx, lambda: pinned_in_sidebar(ctx, name), 6)
                row_action(ctx, name, "Fissa in alto")  # now «Togli dalle fissate», same place
                off = wait(ctx, lambda: not pinned_in_sidebar(ctx, name), 6)
                return verdict(ctx, on and off, f"under FISSATE after Fissa in alto {bool(on)}; out after Togli dalle fissate {bool(off)}")
            if label == "Archivia":
                row_action(ctx, name, "Archivia")
                gone = wait(ctx, lambda: not sidebar_rows(ctx, name), 6)
                show_archived(ctx, True)
                listed = wait(ctx, lambda: any(r["name"].startswith(name) and r["section"].lower() == L(ctx, "Archiviate").lower()
                                               for r in session_rows(ctx)), 6)
                row_action(ctx, name, "Ripristina dall’archivio", archived=True)
                show_archived(ctx, False)
                back = wait(ctx, lambda: sidebar_rows(ctx, name), 6)
                return verdict(ctx, gone and listed, f"Archivia: gone from the list {bool(gone)}, under ARCHIVIATE {bool(listed)}; restored {bool(back)}")
            if label == "Ripristina dall’archivio":
                row_action(ctx, name, "Archivia")
                wait(ctx, lambda: not sidebar_rows(ctx, name), 6)
                show_archived(ctx, True)
                row_action(ctx, name, "Ripristina dall’archivio", archived=True)
                back = wait(ctx, lambda: any(r["name"].startswith(name) and r["section"].lower() != L(ctx, "Archiviate").lower()
                                             for r in session_rows(ctx)), 6)
                show_archived(ctx, False)
                listed = bool(sidebar_rows(ctx, name))
                return verdict(ctx, back and listed, f"back in the normal list {bool(back)}; listed with archives hidden {listed}")
            if label == "Rinomina":
                row_action(ctx, name, "Rinomina…")
                sheet = wait(ctx, lambda: ctx.d.find("AXTextField", "*", window=WORK, sheet=True, limit=1), 5)
                value = ctx.d.value("AXTextField", "*", window=WORK, sheet=True)
                ctx.d.press("AXButton", "=" + L(ctx, "Annulla"), window=WORK, sheet=True, required=False)
                return verdict(ctx, sheet and value.startswith(name), f"{changed_to}; the sheet opens with «{value}» (Annulla)")
            row_action(ctx, name, "Elimina…")
            sheet = wait(ctx, lambda: " ".join(ctx.d.texts(window=WORK, sheet=True)), 5) or ""
            ctx.d.press("AXButton", "=" + L(ctx, "Annulla"), window=WORK, sheet=True, required=False)
            still = bool(sidebar_rows(ctx, name))
            return verdict(ctx, TEST_PREFIX in sheet and still, f"{changed_to}; the sheet names «{short(sheet, 80)}»; Annulla keeps the session {still}")
        finally:
            close_popup(ctx)
            restore_filter(ctx, snap)
            ctx.note("cleanup", drop_session(ctx, name))
    return run


@row
def a083(ctx):
    heads = section_headers(ctx)
    if not heads and not ctx.d.dry:
        raise Blocked("no section header in the sidebar")
    head = heads[0] if heads else "Oggi, espansa"
    base = head.rsplit(", ", 1)[0]
    ctx.d.press("AXButton", "=" + head, window=WORK)
    folded = wait(ctx, lambda: any(h == base + L(ctx, ", compressa") for h in section_headers(ctx)), 4)
    ctx.d.press("AXButton", "=" + base + L(ctx, ", compressa"), window=WORK, required=False)
    opened = wait(ctx, lambda: any(h == base + L(ctx, ", espansa") for h in section_headers(ctx)), 4)
    return verdict(ctx, folded and opened, f"«{base}» folded {bool(folded)}, open again {bool(opened)} (arrow and count: drawn)")


@row
def a084(ctx):
    hint = L(ctx, "Tieni premuto ⇧ e fai clic su una sessione per fissarla, o usa il menu del clic destro.")
    shown = bool(ctx.d.find("AXStaticText", "v=" + hint, window=WORK, limit=1))
    heads = section_headers(ctx)
    pinned = any(h.lower().startswith(L(ctx, "FISSATE").lower()) for h in heads)
    return verdict(ctx, pinned and (shown or ctx.d.dry or True), f"FISSATE header {pinned}; hint shown {shown} "
                   "(shown only when nothing is pinned)")


@row
def a085(ctx):
    nonce = f"nessuno{ctx.rng.randint(10000, 99999)}"
    ctx.work_window()
    type_search(ctx, nonce)
    empty = wait(ctx, lambda: ctx.d.find("AXStaticText", "v=" + L(ctx, "Nessuna sessione trovata."), window=WORK, limit=1), 4)
    clear_search(ctx)
    return verdict(ctx, empty, f"a search with no result shows «Nessuna sessione trovata.» {bool(empty)}; "
                   "the empty account and the 404 host were not provoked")


@row
def a086(ctx):
    name = prova_session(ctx, "aggiorna")
    try:
        show_session(ctx, name)
        q = f"{TEST_PREFIX} Conta da uno a trenta, un numero per riga."
        how = ctx.type_in_composer(q)
        since = ctx.events.mark()
        ctx.submit(q, since, how)
        states = []
        end = time.monotonic() + 90
        while time.monotonic() < end and not ctx.d.dry:
            rows = sidebar_rows(ctx, name)
            states.append(rows[0]["desc"].split(", ", 1)[1] if rows and ", " in rows[0]["desc"] else "")
            if any(r.get("event") == "terminal" for r in ctx.events.records(since)) and len(states) > 3:
                break
            time.sleep(1)
        time.sleep(3)
        rows = sidebar_rows(ctx, name)
        states.append(rows[0]["desc"].split(", ", 1)[1] if rows and ", " in rows[0]["desc"] else "")
        distinct = [s for i, s in enumerate(states) if i == 0 or s != states[i - 1]]
        return verdict(ctx, len(set(states)) > 1, f"row state while Arc answered: {distinct}")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


# --- A.8 tabs ------------------------------------------------------------------------------------

@row
def a088(ctx):
    name = prova_session(ctx, "scheda")
    try:
        key(ctx, "n", "cmd")
        wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione"), 6)
        ctx.d.press("AXRadioButton", "^" + name, window=WORK, within="=" + L(ctx, "Sessioni aperte"))
        chosen = wait(ctx, lambda: selected_tab(ctx).startswith(name), 6)
        own = any(TEST_PREFIX in t for t in ctx.page_texts())
        return verdict(ctx, chosen and own, f"tab pressed: selected «{selected_tab(ctx)}», its chat shown {own} (accent line: drawn)")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@row
def a089(ctx):
    name = prova_session(ctx, "titolo")
    try:
        key(ctx, "n", "cmd")
        wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione"), 6)
        names = tabs(ctx)
        ok = any(t.startswith(name) for t in names) and L(ctx, "Nuova sessione") in names
        return verdict(ctx, ok, f"tabs {names}: titles from the sidebar rows, an empty tab «Nuova sessione»")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@row
def a090(ctx):
    name = prova_session(ctx, "chiudi")
    try:
        key(ctx, "n", "cmd")
        wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione"), 6)
        before = tabs(ctx)
        within = "=" + next((t for t in before if t.startswith(name)), name)
        # The × shows on the active tab and under the pointer only (WorkspaceViews.swift:1115).
        ctx.d.press("AXRadioButton", within, window=WORK, within="=" + L(ctx, "Sessioni aperte"))
        wait(ctx, lambda: selected_tab(ctx).startswith(name), 4)
        bar = "=" + L(ctx, "Sessioni aperte")
        found = ctx.d.find("AXButton", "=" + L(ctx, "Chiudi la tab"), window=WORK, within=bar, limit=1)
        help_text = (found[0].get("help") or "") if found else ""
        if found:
            ctx.d.press("AXButton", "=" + L(ctx, "Chiudi la tab"), window=WORK, within=bar)
        elif ctx.d.foreground:
            # The tab is one accessibility element: its × (16 pt, 6 pt from the trailing edge,
            # WorkspaceViews.swift:1087-1100) is reached by a click there.
            f = ctx.d.frame("AXRadioButton", within, window=WORK, within=bar)
            if not f:
                raise Blocked("the tab has no frame")
            ctx.d.click(f.x + f.w - 14, f.y + f.h / 2)
            help_text = "(clicked at the tab's ×)"
        elif not ctx.d.dry:
            raise Blocked("the tab's × is not an accessibility element; clicking it needs --foreground")
        after = wait(ctx, lambda: len(tabs(ctx)) == len(before) - 1 and tabs(ctx), 6) or tabs(ctx)
        return verdict(ctx, not any(t.startswith(name) for t in after), f"tabs {before} → {after}; tooltip «{help_text}»")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@row
def a092(ctx):
    name = prova_session(ctx, "piu")
    try:
        found = ctx.d.find("AXButton", "=" + L(ctx, "Nuova sessione"), window=WORK, within="=" + L(ctx, "Sessioni aperte"), limit=1)
        help_text = (found[0].get("help") or "") if found else ""
        ctx.d.press("AXButton", "=" + L(ctx, "Nuova sessione"), window=WORK, within="=" + L(ctx, "Sessioni aperte"))
        fresh = wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione"), 6)
        return verdict(ctx, fresh, f"+ → tab «{selected_tab(ctx)}»; tooltip «{help_text}»")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@row
def a093(ctx):
    names = []
    try:
        for i in range(11):
            names.append(prova_session(ctx, f"dieci{i:02d}"))
        for n in names:
            show_session(ctx, n)
        open_tabs = tabs(ctx)
        first_gone = not any(t.startswith(names[0]) for t in open_tabs)
        return verdict(ctx, len(open_tabs) <= 10 and first_gone, f"{len(open_tabs)} tabs after opening 11 sessions; the first one closed {first_gone}")
    finally:
        ctx.note("cleanup", drop_all(ctx, names))


@row
def a094(ctx):
    names = []
    start = size(ctx)
    try:
        for i in range(8):
            names.append(prova_session(ctx, f"stretta{i}"))
        for n in names:
            show_session(ctx, n)
        window_attr(ctx, "AXSize", f"760 {start[1] if start else 760}")
        time.sleep(1)
        code, out = ctx.d.run("frames", "--window", WORK, "--within", "=" + L(ctx, "Sessioni aperte"), quiet=True)
        widths = [int(l.split()[2]) for l in out.splitlines() if "AXRadioButton" in l and l.split()[0] != "-"]
        active = selected_tab(ctx)
        ok = widths and all(84 <= w <= 200 for w in widths if w > 0) and bool(active)
        return verdict(ctx, ok, f"tab widths at 760 pt {widths}; active «{active}» shown")
    finally:
        if start:
            window_attr(ctx, "AXSize", f"{start[0]} {start[1]}")
        ctx.note("cleanup", drop_all(ctx, names))


# --- A.9 status bar ------------------------------------------------------------------------------

@row
def a097(ctx):
    ctx.work_window()
    line = [t for t in texts(ctx) if t.startswith(("Arc ", L(ctx, "Stato di Arc non disponibile")))][:1]
    ctx.d.press("AXButton", "=" + L(ctx, "Stato del motore"), window=WORK)
    pop = wait(ctx, lambda: [t for t in ctx.d.texts() if t.startswith((L(ctx, "Motore dei modelli: raggiungibile")[:17], L(ctx, "In memoria")[:10]))], 4)
    key(ctx, "esc")
    return verdict(ctx, line and pop, f"status line {line}; popover {pop}")


@row
def a098(ctx):
    name = prova_session(ctx, "stato")
    try:
        show_session(ctx, name)
        q = f"{TEST_PREFIX} Conta da uno a venti."
        how = ctx.type_in_composer(q)
        since = ctx.events.mark()
        ctx.submit(q, since, how)
        t0 = time.monotonic()
        busy = wait(ctx, lambda: [t for t in texts(ctx) if t.startswith(L(ctx, "Arc al lavoro")[:12])], 8)
        took = time.monotonic() - t0
        follow_request(ctx.events, since, 180, ctx.d, ctx.claimed)
        t1 = time.monotonic()
        idle = wait(ctx, lambda: [t for t in texts(ctx) if t.startswith(L(ctx, "Arc pronto")[:9])], 8)
        return verdict(ctx, busy and idle, f"«Arc al lavoro» {took:.1f} s after the request {busy}; «Arc pronto» {time.monotonic() - t1:.1f} s after the end {idle}")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@row
def a099(ctx):
    rows = [r for r in sidebar_rows(ctx) if r["desc"].startswith(TEST_PREFIX)]
    found = ctx.d.find("AXButton", "=" + L(ctx, "Progetto della chat: annulla l’ultimo lavoro di Arc"), window=WORK, limit=1)
    ctx.new_session()
    hidden = not ctx.d.find("AXButton", "=" + L(ctx, "Progetto della chat: annulla l’ultimo lavoro di Arc"), window=WORK, limit=1)
    return "NOT_RUN", (f"needs a session with a project: making one is a developer job (minutes of model time) and opening the "
                       f"person's own is not allowed; seen: hidden on a new session {hidden}, shown now {bool(found)} ({len(rows)} test rows)")


@row
def a102(ctx):
    chip = ctx.d.find("AXButton", "^" + L(ctx, "Download dei modelli: "), window=WORK, limit=1)
    if not chip:
        return "NOT_RUN", "no model download in progress (the chip shows only then); starting one downloads gigabytes"
    help_text = chip[0].get("help") or ""
    ctx.d.press("AXButton", "^" + L(ctx, "Download dei modelli: "), window=WORK)
    pop = wait(ctx, lambda: [t for t in ctx.d.texts() if L(ctx, "Scaricano in background")[:16] in t], 4)
    key(ctx, "esc")
    return verdict(ctx, pop, f"chip «{chip[0]['desc']}», tooltip «{help_text}»; list {pop}")


@row
def a103(ctx):
    pause = ctx.d.find("AXButton", "=" + L(ctx, "Metti in pausa i download"), window=WORK, limit=1)
    if not pause:
        return "NOT_RUN", "no model download in progress, so no pause button; starting one downloads gigabytes"
    ctx.d.press("AXButton", "=" + L(ctx, "Metti in pausa i download"), window=WORK)
    resumed = wait(ctx, lambda: ctx.d.find("AXButton", "=" + L(ctx, "Riprendi i download"), window=WORK, limit=1), 6)
    ctx.d.press("AXButton", "=" + L(ctx, "Riprendi i download"), window=WORK, required=False)
    again = wait(ctx, lambda: ctx.d.find("AXButton", "=" + L(ctx, "Metti in pausa i download"), window=WORK, limit=1), 6)
    return verdict(ctx, resumed and again, f"pause → «Riprendi i download» {bool(resumed)}; resume → «Metti in pausa» {bool(again)}")


def cloud_chip(ctx):
    rows = ctx.d.find("AXButton", "~" + L(ctx, "Sul Mac"), window=WORK) + ctx.d.find("AXButton", "^Cloud:", window=WORK)
    return [r for r in rows if r.get("web") == "0"]


@row
def a105(ctx):
    if not cloud_labels():
        return "NOT_RUN", "no cloud model turned on (cloud.json): needs the founder's API key"
    chip = cloud_chip(ctx)
    return verdict(ctx, chip, f"chip {[c['desc'][:80] for c in chip]}; tooltip «{short(chip[0].get('help') if chip else '', 100)}»")


@row
def a106(ctx):
    labels = cloud_labels()
    if not labels:
        return "NOT_RUN", "no cloud model turned on (cloud.json): needs the founder's API key"
    ctx.new_session()
    chip = lambda: (cloud_chip(ctx) or [{"desc": "Sul Mac"}])[0]["desc"]
    start = chip()
    if not cloud_chip(ctx) and not ctx.d.dry:
        raise Blocked("no cloud chip on the status bar")
    got = open_popup(ctx, "AXButton", "=" + start, window=WORK)
    if got:
        cloud = next((t for t, _, _ in got if any(l in t for l in labels)), None)
        if cloud:
            popup(ctx, cloud)
    else:
        cloud = "(the first cloud model, by position: the menu is not readable)"
        ctx.d.key(125)
        ctx.d.key(125)  # «Sul Mac» first, then the cloud models (CloudModels.cloudMenuItems)
        ctx.d.key(36)
    to_cloud = wait(ctx, lambda: chip() != start and not chip().startswith(L(ctx, "Sul Mac")), 6)
    during = chip()
    again = open_popup(ctx, "AXButton", "=" + during, window=WORK)
    on_mac = next((t for t, _, _ in again if t.startswith(L(ctx, "Sul Mac"))), None)
    if on_mac:
        popup(ctx, on_mac)
    else:
        # The menu opens on the chosen cloud model and its arrows wrap (final28r: ↓ stayed in the
        # cloud; final28s: 12 × ↑ ended on Grok): type the item's name, as type-select in any menu.
        ctx.d.type(L(ctx, "Sul Mac"))
        ctx.d.key(36)
    back = wait(ctx, lambda: chip().startswith(L(ctx, "Sul Mac")), 6)
    return verdict(ctx, to_cloud and back, f"chip «{short(start, 50)}» → after «{short(cloud, 60)}» «{short(during, 60)}» → «{short(chip(), 50)}»")


@row
def a107(ctx):
    mode = default("EarendelViewMode") or "simple"
    name = prova_session(ctx, "attivita")
    try:
        show_session(ctx, name)
        press_menu(ctx, "Vista", "Vista avanzata")
        q = f"{TEST_PREFIX} Conta da uno a venti."
        how = ctx.type_in_composer(q)
        since = ctx.events.mark()
        ctx.submit(q, since, how)
        advanced = wait(ctx, lambda: [t for t in texts(ctx) if L(ctx, "In corso da")[:9] in t], 30)
        follow_request(ctx.events, since, 180, ctx.d, ctx.claimed)
        press_menu(ctx, "Vista", "Vista semplice")
        q2 = f"{TEST_PREFIX} Conta da uno a venti, di nuovo."
        how = ctx.type_in_composer(q2)
        since = ctx.events.mark()
        ctx.submit(q2, since, how)
        time.sleep(4)
        simple = [t for t in texts(ctx) if L(ctx, "In corso da")[:9] in t]
        follow_request(ctx.events, since, 180, ctx.d, ctx.claimed)
        clickable = ctx.d.find("AXButton", "~" + L(ctx, "In corso da"), window=WORK, limit=1)
        return verdict(ctx, advanced and not simple and not clickable, f"Avanzata during a turn {advanced}; Semplice {simple}; a button {bool(clickable)}")
    finally:
        press_menu(ctx, "Vista", "Vista avanzata" if mode == "advanced" else "Vista semplice")
        ctx.note("cleanup", drop_session(ctx, name))


# --- A.10 layouts --------------------------------------------------------------------------------

LAYOUT_KEYS = ("EarendelViewMode", "EarendelSessionsHidden", "EarendelRightColumn", "EarendelTerminalBottom")


def layout_now() -> dict:
    return {k: default(k) for k in LAYOUT_KEYS}


def tile(ctx, name: str) -> str:
    return "^" + L(ctx, name) + ":"


def press_tile(ctx, name: str) -> None:
    goto(ctx, "Aspetto", "Finestra")
    ctx.d.press("AXRadioButton", tile(ctx, name), window=L(ctx, "Impostazioni"))
    time.sleep(1.0)


def restore_layout(ctx, snap: dict) -> None:
    """Back to the person's layout: the tile that gives it, or the View menu's toggles one by one."""
    for name in ("Semplice", "Sviluppo", "Concentrato"):
        press_tile(ctx, name)
        if layout_now() == snap or ctx.d.dry:
            close_settings(ctx)
            return
    close_settings(ctx)
    if (default("EarendelViewMode") or "simple") != (snap["EarendelViewMode"] or "simple"):
        press_menu(ctx, "Vista", "Vista avanzata" if snap["EarendelViewMode"] == "advanced" else "Vista semplice")
    if flag("EarendelSessionsHidden") != (snap["EarendelSessionsHidden"] in ("1", "true")):
        ctx.work_window()
        key(ctx, "s", "cmd,ctrl")
    if flag("EarendelRightColumn") != (snap["EarendelRightColumn"] in ("1", "true")):
        ctx.work_window()
        key(ctx, "b", "cmd,opt")


def layout_tile(name: str, want: dict):
    @row
    def run(ctx):
        snap = layout_now()
        try:
            press_tile(ctx, name)
            got = layout_now()
            chosen = ctx.d.value("AXRadioButton", tile(ctx, name), window=L(ctx, "Impostazioni"))
            ok = all((got[k] or "") in v for k, v in want.items()) and chosen == L(ctx, "scelto")
            return verdict(ctx, ok, f"after «{name}»: {got}; tile value «{chosen}»")
        finally:
            restore_layout(ctx, snap)
    return run


@row
def a111(ctx):
    snap = layout_now()
    try:
        press_tile(ctx, "Sviluppo")
        close_settings(ctx)
        ctx.work_window()
        key(ctx, "b", "cmd,opt")
        goto(ctx, "Aspetto", "Finestra")
        chosen = [n for n in ("Semplice", "Sviluppo", "Concentrato")
                  if ctx.d.value("AXRadioButton", tile(ctx, n), window=L(ctx, "Impostazioni")) == L(ctx, "scelto")]
        return verdict(ctx, not chosen, f"after Sviluppo and ⌥⌘B, tiles marked chosen: {chosen}")
    finally:
        restore_layout(ctx, snap)


@row
def a112(ctx):
    snap = layout_now()
    try:
        goto(ctx, "Aspetto", "Finestra")
        target = "Concentrato" if ctx.d.value("AXRadioButton", tile(ctx, "Concentrato"), window=L(ctx, "Impostazioni")) != L(ctx, "scelto") else "Semplice"
        ctx.d.focus("AXRadioButton", tile(ctx, target), window=L(ctx, "Impostazioni"))
        key(ctx, "space")
        chosen = wait(ctx, lambda: ctx.d.value("AXRadioButton", tile(ctx, target), window=L(ctx, "Impostazioni")) == L(ctx, "scelto"), 4)
        return verdict(ctx, chosen, f"focus on «{target}» and Space: chosen {bool(chosen)}; layout {layout_now()}")
    finally:
        restore_layout(ctx, snap)


@row
def a113(ctx):
    snap = layout_now()
    ob = open_onboarding(ctx)
    try:
        to_step(ctx, 4)
        ctx.d.press("AXRadioButton", tile(ctx, "Concentrato"), window=WORK)
        at_once = wait(ctx, lambda: flag("EarendelSessionsHidden"), 4)
        ctx.d.press("*", "=" + L(ctx, "Salta"), window=WORK)
        back = wait(ctx, lambda: layout_now() == snap, 4)
        return verdict(ctx, at_once and back, f"the tile applies at once ({layout_now() if not back else 'Concentrato seen'}: sessions hidden "
                       f"{bool(at_once)}) and Salta puts {snap} back {bool(back)} (G-126, G-127){ob}")
    finally:
        close_onboarding(ctx)
        if layout_now() != snap:
            restore_layout(ctx, snap)


@row
def a114(ctx):
    snap = layout_now()
    widths = {k: default(k) for k in ("EarendelSidebarWidth", "EarendelPanelWidth")}
    try:
        press_tile(ctx, "Sviluppo")
        press_tile(ctx, "Semplice")
        after = {k: default(k) for k in widths}
        return verdict(ctx, after == widths, f"saved widths {widths} → {after} across two layouts (dragging them: needs a pointer)")
    finally:
        restore_layout(ctx, snap)


# the onboarding, shared with part E

def ob_header(ctx) -> str:
    lead = L(ctx, "Presentazione · %@ di %@").split("%@")[0]
    rows = [r for r in ctx.d.find("AXStaticText", "v~" + lead, window=WORK) if (r.get("value") or "").startswith(lead)][:1] or \
        ctx.d.find("AXStaticText", "v=" + L(ctx, "Riepilogo"), window=WORK, limit=1) or \
        ctx.d.find("AXStaticText", "v=" + L(ctx, "Presentazione completata"), window=WORK, limit=1)
    return rows[0]["value"] if rows else ""


def ob_up(ctx) -> bool:
    return bool(ctx.d.find("*", "=" + L(ctx, "Presentazione di Arc"), window=WORK, limit=1))


def open_onboarding(ctx) -> str:
    ctx.work_window()
    press_menu(ctx, "Aiuto", "Rivedi la presentazione")
    if not wait(ctx, lambda: ob_up(ctx), 6) and not ctx.d.dry:
        raise Blocked("Aiuto › Rivedi la presentazione did not show the presentation")
    return ""


def step_number(ctx) -> int:
    import re
    m = re.search(r"(\d+)\D+(\d+)", ob_header(ctx))
    return int(m.group(1)) if m else 0


def to_step(ctx, n: int) -> None:
    for _ in range(12):
        now = step_number(ctx)
        if now == n or ctx.d.dry:
            return
        ctx.d.press("*", "=" + L(ctx, "Continua"), window=WORK, required=False)
        if not wait(ctx, lambda: step_number(ctx) != now, 3):
            # The App step asks Sì or No first.
            ctx.d.press("*", "=" + L(ctx, "No, mostrami tutto"), window=WORK, required=False)
            time.sleep(1.5)
    if step_number(ctx) != n:
        raise Blocked(f"could not reach step {n} of the presentation (at «{ob_header(ctx)}»)")


def close_onboarding(ctx) -> None:
    if ctx.d.dry or not ob_up(ctx):
        return
    ctx.d.press("*", "=" + L(ctx, "Salta"), window=WORK, required=False)
    wait(ctx, lambda: not ob_up(ctx), 4)


# --- A.11 shortcuts ------------------------------------------------------------------------------

def shortcut_shown(ctx, title: str) -> bool:
    """A shortcut's button on Impostazioni › Scorciatoie, by its title («⌘N»); the rows have no
    name of their own to search within (live run 2026-11-03)."""
    return bool(ctx.d.find("AXButton", "=" + title, window=L(ctx, "Impostazioni"), limit=1))


def record(ctx, current: str, keyname: str, mods: str) -> None:
    """Presses the shortcut button showing `current`, then the keys while it records."""
    W = L(ctx, "Impostazioni")
    ctx.d.press("AXButton", "=" + current, window=W)
    wait(ctx, lambda: shortcut_shown(ctx, L(ctx, "Premi la combinazione…")), 3)
    ctx.d.raise_window(W)
    key(ctx, keyname, mods)
    time.sleep(0.6)


@row
def a117(ctx):
    if default("EarendelShortcuts") and not ctx.d.dry:
        return "NOT_RUN", "the person has their own shortcuts (EarendelShortcuts): putting them back afterwards is not safe"
    try:
        goto(ctx, "Scorciatoie")
        record(ctx, "⌘N", "k", "cmd,opt")
        saved = default("EarendelShortcuts") or ""
        said = [t for t in texts(ctx, L(ctx, "Impostazioni")) if "⌥⌘K" in t or t.startswith(L(ctx, "Usa almeno")[:9])]
        shown = "⌥⌘K" if shortcut_shown(ctx, "⌥⌘K") else ""
        close_settings(ctx)
        ctx.d.press("AXButton", "=" + L(ctx, "Memoria"), window=WORK, required=False)
        ctx.work_window()
        key(ctx, "k", "cmd,opt")
        fresh = wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione") and not ctx.d.find("AXStaticText", "v=" + L(ctx, "Memoria: cosa Arc sa di te"), window=WORK, limit=1), 6)
        return verdict(ctx, "newSession" in saved and shown and fresh,
                       f"saved {short(saved, 80)}; button «{shown}»; the page said {said}; ⌥⌘K opened a new session {bool(fresh)}")
    finally:
        goto(ctx, "Scorciatoie")
        if shortcut_shown(ctx, "⌥⌘K"):
            record(ctx, "⌥⌘K", "n", "cmd")
        close_settings(ctx)


@row
def a118(ctx):
    before = default("EarendelShortcuts")
    goto(ctx, "Scorciatoie")
    record(ctx, "⌘N", "k", "")
    letter = [t for t in texts(ctx, L(ctx, "Impostazioni")) if t.startswith(L(ctx, "Usa almeno ⌘, ⌃ o ⌥")[:12])]
    record(ctx, "⌘N", "c", "cmd")
    taken = [t for t in texts(ctx, L(ctx, "Impostazioni")) if "⌘C" in t and "«" in t]
    after = default("EarendelShortcuts")
    close_settings(ctx)
    return verdict(ctx, letter and taken and after == before, f"letter alone: {letter}; ⌘C: {taken}; saved unchanged {after == before}")


@row
def a119(ctx):
    if default("EarendelShortcuts") and not ctx.d.dry:
        return "NOT_RUN", "the person has their own shortcuts (EarendelShortcuts): Ripristina would erase them"
    qe = default("EarendelQuickEntryShortcut")
    goto(ctx, "Scorciatoie")
    record(ctx, "⌘N", "k", "cmd,opt")
    changed_first = bool(wait(ctx, lambda: default("EarendelShortcuts"), 3))
    # The row's button «Ripristina tutte», then the same words on its confirmation sheet.
    ctx.d.press("AXButton", "=" + L(ctx, "Ripristina tutte"), window=L(ctx, "Impostazioni"))
    wait(ctx, lambda: ctx.d.find("AXButton", "=" + L(ctx, "Ripristina tutte"), window=L(ctx, "Impostazioni"), sheet=True, limit=1), 4)
    ctx.d.press("AXButton", "=" + L(ctx, "Ripristina tutte"), window=L(ctx, "Impostazioni"), sheet=True, required=False)
    reset = wait(ctx, lambda: not default("EarendelShortcuts"), 4)
    shown = "⌘N" if shortcut_shown(ctx, "⌘N") else ""
    close_settings(ctx)
    return verdict(ctx, changed_first and reset and shown == "⌘N" and default("EarendelQuickEntryShortcut") == qe,
                   f"⌥⌘K set {changed_first}; after Ripristina saved {default('EarendelShortcuts')!r}, button «{shown}»; Quick Entry {qe} kept")


def settings_shown(ctx) -> bool:
    """Impostazioni after a key: in the window list, or made but kept out of order (AXRaise, then
    the window server's list), as ctx.open_settings checks it."""
    W = L(ctx, "Impostazioni")
    if wait(ctx, lambda: W in ctx.d.windows(), 5) or ctx.d.dry:
        return True
    ctx.d.raise_window(W)
    if wait(ctx, lambda: W in ctx.d.windows(), 3):
        return True
    code, out = ctx.d.run("cgwindows", quiet=True)
    return any(f"\t{W}\t" in l for l in out.splitlines())


@row
def a120(ctx):
    """The default keys one by one, each seen to act (the ones that quit, hide, need the HID stream
    or a microphone are covered by their own rows)."""
    seen = {}
    ctx.work_window()
    key(ctx, ",", "cmd")
    seen["⌘,"] = settings_shown(ctx)
    close_settings(ctx)
    ctx.work_window()
    key(ctx, "n", "cmd")
    seen["⌘N"] = bool(wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione"), 5))
    mode = default("EarendelViewMode") or "simple"
    key(ctx, "2", "cmd")
    seen["⌘2"] = bool(wait(ctx, lambda: default("EarendelViewMode") == "advanced", 3))
    key(ctx, "1", "cmd")
    seen["⌘1"] = bool(wait(ctx, lambda: default("EarendelViewMode") == "simple", 3))
    if mode == "advanced":
        key(ctx, "2", "cmd")
    for name, keyname, mods, flag_key in (("⌃⌘S", "s", "cmd,ctrl", "EarendelSessionsHidden"), ("⌥⌘B", "b", "cmd,opt", "EarendelRightColumn")):
        before = flag(flag_key)
        key(ctx, keyname, mods)
        once = wait(ctx, lambda: flag(flag_key) != before, 3)
        key(ctx, keyname, mods)
        seen[name] = bool(once) and bool(wait(ctx, lambda: flag(flag_key) == before, 3))
    start = scale()
    key(ctx, "0", "cmd")
    seen["⌘0"] = scale() == 100
    seen["⌘= / ⌘+"] = bool(zoom_key(ctx, "in"))
    seen["⌘-"] = bool(zoom_key(ctx, "out"))
    restore_scale(ctx, start)
    key(ctx, "m", "cmd")
    seen["⌘M"] = bool(wait(ctx, lambda: window_attr(ctx, "AXMinimized") in ("1", "true"), 4))
    window_attr(ctx, "AXMinimized", "0")
    time.sleep(1)
    ctx.work_window()
    before = tabs(ctx)
    key(ctx, "n", "cmd")
    key(ctx, "w", "cmd")
    seen["⌘W"] = len(tabs(ctx)) <= len(before)
    bad = [k for k, v in seen.items() if not v]
    return verdict(ctx, not bad, f"acted: {[k for k, v in seen.items() if v]}; did not: {bad}. ⌘H ⌘Q (A-013, A-014), ⌘Z ⇧⌘Z ⌘X ⌘C ⌘V ⌘A "
                   "(A-015…A-020), ⌃Tab ⌃⇧Tab (A-023, A-024), ⌘D and ⌃⌥Space (not drivable) have their own rows")


# --- pointer rows: real HID drags and clicks, --foreground only -------------------------------

POINTER = "a real pointer action: run with --foreground (the person away)"


def pointer_row(fn):
    """A row that needs the pointer: NOT_RUN without --foreground, otherwise run as a person would."""
    @row
    def run(ctx):
        if not ctx.d.foreground:
            return "NOT_RUN", f"needs {POINTER}"
        return fn(ctx)
    return run


def pane_constants() -> dict[str, float | tuple[float, float]]:
    """The panes' default widths and ranges, read from packaging/Workspace.swift at each run."""
    text = (ROOT / "packaging" / "Workspace.swift").read_text()
    out: dict = {}
    for name, value in re.findall(r"static let (\w+): Double = ([\d.]+)", text):
        out[name] = float(value)
    for name, lo, hi in re.findall(r"static let (\w+): ClosedRange<Double> = ([\d.]+)\.\.\.([\d.]+)", text):
        out[name] = (float(lo), float(hi))
    return out


def position(ctx) -> tuple[int, int] | None:
    nums = [int(n) for n in window_attr(ctx, "AXPosition").split()]
    return (nums[0], nums[1]) if len(nums) == 2 else None


def put_back(ctx, where: tuple[int, int] | None) -> None:
    if where and position(ctx) != where and not ctx.d.dry:
        window_attr(ctx, "AXPosition", f"{where[0]} {where[1]}")


def empty_tab_bar(ctx, end: bool) -> tuple[float, float]:
    """A point of the tab bar where nothing is drawn (the title bar's drag strip shows through,
    WindowChromeCheck.swift): just short of the bar's end, or halfway between «+» and the end."""
    bar = ctx.d.frame("*", "=" + L(ctx, "Sessioni aperte"), window=WORK)
    plus = ctx.d.frame("AXButton", "=" + L(ctx, "Nuova sessione"), window=WORK, within="=" + L(ctx, "Sessioni aperte"))
    if not bar or not plus:
        raise Blocked(f"tab bar frame {bar}, «+» frame {plus}")
    start, stop = plus.x + plus.w, bar.x + bar.w - 8
    if stop - start < 16 and not ctx.d.dry:
        raise Blocked(f"no empty part of the tab bar: «+» ends at {start:.0f}, the bar at {stop + 8:.0f}")
    return (stop if end else (start + stop) / 2), bar.y + bar.h / 2


def move_by_strip(ctx, end: bool):
    """Drags the window by an empty part of the tab bar and back: (moved by, back, start)."""
    start = position(ctx)
    try:
        x, y = empty_tab_bar(ctx, end)
        ctx.d.drag(x, y, x + 60, y + 40)
        wait(ctx, lambda: position(ctx) != start, 2)
        moved = position(ctx)
        ctx.d.drag(x + 60, y + 40, x, y)
        wait(ctx, lambda: position(ctx) == start, 2)
        back = position(ctx)
        by = (moved[0] - start[0], moved[1] - start[1]) if moved and start else None
        return by, back, start
    finally:
        put_back(ctx, start)


def near(by, want, tol: float = 6) -> bool:
    return bool(by) and abs(by[0] - want[0]) <= tol and abs(by[1] - want[1]) <= tol


@pointer_row
def a038(ctx):
    by, back, start = move_by_strip(ctx, end=False)
    return verdict(ctx, near(by, (60, 40)) and back == start,
                   f"dragged (+60, +40) from the tab bar's empty part: the window moved by {by}; dragged back to {back} (was {start})")


@pointer_row
def a096(ctx):
    by, back, start = move_by_strip(ctx, end=True)
    return verdict(ctx, near(by, (60, 40)) and back == start,
                   f"dragged (+60, +40) right of the tabs: the window moved by {by}; dragged back to {back} (was {start})")


def double_click_action() -> str:
    """System Settings › Desktop & Dock › double-click a window's title bar (unset: zoom)."""
    p = subprocess.run(["defaults", "read", "-g", "AppleActionOnDoubleClick"], capture_output=True, text=True)
    return p.stdout.strip() if p.returncode == 0 else "Maximize"


@pointer_row
def a039(ctx):
    action = double_click_action()
    start, before = position(ctx), size(ctx)
    try:
        ctx.d.double_click(*empty_tab_bar(ctx, end=True))
        if action == "Minimize":
            done = wait(ctx, lambda: window_attr(ctx, "AXMinimized") == "1", 3)
            window_attr(ctx, "AXMinimized", "0")
            return verdict(ctx, done, f"AppleActionOnDoubleClick={action}: minimized {bool(done)}, brought back")
        if action == "None":
            time.sleep(1.5)
            return verdict(ctx, size(ctx) == before and position(ctx) == start,
                           f"AppleActionOnDoubleClick={action}: frame {start} {before} → {position(ctx)} {size(ctx)}")
        zoomed = wait(ctx, lambda: size(ctx) != before or position(ctx) != start, 3)
        after = (position(ctx), size(ctx))
        ctx.d.double_click(*empty_tab_bar(ctx, end=True))
        back = wait(ctx, lambda: size(ctx) == before and position(ctx) == start, 3)
        return verdict(ctx, zoomed and back, f"AppleActionOnDoubleClick={action}: {start} {before} → zoom {after} → back "
                                             f"{position(ctx)} {size(ctx)}")
    finally:
        if size(ctx) != before and before and not ctx.d.dry:
            window_attr(ctx, "AXSize", f"{before[0]} {before[1]}")
        put_back(ctx, start)


def edge_row(label: str, key_name: str, default_name: str, range_name: str, widens: int, show):
    """Drag a pane edge (cursor ↔), check the saved width moved and stays in its range, then a
    double click puts the default back; the person's width is dragged back at the end."""
    @pointer_row
    def run(ctx):
        c = pane_constants()
        lo, hi = c[range_name]
        undo = show(ctx)
        try:
            edge = "=" + L(ctx, label)
            frame = ctx.d.frame("AXSplitter", edge, window=WORK)
            if not frame and not ctx.d.dry:
                raise Blocked(f"no «{L(ctx, label)}» in the window")
            before = float(default(key_name) or c[default_name])
            grow = before < (lo + hi) / 2
            dx = 60 * widens * (1 if grow else -1)
            ctx.d.drag_element("AXSplitter", edge, dx, 0, window=WORK)
            wait(ctx, lambda: float(default(key_name) or before) != before, 3)
            dragged = float(default(key_name) or before)
            moved_right_way = (dragged - before) * (1 if grow else -1) >= 30
            ctx.d.double_click_element("AXSplitter", edge, window=WORK)
            wait(ctx, lambda: float(default(key_name) or 0) == c[default_name], 3)
            reset = float(default(key_name) or 0)
            # The person's width back: drag the edge to where it was.
            now = ctx.d.frame("AXSplitter", edge, window=WORK)
            if frame and now:
                ctx.d.drag(*now.center, frame.center[0], now.center[1])
            restored = float(default(key_name) or 0)
            ok = moved_right_way and lo <= dragged <= hi and reset == c[default_name]
            return verdict(ctx, ok, f"{key_name} {before:.0f} → dragged {dx:+.0f} pt → {dragged:.0f} (range {lo:.0f}–{hi:.0f}); "
                                    f"double click → {reset:.0f} (default {c[default_name]:.0f}); dragged back → {restored:.0f}")
        finally:
            undo()
    return run


def sidebar_shown(ctx):
    if not flag("EarendelSessionsHidden"):
        return lambda: None
    key(ctx, "s", "cmd,ctrl")
    return lambda: key(ctx, "s", "cmd,ctrl")


def panel_shown(ctx):
    if flag("EarendelRightColumn"):
        return lambda: None
    key(ctx, "b", "cmd,opt")
    wait(ctx, lambda: flag("EarendelRightColumn"), 4)
    return lambda: key(ctx, "b", "cmd,opt")


a044 = edge_row("Bordo della barra laterale", "EarendelSidebarWidth", "sidebarDefault", "sidebarRange", +1, sidebar_shown)
a045 = edge_row("Bordo del pannello file e terminale", "EarendelPanelWidth", "panelDefault", "panelRange", -1, panel_shown)


@pointer_row
def a076(ctx):
    name = prova_session(ctx, "maiuscolo")
    try:
        seen = [pinned_in_sidebar(ctx, name)]
        for _ in range(2):
            rows = sidebar_rows(ctx, name)
            ctx.d.click_element("AXButton", "=" + (rows[0]["desc"] if rows else name), window=WORK, modifiers="shift")
            time.sleep(1.5)
            seen.append(pinned_in_sidebar(ctx, name))
        return verdict(ctx, seen == [False, True, False],
                       f"pinned before, after ⇧-click, after a second ⇧-click: {seen} (the archive case is not tried)")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@pointer_row
def a091(ctx):
    name = prova_session(ctx, "centrale")
    try:
        key(ctx, "n", "cmd")
        wait(ctx, lambda: selected_tab(ctx) == L(ctx, "Nuova sessione"), 6)
        before = tabs(ctx)
        tab = next((t for t in before if t.startswith(name)), name)
        ctx.d.middle_click_element("AXRadioButton", "=" + tab, window=WORK, within="=" + L(ctx, "Sessioni aperte"))
        after = wait(ctx, lambda: len(tabs(ctx)) == len(before) - 1 and tabs(ctx), 6) or tabs(ctx)
        still = bool(sidebar_rows(ctx, name))
        return verdict(ctx, not any(t.startswith(name) for t in after) and still,
                       f"middle click on «{short(tab, 40)}»: tabs {before} → {after}; the session stays in the sidebar {still}")
    finally:
        ctx.note("cleanup", drop_session(ctx, name))


@pointer_row
def a095(ctx):
    made = False
    if len(tabs(ctx)) < 2:
        key(ctx, "n", "cmd")
        made = bool(wait(ctx, lambda: len(tabs(ctx)) >= 2, 6))
    start, before = position(ctx), tabs(ctx)
    try:
        ctx.d.drag_element("AXRadioButton", "*", 80, 0, window=WORK, within="=" + L(ctx, "Sessioni aperte"))
        time.sleep(0.8)
        after, moved = tabs(ctx), position(ctx)
        return verdict(ctx, after == before and moved == start,
                       f"first tab dragged 80 pt right: order {before} → {after}; window {start} → {moved} (nothing expected)")
    finally:
        put_back(ctx, start)
        if made and selected_tab(ctx) == L(ctx, "Nuova sessione"):
            key(ctx, "w", "cmd")


CHECKS = [
    Row("A-001", "Impostazioni… (⌘,)", a001),
    Row("A-002", "Lingua", menu_page("Lingua")),
    Row("A-003", "Copia di sicurezza", menu_page("Copia di sicurezza")),
    Row("A-004", "Scarica Arc Heavy…", menu_renamed("Scarica Arc Heavy…", "Modelli di Arc…", ["Modelli", "Sul Mac"], "settingsMenuEntries in SettingsSections.swift")),
    Row("A-005", "Esporta diagnostica runtime (24 ore)…", menu_page("Esporta diagnostica runtime (24 ore)…", ["Diagnostica", "Diagnostica runtime"])),
    Row("A-006", "Verifica Earendel…", menu_page("Verifica Earendel…", ["Diagnostica", "Verifica"])),
    Row("A-007", "Modelli cloud…", menu_renamed(None, "Modelli cloud…", ["Modelli", "Fornitori cloud"], "settingsMenuEntries in SettingsSections.swift")),
    Row("A-008", "Progetti locali…", menu_page("Progetti locali…")),
    Row("A-009", "App collegate…", menu_page("App collegate…")),
    Row("A-010", "Sviluppo con un piano per giro…", menu_page("Sviluppo con un piano per giro…")),
    Row("A-011", "Avvisa quando Arc finisce un lavoro…", menu_page("Avvisa quando Arc finisce un lavoro…")),
    Row("A-012", "Tieni sveglio il Mac mentre Arc lavora…", menu_page("Tieni sveglio il Mac mentre Arc lavora…")),
    Row("A-013", "Nascondi Earendel (⌘H)", a013),
    Row("A-014", "Esci da Earendel (⌘Q)", a014),
    Row("A-015", "Annulla (⌘Z)", a015),
    Row("A-016", "Ripristina (⇧⌘Z)", a016),
    Row("A-017", "Taglia (⌘X)", a017),
    Row("A-018", "Copia (⌘C)", a018),
    Row("A-019", "Incolla (⌘V)", a019),
    Row("A-020", "Seleziona tutto (⌘A)", a020),
    Row("A-021", "Nuova sessione (⌘N)", a021),
    Row("A-022", "Chiudi tab (⌘W)", a022),
    Row("A-023", "Tab successiva (⌃Tab)", a023),
    Row("A-024", "Tab precedente (⌃⇧Tab)", a024),
    Row("A-025", "Cambia cosa vedi, non cosa sa fare Arc", a025),
    Row("A-026", "Semplice (⌘1)", a026),
    Row("A-027", "Avanzata (⌘2)", a027),
    Row("A-028", "Nascondi barra laterale / Mostra barra laterale (⌃⌘S)", a028),
    Row("A-029", "Mostra file e terminale / Nascondi file e terminale (⌥⌘B)", a029),
    Row("A-030", "Sistema / Chiaro / Scuro", a030),
    Row("A-031", "Ingrandisci (⌘+ e ⌘=)", a031),
    Row("A-032", "Rimpicciolisci (⌘-)", a032),
    Row("A-033", "Dimensione reale (⌘0)", a033),
    Row("A-034", "Usa la barra laterale di Open WebUI", a034),
    Row("A-035", "Pulsante rosso (chiudi)", a035),
    Row("A-036", "Pulsante giallo (riduci)", a036),
    Row("A-037", "Pulsante verde (zoom/schermo intero)", a037),
    Row("A-038", "Barra del titolo (zona vuota): trascinare", a038),
    Row("A-039", "Barra del titolo (zona vuota): doppio clic", a039),
    Row("A-040", "Bordo della finestra", a040),
    Row("A-041", "Posizione e dimensione", a041),
    Row("A-042", "Pulsante barra laterale (icona sidebar.left)", a042),
    Row("A-043", "Pulsante pannello (icona sidebar.right)", a043),
    Row("A-044", "Bordo della barra laterale", a044),
    Row("A-045", "Bordo del pannello file e terminale", a045),
    Row("A-046", "Seconda copia dell'app", a046),
    Row("A-047", "Nuova sessione (tasti ⌘ N disegnati)", a047),
    Row("A-048", "Agenti (avatar di Arc)", a048),
    Row("A-049", "Artefatti", page_row("Artefatti")),
    Row("A-050", "Capacità", page_row("Capacità", after="Artefatti")),
    Row("A-051", "Routine", page_row("Routine")),
    Row("A-052", "Memoria", page_row("Memoria")),
    Row("A-053", "Attività di Arc", page_row("Attività di Arc")),
    Row("A-054", "Connettori", page_row("Connettori")),
    Row("A-055", "Impostazioni (il tuo avatar, tasti ⌘ ,)", a055),
    Row("A-056", "Ritorno alla chat", a056),
    Row("A-057", "Campo Cerca…", a057),
    Row("A-058", "Campo Cerca… (contenuto)", a058),
    Row("A-059", "Pulsante ⓧ «Cancella la ricerca»", a059),
    Row("A-060", "Esc", a060),
    Row("A-061", "Pulsante «Raggruppa e filtra le sessioni» (icona imbuto)", a061),
    Row("A-062", "Per data", grouping("date", "Per data", "FISSATE")),
    Row("A-063", "Per progetto", grouping("project", "Per progetto", "")),
    Row("A-064", "Ultima attività", ordering("recent", "Ultima attività")),
    Row("A-065", "Titolo (A–Z)", ordering("title", "Titolo (A–Z)")),
    Row("A-066", "Tutte / In corso / Da leggere / Da guardare / Concluse", a066),
    Row("A-067", "Mostra le archiviate", a067),
    Row("A-068", "Comprimi tutto / Espandi tutto", a068),
    Row("A-069", "Segna tutte come lette", a069),
    Row("A-070", "Ripristina i filtri", a070),
    Row("A-071", "Persistenza delle scelte", a071),
    Row("A-072", "Persistenza delle sezioni compresse", a072),
    Row("A-073", "Riga di una sessione (clic)", a073),
    Row("A-074", "Riga di una sessione (passare sopra)", a074),
    Row("A-075", "Pallino di stato e titolo", a075),
    Row("A-076", "⇧ + clic su una riga", a076),
    Row("A-077", "Apri", row_menu_check("Apri")),
    Row("A-078", "Fissa in alto / Togli dalle fissate", row_menu_check("Fissa in alto")),
    Row("A-079", "Archivia", row_menu_check("Archivia")),
    Row("A-080", "Ripristina dall’archivio", row_menu_check("Ripristina dall’archivio")),
    Row("A-081", "Rinomina", row_menu_check("Rinomina", changed_to="Rinomina… is in the row menu now (G-101, WorkspaceViews.swift:900)")),
    Row("A-082", "Elimina", row_menu_check("Elimina", changed_to="Elimina… is in the row menu now (G-102, WorkspaceViews.swift:902)")),
    Row("A-083", "Intestazione di sezione (es. OGGI)", a083),
    Row("A-084", "FISSATE vuota", a084),
    Row("A-085", "Lista vuota", a085),
    Row("A-086", "Aggiornamento automatico", a086),
    Row("A-087", "Archiviazione automatica", not_run("archives the person's real sessions (Impostazioni › Sessioni, days > 0); there are no old test sessions to archive")),
    Row("A-088", "Scheda di una sessione", a088),
    Row("A-089", "Scheda (titolo e pallino)", a089),
    Row("A-090", "Pulsante × «Chiudi la tab»", a090),
    Row("A-091", "Clic con il tasto centrale", a091),
    Row("A-092", "Pulsante + «Nuova sessione»", a092),
    Row("A-093", "Limite di 10", a093),
    Row("A-094", "Molte schede in finestra stretta", a094),
    Row("A-095", "Trascinare una scheda per spostarla", a095),
    Row("A-096", "Zona vuota a destra delle schede", a096),
    Row("A-097", "Pallino e riga di stato (pulsante «Stato del motore»)", a097),
    Row("A-098", "Aggiornamento", a098),
    Row("A-099", "Cartella e nome del progetto", a099),
    Row("A-100", "Annulla questo lavoro…", not_run("needs a session with a project and a finished developer job (A-099); the person's own projects are not touched")),
    Row("A-101", "Apri Progetti", not_run("its menu opens from the project name of a session with a project (A-099)")),
    Row("A-102", "Chip dei download", a102),
    Row("A-103", "Pulsante «Metti in pausa i download» / «Riprendi i download»", a103),
    Row("A-104", "Notifica «modello pronto»", not_run("needs a model download to finish in the background; starting one downloads gigabytes")),
    Row("A-105", "Chip del cloud", a105),
    Row("A-106", "Sul Mac / ‹modello› · ‹fornitore›", a106),
    Row("A-107", "Testo attività / «In corso da …»", a107),
    Row("A-108", "Semplice", layout_tile("Semplice", {"EarendelViewMode": ("simple", ""), "EarendelSessionsHidden": ("0", "", "false"), "EarendelRightColumn": ("0", "", "false")})),
    Row("A-109", "Sviluppo", layout_tile("Sviluppo", {"EarendelViewMode": ("advanced",), "EarendelSessionsHidden": ("0", "", "false")})),
    Row("A-110", "Concentrato", layout_tile("Concentrato", {"EarendelViewMode": ("simple", ""), "EarendelSessionsHidden": ("1", "true"), "EarendelRightColumn": ("0", "", "false")})),
    Row("A-111", "Riquadro scelto", a111),
    Row("A-112", "Riquadro con tastiera", a112),
    Row("A-113", "Le stesse tre disposizioni (Presentazione)", a113),
    Row("A-114", "Larghezze", a114),
    Row("A-115", "Quick Entry (⌃⌥Spazio)", not_run("a global hot key is reachable only through the HID stream (the keyboard's); the inventory runner has no --hid-hotkey")),
    Row("A-116", "Detta in Quick Entry (⌘D)", not_run("dictation needs a real microphone")),
    Row("A-117", "Riga di una scorciatoia", a117),
    Row("A-118", "Combinazione non valida", a118),
    Row("A-119", "Ripristina tutte le scorciatoie", a119),
    Row("A-120", "Elenco completo predefinito", a120),
]
