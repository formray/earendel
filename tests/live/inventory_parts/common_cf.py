"""Helpers shared by the inventory parts (tests/live/inventory.py). One section per part, named for
it: a session edits only its own part's section. Every helper acts on the real app through the
suite's driver (ctx.d) and reads back what the app did; in --dry-run it does nothing and returns at
once, so a dry run walks every row without touching the app."""
from __future__ import annotations

import json
import re
import shutil
import sqlite3
import subprocess
import time
from pathlib import Path

import scenarios as sc
from livekit import (KEY_A, KEY_DELETE, KEY_ESCAPE, KEY_RETURN, ROOT, SUPPORT, TEST_PREFIX, Blocked, Tail,
                     defaults_read, follow_request, http_ok, port_open)

WORK = sc.WORK
OUT = ROOT / "output" / "live" / "inventory"


# =============================================================================================
# Part C: the project panel and the terminal
# =============================================================================================

KEY_B, KEY_P, KEY_T, KEY_L, KEY_D, KEY_V, KEY_C, KEY_Q, KEY_SPACE = 11, 35, 17, 37, 2, 9, 8, 12, 49
KEY_LEFT, KEY_RIGHT, KEY_DOWN, KEY_UP = 123, 124, 125, 126
PROJECTS = SUPPORT / "Projects"
PANEL_SHOW, PANEL_HIDE = "Mostra il pannello laterale", "Nascondi il pannello laterale"


def verdict(ctx, ok, evidence: str) -> tuple[str, str]:
    """PASS or FAIL from what was seen; a dry run walks the row and says so."""
    if ctx.d.dry:
        return "PASS", "dry run: " + evidence[:200]
    return ("PASS" if ok else "FAIL"), evidence


def short(text, n: int = 160) -> str:
    return " ".join(str(text).split())[:n]


def nonce(ctx) -> str:
    return str(ctx.rng.randint(1000, 9999))


# --- the panel ------------------------------------------------------------------------------

def panel_shown(ctx) -> bool:
    return bool(ctx.d.find("AXButton", "=" + ctx.L(PANEL_HIDE), window=WORK, limit=1))


def toggle_button(ctx) -> dict:
    rows = ctx.d.find("AXButton", "=" + ctx.L(PANEL_HIDE), window=WORK, limit=1) or \
        ctx.d.find("AXButton", "=" + ctx.L(PANEL_SHOW), window=WORK, limit=1)
    return rows[0] if rows else {}


def set_panel(ctx, shown: bool) -> bool:
    """Opens or closes the panel with its title bar button; True once the button says so."""
    ctx.work_window()
    if ctx.d.dry or panel_shown(ctx) == shown:
        return True
    ctx.d.press("AXButton", "=" + ctx.L(PANEL_SHOW if shown else PANEL_HIDE), window=WORK)
    return bool(ctx.d.wait(lambda: panel_shown(ctx) == shown, 5))


def tree_shown(ctx) -> bool:
    return bool(ctx.d.find("AXOutline", "=" + ctx.L("File del progetto"), window=WORK, limit=1))


def panel_title(ctx) -> dict:
    """The panel's title (a project name in capitals, or NESSUN PROGETTO) as a static text row."""
    for r in ctx.d.find("AXStaticText", "*", window=WORK):
        v = r.get("value", "")
        if v and v == v.upper() and len(v) > 2 and (v == ctx.L("Nessun progetto").upper() or r.get("help", "").startswith("/")):
            return r
    return {}


def tree_entries(ctx) -> list[tuple[str, bool]]:
    """The project tree as shown, in order: (name, is folder). Each row's cell is labelled with the
    file's name, a folder's «Cartella NAME» (ProjectPanel.swift, outlineView viewFor)."""
    out: list[tuple[str, bool]] = []
    folder = ctx.L("Cartella ")
    for r in ctx.d.find("*", "*", window=WORK, within="=" + ctx.L("File del progetto")):
        if r.get("role") in ("AXOutline", "AXRow", "AXColumn", "AXDisclosureTriangle", "AXImage", "AXStaticText", "AXScrollBar"):
            continue
        desc = r.get("desc", "")
        if not desc:
            continue
        entry = (desc[len(folder):], True) if desc.startswith(folder) else (desc, False)
        if not out or out[-1] != entry:
            out.append(entry)
    return out


def tree_names(ctx) -> list[str]:
    return [n for n, _ in tree_entries(ctx)]


def triangle_of(ctx, name: str) -> int:
    """The n-th disclosure triangle (from 1) is the n-th folder shown: the one for `name`."""
    folders = [n for n, f in tree_entries(ctx) if f]
    return folders.index(name) + 1 if name in folders else 0


NO_ENABLED = "enabled state not readable: the driver reads no AXEnabled, and AXPress on a disabled NSButton still succeeds (night run C-033)"


def layout_state() -> dict:
    keys = ["EarendelViewMode", "EarendelSessionsHidden", "EarendelRightColumn", "EarendelTerminalBottom",
            "EarendelTerminalShown", "EarendelPanelWidth"]
    return {k: defaults_read(k) for k in keys}


def open_settings_page(ctx, section: str, sub: str | None = None) -> str:
    W = ctx.open_settings(ctx.L("Impostazioni…"))
    ctx.d.press("AXButton", "=" + ctx.L(section), window=W)
    if sub:
        ctx.d.press("AXButton", "=" + ctx.L(sub), window=W, required=False)
    time.sleep(0.6)
    return W


