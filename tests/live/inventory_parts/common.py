"""Helpers shared by the inventory parts (tests/live/inventory.py). Each part's helpers live in a
section of their own, named after the parts that use them, so parallel sessions merge cleanly."""
from __future__ import annotations

import re
import subprocess
import time

from livekit import BUNDLE, TEST_PREFIX, Blocked, defaults_read
from scenarios import WORK

# --- parts A and E (session inv-a-e) -------------------------------------------------------------
# Verdicts, the app's language, menus and pop-up menus, Impostazioni, window attributes, quit and
# relaunch, and «[prova]» sessions this run makes and deletes. Everything reads what the app shows
# (accessibility, `defaults read`, its logs); nothing here decides from the source code alone.

KEY = {"a": 0, "s": 1, "d": 2, "h": 4, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12, "w": 13, "t": 17,
       "1": 18, "2": 19, "=": 24, "-": 27, "0": 29, "k": 40, ",": 43, "/": 44, "n": 45, "m": 46,
       "tab": 48, "space": 49, "delete": 51, "esc": 53, "return": 36}


def verdict(ctx, ok, evidence: str) -> tuple[str, str]:
    """PASS or FAIL from what was seen; a dry run only proves the row runs."""
    if ctx.d.dry:
        return "PASS", "dry run: " + evidence
    return ("PASS" if ok else "FAIL"), evidence


def changed(ctx, ok_now, evidence: str) -> tuple[str, str]:
    """The row's control was changed by design: CHANGED when the app does what it does now (seen
    live), FAIL when not even that works."""
    if ctx.d.dry:
        return "PASS", "dry run: " + evidence
    return ("CHANGED" if ok_now else "FAIL"), evidence


def not_run(reason: str):
    return lambda ctx: ("NOT_RUN", reason)


def blocked(reason: str):
    def run(ctx):
        raise Blocked(reason)
    return run


def short(text, n: int = 160) -> str:
    return " ".join(str(text).split())[:n]


def prepare(ctx) -> None:
    """Once per run: the app's language (its menus say «Settings…» when it runs in English)."""
    if getattr(ctx, "_ae_ready", False):
        return
    ctx._ae_ready = True
    if not ctx.d.dry and ctx.L("Impostazioni…") not in ctx.d.menu_items("Earendel") \
            and "Settings…" in ctx.d.menu_items("Earendel"):
        ctx.d.language = "en"


def L(ctx, italian: str) -> str:
    return ctx.d.L(italian)


def work_open(ctx) -> bool:
    """The work window is open: its title is «Earendel» or names the session first («… / Earendel»)."""
    return any(t == WORK or t.endswith(" / " + WORK) for t in ctx.d.windows())


def default(key: str) -> str | None:
    return defaults_read(key)


def flag(key: str) -> bool:
    return defaults_read(key) in ("1", "true", "YES")


def wait(ctx, check, timeout: float = 5.0, every: float = 0.3):
    return ctx.d.wait(check, timeout, every)


# menus

def bar(ctx, italian: str) -> str:
    return "Earendel" if italian == "Earendel" else L(ctx, italian)


def items(ctx, menu: str) -> dict[str, bool]:
    return ctx.d.menu_items(bar(ctx, menu))


def press_menu(ctx, menu: str, *path: str) -> None:
    """Presses a menu item (or a submenu's item) by its titles as the app shows them now."""
    if len(path) == 1:
        ctx.d.menu(L(ctx, path[0]), bar=bar(ctx, menu))
        return
    code, out = ctx.d.run("menu", bar(ctx, menu), *[L(ctx, p) for p in path])
    if code != 0 and not ctx.d.dry:
        raise Blocked(out)
    time.sleep(0.6)


def key(ctx, name: str, mods: str = "") -> None:
    ctx.d.key(KEY[name], mods)
    time.sleep(0.4)


# pop-up and right-click menus (driver commands popupitems / popup)

