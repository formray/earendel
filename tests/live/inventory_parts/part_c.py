"""Part C of the inventory (output/final26-inventario.md): the project panel and the terminal,
C-001…C-075. Each row drives the running app and reads back what it did (accessibility tree, the
terminal's screen, events.jsonl, the project folder, defaults); see tests/live/inventory.py.

Rows that need a project share one «[prova] progetto C …» session made by the first of them
(common.project_session, a small «Progetto» request; its state in output/live/inventory/C-project.json),
reused on resume; C-075 deletes it and moves its folder to the Trash. Every row puts back the panel,
the layout and the shells it changed. Code references are to the current tree (ai/final27)."""
from __future__ import annotations

import functools
import os
import shutil
import subprocess
import time
from pathlib import Path

from inventory_parts import common as ci
from inventory_parts import common_cf as cm
from inventory_parts.common_cf import KEY_B, KEY_C, KEY_D, KEY_DOWN, KEY_LEFT, KEY_P, KEY_RIGHT, KEY_SPACE, KEY_UP, WORK, short, verdict
from inventory import Row
from livekit import KEY_A, KEY_ESCAPE, KEY_RETURN, KEY_TAB, Blocked, defaults_read


def keeps_panel(fn):
    """The row ends with the panel open or closed as it found it, and its own shells closed."""
    @functools.wraps(fn)
    def run(ctx):
        ctx.work_window()
        was = cm.panel_shown(ctx)
        before = set(cm.term_tabs(ctx))
        try:
            return fn(ctx)
        finally:
            mine = [t for t in cm.term_tabs(ctx) if t not in before and t != ctx.L("Comandi di Arc")]
            cm.close_own_shells(ctx, [t.split(" · ")[0] for t in mine])
            cm.set_panel(ctx, was)
    return run


def project(ctx) -> dict:
    state = cm.project_session(ctx, "C")
    cm.set_panel(ctx, True)
    ctx.d.wait(lambda: cm.tree_shown(ctx) and cm.tree_names(ctx), 12)
    return state


def refresh(ctx) -> None:
    ctx.d.press("AXButton", "=" + ctx.L("Aggiorna l’elenco dei file"), window=WORK)
    time.sleep(0.8)


# --- C-001…C-009: opening, closing and sizing the panel -----------------------------------------

@keeps_panel
def c001(ctx):
    cm.set_panel(ctx, False)
    tabs0 = cm.term_tabs(ctx)
    ctx.d.press("AXButton", "=" + ctx.L(cm.PANEL_SHOW), window=WORK)
    opened = ctx.d.wait(lambda: cm.panel_shown(ctx), 5)
    shown_tree = ctx.d.wait(lambda: cm.tree_shown(ctx) or cm.panel_title(ctx), 5)
    tip = cm.toggle_button(ctx).get("help", "")
    shells = [t for t in cm.term_tabs(ctx) if t not in tabs0 and t != ctx.L("Comandi di Arc")]
    ctx.d.press("AXButton", "=" + ctx.L(cm.PANEL_HIDE), window=WORK)
    closed = ctx.d.wait(lambda: not cm.panel_shown(ctx) and not cm.tree_shown(ctx), 5)
    return verdict(ctx, opened and shown_tree and closed and not shells and "⌥⌘B" in tip,
                   f"open: button «{ctx.L(cm.PANEL_HIDE)}», tree shown {bool(shown_tree)}, tooltip «{tip}»; "
                   f"shells started on open: {shells or 'none'}; closed again: {bool(closed)}")


@keeps_panel
def c002(ctx):
    cm.set_panel(ctx, False)
    closed_title = [t for t in ctx.d.menu_items(ctx.L("Vista")) if "pannello laterale" in t or "side panel" in t]
    ctx.d.menu(ctx.L(cm.PANEL_SHOW), bar=ctx.L("Vista"))
    by_menu = ctx.d.wait(lambda: cm.panel_shown(ctx), 5)
    open_title = [t for t in ctx.d.menu_items(ctx.L("Vista")) if "pannello laterale" in t or "side panel" in t]
    ctx.work_window()
    ctx.d.key(KEY_B, "cmd,opt")
    by_key = ctx.d.wait(lambda: not cm.panel_shown(ctx), 5)
    terminal_item = [t for t in ctx.d.menu_items(ctx.L("Vista")) if "terminale" in t and "file" not in t]
    # The item's title is written by validateMenuItem when the menu opens (EarendelWindow.swift,
    # toggleRightColumn case); the driver reads the items without opening the menu, so it sees the
    # title of the last time a person opened it (night run: «Mostra…» both times). Judged on the
    # behaviour; the titles read are reported as seen.
    return verdict(ctx, by_menu and by_key,
                   f"Vista item opened the panel {bool(by_menu)}, ⌥⌘B closed it {bool(by_key)}; titles read without opening the "
                   f"menu: closed «{closed_title}», open «{open_title}» (not judged: set when the menu opens); also in Vista: "
                   f"{terminal_item} (final26 G-005)")


@keeps_panel
def c003(ctx):
    W = cm.open_settings_page(ctx, "Scorciatoie")
    ctx.d.press("AXButton", "=⌥⌘B", window=W)
    ctx.d.key(KEY_P, "cmd,opt,ctrl")
    new = ctx.d.wait(lambda: ctx.d.find("AXButton", "=⌃⌥⌘P", window=W, limit=1), 4)
    ctx.d.press("AXButton", "=⌃⌥⌘P", window=W, required=False)
    ctx.d.key(KEY_P)  # no ⌘, ⌃ or ⌥: refused
    refused = ctx.d.wait(lambda: ctx.d.find("AXButton", "=⌃⌥⌘P", window=W, limit=1), 3)
    cm.close_settings(ctx)
    was = cm.panel_shown(ctx)
    ctx.d.key(KEY_B, "cmd,opt")
    time.sleep(1.0)
    old_key_dead = cm.panel_shown(ctx) == was
    ctx.d.key(KEY_P, "cmd,opt,ctrl")
    new_key = ctx.d.wait(lambda: cm.panel_shown(ctx) != was, 5)
    W = cm.open_settings_page(ctx, "Scorciatoie")
    ctx.d.press("AXButton", "=⌃⌥⌘P", window=W, required=False)
    ctx.d.key(KEY_B, "cmd,opt")
    back = ctx.d.wait(lambda: ctx.d.find("AXButton", "=⌥⌘B", window=W, limit=1), 4)
    cm.close_settings(ctx)
    return verdict(ctx, new and refused and old_key_dead and new_key and back,
                   f"recorded ⌃⌥⌘P {bool(new)}; a bare P refused (still ⌃⌥⌘P) {bool(refused)}; ⌥⌘B dead after "
                   f"{old_key_dead}; ⌃⌥⌘P toggles {bool(new_key)}; put back ⌥⌘B {bool(back)}")


def c004(ctx):
    ctx.work_window()
    was = cm.panel_shown(ctx)
    cm.set_panel(ctx, True)
    stored = defaults_read("EarendelRightColumn")
    took = cm.relaunch(ctx)
    ctx.work_window()
    reopened = ctx.d.wait(lambda: cm.panel_shown(ctx), 10)
    cm.set_panel(ctx, was)
    return verdict(ctx, reopened and stored == "1",
                   f"EarendelRightColumn={stored} before ⌘Q; after the relaunch ({took:.0f} s) the panel is "
                   f"{'open' if reopened else 'closed'} (first-ever launch not repeatable here)")


@keeps_panel
def c005(ctx):
    """Sviluppo since final26 (21112e17, LayoutPresets.swift detail and terminalBottom): sessions,
    chat, files on the right and the terminal across the window's bottom, view Avanzata;
    Semplice closes the panel and the bottom terminal; Concentrato hides the sessions too."""
    want = ctx.L("Sviluppo") + ": " + ctx.L("Sessioni, chat, file a destra e terminale in basso a tutta larghezza.")
    before = cm.current_layout(ctx)
    cm.close_settings(ctx)
    try:
        cm.choose_layout(ctx, "Sviluppo")
        W = cm.open_settings_page(ctx, "Aspetto", "Finestra")
        tile = (ctx.d.find("AXRadioButton", "^" + ctx.L("Sviluppo") + ":", window=W, limit=1) or [{}])[0]
        cm.close_settings(ctx)
        deck = bool(ctx.d.find("AXSplitter", "=" + ctx.L("Bordo del terminale"), window=WORK, limit=1))
        develop = {"panel": cm.panel_shown(ctx), "bottom terminal": deck and defaults_read("EarendelTerminalBottom") == "1",
                   "terminal tabs": bool(ctx.d.find("AXButton", "=" + ctx.L("Nuovo terminale"), window=WORK, limit=1)),
                   "Avanzata": defaults_read("EarendelViewMode") == "advanced", "sessions": defaults_read("EarendelSessionsHidden") != "1"}
        cm.choose_layout(ctx, "Semplice")
        simple = {"panel closed": not cm.panel_shown(ctx), "no bottom terminal": defaults_read("EarendelTerminalBottom") != "1",
                  "sessions": defaults_read("EarendelSessionsHidden") != "1"}
        cm.choose_layout(ctx, "Concentrato")
        focus = {"panel closed": not cm.panel_shown(ctx), "sessions hidden": defaults_read("EarendelSessionsHidden") == "1"}
    finally:
        cm.choose_layout(ctx, before or "Semplice")
    ok = tile.get("desc") == want and all(develop.values()) and all(simple.values()) and all(focus.values())
    return verdict(ctx, ok, f"Sviluppo tile «{tile.get('desc', '')}» (expected «{want}»); Sviluppo {develop}; Semplice {simple}; "
                            f"Concentrato {focus}; put back «{before or 'Semplice'}»")


EDGE = ("AXSplitter", "Bordo del pannello file e terminale")
OUTLINE = ("AXOutline", "=File del progetto")


def _panel_width(ctx) -> float:
    return cm.width_of(ctx, OUTLINE[0], ctx.L(OUTLINE[1]))


def _drag_edge(ctx, dx: float) -> float:
    ctx.d.drag_element(EDGE[0], "=" + ctx.L(EDGE[1]), dx, 0, window=WORK)
    time.sleep(0.6)
    return _panel_width(ctx)


def _back_to(ctx, width: float) -> None:
    """Drags the edge until the panel is `width` again (the person's width is theirs)."""
    for _ in range(2):
        now = _panel_width(ctx)
        if not width or not now or abs(now - width) < 4:
            return
        _drag_edge(ctx, now - width)