def close_settings(ctx) -> None:
    W = ctx.L("Impostazioni")
    if ctx.d.dry or W in ctx.d.windows():
        ctx.d.press("AXButton", "=" + ctx.L("Chiudi le impostazioni"), window=W, required=False)
    ctx.work_window()


def current_layout(ctx) -> str:
    """The layout tile marked «scelto» in Aspetto › Finestra ('' when arranged by hand)."""
    W = open_settings_page(ctx, "Aspetto", "Finestra")
    chosen = [r["desc"].split(":")[0] for r in ctx.d.find("AXRadioButton", "*", window=W) if r.get("value") == ctx.L("scelto")]
    return chosen[0] if chosen else ""


def choose_layout(ctx, name: str) -> bool:
    """Picks Semplice, Sviluppo or Concentrato in Impostazioni › Aspetto › Finestra."""
    W = open_settings_page(ctx, "Aspetto", "Finestra")
    ctx.d.press("AXRadioButton", "^" + ctx.L(name) + ":", window=W)
    ok = ctx.d.wait(lambda: any(r.get("value") == ctx.L("scelto") for r in
                                ctx.d.find("AXRadioButton", "^" + ctx.L(name) + ":", window=W, limit=1)), 4)
    close_settings(ctx)
    time.sleep(0.8)
    return bool(ok) or ctx.d.dry


def restore_layout(ctx, layout: str, panel: bool | None) -> None:
    """Puts back the layout tile (if one was chosen) and the panel's open state."""
    if layout:
        choose_layout(ctx, layout)
    if panel is not None:
        set_panel(ctx, panel)


# --- the terminals ----------------------------------------------------------------------------

def term_tabs(ctx) -> list[str]:
    return [r["desc"] for r in ctx.d.find("AXRadioButton", "*", window=WORK, within="=" + ctx.L("Terminali"))]


def active_term_tab(ctx) -> str:
    rows = ctx.d.find("AXRadioButton", "*", window=WORK, within="=" + ctx.L("Terminali"))
    return next((r["desc"] for r in rows if r.get("value") == "1"), "")


def show_terminals(ctx) -> None:
    """The terminal tabs on screen: in the panel, or at the bottom in Sviluppo."""
    ctx.work_window()
    if ctx.d.dry or ctx.d.find("AXButton", "=" + ctx.L("Nuovo terminale"), window=WORK, limit=1):
        return
    ctx.d.menu(ctx.L("Mostra il terminale"))
    if not ctx.d.wait(lambda: ctx.d.find("AXButton", "=" + ctx.L("Nuovo terminale"), window=WORK, limit=1), 5):
        raise Blocked("«Mostra il terminale» did not show the terminal tabs")


def select_term_tab(ctx, title: str) -> None:
    ctx.d.press("AXRadioButton", "^" + title, window=WORK, within="=" + ctx.L("Terminali"))
    time.sleep(0.4)