def popup_items(ctx, *path: str) -> list[tuple[str, bool, bool]]:
    """(title, enabled, checked) of the menu the app shows now; [] when none is open."""
    code, out = ctx.d.run("popupitems", *path, quiet=True)
    rows = []
    for line in out.splitlines() if code == 0 else []:
        title, _, rest = line.partition("\tenabled=")
        enabled, _, mark = rest.partition("\tmark=")
        rows.append((title, enabled != "0", bool(mark.strip())))
    return rows


def menu_window_open(ctx) -> bool:
    """A menu window of the app is on screen (layer above the normal one): the menu opened, whether
    or not accessibility can read it."""
    code, out = ctx.d.run("menuwindows", quiet=True)
    return code == 0 and any(l.startswith("layer=101\t") for l in out.splitlines())  # kCGPopUpMenuWindowLevel


def open_popup(ctx, role: str, match: str, **where) -> list[tuple[str, bool, bool]]:
    """Opens the menu a control pops up and returns its items.

    In --foreground: a real click first. AXPress on such a control runs the menu inside the
    accessibility call, so the app answers no other accessibility request until the menu closes;
    the click fallback after it never reached the app (reruns of 2026-11-04). In background only
    AXPress exists. Blocked when no menu window shows; when one shows but its items cannot be read,
    returns [] and sets ctx._menu_unread (callers can still drive it with the keyboard)."""
    ctx._menu_unread = False
    close_popup(ctx)
    if ctx.d.foreground:
        ctx.d.click_element(role, match, **where)
    else:
        ctx.d.press(role, match, required=False, **where)
    got = wait(ctx, lambda: popup_items(ctx), 5)
    if got or ctx.d.dry:
        return got or []
    if menu_window_open(ctx):
        ctx._menu_unread = True
        return []
    raise Blocked(f"pressing {match!r} showed no menu (no menu window on screen)" + ("" if ctx.d.foreground else "; a real click needs --foreground"))


def popup(ctx, *path: str) -> None:
    code, out = ctx.d.run("popup", *path)
    if code != 0 and not ctx.d.dry:
        raise Blocked(out)
    time.sleep(0.6)


def close_popup(ctx) -> None:
    if ctx.d.dry or not (popup_items(ctx) or menu_window_open(ctx)):
        return
    key(ctx, "esc")
    wait(ctx, lambda: not popup_items(ctx), 3)


# Impostazioni

def open_settings(ctx) -> str:
    return ctx.open_settings(L(ctx, "Impostazioni…"))


def crumb(ctx) -> str:
    return ctx.d.value("AXGroup", "=" + L(ctx, "Percorso"), window=L(ctx, "Impostazioni"))


def want_crumb(ctx, parts: list[str]) -> str:
    return " › ".join([L(ctx, "Impostazioni")] + [L(ctx, p) for p in parts])


def goto(ctx, section: str, sub: str | None = None) -> bool:
    """Shows a page of Impostazioni (opened first if needed) and says whether the breadcrumb got there."""
    W = L(ctx, "Impostazioni")
    if ctx.d.dry or W not in ctx.d.windows():
        open_settings(ctx)
    ctx.d.press("AXButton", "=" + L(ctx, section), window=W, required=False)
    if sub:
        ctx.d.press("AXButton", "=" + L(ctx, sub), window=W, required=False)
    want = want_crumb(ctx, [section] + ([sub] if sub else []))
    return bool(wait(ctx, lambda: crumb(ctx) == want, 4))


def close_settings(ctx) -> bool:
    W = L(ctx, "Impostazioni")
    if not ctx.d.dry and W not in ctx.d.windows():
        return True
    ctx.d.press("AXButton", "=" + L(ctx, "Chiudi le impostazioni"), window=W, required=False)
    return bool(wait(ctx, lambda: W not in ctx.d.windows(), 4)) or ctx.d.dry


# the work window and its parts

def window_attr(ctx, name: str, value: str | None = None, window: str = WORK) -> str:
    code, out = ctx.d.run("winattr", window, name, *([value] if value is not None else []), quiet=value is None)
    if code != 0 and value is not None and not ctx.d.dry:
        raise Blocked(out)
    return out if code == 0 else ""