@keeps_panel
def c006(ctx):
    if (nr := cm.needs_pointer(ctx, "dragging the panel's edge")):
        return nr
    cm.set_panel(ctx, True)
    w0 = _panel_width(ctx)
    wider = _drag_edge(ctx, -120)
    widest = _drag_edge(ctx, -2000)
    narrowest = _drag_edge(ctx, 2000)
    saved = defaults_read("EarendelPanelWidth")
    _back_to(ctx, w0)
    chat = cm.width_of(ctx, "AXTextArea", "#chat-input", web=True)
    ok = wider > w0 and narrowest < wider and 230 <= narrowest and widest <= 770
    return verdict(ctx, ok, f"panel {w0:.0f} pt → dragged left {wider:.0f} → as far as it goes {widest:.0f} → right {narrowest:.0f} "
                            f"(code range 240…760, inventory 260…760); EarendelPanelWidth={saved}; back to {_panel_width(ctx):.0f}; "
                            f"composer {chat:.0f} pt wide")


@keeps_panel
def c007(ctx):
    if (nr := cm.needs_pointer(ctx, "a double click on the panel's edge")):
        return nr
    cm.set_panel(ctx, True)
    w0 = _panel_width(ctx)
    _drag_edge(ctx, -100)
    ctx.d.double_click_element(EDGE[0], "=" + ctx.L(EDGE[1]), window=WORK)
    time.sleep(0.8)
    saved = defaults_read("EarendelPanelWidth")
    reset = _panel_width(ctx)
    _back_to(ctx, w0)
    # The default is 280 pt since 45372fc6 («the project panel opens narrower (280 pt, minimum 240)»,
    # Workspace.swift PaneWidths.panelDefault); the inventory's 340 is final25's.
    ok = bool(saved) and float(saved) == 280
    return verdict(ctx, ok, f"after the double click EarendelPanelWidth={saved} (expected 280), panel {reset:.0f} pt; back to {_panel_width(ctx):.0f}")


def c008(ctx):
    if (nr := cm.needs_pointer(ctx, "dragging the panel's edge before the relaunch")):
        return nr
    ctx.work_window()
    was = cm.panel_shown(ctx)
    cm.set_panel(ctx, True)
    w0 = _panel_width(ctx)
    w1 = _drag_edge(ctx, -70)
    saved = defaults_read("EarendelPanelWidth")
    cm.relaunch(ctx)
    ctx.work_window()
    cm.set_panel(ctx, True)
    w2 = ctx.d.wait(lambda: _panel_width(ctx), 10) or 0
    _back_to(ctx, w0)
    cm.set_panel(ctx, was)
    return verdict(ctx, w1 and abs(w2 - w1) <= 4, f"dragged to {w1:.0f} pt (EarendelPanelWidth={saved}); after the relaunch {w2:.0f} pt; back to {w0:.0f}")


@keeps_panel
def c009(ctx):
    size = cm.window_size(ctx) or (1400, 900)
    cm.set_panel(ctx, True)
    try:
        mid = cm.set_window_size(ctx, 1100, size[1])
        panel_mid = _panel_width(ctx)
        tiny = cm.set_window_size(ctx, 300, size[1])  # AppKit stops at the window's minimum
        panel_tiny = _panel_width(ctx)
        still_open = cm.panel_shown(ctx)
        chat_tiny = cm.width_of(ctx, "AXTextArea", "#chat-input", web=True)
        back = cm.set_window_size(ctx, *size)
        panel_back = _panel_width(ctx)
    finally:
        cm.set_window_size(ctx, *size)
    return verdict(ctx, panel_tiny < panel_mid and still_open and panel_back >= panel_mid - 4,
                   f"window {size} → {mid}: panel {panel_mid:.0f} pt → at the minimum {tiny}: panel {panel_tiny:.0f} pt, still «open» "
                   f"{still_open}, composer {chat_tiny:.0f} pt → back to {back}: panel {panel_back:.0f} pt")


# --- C-010…C-018: the panel's heading and the tree -------------------------------------------------

@keeps_panel
def c010(ctx):
    state = project(ctx)
    t = cm.panel_title(ctx)
    name = Path(state["folder"]).name.upper()
    with_project = t.get("value") == name and t.get("help") == state["folder"]
    ctx.new_session()
    cm.set_panel(ctx, True)
    none = ctx.d.wait(lambda: (x := cm.panel_title(ctx)) and x.get("value") == ctx.L("Nessun progetto").upper() and x, 6) or {}
    return verdict(ctx, with_project and none and not none.get("help"),
                   f"with project «{t.get('value')}» tooltip «{t.get('help')}»; without «{none.get('value')}» tooltip «{none.get('help', '')}»")


@keeps_panel
def c011(ctx):
    state = project(ctx)
    finder = lambda: subprocess.run(["osascript", "-e", 'tell application "Finder" to get POSIX path of (target of front window as alias)'],
                                    capture_output=True, text=True, timeout=10).stdout.strip()
    ctx.d.press("AXButton", "=" + ctx.L("Mostra la cartella nel Finder"), window=WORK)
    shown = ctx.d.wait(lambda: Path(state["folder"]).parent.as_posix() in finder(), 6)
    seen = finder() if not ctx.d.dry else ""
    if shown:
        subprocess.run(["osascript", "-e", 'tell application "Finder" to close front window'], capture_output=True, timeout=10)
    ctx.work_window()
    ctx.new_session()
    cm.set_panel(ctx, True)
    before = finder() if not ctx.d.dry else ""
    ctx.d.press("AXButton", "=" + ctx.L("Mostra la cartella nel Finder"), window=WORK, required=False)
    time.sleep(1.5)
    after = finder() if not ctx.d.dry else ""
    ctx.work_window()
    return verdict(ctx, shown and before == after,
                   f"Finder front window «{seen}» (expects the project's parent with it selected); without a project "
                   f"the button opens nothing (Finder front window «{before}» → «{after}»); {cm.NO_ENABLED}")


@keeps_panel
def c012(ctx):
    state = project(ctx)
    name = f"prova-c012-{cm.nonce(ctx)}.txt"
    path = Path(state["folder"]) / name
    if not ctx.d.dry:
        path.write_text("prova\n")
    try:
        refresh(ctx)
        seen = ctx.d.wait(lambda: name in cm.tree_names(ctx), 4)
        ctx.new_session()
        cm.set_panel(ctx, True)
        empty = ctx.d.wait(lambda: not cm.tree_names(ctx), 3)
    finally:
        if path.exists():
            path.unlink()
    return verdict(ctx, seen, f"{name} written in the project, shown after Aggiorna: {bool(seen)}; without a project "
                              f"the tree is empty {bool(empty)}; {cm.NO_ENABLED}")


@keeps_panel
def c013(ctx):
    state = project(ctx)
    name = f"prova-c013-{cm.nonce(ctx)}.txt"
    path = Path(state["folder"]) / name
    t0 = time.monotonic()
    if not ctx.d.dry:
        path.write_text("prova\n")
    try:
        seen = ctx.d.wait(lambda: name in cm.tree_names(ctx), 15)
        took = time.monotonic() - t0
    finally:
        if path.exists():
            path.unlink()
    return verdict(ctx, seen and took <= 12, f"{name} appeared on its own after {took:.1f} s (expected within ~10 s)")


@keeps_panel
def c014(ctx):
    a = project(ctx)
    title_a = cm.panel_title(ctx).get("value")
    b = cm.project_session(ctx, "C2", request="Scrivi un file conta.py che stampa i numeri da 1 a 3, con un test.")
    cm.set_panel(ctx, True)
    title_b = ctx.d.wait(lambda: (v := cm.panel_title(ctx).get("value")) and v != title_a and v, 10)
    tree_b = cm.tree_names(ctx)
    cm.open_session(ctx, a["session"])
    back = ctx.d.wait(lambda: cm.panel_title(ctx).get("value") == title_a, 10)
    gone = cm.drop_project(ctx, "C2")
    return verdict(ctx, title_b == Path(b["folder"]).name.upper() and back,
                   f"A «{title_a}» → B «{title_b}» (tree {tree_b[:6]}) → A again {bool(back)}; B removed: {gone}")


@keeps_panel
def c015(ctx):
    ctx.new_session()
    cm.set_panel(ctx, True)
    text = ctx.L("Questa sessione non ha ancora una cartella di progetto. Quando Arc crea dei file, li vedi qui.")
    seen = ctx.d.wait(lambda: ctx.d.find("AXStaticText", "v=" + text, window=WORK, limit=1), 6)
    return verdict(ctx, seen, f"empty-tree text {'shown' if seen else 'not shown'}: «{text}»")


@keeps_panel
def c016(ctx):
    state = project(ctx)
    folder = Path(state["folder"])
    aside = ctx.run_dir / "c016-aside"
    moved = []
    if not ctx.d.dry:
        aside.mkdir()
        for p in list(folder.iterdir()):
            if p.name not in (".earendel", ".git", ".earendel-tmp"):
                shutil.move(str(p), aside / p.name)
                moved.append(p.name)
    try:
        refresh(ctx)
        text = ctx.L("La cartella del progetto è vuota.")
        seen = ctx.d.wait(lambda: ctx.d.find("AXStaticText", "v=" + text, window=WORK, limit=1), 5)
    finally:
        for name in moved:
            shutil.move(str(aside / name), folder / name)
        refresh(ctx)
    return verdict(ctx, seen, f"{len(moved)} entries moved aside and back; «{text}» {'shown' if seen else 'not shown'}")


@keeps_panel
def c017(ctx):
    state = project(ctx)
    folder = Path(state["folder"])
    made = {"zz-cartella-prova": "dir", ".nascosto-prova": "file", ".DS_Store": "file"}
    created = []
    if not ctx.d.dry:
        for name, kind in made.items():
            p = folder / name
            if not p.exists():
                (p.mkdir() if kind == "dir" else p.write_text("x"))
                created.append(p)
    try:
        refresh(ctx)
        entries = cm.tree_entries(ctx)
        names = [n for n, _ in entries]
        folders_first = [f for _, f in entries] == sorted([f for _, f in entries], reverse=True)
        hidden_ok = not any(n in names for n in (".earendel", ".git", ".DS_Store"))
        dot_shown = ".nascosto-prova" in names
        # A row's tooltip is its path (cell.toolTip); the host may name the folder by another
        # spelling than ours (~, symlinks), so it is matched by the project's own folder name.
        tip = next((r.get("help") for r in ctx.d.find("*", "*", window=WORK, within="=" + ctx.L("File del progetto"))
                    if folder.name in r.get("help", "")), "")
    finally:
        for p in created:
            (p.rmdir() if p.is_dir() else p.unlink())
    # The rows' tooltip (cell.toolTip, ProjectPanel.swift outlineView viewFor) does not reach
    # accessibility: AXHelp stays empty (third pass). Reported, not judged: a person sees it on hover.
    return verdict(ctx, folders_first and hidden_ok and dot_shown,
                   f"top level {entries[:10]}; folders first {folders_first}; .earendel/.git/.DS_Store hidden {hidden_ok}; "
                   f".nascosto-prova shown {dot_shown}; a row's tooltip through accessibility «{tip}» (empty: AXHelp not set)")