def open_shell(ctx) -> str:
    """«+» in the terminal bar; returns the new tab's title («zsh N»)."""
    show_terminals(ctx)
    before = term_tabs(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Nuovo terminale"), window=WORK)
    added = ctx.d.wait(lambda: [t for t in term_tabs(ctx) if t not in before], 8)
    if not added and not ctx.d.dry:
        raise Blocked("«Nuovo terminale» added no tab")
    wait_prompt(ctx)
    return (added or ["zsh 1"])[0]


def wait_prompt(ctx, timeout: float = 20) -> bool:
    """Waits until the newest shell has drawn its prompt and stopped drawing for a second: a login
    zsh with a prompt theme takes seconds, and text pasted before its line editor runs never shows
    (third pass C 2026-11-04: six rows' first command did not reach the screen). The newest
    shell's view is the last «Terminale» (TerminalDockView.place adds it last)."""
    if ctx.d.dry:
        return True
    last = {"text": None, "since": time.monotonic()}

    def settled():
        rows = screens(ctx)
        now = rows[-1].strip() if rows else ""
        if now != last["text"]:
            last["text"], last["since"] = now, time.monotonic()
            return False
        return bool(now) and time.monotonic() - last["since"] >= 1.0
    return bool(ctx.d.wait(settled, timeout, every=0.25))


def screens(ctx) -> list[str]:
    """Every shell's screen as accessibility shows it. Hidden shells (other tabs) stay in the
    accessibility tree with their screens (rerun C-038, 2026-11-04: the first «Terminale» was a
    hidden tab's), so a check reads them all and tells them apart by its own markers."""
    return [r.get("value", "") for r in ctx.d.find("AXTextArea", "=" + ctx.L("Terminale"), window=WORK)]


def screen(ctx) -> str:
    return "\n".join(screens(ctx))


def flat(text: str) -> str:
    """Text without white space: a long command wraps on a narrow terminal (rerun C-055…C-058)."""
    return re.sub(r"\s+", "", text)


def on_screen(ctx, text: str) -> bool:
    return flat(text) in flat(screen(ctx))


def shell_focus(ctx) -> None:
    """Gives the shown shell the keyboard focus the way the app does: pressing its tab calls
    makeFirstResponder on the shell view (ProjectPanel.swift, TerminalDockView.select). The shell
    view has no AXFocused of its own, so a click checked by AXFocused always reads false (night run
    C 2026-11-04, C-035…C-048)."""
    ctx.work_window()
    tab = active_term_tab(ctx)
    if tab and tab != ctx.L("Comandi di Arc"):
        select_term_tab(ctx, tab)


def shell_type(ctx, text: str) -> str:
    """Puts `text` on the shown shell's command line, proved on its screen, without Return: the
    tab pressed (focus), the text typed (pasted in --foreground); then once more after a real click
    on the terminal, the line cleared with ⌃U first."""
    landed = lambda: on_screen(ctx, text[-30:])
    shown = active_term_tab(ctx)
    for attempt in range(3):
        shell_focus(ctx)
        if ctx.d.foreground:
            # A real click in the shown shell: its mouseDown makes it first responder
            # (ShellTerminal.swift mouseDown). The shown shell is the one whose tab is active;
            # hidden shells keep a frame, so the click goes to the terminal area's centre.
            ctx.d.click_element("AXTextArea", "=" + ctx.L("Terminale"), window=WORK,
                                nth=max(1, len(screens(ctx))) if attempt == 1 else 1)
        if attempt < 2:
            ctx.d.type(text)  # --foreground: the text on the pasteboard and a HID ⌘V
        else:
            ctx.d.paste(text=text)
        if ctx.d.dry or ctx.d.wait(landed, 6):
            return ["typed", "typed after a click on the newest shell", "pasted"][attempt]
        ctx.d.key(32, "ctrl")  # ⌃U: the shell drops whatever reached the line
        wait_prompt(ctx, 6)
    rows = screens(ctx)
    raise Blocked(f"«{text[:30]}» did not reach the shell's screen (tab «{shown}» pressed, clicks, paste); "
                  f"{len(rows)} screens, the last ends «{short(rows[-1][-80:] if rows else '', 80)}»")


def shell_run(ctx, command: str) -> None:
    shell_type(ctx, command)
    ctx.d.key(KEY_RETURN)


def wait_screen(ctx, text: str, timeout: float = 8) -> bool:
    return bool(ctx.d.wait(lambda: on_screen(ctx, text), timeout))


def close_shell(ctx, tab: str) -> bool:
    """Shows the tab, then presses its «Chiudi la tab»; True once the tab is gone."""
    name = next((t for t in term_tabs(ctx) if t.startswith(tab)), tab)
    if not ctx.d.dry and name not in term_tabs(ctx):
        return True
    select_term_tab(ctx, name)
    ctx.d.press("AXButton", "=" + ctx.L("Chiudi la tab"), window=WORK, within="=" + name, required=False)
    return bool(ctx.d.wait(lambda: not any(t.startswith(tab) and (t == tab or t[len(tab):].startswith(" ")) for t in term_tabs(ctx)), 6))


def close_own_shells(ctx, tabs: list[str]) -> None:
    for t in tabs:
        close_shell(ctx, t)


def stop_button(ctx) -> dict:
    # A shell's tab names it for the shell; Arc's tab for Arc's work (2026-11-25, build d3769b0d).
    for label in ("Interrompi il comando del terminale", "Ferma il lavoro di Arc", "Fermo in corso"):
        rows = ctx.d.find("AXButton", "=" + ctx.L(label), window=WORK, limit=1)
        if rows:
            return rows[0]
    return {}


# --- relaunch (⌘Q and open again) -------------------------------------------------------------

def app_bundle(ctx) -> str:
    if ctx.d.dry:
        return "/Applications/Earendel.app"
    out = subprocess.run(["ps", "-o", "comm=", "-p", str(ctx.d.pid)], capture_output=True, text=True).stdout.strip()
    m = re.match(r"(.*?\.app)/", out)
    if not m:
        raise Blocked(f"cannot tell Earendel's bundle from {out!r}")
    return m.group(1)


def relaunch(ctx) -> float:
    """Quits Earendel as ⌘Q does (osascript quit), waits for every process to end, opens the same
    bundle in the background and waits until it is ready; returns the seconds it took."""
    bundle = app_bundle(ctx)
    t0 = time.monotonic()
    if ctx.d.dry:
        ctx.d.trace.append(f"relaunch {bundle}")
        return 0.0
    gone = lambda: not ctx.d.app_pids() and ctx.d.hosts() == (0, 0)
    windows = ctx.d.windows()
    sheet = ctx.d.texts(window=WORK, sheet=True)
    ctx.work_window()
    try:
        ctx.d.menu(ctx.L("Esci da Earendel"), bar="Earendel")  # ⌘Q as the menu holds it
    except Blocked:
        pass  # the app may stop answering accessibility while it quits; osascript below
    said = ""
    if not ctx.d.wait(gone, 60):
        p = subprocess.run(["osascript", "-e", 'tell application id "com.formray.earendel" to quit'],
                           capture_output=True, text=True, timeout=120)
        said = (p.stderr or p.stdout).strip()
        if not ctx.d.wait(gone, 60):
            raise Blocked(f"Earendel did not quit by Esci da Earendel nor by osascript ({said or 'no error'}); "
                          f"pids {ctx.d.app_pids()}, hosts {ctx.d.hosts()}; windows before {windows}, sheet {sheet[:3]}")
    time.sleep(12)  # the resident hold outlives the last window (scenarios.start)
    ctx.d.mark_own()
    subprocess.run(["open", "-g", bundle])
    ctx.d.forget_pid()
    if not ctx.d.wait(lambda: len(ctx.d.app_pids()) == 1 and ctx.ready(), 240):
        raise Blocked("Earendel was not ready again within 240 s of the relaunch")
    ctx.d.reset()
    return time.monotonic() - t0


# --- the test project («[prova] progetto …») -----------------------------------------------------

def _state_path(key: str) -> Path:
    return OUT / f"{key}-project.json"


def _project_dirs() -> dict[Path, float]:
    out = {}
    if PROJECTS.is_dir():
        for owner in PROJECTS.iterdir():
            if owner.is_dir() and not owner.name.startswith("."):
                for p in owner.iterdir():
                    if p.is_dir() and not p.name.startswith("."):
                        out[p] = p.stat().st_ctime
    return out


def open_session(ctx, name: str) -> bool:
    """Shows a sidebar session by its exact name; True once its tab is the shown one."""
    ctx.work_window()
    rows = [r for r in ctx.d.find("AXButton", "^" + name, window=WORK) if r.get("web") == "0"]
    if not rows and not ctx.d.dry:
        return False
    ctx.d.press("AXButton", "=" + (rows[0]["desc"] if rows else name), window=WORK)
    return bool(ctx.d.wait(lambda: ctx.selected_tab().startswith(name), 8)) or ctx.d.dry


def project_session(ctx, key: str, request: str | None = None) -> dict:
    """A «[prova] progetto KEY» session whose chat has a delivered project folder: the one this part
    made earlier (output/live/inventory/KEY-project.json), or a new one made now by sending a small
    project request. Returns {"session", "folder", "request_id"}; shows that session."""
    path = _state_path(key)
    if path.exists() and not ctx.d.dry:
        state = json.loads(path.read_text())
        if Path(state["folder"]).is_dir() and open_session(ctx, state["session"]):
            return state
        path.unlink()
    if ctx.d.dry:
        return {"session": f"{TEST_PREFIX} progetto {key}", "folder": str(PROJECTS / "dry" / "prova"), "request_id": ""}
    before = _project_dirs()
    ctx.new_session()

    word = ctx.rng.choice(["airone", "betulla", "cometa", "duna", "elica", "fiordo"])
    question = request or (f"Crea un piccolo programma Python saluta.py che stampa «ciao {word}», con un test "
                           f"test_saluta.py che lo verifica.")
    try:
        turn = ctx.send(question, timeout=1500)
    except Blocked as first:
        # The composer did not take the text (night run 2026-11-04: «the text did not arrive by a
        # click and a HID ⌘V in front» for C-010…C-034): close what may hold the keys, once more.
        if any(r.get("event") == "request" for r in ctx.events.records(ctx.events.offset)):
            raise
        ctx.d.key(KEY_ESCAPE)
        ctx.work_window()
        composer_clear(ctx)
        try:
            turn = ctx.send(question, timeout=1500)
        except Blocked as second:
            raise Blocked(f"the project request could not be typed twice: {first}; {second}")

    made = [p for p in _project_dirs() if p not in before]
    if not made:
        raise Blocked(f"the project request made no folder under {PROJECTS} ({turn.summary()})")
    name = f"{TEST_PREFIX} progetto {key} {ctx.run_id}-{ctx.rng.randint(100, 999)}"
    if not ctx.rename_shown(name):
        raise Blocked("the project session could not be renamed «[prova] …»")
    state = {"session": name, "folder": str(max(made, key=lambda p: p.stat().st_ctime)), "request_id": turn.request_id or ""}
    OUT.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(state))
    return state