def size(ctx, window: str = WORK) -> tuple[int, int] | None:
    nums = [int(n) for n in window_attr(ctx, "AXSize", window=window).split()]
    return (nums[0], nums[1]) if len(nums) == 2 else None


def selected_tab(ctx) -> str:
    return ctx.selected_tab()


def tabs(ctx) -> list[str]:
    return [r["desc"] for r in ctx.d.find("AXRadioButton", "*", window=WORK, within="=" + L(ctx, "Sessioni aperte"))]


def sidebar_rows(ctx, prefix: str = "") -> list[dict]:
    """The sidebar's session rows (native buttons; the action rows and the web page excluded)."""
    actions = {L(ctx, t) for t in ("Nuova sessione", "Agenti", "Artefatti", "Capacità", "Routine", "Memoria",
                                   "Attività di Arc", "Connettori", "Impostazioni")}
    rows = ctx.d.find("AXButton", ("^" + prefix) if prefix else "*", window=WORK)
    return [r for r in rows if r.get("web") == "0" and r.get("desc") and r["desc"] not in actions
            and not r["desc"].endswith((L(ctx, ", espansa"), L(ctx, ", compressa")))]


def section_headers(ctx) -> list[str]:
    return [r["desc"] for r in ctx.d.find("AXButton", "*", window=WORK)
            if r.get("web") == "0" and (r.get("desc") or "").endswith((L(ctx, ", espansa"), L(ctx, ", compressa")))]


def static_count(ctx, text: str) -> int:
    return len(ctx.d.find("AXStaticText", "v=" + text, window=WORK))


def texts(ctx, window: str = WORK) -> list[str]:
    return ctx.d.texts(window=window)


# quit and relaunch

def app_path(ctx) -> str:
    """The running Earendel.app's path (from its executable), to open the same build again."""
    if ctx.d.dry:
        return "/Applications/Earendel.app"
    exe = subprocess.run(["ps", "-o", "comm=", "-p", str(ctx.d.pid)], capture_output=True, text=True).stdout.strip()
    m = re.match(r"(.*?\.app)/", exe)
    if not m:
        raise Blocked(f"cannot tell the app's path from {exe!r}")
    return m.group(1)


def gone(ctx, timeout: float = 60) -> bool:
    return bool(wait(ctx, lambda: not ctx.d.app_pids() and ctx.d.hosts() == (0, 0), timeout, 0.5))


def quit_app(ctx, timeout: float = 60) -> bool:
    """Quits Earendel as a person would with «Esci da Earendel» and waits until it and its host are gone."""
    if not ctx.d.dry:
        ctx.d.menu(L(ctx, "Esci da Earendel"), bar="Earendel")
    return gone(ctx, timeout)


def running_language(ctx) -> str:
    """"en" when the app's menus are English («Settings…»), else "it"."""
    return "en" if not ctx.d.dry and "Settings…" in ctx.d.menu_items("Earendel") else "it"


def keep_language(language: str) -> list[str]:
    """Before a relaunch: the saved language made the same as the one the app was running in, so a
    choice left pending by another row (live rerun 2026-11-04: A-035's reopening came back in English
    and 37 rows after it looked for Italian titles) does not take effect mid-run. Returns what it wrote."""
    from livekit import SUPPORT
    code = "en" if language == "en" else "it"
    wrote = []
    if default("appLanguage") != code:
        subprocess.run(["defaults", "write", BUNDLE, "appLanguage", "-string", code], capture_output=True)
        wrote.append(f"appLanguage={code}")
    locale = "en-US" if code == "en" else "it-IT"
    if default("chatLocale") != locale:
        subprocess.run(["defaults", "write", BUNDLE, "chatLocale", "-string", locale], capture_output=True)
        wrote.append(f"chatLocale={locale}")
    apple = default("AppleLanguages") or ""
    if code not in apple or ("en" in apple and code == "it") or ("it" in apple and code == "en"):
        subprocess.run(["defaults", "write", BUNDLE, "AppleLanguages", "-array", code], capture_output=True)
        wrote.append(f"AppleLanguages=({code})")
    host_file = SUPPORT / "language"
    try:
        if host_file.read_text().strip() != code:
            host_file.write_text(code)
            wrote.append(f"language file={code}")
    except OSError:
        pass
    return wrote