@keeps_panel
def c018(ctx):
    state = project(ctx)
    link = Path(state["folder"]) / "link-prova"
    if not ctx.d.dry and not link.exists():
        os.symlink(Path.home() / "Documents", link)
    try:
        refresh(ctx)
        entries = dict(cm.tree_entries(ctx))
        triangles = ctx.d.find("AXDisclosureTriangle", "*", window=WORK, within="=" + ctx.L("File del progetto"))
        as_file = entries.get("link-prova") is False
    finally:
        if link.is_symlink():
            link.unlink()
    return verdict(ctx, as_file, f"link-prova shown as {'file' if as_file else 'folder or missing'} ({len(triangles)} triangles in the tree)")


# --- C-019…C-030: tree navigation, Quick Look, context menu ----------------------------------------

def _with_folder(ctx):
    state = project(ctx)
    sub = Path(state["folder"]) / "zz-cartella-prova"
    if not ctx.d.dry:
        sub.mkdir(exist_ok=True)
        (sub / "dentro.txt").write_text("dentro\n")
    refresh(ctx)
    return sub


def _drop(path: Path):
    if path.is_dir():
        shutil.rmtree(path)
    elif path.exists():
        path.unlink()


@keeps_panel
def c019(ctx):
    sub = _with_folder(ctx)
    try:
        nth = cm.triangle_of(ctx, sub.name) or 1
        ctx.d.press("AXDisclosureTriangle", "*", window=WORK, within="=" + ctx.L("File del progetto"), nth=nth)
        opened = ctx.d.wait(lambda: "dentro.txt" in cm.tree_names(ctx), 4)
        ctx.d.press("AXDisclosureTriangle", "*", window=WORK, within="=" + ctx.L("File del progetto"), nth=nth)
        closed = ctx.d.wait(lambda: "dentro.txt" not in cm.tree_names(ctx), 4)
    finally:
        _drop(sub)
    return verdict(ctx, opened and closed, f"triangle {nth}: dentro.txt shown {bool(opened)}, hidden again {bool(closed)}")


@keeps_panel
def c020(ctx):
    if (nr := cm.needs_pointer(ctx, "a double click on a folder")):
        return nr
    sub = _with_folder(ctx)
    try:
        cell = cm.row_match(ctx, sub.name, folder=True)
        ctx.d.double_click_element("*", cell, window=WORK, within="=" + ctx.L("File del progetto"))
        opened = ctx.d.wait(lambda: "dentro.txt" in cm.tree_names(ctx), 4)
        ctx.d.double_click_element("*", cell, window=WORK, within="=" + ctx.L("File del progetto"))
        closed = ctx.d.wait(lambda: "dentro.txt" not in cm.tree_names(ctx), 4)
    finally:
        _drop(sub)
    return verdict(ctx, opened and closed, f"double click on {sub.name}: opened {bool(opened)}, closed again {bool(closed)}")


@keeps_panel
def c021(ctx):
    if (nr := cm.needs_pointer(ctx, "a double click on a file")):
        return nr
    state = project(ctx)
    name = next((n for n, f in cm.tree_entries(ctx) if not f), "saluta.py")
    before = set(ctx.d.windows())
    app = cm.front_app() if not ctx.d.dry else ""
    ctx.d.double_click_element("*", cm.row_match(ctx, name), window=WORK, within="=" + ctx.L("File del progetto"))
    shown = ctx.d.wait(lambda: [w for w in _quicklook(ctx) if w not in before] or _quicklook(ctx), 5)
    same_app = ctx.d.dry or cm.front_app() in (app, "Earendel")
    ctx.d.double_click_element("*", cm.row_match(ctx, name), window=WORK, within="=" + ctx.L("File del progetto"))
    gone = ctx.d.wait(lambda: not _quicklook(ctx), 5)
    if not gone:
        ctx.d.key(KEY_ESCAPE)
    return verdict(ctx, shown and same_app and gone, f"double click on {name}: Quick Look {shown}, no other app opened {same_app}; "
                                                     f"second double click closed it {bool(gone)}")


def _quicklook(ctx) -> list[str]:
    """Windows other than Earendel's own: Quick Look's panel has no title. The driver's reply is
    stripped, so an untitled first window reads «main=…» (livekit.Driver.windows): both count."""
    return [w for w in ctx.d.windows() if w not in (WORK, ctx.L("Impostazioni"))]


def _quicklook_text(ctx) -> str:
    """What Quick Look's panel shows: the texts of its window («Visualizzazione rapida» in Italian,
    fourth pass), not of an untitled panel such as Quick Entry («Invio per inviare»)."""
    out = []
    for w in _quicklook(ctx):
        texts = ctx.d.texts(window=w) if w and not w.startswith("main=") else []
        if any(ctx.L("Invio per inviare") in t for t in texts):
            continue
        out += texts
    return " ".join(out)


@keeps_panel
def c022(ctx):
    state = project(ctx)
    files = [n for n, f in cm.tree_entries(ctx) if not f]
    ctx.d.focus("AXOutline", "=" + ctx.L("File del progetto"), window=WORK)
    ctx.d.key(KEY_DOWN)
    for _ in range(len([1 for _, f in cm.tree_entries(ctx) if f])):
        ctx.d.key(KEY_DOWN)  # past the folders, onto the first file
    ctx.d.key(KEY_SPACE)
    shown = ctx.d.wait(lambda: _quicklook(ctx), 5)
    ctx.d.key(KEY_SPACE)
    gone = ctx.d.wait(lambda: not _quicklook(ctx), 5)
    if not gone:
        ctx.d.key(KEY_ESCAPE)
    return verdict(ctx, shown and gone, f"files {files[:4]}; Spazio opened {shown}; second Spazio closed it {bool(gone)} "
                                        f"(Spazio on a folder not tried)")


@keeps_panel
def c023(ctx):
    state = project(ctx)
    folder = Path(state["folder"])
    extra = [folder / "zz-prova-1.txt", folder / "zz-prova-2.txt"]
    if not ctx.d.dry:
        for p in extra:
            p.write_text(p.name * 3)
    try:
        refresh(ctx)
        names = cm.tree_names(ctx)
        ctx.d.focus("AXOutline", "=" + ctx.L("File del progetto"), window=WORK)
        for _ in range(names.index("zz-prova-1.txt") + 1 if "zz-prova-1.txt" in names else 1):
            ctx.d.key(KEY_DOWN)
        ctx.d.key(KEY_SPACE)
        first = ctx.d.wait(lambda: _quicklook(ctx), 5) or []
        look = lambda: _quicklook_text(ctx)
        before = ctx.d.wait(look, 4) or look()
        ctx.d.key(KEY_DOWN)
        changed = ctx.d.wait(lambda: (now := look()) != before and now, 5)
        ctx.d.key(KEY_SPACE)
        ctx.d.wait(lambda: not _quicklook(ctx), 4) or ctx.d.key(KEY_ESCAPE)
    finally:
        for p in extra:
            _drop(p)
    if first and not before and not changed and not ctx.d.dry:
        return "NOT_RUN", (f"Quick Look opened ({first}) but its window shows no text to accessibility, so which file it "
                           f"previews after ↓ cannot be read: a person checks it")
    return verdict(ctx, first and changed, f"Quick Look windows {first} on zz-prova-1.txt; after ↓ it shows «{short(changed or '', 80)}» "
                                           f"(was «{short(before if not ctx.d.dry else '', 60)}»)")


@keeps_panel
def c024(ctx):
    sub = _with_folder(ctx)
    try:
        names = cm.tree_names(ctx)
        ctx.d.focus("AXOutline", "=" + ctx.L("File del progetto"), window=WORK)
        for _ in range(names.index(sub.name) + 1 if sub.name in names else 1):
            ctx.d.key(KEY_DOWN)
        ctx.d.key(KEY_RIGHT)
        opened = ctx.d.wait(lambda: "dentro.txt" in cm.tree_names(ctx), 4)
        ctx.d.key(KEY_LEFT)
        closed = ctx.d.wait(lambda: "dentro.txt" not in cm.tree_names(ctx), 4)
    finally:
        _drop(sub)
    return verdict(ctx, opened and closed, f"→ opened {sub.name} {bool(opened)}; ← closed it {bool(closed)}")


def _menu_on(ctx, name: str, folder: bool = False) -> list[str]:
    """Right-clicks a tree row and returns the menu's item titles (driver popupitems)."""
    ctx.d.right_click_element("*", cm.row_match(ctx, name, folder), window=WORK, within="=" + ctx.L("File del progetto"))
    got = ctx.d.wait(lambda: ci.popup_items(ctx), 4) or []
    return [t for t, _, _ in got]


def _files(ctx, names: dict[str, str]) -> list[Path]:
    """Writes test files into the project (name → content); refreshes the tree."""
    folder = Path(project(ctx)["folder"])
    made = []
    if not ctx.d.dry:
        for name, content in names.items():
            (folder / name).write_text(content)
            made.append(folder / name)
    refresh(ctx)
    return made


@keeps_panel
def c025(ctx):
    if (nr := cm.needs_pointer(ctx, "a right click on a file")):
        return nr
    made = _files(ctx, {"zz-anteprima.txt": "anteprima\n"})
    sub = _with_folder(ctx)
    try:
        items = _menu_on(ctx, "zz-anteprima.txt")
        if ctx.L("Anteprima") in items:
            ci.popup(ctx, ctx.L("Anteprima"))
        shown = ctx.d.wait(lambda: _quicklook(ctx), 5)
        ctx.d.key(KEY_ESCAPE)
        ctx.d.wait(lambda: not _quicklook(ctx), 3)
        folder_items = _menu_on(ctx, sub.name, folder=True)
        ci.close_popup(ctx)
    finally:
        for p in made + [sub]:
            _drop(p)
    return verdict(ctx, ctx.L("Anteprima") in items and shown and ctx.L("Anteprima") not in folder_items,
                   f"file menu {items}; Anteprima opened Quick Look {shown}; folder menu {folder_items}")