def to_trash(path: Path) -> bool:
    """Moves one folder this suite made to the Trash (Finder), never anything outside Projects."""
    if not path.exists() or PROJECTS not in path.parents:
        return False
    return subprocess.run(["osascript", "-e", f'tell application "Finder" to delete POSIX file "{path}"'],
                          capture_output=True, timeout=30).returncode == 0


def drop_project(ctx, key: str) -> str:
    """Deletes the «[prova] progetto KEY» session (its sheet must name «[prova]») and moves its
    folder to the Trash. Returns what was done."""
    path = _state_path(key)
    if ctx.d.dry or not path.exists():
        return "no test project to remove"
    state = json.loads(path.read_text())
    done = []
    if open_session(ctx, state["session"]):
        try:
            ok, detail = ctx.delete_shown()
            done.append(f"session deleted: {ok} ({short(detail, 60)})")
        except Blocked as e:
            done.append(f"session not deleted: {short(str(e), 80)}")
        done += tidy(ctx)
    if to_trash(Path(state["folder"])):
        done.append(f"folder to the Trash: {Path(state['folder']).name}")
    path.unlink()
    return "; ".join(done) or "nothing found"


def jobs_text(ctx) -> list[str]:
    """What the shown «Comandi di Arc» or Attività di Arc says, in order."""
    return ctx.d.texts(window=WORK)


def wait_job(ctx, request_id: str | None, timeout: float) -> str | None:
    """The outcome of a request followed by id in events.jsonl."""
    if ctx.d.dry or not request_id:
        return None

    def done():
        for r in ctx.events.all_records()[-4000:]:
            if r.get("request_id") == request_id and r.get("event") == "terminal":
                return r.get("outcome") or "ended"
        return None
    return ctx.d.wait(done, timeout)


def start_project_job(ctx, request: str):
    """Sends a project request in the shown session and returns once the host has it,
    without waiting for the end: (request id, events mark)."""

    text = f"{TEST_PREFIX} {request}"
    try:
        how = ctx.type_in_composer(text)
    except Blocked:
        # The keys may still belong to a shell the previous row used (third pass C-062): Escape,
        # the work window again, the composer once more.
        ctx.d.key(KEY_ESCAPE)
        ctx.work_window()
        composer_clear(ctx)
        how = ctx.type_in_composer(text)
    since = ctx.events.mark()
    ctx.submit(text, since, how)
    turn = sc.Turn(question=text)
    got = ctx.d.wait(lambda: next((r.get("request_id") for r in ctx.events.records(since)
                                   if r.get("event") == "request" and r.get("request_id") not in ctx.claimed), None), 30)
    if got:
        ctx.claimed.add(got)

    return got, since