def _open(ctx, path: str, timeout: float) -> bool:
    if not ctx.d.dry:
        time.sleep(12)  # the engine's resident hold outlives the last window by ~10 s (scenarios.start)
        ctx.d.mark_own()
        subprocess.run(["open", "-g", path])
    ctx.d.forget_pid()
    ok = wait(ctx, lambda: len(ctx.d.app_pids()) == 1 and ctx.ready(), timeout, 1.0)
    ctx.d.reset()
    ctx.events.mark()
    return bool(ok)


def launch(ctx, path: str, timeout: float = 240) -> tuple[bool, float]:
    """Opens the app in the background (no activation), waits until it is ready, and checks it came
    back in the language it was running in; if not, quits, sets it again and opens it once more.
    False (the row fails) when the language still differs."""
    t0 = time.monotonic()
    language = ctx.d.language
    wrote = [] if ctx.d.dry else keep_language(language)
    ok = _open(ctx, path, timeout)
    now = running_language(ctx)
    if ok and now != language and not ctx.d.dry:
        quit_app_any(ctx)
        wrote += keep_language(language)
        ok = _open(ctx, path, timeout)
        now = running_language(ctx)
    if wrote:
        ctx.note("language", f"before reopening, set {wrote}")
    if now != language and not ctx.d.dry:
        ctx.note("language", f"the app came back in {now}, not {language}")
        return False, time.monotonic() - t0
    return ok, time.monotonic() - t0


def quit_app_any(ctx, timeout: float = 60) -> bool:
    """Quits by the menu item in whichever language the app shows."""
    if not ctx.d.dry:
        title = "Quit Earendel" if running_language(ctx) == "en" else "Esci da Earendel"
        ctx.d.menu(title, bar="Earendel")
    return gone(ctx, timeout)


def ensure_running(ctx, path: str) -> None:
    """After a row that quits: the app must be back for the next rows."""
    if ctx.d.dry or ctx.d.app_pids():
        return
    ok, _ = launch(ctx, path)
    if not ok:
        raise Blocked("Earendel did not come back after the row's quit")


# «[prova]» sessions: made by this run, deleted by this run

def prova_session(ctx, label: str, question: str = "Rispondi soltanto con la parola: ok.") -> str:
    """A new session with one short turn, renamed «[prova] <label> <run id>»; returns its name."""
    ctx.new_session()
    turn = ctx.send(question, timeout=180)
    if not ctx.shows_own_session(turn.question):
        raise Blocked("the shown chat is not the one just sent")
    name = f"{TEST_PREFIX} {label} {ctx.run_id}"
    if not ctx.rename_shown(name) and not ctx.d.dry:
        raise Blocked(f"could not rename the test session to «{name}»")
    return name


def show_session(ctx, name: str) -> bool:
    ctx.work_window()
    rows = sidebar_rows(ctx, name)
    if not rows and not ctx.d.dry:
        return False
    ctx.d.press("AXButton", "=" + (rows[0]["desc"] if rows else name), window=WORK, required=False)
    return bool(wait(ctx, lambda: selected_tab(ctx).startswith(name), 6)) or ctx.d.dry


def drop_session(ctx, name: str) -> str:
    """Deletes a session this run made (Elimina la sessione…, only on a sheet naming «[prova]»)."""
    if not name.startswith(TEST_PREFIX):
        return "refused: not a test session"
    if not show_session(ctx, name):
        return "not in the sidebar"
    ok, detail = ctx.delete_shown()
    left = wait(ctx, lambda: not sidebar_rows(ctx, name), 10)
    return ("deleted" if ok and left else "NOT deleted: " + detail)


def drop_all(ctx, names: list[str]) -> str:
    return "; ".join(f"{n[-24:]}: {drop_session(ctx, n)}" for n in names)