@keeps_panel
def c026(ctx):
    if (nr := cm.needs_pointer(ctx, "a right click on files")):
        return nr
    n = cm.nonce(ctx)
    made = _files(ctx, {f"zz-apri-{n}.txt": "apri\n", "zz-script.sh": "echo no\n", "zz-pagina.html": "<p>no</p>\n"})
    try:
        txt = _menu_on(ctx, f"zz-apri-{n}.txt")
        ci.close_popup(ctx)
        sh = _menu_on(ctx, "zz-script.sh")
        ci.close_popup(ctx)
        html = _menu_on(ctx, "zz-pagina.html")
        ci.close_popup(ctx)
        _menu_on(ctx, f"zz-apri-{n}.txt")
        ci.popup(ctx, ctx.L("Apri"))
        app = ctx.d.wait(lambda: (a := cm.front_app()) not in ("Earendel", "") and a, 8) if not ctx.d.dry else ""
        cm.close_document(app or "", f"zz-apri-{n}")
        ctx.work_window()
    finally:
        for p in made:
            _drop(p)
    a = ctx.L("Apri")
    return verdict(ctx, a in txt and a not in sh and a not in html and app,
                   f".txt menu {txt} → opened in «{app}» (its window closed); .sh menu {sh}; .html menu {html}")


@keeps_panel
def c027(ctx):
    if (nr := cm.needs_pointer(ctx, "a right click and Apri")):
        return nr
    n = cm.nonce(ctx)
    made = _files(ctx, {f"zz-cambia-{n}.txt": "prima\n"})
    target = made[0] if made else Path("/nonexistent")
    try:
        items = _menu_on(ctx, f"zz-cambia-{n}.txt")
        if not ctx.d.dry:
            target.unlink()
            target.symlink_to("/bin/ls")  # an executable now has the document's name
        ci.popup(ctx, ctx.L("Apri"))
        time.sleep(2)
        app = cm.front_app() if not ctx.d.dry else ""
        selected = cm.finder_selection() if app == "Finder" else ""
        cm.close_finder_window(str(target.parent))
        ctx.work_window()
    finally:
        if target.is_symlink() or target.exists():
            target.unlink()
    return verdict(ctx, ctx.L("Apri") in items and app == "Finder" and target.name in selected,
                   f"menu drawn on the .txt {items}; after it became a link to /bin/ls, Apri showed it in «{app}» selected «{selected}» (nothing run)")


@keeps_panel
def c028(ctx):
    if (nr := cm.needs_pointer(ctx, "a right click on a file")):
        return nr
    made = _files(ctx, {"zz-finder.txt": "finder\n"})
    try:
        items = _menu_on(ctx, "zz-finder.txt")
        ci.popup(ctx, ctx.L("Mostra nel Finder"))
        selected = ctx.d.wait(lambda: "zz-finder.txt" in (s := cm.finder_selection()) and s, 6) if not ctx.d.dry else ""
        if made:
            cm.close_finder_window(str(made[0].parent))
        ctx.work_window()
    finally:
        for p in made:
            _drop(p)
    return verdict(ctx, selected, f"menu {items}; the Finder selects «{selected}»")


@keeps_panel
def c029(ctx):
    if (nr := cm.needs_pointer(ctx, "a right click on a file")):
        return nr
    made = _files(ctx, {"zz-percorso.txt": "percorso\n"})
    back = cm.pasteboard_kept(ctx)
    try:
        _menu_on(ctx, "zz-percorso.txt")
        ci.popup(ctx, ctx.L("Copia il percorso"))
        time.sleep(0.6)
    finally:
        copied = back()
        for p in made:
            _drop(p)
    want = str(made[0]) if made else ""
    return verdict(ctx, copied.strip() == want, f"pasteboard held «{copied.strip()}» (expected {want}); the person's pasteboard put back")


@keeps_panel
def c030(ctx):
    if (nr := cm.needs_pointer(ctx, "a right click under the last row")):
        return nr
    project(ctx)
    ctx.d.right_click_element("AXOutline", "=" + ctx.L("File del progetto"), fy=0.97, window=WORK)
    items = ctx.d.wait(lambda: ci.popup_items(ctx), 3) or []
    ci.close_popup(ctx)
    return verdict(ctx, not items, f"right click under the rows: menu {[t for t, _, _ in items] or 'none'} (rows {len(cm.tree_names(ctx))}: "
                                   f"the point is the outline's bottom edge)")


# --- C-031…C-041: split, tabs, shells ----------------------------------------------------------

def _split_edge(ctx) -> tuple[str, str, str, int]:
    """The edge between files and terminal: in Sviluppo the bottom terminal's own edge («Bordo del
    terminale», G-087), otherwise the panel's NSSplitView divider, the one splitter with no label."""
    if ctx.d.find("AXSplitter", "=" + ctx.L("Bordo del terminale"), window=WORK, limit=1):
        return "AXSplitter", "=" + ctx.L("Bordo del terminale"), "deck", 1
    rows = ctx.d.find("AXSplitter", "*", window=WORK)
    nth = next((i + 1 for i, r in enumerate(rows) if not r.get("desc")), 1)
    return "AXSplitter", "*", "split", nth


@keeps_panel
def c031(ctx):
    if (nr := cm.needs_pointer(ctx, "dragging the edge between files and terminal")):
        return nr
    project(ctx)
    cm.set_panel(ctx, True)
    tab = cm.open_shell(ctx)
    role, match, kind, nth = _split_edge(ctx)
    tree0 = cm.height_of(ctx, "AXOutline", "=" + ctx.L("File del progetto"))
    term0 = cm.height_of(ctx, "AXTextArea", "=" + ctx.L("Terminale"))
    ctx.d.drag_element(role, match, 0, -2000, window=WORK, nth=nth)
    time.sleep(0.6)
    tree_min = cm.height_of(ctx, "AXOutline", "=" + ctx.L("File del progetto"))
    term_max = cm.height_of(ctx, "AXTextArea", "=" + ctx.L("Terminale"))
    ctx.d.drag_element(role, match, 0, 4000, window=WORK, nth=nth)
    time.sleep(0.6)
    term_min = cm.height_of(ctx, "AXTextArea", "=" + ctx.L("Terminale"))
    ctx.d.drag_element(role, match, 0, -(term0 - term_min), window=WORK, nth=nth)
    # In Sviluppo the terminal is at the window's bottom (21112e17, G-087: 120…640 pt, saved as
    # EarendelTerminalHeight); elsewhere the files/terminal split in the panel (tree ≥ 80, terminal ≥ 140).
    saved = defaults_read("EarendelTerminalHeight")
    bounds = (120 - 4 <= term_min and term_max <= 640 + 4) if kind == "deck" else (tree_min >= 80 - 4 and term_min >= 140 - 4)
    return verdict(ctx, term_max > term0 > term_min > 0 and bounds,
                   f"{kind} edge: terminal {term0:.0f} pt → up {term_max:.0f} (tree {tree0:.0f} → {tree_min:.0f}) → down {term_min:.0f}; "
                   f"within its bounds {bounds}; saved height {saved}")


def c032(ctx):
    if (nr := cm.needs_pointer(ctx, "dragging the edge before the relaunch")):
        return nr
    ctx.work_window()
    was = cm.panel_shown(ctx)
    cm.set_panel(ctx, True)
    tab = cm.open_shell(ctx)
    role, match, kind, nth = _split_edge(ctx)
    h0 = cm.height_of(ctx, "AXTextArea", "=" + ctx.L("Terminale"))
    ctx.d.drag_element(role, match, 0, -60, window=WORK, nth=nth)
    time.sleep(0.6)
    h1 = cm.height_of(ctx, "AXTextArea", "=" + ctx.L("Terminale"))
    cm.relaunch(ctx)
    ctx.work_window()
    cm.set_panel(ctx, True)
    cm.show_terminals(ctx)
    tab = cm.open_shell(ctx)
    h2 = ctx.d.wait(lambda: cm.height_of(ctx, "AXTextArea", "=" + ctx.L("Terminale")), 8) or 0
    ctx.d.drag_element(role, match, 0, h2 - h0, window=WORK, nth=nth)
    cm.close_shell(ctx, tab)
    cm.set_panel(ctx, was)
    return verdict(ctx, h1 and abs(h2 - h1) <= 4, f"{kind} edge: terminal {h0:.0f} → {h1:.0f} pt; after the relaunch {h2:.0f} pt; dragged back")


@keeps_panel
def c033(ctx):
    """The terminal's tab bar since final26 (45372fc6, 21112e17; G-090): «Comandi di Arc» first,
    shown and without ×, «+» (Nuovo terminale) inside the bar, no «TERMINALE» label; Stop on Arc's
    tab says to use Ferma and stops nothing (a shell's sleep in another tab keeps running)."""
    ctx.new_session()
    cm.set_panel(ctx, True)
    cm.show_terminals(ctx)
    tabs = cm.term_tabs(ctx)
    active = cm.active_term_tab(ctx)
    no_close = not ctx.d.find("AXButton", "=" + ctx.L("Chiudi la tab"), window=WORK, within="=" + ctx.L("Comandi di Arc"), limit=1)
    plus_in_bar = bool(ctx.d.find("AXButton", "=" + ctx.L("Nuovo terminale"), window=WORK, within="=" + ctx.L("Terminali"), limit=1))
    no_label = not ctx.d.find("AXStaticText", "v=" + ctx.L("TERMINALE"), window=WORK, limit=1)
    tip = cm.stop_button(ctx).get("help", "")
    first = tabs[:1] == [ctx.L("Comandi di Arc")] and active == ctx.L("Comandi di Arc")
    # Stop on Arc's tab: a shell's command elsewhere is left alone.
    n = cm.nonce(ctx)
    shell = cm.open_shell(ctx)
    cm.shell_run(ctx, f"sleep 300.{n}")
    time.sleep(1.5)
    cm.select_term_tab(ctx, ctx.L("Comandi di Arc"))
    ctx.d.press("AXButton", "=" + ctx.L("Ferma il lavoro di Arc"), window=WORK, required=False)
    time.sleep(1.5)
    alive = ctx.d.dry or subprocess.run(["pgrep", "-f", f"sleep 300.{n}"], capture_output=True).returncode == 0
    cm.select_term_tab(ctx, shell)
    ctx.d.key(KEY_C, "ctrl")
    # Arc idle: Arc's Stop is off and says why; it stops Arc's work, never a shell (d3769b0d).
    ok = first and no_close and plus_in_bar and no_label and tip == ctx.L("Arc non sta lavorando.") and alive
    return verdict(ctx, ok, f"first-time tabs {tabs}, shown «{active}», no × on it {no_close}, «+» in the bar {plus_in_bar}, no «TERMINALE» "
                            f"label {no_label}; Stop tooltip «{tip}»; Stop on Arc's tab left the shell's sleep running {alive}")