def stop_shown_job(ctx) -> str:
    """Stops whatever job the shown chat runs, through the page's «Arresta il lavoro di Arc»."""
    if ctx.d.press("*", "#earendel-arc-stop", window=WORK, web=True, required=False):
        return "Arresta pressed"
    return "no Arresta button"


# --- the Attività di Arc page ------------------------------------------------------------------

def open_activity(ctx) -> bool:
    """Attività di Arc open, with its filters on screen (Blocked otherwise: rerun C-070 found no
    «Filtra per stato» right after the press)."""
    ctx.work_window()
    shown = lambda: ctx.d.find("AXPopUpButton", "=" + ctx.L("Filtra per stato"), window=WORK, limit=1)
    if not shown():
        ctx.d.press("AXButton", "=" + ctx.L("Attività di Arc"), window=WORK)
    if ctx.d.dry or ctx.d.wait(shown, 8):
        return True
    raise Blocked("Attività di Arc showed no «Filtra per stato» within 8 s of its sidebar row")


def close_activity(ctx) -> None:
    ctx.d.press("AXButton", "=" + ctx.L("Torna alla conversazione"), window=WORK, required=False)
    time.sleep(0.5)


def popup_choose(ctx, popup: str, item: str, window: str = WORK) -> bool:
    """Opens a native pop-up button (by its label) and presses one of its items; True only once
    the pop-up shows that item (night run C-070: the press was taken for the choice, and the page
    kept «Tutti gli stati»). A real click on the item is the second try in --foreground."""
    for attempt in range(2):
        ctx.d.press("AXPopUpButton", popup, window=window)
        ctx.d.wait(lambda: ctx.d.find("AXMenuItem", "=" + item, window=window, limit=1), 4)
        if attempt and ctx.d.foreground:
            ctx.d.click_element("AXMenuItem", "=" + item, window=window)
        else:
            ctx.d.press("AXMenuItem", "=" + item, window=window, required=False)
        if ctx.d.dry or ctx.d.wait(lambda: popup_value(ctx, popup.replace("v=", "="), window) == item
                                   or bool(ctx.d.find("AXPopUpButton", "v=" + item, window=window, limit=1)), 3):
            return True
        ctx.d.key(KEY_ESCAPE)
    return False


def popup_value(ctx, popup: str, window: str = WORK) -> str:
    rows = ctx.d.find("AXPopUpButton", popup, window=window, limit=1)
    return rows[0].get("value", "") if rows else ""


# --- pointer rows (--foreground) and what they open ---------------------------------------------

def needs_pointer(ctx, what: str):
    """None when the row may use a real pointer; else its NOT_RUN: pointer events go to the HID
    stream and are allowed only in --foreground runs (livekit._pointer)."""
    if ctx.d.foreground:
        return None
    return "NOT_RUN", f"{what} needs a real pointer: run the part with --foreground"


def width_of(ctx, role: str, match: str, **kw) -> float:
    f = ctx.d.frame(role, match, window=WORK, **kw)
    return f.w if f else 0.0


def height_of(ctx, role: str, match: str, **kw) -> float:
    f = ctx.d.frame(role, match, window=WORK, **kw)
    return f.h if f else 0.0


def window_size(ctx) -> tuple[int, int] | None:
    code, out = ctx.d.run("winattr", WORK, "AXSize", quiet=True)
    try:
        w, h = out.split()
        return int(w), int(h)
    except ValueError:
        return None


def set_window_size(ctx, w: int, h: int) -> tuple[int, int] | None:
    ctx.d.run("winattr", WORK, "AXSize", f"{w} {h}")
    time.sleep(0.8)
    return window_size(ctx)


def front_app() -> str:
    return subprocess.run(["osascript", "-e", 'tell application "System Events" to get name of first process whose frontmost is true'],
                          capture_output=True, text=True, timeout=10).stdout.strip()


def finder_front() -> str:
    return subprocess.run(["osascript", "-e", 'tell application "Finder" to get POSIX path of (target of front window as alias)'],
                          capture_output=True, text=True, timeout=10).stdout.strip()


def finder_selection() -> str:
    return subprocess.run(["osascript", "-e", 'tell application "Finder" to get POSIX path of (item 1 of (get selection) as alias)'],
                          capture_output=True, text=True, timeout=10).stdout.strip()


def close_finder_window(folder: str) -> None:
    """Closes the Finder window this row opened (only one showing `folder`)."""
    if folder:
        subprocess.run(["osascript", "-e", f'tell application "Finder" to close (every window whose target is (POSIX file "{folder}" as alias))'],
                       capture_output=True, timeout=10)


def close_document(app: str, name: str) -> None:
    """Closes the windows of `app` whose name holds `name` (the file a row opened), nothing else."""
    if app and name and app not in ("Earendel", "Finder"):
        subprocess.run(["osascript", "-e", f'tell application "{app}" to close (every window whose name contains "{name}")'],
                       capture_output=True, timeout=15)


def row_match(ctx, name: str, folder: bool = False) -> str:
    """The tree row's cell: a file's name, a folder's «Cartella NAME» (ProjectPanel.swift)."""
    return "=" + (ctx.L("Cartella ") + name if folder else name)


# =============================================================================================
# Part F: the chat
# =============================================================================================

WEBUI_DB = SUPPORT / "open-webui" / "webui.db"
WEBUI_LOG = SUPPORT / "open-webui.log"


def web(ctx, match: str, role: str = "*", **kw) -> list[dict]:
    return ctx.d.find(role, match, window=WORK, web=True, **kw)