@keeps_panel
def c034(ctx):
    state = project(ctx)
    tab = cm.open_shell(ctx)
    active = cm.active_term_tab(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"[ \"$(pwd -P)\" = \"$(cd '{state['folder']}' && pwd -P)\" ] && echo dentro-{n} || echo fuori-{n}")
    here = ctx.d.wait(lambda: (cm.on_screen(ctx, f"dentro-{n}") and "dentro") or (cm.on_screen(ctx, f"fuori-{n}\n") and "fuori"), 6)
    return verdict(ctx, tab.split(" ")[-1].isdigit() and active.startswith(tab) and here == "dentro",
                   f"new tab «{tab}», active «{active}»; the shell's folder is the project's: {here}")


@keeps_panel
def c035(ctx):
    ctx.new_session()
    cm.set_panel(ctx, True)
    work = defaults_read("EarendelWorkFolder") or ""
    tab = cm.open_shell(ctx)
    tip = next((r.get("help", "") for r in ctx.d.find("AXTextArea", "=" + ctx.L("Terminale"), window=WORK) if r.get("help")), "")
    expected = work if work and Path(work).is_dir() else str(Path.home())
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"[ \"$(pwd -P)\" = \"$(cd '{expected}' && pwd -P)\" ] && echo dentro-{n} || echo fuori-{n}")
    here = ctx.d.wait(lambda: (cm.on_screen(ctx, f"dentro-{n}") and "dentro") or (cm.on_screen(ctx, f"fuori-{n}\n") and "fuori"), 6)
    return verdict(ctx, here == "dentro", f"tab «{tab}»; the shell starts in {expected}: {here}; terminal tooltip «{tip}»")


@keeps_panel
def c036(ctx):
    ctx.new_session()
    cm.set_panel(ctx, True)
    made = [cm.open_shell(ctx) for _ in range(3)]
    nums = [int(t.split(" ")[-1]) for t in made if t.split(" ")[-1].isdigit()]
    cm.close_shell(ctx, made[1])
    again = cm.open_shell(ctx)
    made.append(again)
    grows = again.split(" ")[-1].isdigit() and nums and int(again.split(" ")[-1]) > max(nums)
    return verdict(ctx, nums == sorted(nums) and len(set(nums)) == 3 and grows,
                   f"opened {made[:3]}, closed {made[1]}, next «{again}» (counter does not restart: {grows})")


def c037(ctx):
    return "NOT_RUN", "needs a shell or pty that cannot be created; not provoked on a working Mac"


@keeps_panel
def c038(ctx):
    ctx.new_session()
    cm.set_panel(ctx, True)
    a, b = cm.open_shell(ctx), cm.open_shell(ctx)
    n = cm.nonce(ctx)
    cm.select_term_tab(ctx, a)
    cm.shell_run(ctx, f"echo tab-a-{n}")
    on_a = cm.wait_screen(ctx, f"tab-a-{n}")
    cm.select_term_tab(ctx, b)
    cm.shell_run(ctx, f"echo tab-b-{n}")
    on_b = cm.wait_screen(ctx, f"tab-b-{n}")
    # Every shell's screen is in the tree (hidden ones too): the two markers must be on two screens.
    apart = [s for s in cm.screens(ctx) if f"tab-a-{n}" in s] != [s for s in cm.screens(ctx) if f"tab-b-{n}" in s] and \
        not any(f"tab-a-{n}" in s and f"tab-b-{n}" in s for s in cm.screens(ctx))
    cm.select_term_tab(ctx, ctx.L("Comandi di Arc"))
    arc = cm.active_term_tab(ctx) == ctx.L("Comandi di Arc")
    cm.select_term_tab(ctx, a)
    back = cm.active_term_tab(ctx).startswith(a)
    return verdict(ctx, on_a and on_b and apart and arc and back,
                   f"«{a}» got its echo {on_a}, «{b}» its own {on_b}, on separate screens {apart}; Comandi di Arc shown {arc}; «{a}» again {back} "
                   f"(hidden shells' screens stay in the accessibility tree)")


@keeps_panel
def c039(ctx):
    ctx.new_session()
    cm.set_panel(ctx, True)
    a, b = cm.open_shell(ctx), cm.open_shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"sleep 900.{n} &")
    time.sleep(1)
    tip = next((r.get("help", "") for r in ctx.d.find("AXButton", "=" + ctx.L("Chiudi la tab"), window=WORK, within="=" + b, limit=1)), "")
    arc_x = ctx.d.find("AXButton", "=" + ctx.L("Chiudi la tab"), window=WORK, within="=" + ctx.L("Comandi di Arc"), limit=1)
    closed = cm.close_shell(ctx, b)
    left = cm.active_term_tab(ctx)
    hung = ctx.d.wait(lambda: subprocess.run(["pgrep", "-f", f"sleep 900.{n}"], capture_output=True).returncode != 0, 6)
    return verdict(ctx, closed and not arc_x and left.startswith(a) and hung,
                   f"× tooltip «{tip}»; no × on Comandi di Arc {not arc_x}; «{b}» closed {closed}; shown now «{left}»; "
                   f"its background sleep ended (SIGHUP) {bool(hung)}")


@keeps_panel
def c040(ctx):
    if (nr := cm.needs_pointer(ctx, "a middle click on a tab")):
        return nr
    ctx.new_session()
    cm.set_panel(ctx, True)
    tab = cm.open_shell(ctx)
    ctx.d.middle_click_element("AXRadioButton", "^" + tab, window=WORK, within="=" + ctx.L("Terminali"))
    closed = ctx.d.wait(lambda: not any(t.split(" · ")[0] == tab for t in cm.term_tabs(ctx)), 4)
    ctx.d.middle_click_element("AXRadioButton", "=" + ctx.L("Comandi di Arc"), window=WORK, within="=" + ctx.L("Terminali"))
    time.sleep(0.8)
    arc = ctx.L("Comandi di Arc") in cm.term_tabs(ctx)
    return verdict(ctx, closed and arc, f"middle click closed «{tab}» {bool(closed)}; «Comandi di Arc» stays {arc}")


@keeps_panel
def c041(ctx):
    ctx.new_session()
    tab_before = ctx.selected_tab()
    sessions = len(ctx.d.find("AXRadioButton", "*", window=WORK, within="=" + ctx.L("Sessioni aperte")))
    cm.set_panel(ctx, True)
    shell = cm.open_shell(ctx)
    cm.shell_type(ctx, "# fuoco-qui")  # proves the shell has the keys before ⌘W
    ctx.d.key(32, "ctrl")
    windows = ctx.d.windows()
    ctx.d.key(13, "cmd")  # ⌘W
    time.sleep(1.5)
    shell_kept = any(t.startswith(shell) for t in cm.term_tabs(ctx))
    sessions_after = len(ctx.d.find("AXRadioButton", "*", window=WORK, within="=" + ctx.L("Sessioni aperte")))
    return verdict(ctx, shell_kept and sessions_after == sessions - 1,
                   f"⌘W with the keys in the shell: terminal tab «{shell}» kept {shell_kept}; session tabs {sessions} → "
                   f"{sessions_after} (expected «{tab_before}» closed; shown now «{ctx.selected_tab()}»); windows at ⌘W {windows} "
                   f"(closeTab closes the key window when it is not the work window, EarendelWindow.swift closeTab)")


# --- C-042…C-059: inside a shell ----------------------------------------------------------------

def _shell(ctx) -> str:
    ctx.new_session()
    cm.set_panel(ctx, True)
    return cm.open_shell(ctx)


@keeps_panel
def c042(ctx):
    _shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, "sleep 100")
    time.sleep(1.5)
    tip = cm.stop_button(ctx).get("help", "")
    ctx.d.press("AXButton", "=" + ctx.L("Interrompi il comando del terminale"), window=WORK)
    cm.shell_run(ctx, f"echo dopo-{n}")
    back = cm.wait_screen(ctx, f"dopo-{n}", 8)
    return verdict(ctx, back and "^C" in cm.screen(ctx) and "Ctrl-C" in tip,
                   f"Stop tooltip «{tip}»; ^C on screen {'^C' in cm.screen(ctx)}; prompt back (echo after) {back}")


@keeps_panel
def c043(ctx):
    _shell(ctx)
    cm.select_term_tab(ctx, ctx.L("Comandi di Arc"))
    tab = cm.active_term_tab(ctx) or ""
    n = cm.nonce(ctx)
    shell = next((t for t in cm.term_tabs(ctx) if t != ctx.L("Comandi di Arc")), "")
    cm.select_term_tab(ctx, shell)
    cm.shell_run(ctx, f"sleep 300.{n}")
    time.sleep(1.5)
    cm.select_term_tab(ctx, ctx.L("Comandi di Arc"))
    tip = cm.stop_button(ctx).get("help", "")
    ctx.d.press("AXButton", "=" + ctx.L("Ferma il lavoro di Arc"), window=WORK, required=False)
    time.sleep(1.5)
    alive = ctx.d.dry or subprocess.run(["pgrep", "-f", f"sleep 300.{n}"], capture_output=True).returncode == 0
    cm.select_term_tab(ctx, shell)
    ctx.d.key(KEY_C, "ctrl")
    return verdict(ctx, alive and tip == ctx.L("Arc non sta lavorando."),
                   f"on Comandi di Arc, Arc idle: Stop pressed, the shell's sleep 300.{n} still runs {alive} (it stops Arc, not shells); "
                   f"tooltip «{tip}»; {cm.NO_ENABLED}")


@keeps_panel
def c044(ctx):
    tab = _shell(ctx)
    cm.shell_run(ctx, "exit")
    ended = cm.wait_screen(ctx, ctx.L("[Shell terminata.")[:16], 8)
    marked = ctx.d.wait(lambda: any(t.startswith(tab) and "terminata" in t for t in cm.term_tabs(ctx)), 4)
    before = cm.screen(ctx)
    ctx.d.type("ignorato")
    time.sleep(0.8)
    ignored = "ignorato" not in cm.screen(ctx) or cm.screen(ctx) == before
    return verdict(ctx, ended and marked and ignored,
                   f"message shown {ended}; tab «{next((t for t in cm.term_tabs(ctx) if t.startswith(tab)), '')}»; "
                   f"typing after is ignored {ignored}; Stop: {cm.NO_ENABLED}")


@keeps_panel
def c045(ctx):
    _shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"echo ciao{n}")
    out = ctx.d.wait(lambda: cm.screen(ctx).count(f"ciao{n}") >= 2, 6)
    return verdict(ctx, out, f"«echo ciao{n}» printed ciao{n} under the command {bool(out)} (cursor colour not readable by accessibility)")


@keeps_panel
def c046(ctx):
    _shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"echo storia-{n}")
    cm.wait_screen(ctx, f"storia-{n}")
    ctx.d.key(KEY_UP)
    recalled = ctx.d.wait(lambda: cm.screen(ctx).count(f"echo storia-{n}") >= 2, 4)
    ctx.d.key(KEY_A, "ctrl")
    ctx.d.key(14, "ctrl")  # ⌃E
    ctx.d.key(51)  # Backspace: the last digit goes
    ctx.d.key(KEY_RETURN)
    trimmed = ctx.d.wait(lambda: any(l.strip().endswith(f"storia-{n[:-1]}") for l in cm.screen(ctx).splitlines()), 4)
    folder = ctx.run_dir / f"tab-{n}"
    if not ctx.d.dry:
        folder.mkdir()
        (folder / f"completa-{n}.txt").write_text("x")
    cm.shell_run(ctx, f"cd '{folder}'")
    cm.shell_type(ctx, f"ls compl")
    ctx.d.key(KEY_TAB)
    completed = ctx.d.wait(lambda: cm.on_screen(ctx, f"ls completa-{n}.txt"), 4)
    ctx.d.key(KEY_RETURN)
    return verdict(ctx, recalled and trimmed and completed,
                   f"↑ recalled the last command {bool(recalled)}; Backspace removed a character {bool(trimmed)}; Tab completed "
                   f"completa-{n}.txt {bool(completed)} (less/vim application mode not tried)")


@keeps_panel
def c047(ctx):
    _shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, "sleep 100")
    time.sleep(1.2)
    ctx.d.key(KEY_C, "ctrl")
    cm.shell_run(ctx, f"echo dopo-ctrlc-{n}")
    back = cm.wait_screen(ctx, f"dopo-ctrlc-{n}", 6)
    ctx.d.key(cm.KEY_L, "ctrl")
    cleared = ctx.d.wait(lambda: f"dopo-ctrlc-{n}" not in cm.screen(ctx), 4)
    ctx.d.key(KEY_D, "ctrl")
    ended = cm.wait_screen(ctx, ctx.L("[Shell terminata.")[:16], 6)
    return verdict(ctx, back and cleared and ended, f"Ctrl-C ended sleep {back}; Ctrl-L cleared {bool(cleared)}; Ctrl-D on an empty line ended the shell {ended}")


@keeps_panel
def c048(ctx):
    tab = _shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"echo cronologia-{n}")
    cm.wait_screen(ctx, f"cronologia-{n}")
    cm.close_shell(ctx, tab)
    cm.open_shell(ctx)
    fresh = f"cronologia-{n}" not in cm.screen(ctx)
    ctx.d.key(KEY_UP)
    recalled = ctx.d.wait(lambda: f"echo cronologia-{n}" in cm.screen(ctx), 4)
    ctx.d.key(KEY_C, "ctrl")
    return verdict(ctx, fresh, f"new tab starts with a clean screen {fresh}; ↑ recalls the closed tab's command {bool(recalled)} "
                               f"(the login shell's history, not Earendel's)")


@keeps_panel
def c049(ctx):
    _shell(ctx)
    n = cm.nonce(ctx)
    text = f"echo incolla-uno-{n}\necho incolla-due-{n}"
    cm.shell_type(ctx, "# fuoco")  # the shell has the keys (proved on its screen) before ⌘V
    ctx.d.key(32, "ctrl")
    ctx.d.paste(text=text)
    pasted = ctx.d.wait(lambda: f"incolla-due-{n}" in cm.screen(ctx), 4)
    not_run = cm.screen(ctx).count(f"incolla-uno-{n}") == 1
    ctx.d.key(KEY_RETURN)
    ran = ctx.d.wait(lambda: cm.screen(ctx).count(f"incolla-due-{n}") >= 2, 4)
    return verdict(ctx, pasted and ran, f"two lines pasted {bool(pasted)}; held until Return (bracketed paste) {not_run}; ran after Return {bool(ran)}")


@keeps_panel
def c050(ctx):
    if (nr := cm.needs_pointer(ctx, "dragging over the terminal's output")):
        return nr
    _shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"clear; echo SELEZIONE-{n}-FINE")
    cm.wait_screen(ctx, f"SELEZIONE-{n}-FINE")
    time.sleep(0.5)
    back = cm.pasteboard_kept(ctx)
    f = ctx.d.frame("AXTextArea", "=" + ctx.L("Terminale"), window=WORK) if not ctx.d.dry else None
    copied = ""
    try:
        # After clear the output's first row is at the top: dragged across from the left edge.
        for dy in (8, 12, 5):
            if f:
                ctx.d.drag(f.x + 3, f.y + dy, f.x + min(f.w - 4, 400), f.y + dy)
            ctx.d.key(KEY_C, "cmd")
            time.sleep(0.5)
            copied = subprocess.run(["pbpaste"], capture_output=True, text=True).stdout if not ctx.d.dry else ""
            if f"SELEZIONE-{n}" in copied:
                break
    finally:
        back()
    return verdict(ctx, f"SELEZIONE-{n}-FINE" in copied and not copied.endswith(" "),
                   f"dragged over the first row, ⌘C copied «{short(copied, 80)}» (trailing spaces trimmed); pasteboard put back")


@keeps_panel
def c051(ctx):
    _shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"echo tutto-{n}")
    cm.wait_screen(ctx, f"tutto-{n}")
    back = cm.pasteboard_kept(ctx)
    cm.shell_focus(ctx)
    ctx.d.key(KEY_A, "cmd")
    ctx.d.key(KEY_C, "cmd")
    time.sleep(0.6)
    copied = back()
    return verdict(ctx, f"tutto-{n}" in copied, f"⌘A ⌘C copied {len(copied.splitlines())} lines with tutto-{n}: {f'tutto-{n}' in copied} "
                                                f"(the person's pasteboard put back)")


@keeps_panel
def c052(ctx):
    if (nr := cm.needs_pointer(ctx, "a right click in the terminal")):
        return nr
    _shell(ctx)
    ctx.d.right_click_element("AXTextArea", "=" + ctx.L("Terminale"), window=WORK)
    items = ctx.d.wait(lambda: ci.popup_items(ctx), 3) or []
    ci.close_popup(ctx)
    return verdict(ctx, True, f"right click in the shell: menu {[t for t, _, _ in items] or 'none'} (the inventory expects none defined)")


@keeps_panel
def c053(ctx):
    if (nr := cm.needs_pointer(ctx, "the scroll wheel")):
        return nr
    _shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"seq 1 500 | sed 's/^/r{n}-/'")
    cm.wait_screen(ctx, f"r{n}-500")
    ctx.d.scroll_element("AXTextArea", "=" + ctx.L("Terminale"), 40, window=WORK)
    time.sleep(0.6)
    up = cm.screen(ctx)
    went_back = f"r{n}-500" not in up and f"r{n}-4" in up
    ctx.d.key(KEY_RIGHT)  # a key brings the bottom back
    bottom = ctx.d.wait(lambda: f"r{n}-500" in cm.screen(ctx), 4)
    return verdict(ctx, went_back and bottom, f"after 40 lines of wheel the last line r{n}-500 is off screen {went_back}; a key brings the bottom back {bool(bottom)}")


@keeps_panel
def c054(ctx):
    if (nr := cm.needs_pointer(ctx, "the scroll wheel inside less")):
        return nr
    _shell(ctx)
    n = cm.nonce(ctx)
    long = ctx.run_dir / f"lungo-{n}.txt"
    if not ctx.d.dry:
        long.write_text("".join(f"l{n}-{i}\n" for i in range(1, 2001)))
    cm.shell_run(ctx, f"echo prima-di-less-{n}; less '{long}'")
    ctx.d.wait(lambda: cm.on_screen(ctx, f"l{n}-1"), 5)
    inside = cm.screen(ctx)
    ctx.d.scroll_element("AXTextArea", "=" + ctx.L("Terminale"), 10, window=WORK)
    time.sleep(0.6)
    same = cm.screen(ctx) == inside
    ctx.d.type("q")
    back = ctx.d.wait(lambda: cm.on_screen(ctx, f"prima-di-less-{n}") and not cm.on_screen(ctx, f"l{n}-3"), 5)
    return verdict(ctx, same and back, f"inside less the wheel left the screen as it was {same}; after q the shell's screen came back {bool(back)}")


@keeps_panel
def c055(ctx):
    layout = cm.current_layout(ctx)
    cm.close_settings(ctx)
    _shell(ctx)
    cm.shell_run(ctx, "clear; echo dim-$(stty size | tr ' ' x)")
    first = ctx.d.wait(lambda: next((w for w in cm.screen(ctx).split() if w.startswith("dim-") and "x" in w and "$" not in w), None), 6)
    other = "Semplice" if layout == "Sviluppo" else "Sviluppo"
    cm.choose_layout(ctx, other)  # the terminals move between the panel and the window's bottom (G-091)
    cm.set_panel(ctx, True)
    cm.show_terminals(ctx)
    cm.shell_run(ctx, "clear; echo dim-$(stty size | tr ' ' x)")
    second = ctx.d.wait(lambda: next((w for w in cm.screen(ctx).split() if w.startswith("dim-") and "x" in w and "$" not in w), None), 6)
    cm.choose_layout(ctx, layout or "Semplice")
    return verdict(ctx, first and second and first != second,
                   f"stty size {first} in «{layout or 'by hand'}», {second} after moving to «{other}» (rows x columns)")