def web_texts(ctx, within: str | None = None) -> list[str]:
    return ctx.d.texts(window=WORK, web=True, within=within)


def page_has(ctx, *fragments: str, timeout: float = 0.0) -> str:
    """The first chat line holding any fragment (case kept), waiting up to `timeout`."""
    def look():
        for line in ctx.page_texts():
            if any(f in line for f in fragments):
                return line
        return ""
    return (ctx.d.wait(look, timeout) if timeout else look()) or ""


def composer_clear(ctx) -> None:
    ctx.d.focus("AXTextArea", "#chat-input", window=WORK, web=True, required=False)
    ctx.d.key(KEY_A, "cmd")
    ctx.d.key(KEY_DELETE)


def send_raw(ctx, text: str, timeout: float = 120) -> sc.Turn:
    """Like ctx.send, for words that must start the message (a «/» command): no «[prova]» prefix.
    The request is followed in events.jsonl when the host records one; the answer is the page's
    text after the message."""
    how = ctx.type_in_composer(text)
    since = ctx.events.mark()
    ctx.d.key(KEY_RETURN)
    emptied = lambda: text[:20] not in ctx.composer_text()
    if not ctx.d.wait(emptied, 10) and not ctx.d.dry:
        ctx.d.press("AXButton", "#send-message-button", window=WORK, web=True, required=False)
        if not ctx.d.wait(emptied, 10):
            raise Blocked(f"«{text[:30]}» did not leave the composer ({how})")
    turn = follow_request(ctx.events, since, timeout, ctx.d, ctx.claimed)
    turn.question = text
    time.sleep(1.5)
    turn.answer = ctx.answer_after(text)
    ctx.evidence(f"turn-{int(time.time())}.txt", f"{text}\n\n{turn.summary()}\n\n{turn.answer}\n")
    return turn


def wait_answer(ctx, question: str, *fragments: str, timeout: float = 60) -> str:
    """The answer after `question` once it holds a fragment (a host answer may not log a request)."""
    got = ctx.d.wait(lambda: (a := ctx.answer_after(question)) and any(f in a for f in fragments) and a, timeout)
    return got or ctx.answer_after(question)


def plus_menu(ctx) -> list[str]:
    """Opens the composer's «+» menu and returns its items' names."""
    ctx.work_window()
    ctx.d.press("AXPopUpButton", "^" + ctx.L("Altro"), window=WORK, web=True, required=False)
    ctx.d.wait(lambda: web(ctx, "~" + ctx.L("Allega"), limit=1), 4)
    rows = web(ctx, "*", role="AXMenuItem") or [r for r in web(ctx, "~" + ctx.L("Allega")) if r.get("role") != "AXPopUpButton"]
    return [r.get("desc") or r.get("title") or r.get("value") for r in rows]


def hit(ctx, *names: str, role: str = "*") -> dict:
    """The first web element named by any of `names`: exact, then prefix, then a static text that
    holds it (a button's words may sit in its texts). {} when none is there."""
    for n in names:
        for m in ("=" + n, "^" + n):
            rows = ctx.d.find(role, m, window=WORK, web=True, limit=1)
            if rows:
                return rows[0]
    for n in names:
        rows = ctx.d.find("AXStaticText", "v~" + n, window=WORK, web=True, limit=1)
        if rows:
            return rows[0]
    return {}


def match_of(row: dict) -> str:
    if row.get("desc"):
        return "=" + row["desc"]
    if row.get("title"):
        return "=" + row["title"]
    return "v=" + row.get("value", "")


def act(ctx, row: dict) -> bool:
    """Presses a web element found by hit(): a real click in --foreground (Open WebUI's menus and
    toolbars answer a pointer), AXPress otherwise. False when there is nothing to press."""
    if not row:
        return False
    if ctx.d.foreground:
        try:
            if ctx.d.click_element(row.get("role") or "*", match_of(row), window=WORK, web=True):
                return True
        except Blocked:
            pass  # scrolled out of sight: its frame is on no display (fourth pass F-058); AXPress
    return ctx.d.press(row.get("role") or "*", match_of(row), window=WORK, web=True, required=False)


def page_find(ctx, *fragments: str) -> str:
    """A line of the chat holding a fragment: its texts, then the titles and labels of its
    elements (a collapsed «Pensiero per…» or a tool's row is a button whose words are its title)."""
    line = page_has(ctx, *fragments)
    if line:
        return line
    for f in fragments:
        rows = ctx.d.find("*", "~" + f, window=WORK, web=True, limit=1)
        if rows:
            return rows[0].get("title") or rows[0].get("desc") or rows[0].get("value", "")
    return ""


def watch_page(ctx, since, fragments: tuple, timeout: float) -> str:
    """Reads the chat while the request after `since` runs: the first line holding a fragment
    (a status line lives only while the turn works)."""
    def look():
        got = page_has(ctx, *fragments)
        if got:
            return got
        if any(r.get("event") == "terminal" for r in ctx.events.records(since)):
            return "-"
        return ""
    got = ctx.d.wait(look, timeout) or ""
    return "" if got == "-" else got


def rename_ready(ctx, timeout: float = 20) -> bool:
    """«Rinomina la sessione…» turns on only once the new chat has its id (EarendelWindow.swift
    validateMenuItem, shownChat): right after a host-only answer it is still off (night run F-031…)."""
    title = ctx.L("Rinomina la sessione…")
    return ctx.d.dry or bool(ctx.d.wait(lambda: any(ctx.d.menu_items(b).get(title) for b in ctx.d.menu_bars()), timeout))