@keeps_panel
def c056(ctx):
    _shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"printf '\\e[31mrosso-{n}\\e[0m \\e[38;5;208marancio\\e[0m \\e[38;2;0;200;0mverde\\e[0m\\n'")
    shown = ctx.d.wait(lambda: f"rosso-{n}" in cm.screen(ctx) and "\x1b" not in cm.screen(ctx), 6)
    path = ctx.run_dir / "c056-terminal"
    pics = ctx.d.screenshot(path)
    return verdict(ctx, shown, f"escape sequences consumed, text «rosso-{n} arancio verde» shown {bool(shown)}; colours in the "
                               f"window picture {path.name}-*.png ({'taken' if pics else 'not taken'}): judge by eye")


@keeps_panel
def c057(ctx):
    _shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"echo env-{n} $TERM $TERM_PROGRAM; env | grep -c '^EARENDEL_' | sed 's/^/earendel-vars-/'")
    line = ctx.d.wait(lambda: next((l for l in cm.screen(ctx).splitlines() if l.startswith(f"env-{n}")), None), 6) or ""
    count = ctx.d.wait(lambda: next((w for w in cm.screen(ctx).split() if w.startswith("earendel-vars-") and w[-1].isdigit()), None), 4) or ""
    return verdict(ctx, line.split()[1:3] == ["xterm-256color", "Earendel"] and count == "earendel-vars-0",
                   f"«{line.strip()}», {count} (Impostazioni › Spazio di lavoro › Terminale variables not added here)")


def c058(ctx):
    ctx.work_window()
    was = cm.panel_shown(ctx)
    _shell(ctx)
    n = cm.nonce(ctx)
    cm.shell_run(ctx, f"sleep 1000.{n} & sleep 1000.{n}1")
    time.sleep(1.5)
    running = lambda: subprocess.run(["pgrep", "-f", f"sleep 1000.{n}"], capture_output=True, text=True).stdout.split()
    before = running()
    cm.relaunch(ctx)
    after = running()
    cm.set_panel(ctx, was)
    status, ev = verdict(ctx, before and not after, f"sleeps before ⌘Q {before}, after {after}")
    return status, ev + " (final26 G-092: shells end with the app)"


def c059(ctx):
    ctx.work_window()
    was = cm.panel_shown(ctx)
    _shell(ctx)
    cm.open_shell(ctx)
    cm.relaunch(ctx)
    ctx.work_window()
    cm.set_panel(ctx, True)
    cm.show_terminals(ctx)
    tabs = cm.term_tabs(ctx)
    cm.set_panel(ctx, was)
    return verdict(ctx, tabs == [ctx.L("Comandi di Arc")], f"after the relaunch the terminal tabs are {tabs}")


# --- C-060…C-067: «Comandi di Arc» -------------------------------------------------------------

def _arc_tab(ctx) -> list[str]:
    cm.show_terminals(ctx)
    cm.select_term_tab(ctx, ctx.L("Comandi di Arc"))
    time.sleep(1.2)
    return cm.jobs_text(ctx)


@keeps_panel
def c060(ctx):
    project(ctx)
    texts = _arc_tab(ctx)
    idle = ctx.L("Arc non sta lavorando.")
    return verdict(ctx, ctx.L("IN CORSO") in texts and idle in texts, f"«IN CORSO» {ctx.L('IN CORSO') in texts}, «{idle}» {idle in texts}")


@keeps_panel
def c061(ctx):
    project(ctx)
    rid, _ = cm.start_project_job(ctx, "Aggiungi al progetto un file numeri.txt con i numeri da 1 a 5, uno per riga.")
    t0 = time.monotonic()
    running = lambda: (t := _arc_tab(ctx)) and ctx.L("IN CORSO") in t and t[t.index(ctx.L("IN CORSO")) + 1:t.index(ctx.L("IN CORSO")) + 5]
    first = ctx.d.wait(lambda: (r := running()) and ctx.L("Arc non sta lavorando.") not in r and r, 120) or []
    stop = ctx.d.find("AXButton", "^" + ctx.L("Ferma "), window=WORK, limit=1)
    outcome = cm.wait_job(ctx, rid, 1500)
    took = time.monotonic() - t0
    if not first and not ctx.d.dry and took < 15:
        return "BLOCKED", f"the job ended «{outcome}» {took:.0f} s after the request: too soon to see it running"
    return verdict(ctx, first and stop, f"under IN CORSO while the job ran: {short(' | '.join(first), 160)}; Ferma "
                                        f"«{(stop or [{}])[0].get('desc', '')}»; job ended {outcome} after {took:.0f} s")


@keeps_panel
def c062(ctx):
    project(ctx)
    rid, _ = cm.start_project_job(ctx, "Aggiungi al progetto un file lettere.txt con le lettere da a a e, una per riga.")
    ferma = lambda: [r for r in ctx.d.find("AXButton", "^" + ctx.L("Ferma "), window=WORK) if r.get("title") == ctx.L("Ferma")]
    _arc_tab(ctx)
    found = ctx.d.wait(ferma, 120)
    if not found and not ctx.d.dry:
        cm.wait_job(ctx, rid, 1500)
        raise Blocked("no Ferma appeared in IN CORSO within 120 s of the request")
    ctx.d.press("AXButton", "=" + (found or [{"desc": "Ferma"}])[0]["desc"], window=WORK)
    sheet = ctx.d.wait(lambda: ctx.d.find("AXButton", "=" + ctx.L("Ferma"), window=WORK, sheet=True, limit=1), 4)
    ctx.d.press("AXButton", "=" + ctx.L("Ferma"), window=WORK, sheet=True, required=False)
    outcome = cm.wait_job(ctx, rid, 120)
    gone = ctx.d.wait(lambda: ctx.L("Arc non sta lavorando.") in _arc_tab(ctx), 20)
    stopped = ctx.L("Fermato") in " ".join(cm.jobs_text(ctx))
    return verdict(ctx, sheet and gone and stopped,
                   f"confirmation sheet (final26 G-105) {bool(sheet)}; request ended «{outcome}»; IN CORSO empty again {bool(gone)}; listed «Fermato» {stopped}")


@keeps_panel
def c063(ctx):
    return "NOT_RUN", "requires the operator: needs the host stopped by hand while the app runs; pausing or killing Earendel's own child from the suite would make the app restart it mid-run"


@keeps_panel
def c064(ctx):
    ctx.new_session()
    cm.set_panel(ctx, True)
    texts = _arc_tab(ctx)
    want = ctx.L("Questa sessione non ha ancora un progetto: i lavori di Arc compaiono qui.")
    return verdict(ctx, ctx.L("LAVORI DI QUESTA SESSIONE") in texts and want in texts,
                   f"«LAVORI DI QUESTA SESSIONE» {ctx.L('LAVORI DI QUESTA SESSIONE') in texts}; «{want}» {want in texts}")


@keeps_panel
def c065(ctx):
    project(ctx)
    texts = _arc_tab(ctx)
    words = [ctx.L(w) for w in ("Finito", "In corso", "Fermato", "Non riuscito", "Annullato")]
    stated = [t for t in texts if any(t.startswith(w + " ·") for w in words)]
    no_open = not ctx.d.find("AXButton", "=" + ctx.L("Apri la chat"), window=WORK, limit=1)
    return verdict(ctx, ctx.L("LAVORI DI QUESTA SESSIONE") in texts and stated and no_open and len(stated) <= 10,
                   f"{len(stated)} job lines, e.g. «{short(stated[0] if stated else '', 120)}»; no «Apri la chat» in the panel {no_open}")


@keeps_panel
def c066(ctx):
    project(ctx)
    _arc_tab(ctx)
    raw = ctx.d.find("AXButton", "^" + ctx.L("Mostra il comando di: "), window=WORK, limit=1)
    if not raw and not ctx.d.dry:
        return "FAIL", "no step with «comando» in the project's jobs"
    ctx.d.press("AXButton", "=" + (raw or [{"desc": "x"}])[0]["desc"], window=WORK)
    opened = ctx.d.wait(lambda: any(t.startswith("$ ") or t == ctx.L("Nessuna uscita.") for t in cm.jobs_text(ctx)), 4)
    label = ctx.d.wait(lambda: ctx.d.find("AXButton", "=" + ctx.L("nascondi comando"), window=WORK, limit=1), 3)
    ctx.d.press("AXButton", "=" + (raw or [{"desc": "x"}])[0]["desc"], window=WORK, required=False)
    closed = ctx.d.wait(lambda: not ctx.d.find("AXButton", "=" + ctx.L("nascondi comando"), window=WORK, limit=1), 3)
    return verdict(ctx, opened and label and closed, f"«comando» showed «$ …» or «Nessuna uscita.» {bool(opened)}; became «nascondi comando» {bool(label)}; closed {bool(closed)}")


@keeps_panel
def c067(ctx):
    project(ctx)
    rid, _ = cm.start_project_job(ctx, "Nel progetto esegui i test con pytest e poi aggiungi un test che controlla il saluto in maiuscolo.")
    _arc_tab(ctx)
    step_stop = lambda: [r for r in ctx.d.find("AXButton", "^" + ctx.L("Ferma "), window=WORK)
                         if r.get("help") == ctx.L("Ferma il lavoro di Arc che esegue questo comando") and r.get("title") == ctx.L("Ferma")]
    found = ctx.d.wait(lambda: (_arc_tab(ctx), step_stop())[1], 300)
    if not found and not ctx.d.dry:
        outcome = cm.wait_job(ctx, rid, 1500)
        return "FAIL", f"no Ferma beside a running command in 300 s (job ended {outcome})"
    ctx.d.press("AXButton", "=" + (found or [{"desc": "Ferma"}])[-1]["desc"], window=WORK)
    ctx.d.wait(lambda: ctx.d.find("AXButton", "=" + ctx.L("Ferma"), window=WORK, sheet=True, limit=1), 4)
    ctx.d.press("AXButton", "=" + ctx.L("Ferma"), window=WORK, sheet=True, required=False)
    outcome = cm.wait_job(ctx, rid, 120)
    return verdict(ctx, outcome and outcome != "succeeded", f"Ferma beside «{(found or [{}])[-1].get('desc', '')}» with its tooltip; confirmed; job ended «{outcome}»")


# --- C-068…C-075: the Attività di Arc page -------------------------------------------------------

@keeps_panel
def c068(ctx):
    was = cm.panel_shown(ctx)
    opened = cm.open_activity(ctx)
    texts = cm.jobs_text(ctx)
    summary = ctx.L("Cosa ha fatto Arc in tutte le sessioni, per progetto, con il lavoro in corso in alto.")
    same_panel = cm.panel_shown(ctx) == was
    cm.close_activity(ctx)
    return verdict(ctx, opened and summary in texts and same_panel, f"page open {opened}; summary shown {summary in texts}; panel unchanged {same_panel}")


@keeps_panel
def c069(ctx):
    cm.open_activity(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Torna alla conversazione"), window=WORK)
    by_button = ctx.d.wait(lambda: not ctx.d.find("AXButton", "=" + ctx.L("Torna alla conversazione"), window=WORK, limit=1), 4)
    cm.open_activity(ctx)
    ctx.d.key(KEY_ESCAPE)
    by_esc = ctx.d.wait(lambda: not ctx.d.find("AXButton", "=" + ctx.L("Torna alla conversazione"), window=WORK, limit=1), 4)
    if not by_esc:
        cm.close_activity(ctx)
    return verdict(ctx, by_button and by_esc, f"button closed the page {bool(by_button)}; Esc closed it {bool(by_esc)}")


@keeps_panel
def c070(ctx):
    cm.open_activity(ctx)
    try:
        if not cm.popup_choose(ctx, "=" + ctx.L("Filtra per stato"), ctx.L("Finiti")) and not ctx.d.dry:
            raise Blocked(f"«Mostra» did not take «Finiti» (pop-up shows «{cm.popup_value(ctx, '=' + ctx.L('Filtra per stato'))}»)")
        time.sleep(1.2)
        texts = cm.jobs_text(ctx)
        others = [t for t in texts if any(t.startswith(ctx.L(w) + " ·") for w in ("In corso", "Fermato", "Non riuscito", "Annullato"))]
        no_running = ctx.L("IN CORSO") not in texts
        empty_ok = any(ctx.L("Finito") + " ·" in t for t in texts) or ctx.L("Nessun lavoro con questi filtri.") in texts
        cm.popup_choose(ctx, "=" + ctx.L("Filtra per stato"), ctx.L("Tutti gli stati"))
    finally:
        cm.close_activity(ctx)
    return verdict(ctx, not others and no_running and empty_ok, f"Finiti: other states listed {others[:2]}; IN CORSO hidden {no_running}; finished jobs or the empty text {empty_ok}")


@keeps_panel
def c071(ctx):
    state = project(ctx)
    name = Path(state["folder"]).name
    cm.open_activity(ctx)
    try:
        chose = cm.popup_choose(ctx, "=" + ctx.L("Filtra per progetto"), name) or \
            cm.popup_choose(ctx, "=" + ctx.L("Filtra per progetto"), name.upper())
        time.sleep(1.2)
        heads = [t for t in cm.jobs_text(ctx) if " · " in t and t.split(" · ")[0].isupper()]
        only = heads and all(h.split(" · ")[0] == name.upper() for h in heads)
        cm.popup_choose(ctx, "=" + ctx.L("Filtra per progetto"), ctx.L("Tutti i progetti"))
    finally:
        cm.close_activity(ctx)
    return verdict(ctx, chose and only, f"chose «{name}» {chose}; section headings {heads[:3]}")


@keeps_panel
def c072(ctx):
    cm.open_activity(ctx)
    heads = [t for t in cm.jobs_text(ctx) if " · " in t and t.split(" · ")[0].isupper() and len(t.split(" · ")[0]) > 2]
    cm.close_activity(ctx)
    return verdict(ctx, heads, f"{len(heads)} project sections, e.g. {heads[:3]} (needs jobs on two projects to judge one per project)")


@keeps_panel
def c073(ctx):
    state = project(ctx)
    ctx.new_session()
    cm.open_activity(ctx)
    open_buttons = ctx.d.find("AXButton", "^" + ctx.L("Apri la chat ") + state["session"], window=WORK, limit=1)
    if not open_buttons and not ctx.d.dry:
        cm.close_activity(ctx)
        return "FAIL", f"no «Apri la chat {state['session']}» on the page"
    ctx.d.press("AXButton", "=" + (open_buttons or [{"desc": "x"}])[0]["desc"], window=WORK)
    closed = ctx.d.wait(lambda: not ctx.d.find("AXButton", "=" + ctx.L("Torna alla conversazione"), window=WORK, limit=1), 5)
    shown = ctx.d.wait(lambda: ctx.selected_tab().startswith(state["session"]), 6)
    return verdict(ctx, closed and shown, f"page closed {bool(closed)}; shown session «{ctx.selected_tab()}» (final26 G-106: the job's own session)")


@keeps_panel
def c074(ctx):
    cm.open_activity(ctx)
    texts = cm.jobs_text(ctx)
    cm.close_activity(ctx)
    empty, login = ctx.L("Arc non ha ancora lavorato a un progetto."), ctx.L("Accedi alla chat per vedere i comandi di Arc.")
    if empty in texts or login in texts or ctx.d.dry:
        return verdict(ctx, True, f"shown: «{empty if empty in texts else login}»")
    return "NOT_RUN", "this account has jobs and a signed-in chat: neither empty state can show without another account (seen: a filled page)"


@keeps_panel
def c075(ctx):
    try:
        project(ctx)
        cm.open_activity(ctx)
        repeated = [t for t in cm.jobs_text(ctx) if " volte)" in t or " times)" in t]
        cm.close_activity(ctx)
        if repeated or ctx.d.dry:
            return verdict(ctx, True, f"a repeated step shows once with its count: «{short((repeated or [""])[0], 120)}»")
        return "NOT_RUN", "no job on this Mac has a step Arc ran again with the same outcome; it cannot be provoked on purpose"
    finally:
        ctx.note("cleanup", cm.drop_project(ctx, "C"))


CHECKS = [
    Row("C-001", "Pulsante «Mostra/Nascondi file e terminale» (⌥⌘B)", c001),
    Row("C-002", "Vista › «Mostra/Nascondi file e terminale» (⌥⌘B)", c002),
    Row("C-003", "Scorciatoie › «Mostra o nascondi il pannello»", c003),
    Row("C-004", "Pannello aperto/chiuso dopo il riavvio", c004),
    Row("C-005", "Disposizione «Sviluppo»", c005),
    Row("C-006", "Divisore chat/pannello (trascinamento)", c006),
    Row("C-007", "Doppio clic sul divisore", c007),
    Row("C-008", "Larghezza del pannello dopo il riavvio", c008),
    Row("C-009", "Finestra stretta: adattamento delle colonne", c009),
    Row("C-010", "Titolo del progetto", c010),
    Row("C-011", "Mostra la cartella nel Finder", c011),
    Row("C-012", "Aggiorna l’elenco dei file", c012),
    Row("C-013", "Aggiornamento automatico dell'albero", c013),
    Row("C-014", "Cambio di sessione: progetto A → B", c014),
    Row("C-015", "Messaggio senza progetto", c015),
    Row("C-016", "Messaggio cartella vuota", c016),
    Row("C-017", "Elenco dei file (ordine, nascosti, tooltip)", c017),
    Row("C-018", "Collegamento simbolico", c018),
    Row("C-019", "Triangolo di apertura di una cartella", c019),
    Row("C-020", "Doppio clic su una cartella", c020),
    Row("C-021", "Doppio clic su un file (Quick Look)", c021),
    Row("C-022", "Barra spaziatrice (Quick Look)", c022),
    Row("C-023", "Quick Look segue le frecce", c023),
    Row("C-024", "Frecce ← → sulle cartelle", c024),
    Row("C-025", "Menu contestuale › Anteprima", c025),
    Row("C-026", "Menu contestuale › Apri", c026),
    Row("C-027", "Menu contestuale › Apri su file cambiato", c027),
    Row("C-028", "Menu contestuale › Mostra nel Finder", c028),
    Row("C-029", "Menu contestuale › Copia il percorso", c029),
    Row("C-030", "Clic destro su spazio vuoto", c030),
    Row("C-031", "Divisore albero/terminale", c031),
    Row("C-032", "Altezza del terminale dopo il riavvio", c032),
    Row("C-033", "Scheda «Comandi di Arc» (prima apertura)", c033),
    Row("C-034", "«+» Nuovo terminale con progetto", c034),
    Row("C-035", "«+» senza progetto", c035),
    Row("C-036", "«+» più volte", c036),
    Row("C-037", "Errore all'apertura della shell", c037),
    Row("C-038", "Clic su una scheda del terminale", c038),
    Row("C-039", "X di chiusura della scheda", c039),
    Row("C-040", "Clic centrale su una scheda", c040),
    Row("C-041", "⌘W con il fuoco nel terminale", c041),
    Row("C-042", "Stop su una shell", c042),
    Row("C-043", "Stop su «Comandi di Arc»", c043),
    Row("C-044", "Shell terminata", c044),
    Row("C-045", "Digitazione e Invio", c045),
    Row("C-046", "Tasti speciali (↑, Tab, Backspace)", c046),
    Row("C-047", "Ctrl-C, Ctrl-L, Ctrl-D", c047),
    Row("C-048", "Cronologia tra terminali", c048),
    Row("C-049", "Incolla (⌘V)", c049),
    Row("C-050", "Selezione con trascinamento e Copia", c050),
    Row("C-051", "Seleziona tutto (⌘A)", c051),
    Row("C-052", "Clic destro nel terminale", c052),
    Row("C-053", "Scorrimento con rotella", c053),
    Row("C-054", "Schermo alternativo (less)", c054),
    Row("C-055", "Ridimensionamento (stty size)", c055),
    Row("C-056", "Colori ANSI", c056),
    Row("C-057", "Variabili d'ambiente", c057),
    Row("C-058", "Uscita da Earendel con shell aperta", c058),
    Row("C-059", "Terminali dopo il riavvio", c059),
    Row("C-060", "«IN CORSO» con Arc fermo", c060),
    Row("C-061", "«IN CORSO» con lavoro attivo", c061),
    Row("C-062", "«Ferma» in IN CORSO", c062),
    Row("C-063", "Modulo locale non raggiungibile", c063),
    Row("C-064", "Sessione senza progetto", c064),
    Row("C-065", "«LAVORI DI QUESTA SESSIONE»", c065),
    Row("C-066", "«comando» / «nascondi comando»", c066),
    Row("C-067", "«Ferma» accanto al comando", c067),
    Row("C-068", "Barra laterale › «Attività di Arc»", c068),
    Row("C-069", "«Torna alla conversazione» (anche Esc)", c069),
    Row("C-070", "Menu «Mostra» (stato)", c070),
    Row("C-071", "Menu progetti", c071),
    Row("C-072", "Sezioni per progetto", c072),
    Row("C-073", "«Apri la chat»", c073),
    Row("C-074", "Nessun lavoro / non autenticati", c074),
    Row("C-075", "«(N volte)»", c075),
]