def finish(ctx, marker: str, label: str) -> str:
    """ctx.finish_session once the chat has its id; a chat that never got one was never saved."""
    if not rename_ready(ctx):
        ctx.note("cleanup", "the chat has no id after 20 s: nothing saved to remove")
        return "no id"
    ctx.finish_session(marker, label)
    return "removed"


SAFE_CLOSE = ("Lascia così", "Annulla", "Chiudi", "OK")


def tidy(ctx) -> list[str]:
    """Leaves no menu, sheet or extra window: Escape, then only non-destructive buttons of a sheet
    on the work window (Lascia così, Annulla, Chiudi, OK) and of other Earendel windows."""
    done = []
    if ctx.d.dry:
        return done
    from inventory_parts import common as ci
    if ci.popup_items(ctx):
        ci.close_popup(ctx)
        done.append("an open pop-up menu")
    ctx.d.key(KEY_ESCAPE)
    for _ in range(3):
        if not ctx.d.find("*", "*", window=WORK, sheet=True, limit=1):
            break
        for b in SAFE_CLOSE:
            if ctx.d.press("AXButton", "=" + ctx.L(b), window=WORK, sheet=True, required=False):
                done.append(f"sheet: {b}")
                time.sleep(0.6)
                break
        else:
            ctx.d.key(KEY_ESCAPE)
    for w in ctx.d.windows():
        if w and w != WORK:
            for b in ("Chiudi le impostazioni",) + SAFE_CLOSE:
                if ctx.d.press("AXButton", "=" + ctx.L(b), window=w, required=False):
                    done.append(f"{w}: {b}")
                    break
    return done


def close_menu(ctx) -> None:
    ctx.d.key(KEY_ESCAPE)
    time.sleep(0.3)


def _trigger_match(ctx) -> str:
    """The reasoning button's label: «Ragionamento: NAME (hint)», or with reasoning off «Richiede il
    livello di ragionamento più basso del modello» (loader.js paint; «Ragionamento spento» of older
    builds). Looked up in the whole page: #earendel-thinking is a plain <div>, not in the
    accessibility tree (night run F-015…F-020)."""
    for m in ("^" + ctx.L("Ragionamento") + ":", "^" + ctx.L("Richiede il livello di ragionamento più basso del modello"),
              "^" + ctx.L("Ragionamento spento")):
        if web(ctx, m, limit=1):
            return m
    return "^" + ctx.L("Ragionamento") + ":"


def thinking_trigger(ctx) -> str:
    # aria-haspopup="menu" makes WebKit expose the trigger as AXPopUpButton (rerun F-015…F-020).
    rows = web(ctx, _trigger_match(ctx), limit=1)
    return (rows[0].get("desc") or rows[0].get("title")) if rows else ""


def thinking_menu_texts(ctx) -> list[str]:
    """The open reasoning menu's section labels and rows, read in the whole page: lookups «within»
    #earendel-thinking-menu found nothing on three passes (F-015…F-019), so nothing relies on it."""
    labels = [ctx.L("OPZIONI"), ctx.L("QUANTO RAGIONA")]
    return [l for l in labels if ctx.d.find("AXStaticText", "v=" + l, window=WORK, web=True, limit=1)]


def thinking_open(ctx) -> bool:
    shown = lambda: thinking_menu_texts(ctx)
    if shown():
        return True
    match = _trigger_match(ctx)
    clicked = False
    if ctx.d.foreground:
        try:
            clicked = ctx.d.click_element("*", match, window=WORK, web=True)
        except Blocked:
            clicked = False
    if clicked and ctx.d.wait(shown, 3):
        return True
    ctx.d.press("*", match, window=WORK, web=True, required=False)
    return bool(ctx.d.wait(shown, 4)) or ctx.d.dry


def _menu_row(ctx, match: str) -> bool:
    """Presses a row of the open reasoning menu (a menu item, never the trigger): a real click in
    --foreground, AXPress otherwise or when the click found no frame."""
    # Not the trigger, and not the menu itself: its aria-label is «Ragionamento» too, so «=Ragionamento»
    # found it before the switch row and the press landed in its middle, on a level (live 2026-12-05).
    rows = [r for r in ctx.d.find("*", match, window=WORK, web=True) if r.get("role") not in ("AXPopUpButton", "AXMenu")
            and not (r.get("desc") or r.get("title") or "").startswith(ctx.L("Ragionamento") + ":")]
    if not rows:
        return False
    return act(ctx, rows[0])


def thinking_level(ctx, name: str) -> bool:
    """Chooses a level by its shown name (Automatico or one of the model's own levels);
    True once the button names it. Never raises: a restore that fails is reported by the caller."""
    if ctx.d.dry:
        return True
    for _ in range(2):
        thinking_open(ctx)
        _menu_row(ctx, "^" + ctx.L(name))
        if ctx.d.wait(lambda: ctx.L(name) in thinking_trigger(ctx), 4):
            close_menu(ctx) if thinking_menu_texts(ctx) else None
            return True
        close_menu(ctx)
    return False


def thinking_switch(ctx) -> bool:
    """Turns Ragionamento off or on (the menu's switch row); True once the button changed."""
    before = thinking_trigger(ctx)
    thinking_open(ctx)
    _menu_row(ctx, "=" + ctx.L("Ragionamento"))
    changed = ctx.d.wait(lambda: thinking_trigger(ctx) != before, 4)
    close_menu(ctx)
    return bool(changed) or ctx.d.dry


def webui_chat(marker: str) -> dict | None:
    """The newest Open WebUI chat whose messages hold `marker`, read-only from webui.db."""
    if not WEBUI_DB.exists():
        return None
    con = sqlite3.connect(f"file:{WEBUI_DB}?mode=ro", uri=True, timeout=5)
    try:
        for title, chat in con.execute("SELECT title, chat FROM chat ORDER BY updated_at DESC LIMIT 40"):
            if marker in (chat or ""):
                data = json.loads(chat)
                data["_title"] = title
                return data
    finally:
        con.close()
    return None


def messages_of(chat: dict | None) -> list[dict]:
    return list(((chat or {}).get("history") or {}).get("messages", {}).values())


def log_since(path: Path):
    """A Tail of an app log marked now: .lines() are what it wrote after."""
    t = Tail(path)
    t.mark()
    return t


def pasteboard_kept(ctx):
    """Saves the person's pasteboard (driver) and returns a function that reads the text copied
    meanwhile and puts the person's pasteboard back."""
    private = Path(subprocess.run(["mktemp", "-d", "-t", "earendel-live-pb"], capture_output=True, text=True).stdout.strip() or "/nonexistent")
    saved = private / "pasteboard.plist"
    ctx.d.run("pasteboard-save", str(saved), pid=False)

    def back() -> str:
        text = "" if ctx.d.dry else subprocess.run(["pbpaste"], capture_output=True, text=True).stdout
        if not ctx.d.dry and saved.exists():
            change = subprocess.run(["osascript", "-l", "JavaScript", "-e",
                                     "ObjC.import('AppKit'); $.NSPasteboard.generalPasteboard.changeCount"],
                                    capture_output=True, text=True).stdout.strip() or "-1"
            ctx.d.run("pasteboard-restore", str(saved), change, pid=False)
        shutil.rmtree(private, ignore_errors=True)
        return text
    return back


def heavy_installed() -> bool:
    models = SUPPORT / "models"
    return models.is_dir() and any("35b" in p.name.lower() for p in models.rglob("*") if p.is_file())


def host_post(path: str, body: bytes, headers: dict) -> tuple[int, str]:
    import urllib.error
    import urllib.request
    req = urllib.request.Request("http://127.0.0.1:47321" + path, data=body, headers=headers, method="POST")
    try:
        with urllib.request.urlopen(req, timeout=10) as r:
            return r.status, r.read().decode("utf-8", "replace")[:300]
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")[:300]
    except OSError as e:
        return 0, str(e)


def settings_pill(ctx, section: str, sub: str, choice: str) -> str:
    """Presses a segment (pill) of a settings page; returns the segment chosen before, if seen."""
    W = open_settings_page(ctx, section, sub)
    before = next((r.get("title") or r.get("desc") for r in ctx.d.find("AXRadioButton", "*", window=W)
                   if r.get("value") == "1" and (r.get("title") or r.get("desc")) in
                   (ctx.L("Prodotto"), ctx.L("Tecnica"), ctx.L("Aperti"), ctx.L("Chiusi"), ctx.L("Nascosti"))), "")
    ctx.d.press("AXRadioButton", "=" + ctx.L(choice), window=W)
    time.sleep(0.6)
    close_settings(ctx)
    return before


def settings_popup(ctx, section: str, sub: str, current: str, choice: str) -> bool:
    """Chooses `choice` in the settings pop-up whose value is now `current`."""
    W = open_settings_page(ctx, section, sub)
    ok = popup_choose(ctx, "v=" + ctx.L(current), ctx.L(choice), window=W)
    time.sleep(0.6)
    close_settings(ctx)
    return ok


def arc_settings() -> dict:
    try:
        return json.loads((SUPPORT / "arc-settings.json").read_text())
    except (OSError, ValueError):
        return {}


APPROVAL_KEYS = ("approval_mode", "allow_commands")


def approval_snapshot() -> dict:
    """The approval keys of arc-settings.json as they are now (absent keys stay absent)."""
    data = arc_settings()
    return {k: json.loads(json.dumps(data[k])) for k in APPROVAL_KEYS if k in data}


def approval_restore(snapshot: dict) -> str:
    """Puts approval_mode and allow_commands back exactly as `snapshot` had them when the UI did
    not (an F-070 restore through the Settings pop-up failed silently and left «always», so every
    later job stopped on a confirmation card, 2026-11-04). Other keys are kept as they are now.
    Returns what was found and done, for the evidence."""
    path = SUPPORT / "arc-settings.json"
    now = arc_settings()
    wrong = [k for k in APPROVAL_KEYS if now.get(k, None) != snapshot.get(k, None) or ((k in now) != (k in snapshot))]
    if not wrong:
        return "approval settings back as they were (checked in arc-settings.json)"
    fixed = dict(now)
    for k in APPROVAL_KEYS:
        if k in snapshot:
            fixed[k] = snapshot[k]
        else:
            fixed.pop(k, None)
    tmp = path.with_name(path.name + ".prova-tmp")
    tmp.write_text(json.dumps(fixed, ensure_ascii=False, indent=2))
    tmp.replace(path)
    seen = {k: now.get(k, "(absent)") for k in wrong}
    return f"arc-settings.json still had {seen} after the UI restore: written back to {({k: snapshot.get(k, '(absent)') for k in wrong})}"


def stack_texts(ctx) -> list[str]:
    return web_texts(ctx, within="#earendel-stack")


def ready(ctx) -> bool:
    return ctx.d.dry or (port_open(47321) and http_ok("http://127.0.0.1:47322/health"))
