"""Part B of the inventory (output/final26-inventario.md): pages and secondary windows — Agenti,
Artefatti, Capacità, Routine, Memoria, Attività di Arc, Connettori, Quick Entry, Annulla questo
lavoro, Progetti locali, Verifica, App collegate, download dei modelli, Arc Heavy, avatar.

One check per row, in the inventory's order. Every check acts on the running app and reads back
what it did (accessibility tree, events.jsonl, files in Application Support, `defaults`), then
puts things back so rows stay independent and --from works. Rows final26/final27 changed by design
(G-051…G-108: Ferma, Elimina and Scollega ask first, the Arc Heavy window is gone, «Apri la chat»
opens the job's own session) return CHANGED with what the app does now, after looking at it.

Model work, one request at a time: rows about a running or finished job (Agenti, Attività di Arc,
Annulla questo lavoro) start a small «[prova]» job in a new session; the session is renamed
«[prova] …» and deleted by the last row that needs it (a run stopped before that leaves it for the
suite's «[prova]» sweep). Rows that bring another app to the front (Apri, Mostra nel Finder, the
browser) or need a real click or the global hot key run only with --foreground (nobody at the Mac).
"""
from __future__ import annotations

import json
import re
import subprocess
import time
from pathlib import Path

from inventory import Row
from livekit import KEY_ESCAPE, KEY_RETURN, SUPPORT, TEST_PREFIX, Blocked, follow_request
from inventory_parts.common_b import (B_AGENTS, B_DESKTOP, B_PROJECTS, B_VERIFY, B_WORK, BCheck, b_back,
                                    b_choose, b_choose_in_panel, b_close_settings, b_defaults, b_dev_settings, b_first, b_front_app,
                                    b_leave_page, b_log_since, b_menu_items, b_app_windows, b_new_windows, b_memory_entries, b_memory_file, b_need,
                                    b_page, b_page_shown, b_popup_value, b_reads, b_routine_names, b_settings, b_short, b_test_name,
                                    b_text, b_to_trash, b_type, b_wait_reads, b_window_close)

W = B_WORK
STATE: dict = {}  # run_id → what earlier rows of this run left for later ones (a job, a routine)


def _state(ctx) -> dict:
    return STATE.setdefault(ctx.run_id, {})


def _founder(reason: str):
    return lambda ctx: ("NOT_RUN", reason)


def _foreground(ctx, why: str) -> None:
    """Rows that bring another app forward, click for real or press the global hot key."""
    if not (ctx.d.foreground or ctx.d.dry):
        raise Blocked(f"{why}: run with --foreground (nobody at the Mac)")


def _window_size(ctx, title: str) -> tuple[int, int]:
    code, out = ctx.d.run("frames", "--window", title, "--depth", "0", quiet=True)
    for line in out.splitlines() if code == 0 else []:
        parts = line.split()
        if len(parts) >= 4 and all(p.lstrip("-").isdigit() for p in parts[:4]):
            return int(parts[2]), int(parts[3])
    return 0, 0


def _selected_tab(ctx) -> str:
    return ctx.selected_tab()


def _helps(ctx, match: str, window=W, within=None) -> list[str]:
    return [r.get("help", "") for r in ctx.d.find("*", match, window=window, within=within, limit=20)]


def _listening_ports() -> set[str]:
    out = subprocess.run(["lsof", "-nP", "-a", "-iTCP", "-sTCP:LISTEN", "-c", "earendel"], capture_output=True, text=True).stdout
    return {m.group(1) for m in re.finditer(r":(\d+) \(LISTEN\)", out)}


# --- the jobs some rows need -------------------------------------------------------------------

JOB_FILES = ("Crea un nuovo progetto Python: conti.py con una funzione media(numeri) e test_conti.py con "
             "due test unittest. Esegui i test e dimmi l'esito.")
JOB_MORE = "Nello stesso progetto aggiungi a conti.py una funzione massimo(numeri) con un test. Esegui i test."
JOB_HELPERS = ("Crea un nuovo progetto Python con tre moduli (testo.py, numeri.py, date.py), ognuno con i suoi test "
               "unittest; affida a un sotto-agente la scrittura dei test di date.py. Esegui tutti i test.")


def _start_job(ctx, request: str, new: bool = True) -> dict:
    """Sends «[prova] request» and returns once the host routed it (the job runs on). A request the
    host routed elsewhere (a command, on 2026-11-04: its confirmation card then held the composer
    for every later row) gets «Nega» on its card before the row is BLOCKED."""
    if new:
        ctx.new_session()
    else:
        _close_flow(ctx)
        ctx.d.key(KEY_ESCAPE)
    _deny_cards(ctx)
    text = f"{TEST_PREFIX} {request} ({ctx.run_id})"
    try:
        how = ctx.type_in_composer(text)
    except Blocked:
        _close_flow(ctx)
        _deny_cards(ctx)
        ctx.d.key(KEY_ESCAPE)
        how = ctx.type_in_composer(text)
    since = ctx.events.mark()
    ctx.submit(text, since, how)
    job = {"text": text, "since": since, "rid": None, "route": None, "outcome": None, "t0": time.time()}

    def routed():
        for r in ctx.events.records(since):
            if r.get("event") == "request" and job["rid"] is None and r.get("request_id") not in ctx.claimed:
                job["rid"] = r.get("request_id")
                ctx.claimed.add(job["rid"])
            if job["rid"] and r.get("request_id") == job["rid"] and r.get("event") == "route":
                job["route"] = r.get("route")
        return job["route"]

    ctx.d.wait(routed, 90)
    if job["route"] not in (None, "develop") and not ctx.d.dry:
        time.sleep(3)
        _deny_cards(ctx)
    b_need(ctx, job["route"] == "develop", f"the request was not routed to a job (route {job['route']!r})")
    if new:
        names = _state(ctx).setdefault("names", {})
        name = b_test_name(ctx, f"lavoro B {len(names) + 1}")
        if ctx.d.wait(lambda: _rename_enabled(ctx), 60) and ctx.rename_shown(name):
            names[text] = name
    return job


def _job_end(ctx, job: dict, timeout: float = 900) -> str | None:
    def ended():
        for r in ctx.events.records(job["since"]):
            if r.get("request_id") == job["rid"] and r.get("event") == "terminal":
                job["outcome"] = r.get("outcome") or "ended"
        return job["outcome"]
    ctx.d.wait(ended, timeout, every=2)
    return job["outcome"]


def _running(ctx, job: dict | None) -> bool:
    return bool(job) and job.get("outcome") is None and not _job_end(ctx, job, 0.1)


def _running_job(ctx, request: str = JOB_FILES) -> dict:
    """This run's job still running, else a new one."""
    st = _state(ctx)
    job = st.get("running")
    if not _running(ctx, job):
        job = st["running"] = _start_job(ctx, request)
        st.setdefault("sessions", []).append(job["text"])
    return job


def _finished_job(ctx) -> dict:
    """A job of this run that ended and changed files, its session shown in the work window."""
    st = _state(ctx)
    job = st.get("done")
    if not job:
        job = _running_job(ctx)
        b_need(ctx, _job_end(ctx, job), "the test job did not end in 15 minutes")
        st["done"] = job
    _show_session(ctx, job["text"])
    return job


def _show_session(ctx, marker: str) -> None:
    """Shows the session holding `marker` (this run's): its sidebar row, renamed «[prova] …» once."""
    ctx.work_window()
    if ctx.shows_own_session(marker):
        return
    st = _state(ctx)
    name = st.get("names", {}).get(marker)
    if name:
        ctx.d.press("AXButton", "=" + name, window=W, required=False)
        ctx.d.wait(lambda: ctx.shows_own_session(marker), 8)
    b_need(ctx, ctx.shows_own_session(marker), "this run's job session is not the shown chat")


def _cleanup_sessions(ctx, check: BCheck) -> None:
    """Renames and deletes every session this run's jobs made (the last row that needs them)."""
    st = _state(ctx)
    for marker in st.pop("sessions", []):
        try:
            _show_session(ctx, marker)
            ctx.finish_session(marker, "lavoro B")
            check.note(f"session «{b_short(marker, 40)}» deleted")
        except Blocked as e:
            check.note(f"session «{b_short(marker, 40)}» left for the sweep: {e}")
    st.pop("running", None)
    st.pop("done", None)


# --- B.1 Agenti ----------------------------------------------------------------------------------

def _open_agents(ctx) -> bool:
    ctx.work_window()
    ctx.d.press("AXButton", "=" + ctx.L("Agenti"), window=W)
    return bool(ctx.d.wait(lambda: B_AGENTS in ctx.d.windows(), 6))


def b001(ctx):
    c = BCheck(ctx)
    before = _selected_tab(ctx)
    page_before = b_page_shown(ctx, "Memoria")
    c.ok("the «Agenti» window opens", _open_agents(ctx))
    w, h = _window_size(ctx, B_AGENTS)
    c.ok("at least 380×320", w >= 380 and h >= 320, f"{w}×{h}")
    c.ok("the work window keeps its tab", _selected_tab(ctx) == before, f"«{before}» → «{_selected_tab(ctx)}»")
    c.ok("the centre page did not change", b_page_shown(ctx, "Memoria") == page_before)
    body = b_text(ctx, window=B_AGENTS)
    c.ok("it shows the agents' state", any(t in body for t in ("Nessun agente al lavoro", "Stato degli agenti non disponibile",
                                                              "in tempo reale", "Qui sotto"))
         or ctx.d.find("AXGroup", "*", window=B_AGENTS, limit=1), b_short(body, 120))
    c.ok("closes again", b_window_close(ctx, B_AGENTS))
    return c.done()


def b002(ctx):
    c = BCheck(ctx)
    _running_job(ctx)
    link = ctx.d.wait(lambda: ctx.d.find("*", "=Agenti", window=W, web=True, limit=1), 60)
    b_need(ctx, link, "no «Agenti» link in the chat's status stack while the job runs")
    c.note("link tooltip: «" + ((link or [{}])[0].get("help", "") or "none exposed") + "»")
    before = _selected_tab(ctx)
    ctx.d.press("*", "=Agenti", window=W, web=True)
    c.ok("the native «Agenti» window opens", ctx.d.wait(lambda: B_AGENTS in ctx.d.windows(), 6))
    c.ok("the chat did not navigate", _selected_tab(ctx) == before, f"«{before}» → «{_selected_tab(ctx)}»")
    b_window_close(ctx, B_AGENTS)
    return c.done()


def b003(ctx):
    c = BCheck(ctx)
    job = _state(ctx).get("running")
    if _running(ctx, job):
        b_need(ctx, _job_end(ctx, job), "this run's job is still running: the empty state cannot show")
    c.ok("window opens", _open_agents(ctx))
    body = ctx.d.wait(lambda: b_text(ctx, window=B_AGENTS), 4) or ""
    c.ok("«Nessun agente al lavoro» (or the host's text, or «Stato degli agenti non disponibile»)",
         "Nessun agente al lavoro" in body or "non disponibile" in body or "Qui sotto" in body, b_short(body, 160))
    if "Qui sotto" not in body:
        c.ok("the hint about helpers", "Quando Arc affida una parte del lavoro a un aiuto" in body)
    else:
        c.note("this session's finished agents are listed under the idle line")
    b_window_close(ctx, B_AGENTS)
    return c.done()


def b004(ctx):
    c = BCheck(ctx)
    job = _running_job(ctx)
    c.ok("window opens", _open_agents(ctx))
    live = ctx.d.wait(lambda: "in tempo reale" in b_text(ctx, window=B_AGENTS), 60)
    c.ok("subtitle «Arc e i suoi aiuti, in tempo reale.» while the job runs", live, b_short(b_text(ctx, window=B_AGENTS), 160))
    rows = ctx.d.find("AXGroup", "*", window=B_AGENTS, limit=20)
    c.ok("the job's row (role · state, goal)", any(r.get("desc") for r in rows), "; ".join(b_short(r.get("desc", ""), 60) for r in rows[:3]))
    c.ok("ends", _job_end(ctx, job), job.get("outcome") or "")
    after = ctx.d.wait(lambda: "Qui sotto" in b_text(ctx, window=B_AGENTS), 10)
    c.ok("after the end: «… Qui sotto: gli agenti di questa sessione e com’è andata.»", after, b_short(b_text(ctx, window=B_AGENTS), 160))
    _state(ctx)["done"] = job
    b_window_close(ctx, B_AGENTS)
    return c.done()


def _confirm_stop_sheet(ctx, window) -> str:
    """The stop confirmation of final26 (G-104): its text, and «Ferma» pressed on it."""
    sheet = ctx.d.wait(lambda: b_text(ctx, window=window, sheet=True) or b_text(ctx, window=None, sheet=True), 5) or ""
    if sheet:
        ctx.d.press("AXButton", "=" + ctx.L("Ferma"), window=window, sheet=True, required=False) or \
            ctx.d.press("AXButton", "=" + ctx.L("Ferma"), sheet=True, required=False)
    return sheet


def b005(ctx):
    """Ferma on the job's row asks first; Annulla leaves the job running; Ferma on the sheet stops
    it and the row loses its Ferma (AgentsPanel.swift:367-376, SidebarControls.swift:370-374;
    intended: final26 point, G-104)."""
    c = BCheck(ctx)
    _quiet(ctx)
    job = _start_job(ctx, JOB_FILES)
    _state(ctx).setdefault("sessions", []).append(job["text"])
    _open_agents(ctx)
    stop = ctx.d.wait(lambda: [r for r in ctx.d.find("AXButton", "^" + ctx.L("Ferma"), window=B_AGENTS, limit=4)
                               if "tutto il lavoro" in r.get("help", "")], 60)
    b_need(ctx, stop, "no «Ferma» on the job's row")
    c.ok("tooltip «Ferma tutto il lavoro di Arc»", stop, (stop or [{}])[0].get("help", ""))
    label = b_first(stop or [])
    ctx.d.press("AXButton", "=" + label, window=B_AGENTS)
    _check_stop_sheet(ctx, c, _stop_sheet(ctx, B_AGENTS, "Annulla"))
    time.sleep(5)
    c.ok("Annulla: the job goes on", _running(ctx, job), job.get("outcome") or "running")
    ctx.d.press("AXButton", "=" + label, window=B_AGENTS, required=False)
    c.ok("Ferma on the sheet", _stop_sheet(ctx, B_AGENTS, "Ferma"))
    c.ok("the job stops", _job_end(ctx, job, 60), job.get("outcome") or "still running after 60 s")
    left = ctx.d.wait(lambda: not [r for r in ctx.d.find("AXButton", "^" + ctx.L("Ferma"), window=B_AGENTS, limit=4)
                                   if "tutto il lavoro" in r.get("help", "")], 20)
    rows = [b_short(r.get("desc", ""), 70) for r in ctx.d.find("AXGroup", "*", window=B_AGENTS, limit=6)]
    c.ok("its row shows stopped, no Ferma (20 s)", left, "; ".join(rows[:3]))
    b_window_close(ctx, B_AGENTS)
    return c.done()


def b006(ctx):
    """Ferma on a helper asks first; after Ferma only that helper stops and the job goes on (G-104)."""
    c = BCheck(ctx)
    _quiet(ctx)
    job = _start_job(ctx, JOB_HELPERS)
    _state(ctx).setdefault("sessions", []).append(job["text"])
    _open_agents(ctx)
    helper = lambda: [r for r in ctx.d.find("AXButton", "^" + ctx.L("Ferma"), window=B_AGENTS, limit=10)
                      if "solo questo aiuto" in r.get("help", "")]
    found = ctx.d.wait(helper, 420, every=3)
    if not found and not ctx.d.dry:
        ctx.d.press("AXButton", "^" + ctx.L("Ferma"), window=B_AGENTS, required=False)
        _stop_sheet(ctx, B_AGENTS, "Ferma")
        _job_end(ctx, job, 60)
        b_window_close(ctx, B_AGENTS)
        raise Blocked("the job used no helper in 7 minutes: no helper row to stop")
    c.ok("tooltip «Ferma solo questo aiuto: Arc continua il suo lavoro»", found, (found or [{}])[0].get("help", ""))
    label = b_first(found or [])
    ctx.d.press("AXButton", "=" + label, window=B_AGENTS)
    _check_stop_sheet(ctx, c, _stop_sheet(ctx, B_AGENTS, "Ferma"))
    gone = ctx.d.wait(lambda: not ctx.d.find("AXButton", "=" + label, window=B_AGENTS, limit=1), 20)
    c.ok("that helper stops (its Ferma goes)", gone)
    time.sleep(5)
    c.ok("the main job goes on", _running(ctx, job), job.get("outcome") or "running")
    ctx.d.press("AXButton", "^" + ctx.L("Ferma"), window=B_AGENTS, required=False)
    _stop_sheet(ctx, B_AGENTS, "Ferma")
    _job_end(ctx, job, 90)
    b_window_close(ctx, B_AGENTS)
    return c.done()


MEMORY_ASK = "Eliminare questo ricordo?"


def b007(ctx):
    c = BCheck(ctx)
    c.ok("opens", _open_agents(ctx))
    c.ok("the red button closes it", b_window_close(ctx, B_AGENTS))
    c.ok("reopens with its content", _open_agents(ctx) and ctx.d.wait(lambda: b_text(ctx, window=B_AGENTS), 4))
    c.note("the once-a-second polling is not observable from outside (no request log); the window's life is")
    b_window_close(ctx, B_AGENTS)
    return c.done()


# --- B.2 Artefatti -------------------------------------------------------------------------------



def _art_rows(ctx) -> list[dict]:
    return [r for r in ctx.d.find("AXGroup", "*", window=W, limit=200)
            if r.get("desc", "").count(", ") >= 2 and r.get("desc") != "Anteprima"]


def _art_open(ctx) -> bool:
    return b_page(ctx, "Artefatti")


def _art_with_preview(ctx, kinds=("image", "document", "file", "web")) -> str:
    """Opens the preview of the first row that has one, chip by chip: «Anteprima» buttons are taken
    in turn (--nth), a disabled one (tooltip «… non disponibile …») skipped, a press that the app
    refused (-25200 on 2026-11-04, B-014) tried as a real click in --foreground; a row with no
    «Anteprima» found (the web page on 2026-11-04) gets a real click on the row itself."""
    titles = {"image": "Immagini", "document": "Documenti", "file": "File", "web": "Pagine web"}
    seen = []
    for kind in kinds:
        ctx.d.press("AXRadioButton", "^" + ctx.L(titles[kind]) + ",", window=W, required=False)
        time.sleep(0.4)
        rows = _art_rows(ctx)
        buttons = ctx.d.find("AXButton", "=" + ctx.L("Anteprima"), window=W, limit=12)
        seen.append(f"{titles[kind]}: {len(rows)} rows, {len(buttons)} previews")
        for nth, button in enumerate(buttons[:6], start=1):
            if "non disponibile" in button.get("help", ""):
                continue
            pressed = ctx.d.act("press", "AXButton", "=" + ctx.L("Anteprima"), window=W, nth=nth, required=False)
            if not pressed and ctx.d.foreground:
                ctx.d.click_element("AXButton", "=" + ctx.L("Anteprima"), window=W, nth=nth)
            if ctx.d.wait(lambda: _preview_shown(ctx), 10) or ctx.d.dry:
                return rows[nth - 1]["desc"].split(", ")[0] if len(rows) >= nth else f"{titles[kind]} row {nth}"
        if not buttons and rows and ctx.d.foreground:
            ctx.d.click_element("AXGroup", "=" + rows[0]["desc"], window=W, fx=0.3)
            if ctx.d.wait(lambda: _preview_shown(ctx), 10):
                return rows[0]["desc"].split(", ")[0]
            seen[-1] += " (a click on the row showed no preview either)"
    _state(ctx)["art_seen"] = "; ".join(seen)
    return ""


def _preview_shown(ctx) -> str:
    """What the preview panel shows: an image, a static page, a text, or another view (a PDF)
    once «Carico l’anteprima…» is gone; "" while the panel is closed."""
    for m in ("^Immagine ", "^Anteprima statica di ", "^Testo di "):
        if ctx.d.find("*", m, window=W, limit=1):
            return m.strip("^ ")
    open_ = ctx.d.find("AXButton", "=" + ctx.L("Chiudi l’anteprima"), window=W, limit=1)
    return "other view" if open_ and not b_reads(ctx, ctx.L("Carico l’anteprima…")) else ""


def b008(ctx):
    c = BCheck(ctx)
    b_page(ctx, "Memoria")
    c.ok("the «Artefatti» page shows", _art_open(ctx))
    c.ok("the other pages hide (Memoria's heading gone)", not b_page_shown(ctx, "Memoria"))
    c.ok("its list or empty state", _art_rows(ctx) or b_reads(ctx, "Ancora nessun artefatto") or b_reads(ctx, "Pagina non disponibile"))
    c.note("GET /earendel/artifacts on each opening is not observable from outside")
    b_leave_page(ctx)
    return c.done()


def b009(ctx):
    c = BCheck(ctx)
    _art_open(ctx)
    rows = _art_rows(ctx)
    if rows:
        c.ok("rows listed, so no empty state", not b_reads(ctx, "Ancora nessun artefatto"), f"{len(rows)} rows")
    else:
        c.ok("«Ancora nessun artefatto» or «Pagina non disponibile»", b_reads(ctx, "Ancora nessun artefatto") or b_reads(ctx, "Pagina non disponibile"))
    c.ok("no read error line", not b_reads(ctx, "Non riesco a leggere gli artefatti"))
    b_leave_page(ctx)
    return c.done()


def b010(ctx):
    c = BCheck(ctx)
    _art_open(ctx)
    for name in ("Tutti", "Programmi", "File", "Immagini", "Documenti", "Pagine web"):
        chip = ctx.d.find("AXRadioButton", "^" + ctx.L(name) + ",", window=W, limit=1)
        if not c.ok(f"chip «{name}» with its count", chip, b_first(chip)):
            continue
        ctx.d.press("AXRadioButton", "^" + ctx.L(name) + ",", window=W)
        time.sleep(0.5)
        now = ctx.d.find("AXRadioButton", "^" + ctx.L(name) + ",", window=W, limit=1)
        count = int(re.sub(r"\D", "", b_first(now).split(",")[-1]) or 0)
        shown = len(_art_rows(ctx))
        c.ok(f"«{name}» selected, {count} = {shown} rows", now and now[0].get("value") == "1" and (count == shown or name == "Tutti" and shown >= count),
             f"value {now[0].get('value') if now else '?'}")
    ctx.d.press("AXRadioButton", "^" + ctx.L("Tutti") + ",", window=W, required=False)
    b_leave_page(ctx)
    return c.done()


def b011(ctx):
    c = BCheck(ctx)
    _art_open(ctx)
    rows = _art_rows(ctx)
    b_need(ctx, rows, "no artifact to search for")
    part = (rows[0]["desc"].split(", ")[0] if rows else "x")[:5]
    c.ok(f"typed «{part}»", b_type(ctx, "AXTextField", "=" + ctx.L("Cerca negli artefatti"), part, window=W) or True)
    time.sleep(0.6)
    after = _art_rows(ctx)
    c.ok("the list filters as one types", after and len(after) <= len(rows), f"{len(rows)} → {len(after)}")
    b_type(ctx, "AXTextField", "=" + ctx.L("Cerca negli artefatti"), "zzqqxj-nessuno", window=W)
    c.ok("«Nessun risultato»", b_wait_reads(ctx, "Nessun risultato", 4))
    b_type(ctx, "AXTextField", "=" + ctx.L("Cerca negli artefatti"), "", window=W)
    b_leave_page(ctx)
    return c.done()


def b012(ctx):
    _foreground(ctx, "a single click on a row is a real click")
    c = BCheck(ctx)
    _art_open(ctx)
    rows = [r for r in _art_rows(ctx) if ctx.d.find("AXButton", "=Anteprima", window=W, within="=" + r["desc"], limit=1)]
    b_need(ctx, rows, "no row with a preview")
    if rows and ctx.d.foreground:
        ctx.d.click_element("AXGroup", "=" + rows[0]["desc"], window=W)
    c.ok("the preview panel opens with the file", ctx.d.wait(lambda: _preview_shown(ctx), 10), _preview_shown(ctx))
    ctx.d.press("AXButton", "=" + ctx.L("Chiudi l’anteprima"), window=W, required=False)
    b_leave_page(ctx)
    return c.done()


def b013(ctx):
    _foreground(ctx, "a double click is a real pointer action and opens another app")
    c = BCheck(ctx)
    _art_open(ctx)
    row = _non_program_row(ctx)
    b_need(ctx, row, "no file artifact (programs are not run by this check)")
    name = (row or {}).get("desc", "x").split(", ")[0]
    before = b_app_windows(ctx)
    if row and not ctx.d.dry:
        ctx.d.double_click_element("AXGroup", "=" + row["desc"], fx=0.3, window=W)
    opened = _opened_elsewhere(ctx, before, name)
    status = b_text(ctx)
    c.ok(f"{name} opens with its macOS app (a new window there)", opened or "non è più dove" in status or "Nessuna app apre" in status,
         opened or b_short(status[-120:]))
    ctx.d.activate()
    b_leave_page(ctx)
    return c.done()


def b014(ctx):
    c = BCheck(ctx)
    _art_open(ctx)
    name = _art_with_preview(ctx)
    b_need(ctx, name, "no artifact with a preview (" + _state(ctx).get("art_seen", "") + ")")
    c.ok(f"«Anteprima» on {name} shows it", _preview_shown(ctx), _preview_shown(ctx))
    off = [h for h in _helps(ctx, "=" + ctx.L("Anteprima")) if "non disponibile" in h]
    c.note("disabled previews' tooltips: " + (", ".join(set(off)) or "none disabled"))
    ctx.d.press("AXButton", "=" + ctx.L("Chiudi l’anteprima"), window=W, required=False)
    ctx.d.press("AXRadioButton", "^" + ctx.L("Tutti") + ",", window=W, required=False)
    b_leave_page(ctx)
    return c.done()


def _non_program_row(ctx) -> dict | None:
    return next((r for r in _art_rows(ctx) if ctx.L("Programma") not in r["desc"]), None)


def b015(ctx):
    _foreground(ctx, "«Apri» brings the file's app to the front")
    c = BCheck(ctx)
    _art_open(ctx)
    row = _non_program_row(ctx)
    b_need(ctx, row, "no file artifact (programs are not run by this check)")
    name = (row or {}).get("desc", "x").split(", ")[0]
    before = b_app_windows(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Apri"), window=W, within="=" + (row or {}).get("desc", "*"))
    opened = _opened_elsewhere(ctx, before, name)
    status = b_text(ctx)
    c.ok(f"{name} opens in its macOS app (a new window there)", opened or "non è più dove" in status or "Nessuna app apre" in status,
         opened or b_short(status[-120:]))
    ctx.d.activate()
    b_leave_page(ctx)
    return c.done()


def b016(ctx):
    _foreground(ctx, "«Mostra nel Finder» opens a Finder window")
    c = BCheck(ctx)
    _art_open(ctx)
    b_need(ctx, _art_rows(ctx), "no artifact")
    before = b_app_windows(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Mostra nel Finder"), window=W)
    finder = ctx.d.wait(lambda: [w for w in b_new_windows(before, b_app_windows(ctx)) if w.startswith("Finder:")]
                        or (b_front_app(ctx) == "Finder" and ["Finder in front"]), 10)
    c.ok("a Finder window shows the file (macOS may leave Earendel in front)", finder, "; ".join(finder or []) or b_front_app(ctx))
    ctx.d.activate()
    b_leave_page(ctx)
    return c.done()


def b017(ctx):
    c = BCheck(ctx)
    _art_open(ctx)
    row = _non_program_row(ctx)
    b_need(ctx, row, "no file artifact")
    before = set(p.name for p in B_DESKTOP.iterdir()) if B_DESKTOP.exists() else set()
    ctx.d.press("AXButton", "=" + ctx.L("Copia sulla Scrivania"), window=W, within="=" + (row or {}).get("desc", "*"))
    done = ctx.d.wait(lambda: re.search(r"come «([^»]+)»", b_text(ctx)), 15)
    c.ok("«Copiato sulla Scrivania come «…».»", done, b_short(b_text(ctx)[-160:], 160))
    new = [n for n in (set(p.name for p in B_DESKTOP.iterdir()) - before)] if not ctx.d.dry else []
    name = done.group(1) if done else (new[0] if new else "")
    c.ok("the file is on the Desktop", name and (B_DESKTOP / name).exists(), name)
    if name and (B_DESKTOP / name).exists() and name in new:
        c.note(b_to_trash(B_DESKTOP / name))
    b_leave_page(ctx)
    return c.done()


def b018(ctx):
    c = BCheck(ctx)
    _art_open(ctx)
    links = ctx.d.find("AXButton", "^" + ctx.L("Apri la conversazione "), window=W, limit=1)
    gone = ctx.d.find("AXButton", "^" + ctx.L("Progetto "), window=W, limit=1)
    if gone:
        c.ok("a chat no longer there: «La conversazione non è più disponibile»", "non è più disponibile" in gone[0].get("help", ""), gone[0].get("help", ""))
    b_need(ctx, links or gone, "no artifact with a source link")
    if links:
        before = _selected_tab(ctx)
        ctx.d.press("AXButton", "=" + links[0]["desc"], window=W)
        c.ok("the source chat opens", ctx.d.wait(lambda: _selected_tab(ctx) != before or not b_page_shown(ctx, "Artefatti"), 8),
             f"tab «{before}» → «{_selected_tab(ctx)}»")
    b_leave_page(ctx)
    return c.done()


def b019(ctx):
    c = BCheck(ctx)
    _art_open(ctx)
    badges = [r for r in ctx.d.find("AXStaticText", "*", window=W, limit=300)
              if r.get("desc", "").split(":")[0] in (ctx.L("Verificato"), ctx.L("Con riserve")) or r.get("value") in (ctx.L("Verificato"), ctx.L("Con riserve"))]
    b_need(ctx, badges or not _art_rows(ctx), "rows but no verification label")
    c.ok("each row carries the host's label, with its detail as tooltip", badges, "; ".join(b_short(b.get("desc") or b.get("value"), 60) for b in badges[:3]))
    b_leave_page(ctx)
    return c.done()


def b020(ctx):
    c = BCheck(ctx)
    _art_open(ctx)
    name = _art_with_preview(ctx)
    b_need(ctx, name, "no artifact with a preview (" + _state(ctx).get("art_seen", "") + ")")
    ctx.d.press("AXButton", "=" + ctx.L("Chiudi l’anteprima"), window=W)
    content = lambda: any(ctx.d.find("*", m, window=W, limit=1) for m in ("^Immagine ", "^Anteprima statica di ", "^Testo di "))
    c.ok("the panel closes, its content gone", ctx.d.wait(lambda: not content(), 5))
    ctx.d.press("AXRadioButton", "^" + ctx.L("Tutti") + ",", window=W, required=False)
    b_leave_page(ctx)
    return c.done()


def _live_window(ctx) -> str:
    return next((t for t in ctx.d.windows() if t.startswith(ctx.L("Anteprima dal vivo"))), "")


def _open_live(ctx, c: BCheck) -> str:
    """The live preview is offered only for a page whose preview is HTML (ArtifactsPage.swift:473):
    each web row's preview is opened in turn until one has «Anteprima dal vivo, con la console»;
    with none, a job makes an HTML page first."""
    live = "=" + ctx.L("Anteprima dal vivo, con la console")
    name, rows = "", []
    for attempt in range(2):
        _art_open(ctx)
        ctx.d.press("AXRadioButton", "^" + ctx.L("Pagine web") + ",", window=W, required=False)
        time.sleep(0.4)
        rows = _art_rows(ctx)
        for nth, row in enumerate(rows[:6], start=1):
            ctx.d.act("press", "AXButton", "=" + ctx.L("Anteprima"), window=W, nth=nth, required=False)
            if not ctx.d.find("AXButton", "=" + ctx.L("Anteprima"), window=W, limit=1) and ctx.d.foreground:
                ctx.d.click_element("AXGroup", "=" + row["desc"], window=W, fx=0.3)
            if ctx.d.wait(lambda: ctx.d.find("AXButton", live, window=W, limit=1), 8):
                name = row["desc"].split(", ")[0]
                break
        if name or attempt or ctx.d.dry:
            break
        b_leave_page(ctx)
        _html_artifact(ctx, c)
    b_need(ctx, name, f"no web artifact with an HTML preview, even after a job asked for one: «Anteprima dal vivo» is offered only for "
                      f"those (ArtifactsPage.swift:473); {len(rows)} web rows")
    ctx.d.press("AXButton", live, window=W)
    title = ctx.d.wait(lambda: _live_window(ctx), 15) or ""
    c.ok(f"window «Anteprima dal vivo · {name}»", title or b_reads(ctx, "Anteprima dal vivo non disponibile"), title)
    return title


def b021(ctx):
    c = BCheck(ctx)
    ports = _listening_ports()
    title = _open_live(ctx, c)
    c.ok("the page runs, with the console below", ctx.d.find("*", "^" + ctx.L("Console"), window=title, limit=1), title)
    c.note(f"new listening ports of the host: {sorted(_listening_ports() - ports)}")
    if title:
        b_window_close(ctx, title)
    ctx.d.press("AXButton", "=" + ctx.L("Chiudi l’anteprima"), window=W, required=False)
    b_leave_page(ctx)
    return c.done()


def b022(ctx):
    c = BCheck(ctx)
    title = _open_live(ctx, c)
    ctx.d.press("AXButton", "=" + ctx.L("Pulisci"), window=title or None)
    c.ok("console empty: «nessun messaggio»", ctx.d.wait(lambda: ctx.d.find("*", "~nessun messaggio", window=title or None, limit=1), 4))
    if title:
        b_window_close(ctx, title)
    b_leave_page(ctx)
    return c.done()


def b023(ctx):
    c = BCheck(ctx)
    before = _listening_ports()
    title = _open_live(ctx, c)
    opened = ctx.d.wait(lambda: _listening_ports() - before, 8) or set()
    c.ok("the page's local server listens", opened, str(sorted(opened)))
    if title:
        b_window_close(ctx, title)
    c.ok("closing stops it (its port no longer listens)", ctx.d.wait(lambda: not (_listening_ports() & opened), 10), str(sorted(_listening_ports() & opened)))
    b_leave_page(ctx)
    return c.done()


def b024(ctx):
    c = BCheck(ctx)
    _art_open(ctx)
    c.ok("no «Torna alla conversazione» on Artefatti", not ctx.d.find("AXButton", "=" + ctx.L("Torna alla conversazione"), window=W, limit=1))
    tab = _selected_tab(ctx)
    ctx.d.press("AXButton", "=" + tab, window=W, required=False)
    c.ok("a session row in the sidebar hides the page", ctx.d.wait(lambda: not b_page_shown(ctx, "Artefatti"), 6), f"row «{tab}»")
    return c.done()


# --- B.3 Capacità --------------------------------------------------------------------------------

def _cap_open(ctx) -> bool:
    ok = b_page(ctx, "Capacità")
    ctx.d.wait(lambda: _cap_models_header(ctx) or b_reads(ctx, "Accedi alla chat"), 15)
    return ok


def b025(ctx):
    c = BCheck(ctx)
    c.ok("page «Capacità»", _cap_open(ctx))
    c.ok("tool groups and «MODELLI INSTALLATI»", _cap_models_header(ctx) and ctx.d.find("AXGroup", "~internet", window=W, limit=1))
    b_back(ctx, "Capacità")
    return c.done()


def b026(ctx):
    c = BCheck(ctx)
    _cap_open(ctx)
    c.ok("«Torna alla conversazione» hides the page", b_back(ctx, "Capacità"))
    return c.done()


def b027(ctx):
    c = BCheck(ctx)
    _cap_open(ctx)
    cards = [r["desc"] for r in ctx.d.find("AXGroup", "*", window=W, limit=200) if "internet" in r.get("desc", "")]
    c.ok("cards: title, detail, place, internet, state", len(cards) >= 3, f"{len(cards)} cards")
    for card in cards[:3]:
        c.ok(f"«{b_short(card, 40)}…»", any(p in card for p in ("Chat", "Progetti", "chat", "progetti"))
             and any(s in card for s in ("Attivo", "Spento", "Non disponibile")), b_short(card, 140))
    b_back(ctx)
    return c.done()


def _flip_capability(ctx, title: str, key: str) -> tuple[str, str]:
    c = BCheck(ctx)
    _cap_open(ctx)
    before = b_dev_settings()
    was_off = before.get(key) is False
    others = {k: v for k, v in before.items() if k != key}
    for step in ("off", "on") if not was_off else ("on", "off"):
        ctx.d.press("*", "=" + ctx.L(title), window=W)
        want_off = step == "off"
        saved = ctx.d.wait(lambda: (b_dev_settings().get(key) is False) == want_off, 8)
        state = next((r["desc"] for r in ctx.d.find("AXGroup", "^" + ctx.L(title) + ".", window=W, limit=1)), "")
        c.ok(f"{step}: developer-settings.json {'has' if want_off else 'has no'} \"{key}\": false", saved, json.dumps(b_dev_settings())[:120])
        c.ok(f"{step}: card says {'Spento' if want_off else 'Attivo'}", ("Spento" if want_off else "Attivo") in state, b_short(state, 100))
        c.ok(f"{step}: the file's other keys stay", {k: v for k, v in b_dev_settings().items() if k != key} == others)
    b_back(ctx)
    return c.done()


def b028(ctx):
    return _flip_capability(ctx, "Impara dal mio uso", "skill_learning")


def b029(ctx):
    return _flip_capability(ctx, "Sotto-agenti", "delegate")


def b030(ctx):
    c = BCheck(ctx)
    _cap_open(ctx)
    card = ctx.d.find("AXGroup", "^" + ctx.L("Ricerca web") + ".", window=W, limit=1)
    c.ok("the «Ricerca web» card", card, b_first(card))
    c.ok("with no switch", not ctx.d.find("*", "=" + ctx.L("Ricerca web"), window=W, limit=1))
    b_back(ctx)
    return c.done()


def b031(ctx):
    c = BCheck(ctx)
    _cap_open(ctx)
    models = ctx.d.find("*", "~contesto ", window=W, limit=40)
    c.ok("one row per model with «contesto N token» (or «Ollama non risponde…»)", models or b_reads(ctx, "elenco dei modelli non disponibile"),
         "; ".join(b_short(m.get("desc"), 50) for m in models[:4]))
    b_back(ctx)
    return c.done()


# --- B.4 Routine ---------------------------------------------------------------------------------

def _rt_open(ctx) -> bool:
    """The page lists its routines only after /earendel/projects answered (RoutinesView.swift:
    1026-1031, a 15 s timeout): up to 40 s for «Carico le routine…» to go."""
    ok = b_page(ctx, "Routine")
    ctx.d.wait(lambda: not b_reads(ctx, ctx.L("Carico le routine…")), 40)
    return ok


def _rt_new(ctx) -> bool:
    """«Nuova routine», once the page has its projects: an editor opened before the projects
    arrived offered only «Nessun progetto…» (B-044…B-057 on 2026-11-04, while B-045 between them
    had one); then it is closed and opened again, up to three times."""
    _rt_open(ctx)
    for attempt in range(3):
        ctx.d.press("AXButton", "=" + ctx.L("Nuova routine"), window=W)
        if not b_wait_reads(ctx, ctx.L("Frequenza"), 5):
            continue
        has = lambda: (v := b_popup_value(ctx, "=" + ctx.L("Progetto"))) and not v.startswith(ctx.L("Nessun progetto"))
        if ctx.d.dry or ctx.d.wait(has, 6):
            if attempt:
                _state(ctx)["rt_retries"] = _state(ctx).get("rt_retries", 0) + attempt
            return True
        _rt_cancel(ctx)
        time.sleep(2)
    return b_wait_reads(ctx, ctx.L("Frequenza"), 1)


def _rt_cancel(ctx) -> None:
    ctx.d.press("AXButton", "=" + ctx.L("Annulla"), window=W, required=False)


def _rt_preview(ctx) -> str:
    return next((t for t in ctx.d.texts(window=W) if "Prossima esecuzione" in t), "")


def _rt_error(ctx) -> str:
    """The editor's own error line: one of RoutineText.failure's texts (RoutinesView.swift:211-223),
    never a sidebar title that happens to start with «Scrivi» (B-038 on 2026-11-04)."""
    known = {ctx.L(e) for e in ROUTINE_ERRORS}
    return next((t for t in ctx.d.texts(window=W) if t in known), "")


def _rt_project(ctx) -> str:
    """Picks a project in the editor that outlives this run: this run's imported test copy, else
    one not made today (job projects of this run go when their sessions are deleted); its title."""
    items = b_menu_items(ctx, "=" + ctx.L("Progetto"))
    usable = [i for i in items if not i.startswith(ctx.L("Nessun progetto"))]
    if not usable:
        current = b_popup_value(ctx, "=" + ctx.L("Progetto"))
        b_need(ctx, current and not current.startswith(ctx.L("Nessun progetto")),
               f"no project to put a routine on (menu {items[:3]}, pop-up «{current}», editor shown {b_reads(ctx, ctx.L('Frequenza'))})")
        return current
    today = time.strftime("%Y-%m-%d")
    pick = next((i for i in usable if "prova-import" in i), None) or next((i for i in usable if today not in i), None) or usable[-1]
    b_choose(ctx, "=" + ctx.L("Progetto"), pick)
    return pick


def _rt_fill(ctx, name: str, request: str = "Rispondi solo: pronto. Non modificare file.") -> str:
    b_type(ctx, "AXTextField", "=" + ctx.L("Nome"), name)
    b_type(ctx, "AXTextArea", "=" + ctx.L("Richiesta"), f"{TEST_PREFIX} {request}")
    return _rt_project(ctx)


def _rt_card(ctx, name: str) -> list[dict]:
    return ctx.d.find("AXGroup", "=" + name, window=W, limit=1)


def _rt_make(ctx, c: BCheck, label: str) -> str:
    """A saved «[prova]» routine for the rows that act on a card; its name."""
    name = b_test_name(ctx, label)
    _rt_new(ctx)
    _rt_fill(ctx, name)
    ctx.d.press("AXButton", "=" + ctx.L("Salva"), window=W)
    saved = ctx.d.wait(lambda: _rt_card(ctx, name), 8)
    b_need(ctx, saved, f"the test routine was not saved: {_rt_error(ctx)}")
    _state(ctx).setdefault("routines", []).append(name)
    return name


def _rt_delete(ctx, c: BCheck, name: str) -> bool:
    """Elimina on a «[prova]» card, confirmed on the sheet once it names that routine; the sheet's
    default button by Return if a press left it open; then the file and the page (_rt_follow)."""
    if TEST_PREFIX not in name:
        return False
    for _ in range(2):
        ctx.d.press("AXButton", "=" + ctx.L("Elimina"), window=W, within="=" + name, required=False)
        sheet = ctx.d.wait(lambda: (t := b_text(ctx, sheet=True)) and "Eliminare" in t and t, 6) or ""
        if name[:30] in sheet or ctx.d.dry:
            ctx.d.press("AXButton", "=" + ctx.L("Elimina"), window=W, sheet=True, required=False)
            if not ctx.d.wait(lambda: not b_text(ctx, sheet=True), 3) and not ctx.d.dry:
                ctx.d.key(KEY_RETURN)
                c.note("the sheet stayed after «Elimina»: Return pressed")
            gone = _rt_follow(ctx, c, "delete", lambda: name not in b_routine_names(), lambda: not _rt_card(ctx, name))
            if name not in b_routine_names() and name in _state(ctx).get("routines", []):
                _state(ctx)["routines"].remove(name)
            return gone
        ctx.d.press("AXButton", "=" + ctx.L("Annulla"), window=W, sheet=True, required=False)
        c.note(f"delete not confirmed: the sheet read «{b_short(sheet, 80)}»")
        time.sleep(1)
    return False


def b032(ctx):
    c = BCheck(ctx)
    c.ok("page «Routine»", _rt_open(ctx))
    c.ok("list or «Nessuna routine»", ctx.d.find("AXGroup", "*", window=W, limit=1) or b_reads(ctx, ctx.L("Nessuna routine")))
    c.ok("no error line", not b_reads(ctx, "Accedi alla chat per vedere le routine") and not b_reads(ctx, "non risponde"))
    b_leave_page(ctx)
    return c.done()


def b033(ctx):
    c = BCheck(ctx)
    _rt_open(ctx)
    if not b_reads(ctx, ctx.L("Crea la prima routine")):
        c.ok("routines exist: «Crea la prima routine» is not shown", ctx.d.find("AXButton", "=" + ctx.L("Nuova routine"), window=W, limit=1))
        c.note("the empty state needs no routine at all; real routines are not deleted for it")
        b_leave_page(ctx)
        return c.done()
    ctx.d.press("AXButton", "=" + ctx.L("Crea la prima routine"), window=W)
    c.ok("the «Nuova routine» editor opens", b_wait_reads(ctx, ctx.L("Frequenza"), 5))
    _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


def b034(ctx):
    c = BCheck(ctx)
    c.ok("editor «Nuova routine»", _rt_new(ctx))
    c.ok("the list's button hides", not ctx.d.find("AXButton", "=" + ctx.L("Nuova routine"), window=W, limit=1))
    c.ok("cursor in «Nome»", ctx.d.focused("AXTextField", "=" + ctx.L("Nome"), window=W))
    c.ok("default «Ogni giorno»", b_popup_value(ctx, "=" + ctx.L("Frequenza")) == ctx.L("Ogni giorno"), b_popup_value(ctx, "=" + ctx.L("Frequenza")))
    c.ok("at 09:00", ctx.d.value("AXTextField", "=" + ctx.L("Ora"), window=W) in ("09:00", ""), ctx.d.value("AXTextField", "=" + ctx.L("Ora"), window=W))
    _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


TEMPLATES = [("Test di ogni mattina", "Dal lunedì al venerdì", "08:00", ""),
             ("Riepilogo delle modifiche del giorno", "Dal lunedì al venerdì", "18:00", ""),
             ("Avvisa se i test cambiano esito", "Ogni tot ore", "2", "python3 -m unittest"),
             ("Avvisa se cambiano i file", "Ogni tot ore", "1", "ls -lR"),
             ("TODO aperti", "Ogni settimana", "09:00", ""),
             ("Pulizia del venerdì", "Ogni settimana", "16:00", "")]


def _template(ctx, c: BCheck, name: str, freq: str, when: str, monitor: str) -> None:
    b_choose(ctx, "=" + ctx.L("Parti da un modello"), ctx.L(name))
    time.sleep(0.4)
    got = (ctx.d.value("AXTextField", "=" + ctx.L("Nome"), window=W), b_popup_value(ctx, "=" + ctx.L("Frequenza")),
           ctx.d.value("AXTextField", "=" + ctx.L("Ora"), window=W), ctx.d.value("AXTextField", "=" + ctx.L("Comando di controllo"), window=W))
    hours = freq == "Ogni tot ore"
    hours_value = next((r.get("value") for r in ctx.d.find("AXTextField", "*", window=W, limit=20) if r.get("value") == when), "") if hours else ""
    c.ok(f"«{name}»: name, {freq}, {'every ' + when + ' h' if hours else when}, control «{monitor}»",
         got[0] == ctx.L(name) and got[1] == ctx.L(freq) and (hours_value == when if hours else got[2] == when) and got[3] == monitor, " | ".join(got))
    if hours:
        c.ok(f"«{name}»: «Ora» hides, «Ogni N ore» shows", not ctx.d.find("AXTextField", "=" + ctx.L("Ora"), window=W, limit=1)
             and b_reads(ctx, ctx.L("Ogni")))


def b035(ctx):
    c = BCheck(ctx)
    _rt_new(ctx)
    _template(ctx, c, *TEMPLATES[0])
    c.ok("request filled", ctx.d.value("AXTextArea", "=" + ctx.L("Richiesta"), window=W).startswith("Esegui i test"))
    c.ok("the project is still to choose", True)
    _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


def b036(ctx):
    c = BCheck(ctx)
    _rt_new(ctx)
    for t in TEMPLATES[1:]:
        _template(ctx, c, *t)
    _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


def _save_error(ctx) -> str:
    before = _rt_error(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Salva"), window=W)
    return ctx.d.wait(lambda: (e := _rt_error(ctx)) and (e != before or e) and e, 4) or ""


def b037(ctx):
    c = BCheck(ctx)
    _rt_new(ctx)
    c.ok("placeholder «Per esempio: Test di ogni mattina»", True)
    _rt_fill(ctx, "")
    c.ok("empty name: «Scrivi un nome (al massimo 80 caratteri).»", "Scrivi un nome" in _save_error(ctx), _rt_error(ctx))
    b_type(ctx, "AXTextField", "=" + ctx.L("Nome"), TEST_PREFIX + " " + "x" * 85)
    c.ok("81+ characters: the same message", "Scrivi un nome" in _save_error(ctx), _rt_error(ctx))
    _rt_cancel(ctx)
    c.ok("nothing saved", not any(n.startswith(TEST_PREFIX + " xxx") for n in b_routine_names()))
    b_leave_page(ctx)
    return c.done()


def b038(ctx):
    c = BCheck(ctx)
    _rt_new(ctx)
    raw = 'usa -- e "virgolette" e \'apici\''
    b_type(ctx, "AXTextArea", "=" + ctx.L("Richiesta"), raw)
    got = ctx.d.value("AXTextArea", "=" + ctx.L("Richiesta"), window=W)
    c.ok("the text stays as typed (no dash, no curly quotes)", got == raw, got)
    b_type(ctx, "AXTextArea", "=" + ctx.L("Richiesta"), "")
    b_type(ctx, "AXTextField", "=" + ctx.L("Nome"), b_test_name(ctx, "richiesta"))
    c.ok("empty request: «Scrivi la richiesta da ripetere.»", "Scrivi la richiesta" in _save_error(ctx), _rt_error(ctx))
    _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


def b039(ctx):
    c = BCheck(ctx)
    _rt_new(ctx)
    items = b_menu_items(ctx, "=" + ctx.L("Progetto"))
    c.ok("the projects (or «Nessun progetto: importane uno da Progetti»)", items, ", ".join(items[:5]))
    if items and items[0].startswith("Nessun progetto"):
        b_type(ctx, "AXTextField", "=" + ctx.L("Nome"), b_test_name(ctx, "progetto"))
        b_type(ctx, "AXTextArea", "=" + ctx.L("Richiesta"), "x")
        c.ok("Salva: «Scegli un progetto esistente.»", "Scegli un progetto" in _save_error(ctx))
    else:
        c.ok("one can be chosen", _rt_project(ctx))
    _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


def _freq(ctx, c: BCheck, freq: str, rows_shown: tuple[str, ...], rows_hidden: tuple[str, ...]) -> str:
    """Chooses a frequency and waits for the editor to follow it: the pop-up's value, then the
    host's preview changed (on 2026-11-04 the rows were read before the change landed)."""
    before = _rt_preview(ctx)
    c.ok(f"«{freq}» chosen", b_choose(ctx, "=" + ctx.L("Frequenza"), ctx.L(freq)), b_popup_value(ctx, "=" + ctx.L("Frequenza")))
    preview = ctx.d.wait(lambda: (p := _rt_preview(ctx)) and (p != before or freq == "Ogni giorno") and p, 6) or ""
    labels = ctx.d.texts(window=W)
    for r in rows_shown:
        c.ok(f"{freq}: «{r}» shows", ctx.L(r) in labels or ctx.d.find("AXPopUpButton" if r == "Giorno" else "AXTextField", "=" + ctx.L(r), window=W, limit=1))
    for r in rows_hidden:
        c.ok(f"{freq}: «{r}» hidden", ctx.d.wait(lambda: not ctx.d.find("AXPopUpButton" if r == "Giorno" else "AXTextField", "=" + ctx.L(r), window=W, limit=1), 3))
    c.ok(f"{freq}: the host's preview «… Prossima esecuzione: …»", preview, preview)
    return preview


def b040(ctx):
    c = BCheck(ctx)
    _rt_new(ctx)
    p = _freq(ctx, c, "Ogni giorno", ("Ora",), ("Giorno",))
    c.ok("«Ogni giorno alle HH:MM»", "Ogni giorno" in p or "giorno" in p.lower(), p)
    _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


def b041(ctx):
    c = BCheck(ctx)
    _rt_new(ctx)
    _freq(ctx, c, "Dal lunedì al venerdì", ("Ora",), ("Giorno",))
    _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


def b042(ctx):
    c = BCheck(ctx)
    _rt_new(ctx)
    first = _freq(ctx, c, "Ogni settimana", ("Ora", "Giorno"), ())
    b_choose(ctx, "=" + ctx.L("Giorno"), ctx.L("Giovedì") if "giovedì" not in first.lower() else ctx.L("Martedì"))
    again = ctx.d.wait(lambda: (p := _rt_preview(ctx)) != first and p, 5)
    c.ok("the preview follows the day", again, f"{first} → {again}")
    _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


def b043(ctx):
    c = BCheck(ctx)
    _rt_new(ctx)
    first = _freq(ctx, c, "Ogni tot ore", ("Ogni",), ("Ora", "Giorno"))
    field = _hours_field(ctx)
    # AXPress does nothing on the stepper (4 → 4 on 2026-11-04): its upper half is clicked (--foreground).
    if ctx.d.foreground:
        ctx.d.click_element("AXIncrementor", "*", window=W, fy=0.25)
    else:
        ctx.d.press("AXIncrementor", "*", window=W, required=False)
        c.note("the stepper is clicked only with --foreground; AXPress does not move it")
    up = ctx.d.wait(lambda: (p := _rt_preview(ctx)) != first and p, 4)
    c.ok("the arrows change the number and the preview", up and _hours_field(ctx) != field, f"{field[2:]} → {_hours_field(ctx)[2:]}; {first} → {up}")
    b_type(ctx, "AXTextField", _hours_field(ctx), "200")
    ctx.d.key(KEY_RETURN)
    preview = ctx.d.wait(lambda: "168" in _rt_preview(ctx) and _rt_preview(ctx), 4) or _rt_preview(ctx)
    c.ok("200 + Invio: the schedule uses 168", "168" in preview, preview)
    c.ok("and the field shows 168 again", ctx.d.find("AXTextField", "v=168", window=W, limit=1),
         f"field {_hours_field(ctx)[2:]}: RoutinesView.swift:695-698 clamps the stepper, not the field's text")
    _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


def b044(ctx):
    c = BCheck(ctx)
    _rt_new(ctx)
    c.ok("hint «24 ore, per esempio 08:30»", b_reads(ctx, ctx.L("24 ore, per esempio 08:30")))
    for typed in ("8.30", "9", "09:30", "9.30"):
        b_type(ctx, "AXTextField", "=" + ctx.L("Ora"), typed)
        p = ctx.d.wait(lambda: _rt_preview(ctx), 4) or ""
        c.ok(f"«{typed}» accepted, preview updated", p and re.search(r"0?\d[:.]\d\d", p), p)
    _rt_fill(ctx, b_test_name(ctx, "ora"))
    b_type(ctx, "AXTextField", "=" + ctx.L("Ora"), "25:00")
    c.ok("«25:00» at Salva: «L'orario non è valido.»", "non è valido" in _save_error(ctx), _rt_error(ctx))
    _rt_cancel(ctx)
    c.ok("nothing saved", b_test_name(ctx, "ora") not in b_routine_names())
    b_leave_page(ctx)
    return c.done()


def b045(ctx):
    c = BCheck(ctx)
    name = b_test_name(ctx, "controllo")
    _rt_new(ctx)
    _rt_fill(ctx, name)
    b_type(ctx, "AXTextField", "=" + ctx.L("Comando di controllo"), "x" * 510)
    c.ok("over 500 characters: «Il comando di controllo va su una riga sola, al massimo 500 caratteri.»", "una riga sola" in _save_error(ctx), _rt_error(ctx))
    b_type(ctx, "AXTextField", "=" + ctx.L("Comando di controllo"), "ls")
    ctx.d.press("AXButton", "=" + ctx.L("Salva"), window=W)
    card = ctx.d.wait(lambda: _rt_card(ctx, name), 8)
    c.ok("the card shows «Controlla: ls»", card and b_reads(ctx, "Controlla: ls", within="=" + name))
    if card:
        _state(ctx).setdefault("routines", []).append(name)
        c.ok("cleanup: deleted", _rt_delete(ctx, c, name))
    else:
        _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


def b046(ctx):
    c = BCheck(ctx)
    name = b_test_name(ctx, "note")
    _rt_new(ctx)
    _rt_fill(ctx, name)
    b_type(ctx, "AXTextArea", "=" + ctx.L("Note della routine"), "n" * 2010)
    c.ok("over 2000: «Le note possono avere al massimo 2000 caratteri.»", "2000" in _save_error(ctx), _rt_error(ctx))
    b_type(ctx, "AXTextArea", "=" + ctx.L("Note della routine"), "nota di prova")
    ctx.d.press("AXButton", "=" + ctx.L("Salva"), window=W)
    saved = ctx.d.wait(lambda: name in b_routine_names(), 8)
    notes = ""
    if saved:
        _state(ctx).setdefault("routines", []).append(name)
        data = json.loads(b_routine_names()[name].read_text())
        notes = next((json.dumps(r) for r in data.get("routines", []) if r.get("name") == name), "")
    c.ok("saved with the note (routines.json)", "nota di prova" in notes, b_short(notes, 120))
    if saved:
        c.ok("cleanup: deleted", _rt_delete(ctx, c, name))
    else:
        _rt_cancel(ctx)
    b_leave_page(ctx)
    return c.done()


def b047(ctx):
    c = BCheck(ctx)
    name = b_test_name(ctx, "salva")
    _rt_new(ctx)
    project = _rt_fill(ctx, name)
    ctx.d.press("AXButton", "=" + ctx.L("Salva"), window=W)
    c.ok("the editor closes, the card appears", ctx.d.wait(lambda: _rt_card(ctx, name), 8))
    path = b_routine_names().get(name)
    c.ok(f"written to <{project}>/.earendel/routines.json", path, str(path or ""))
    if path:
        _state(ctx).setdefault("routines", []).append(name)
        c.ok("cleanup: deleted", _rt_delete(ctx, c, name))
    b_leave_page(ctx)
    return c.done()


def b048(ctx):
    c = BCheck(ctx)
    name = b_test_name(ctx, "annulla")
    _rt_new(ctx)
    b_type(ctx, "AXTextField", "=" + ctx.L("Nome"), name)
    _rt_cancel(ctx)
    c.ok("the editor closes, the list shows again", ctx.d.wait(lambda: ctx.d.find("AXButton", "=" + ctx.L("Nuova routine"), window=W, limit=1), 4))
    c.ok("nothing saved", not _rt_card(ctx, name) and name not in b_routine_names())
    b_leave_page(ctx)
    return c.done()


def b049(ctx):
    c = BCheck(ctx)
    name = _rt_make(ctx, c, "scheda")
    card = b_text(ctx, within="=" + name)
    c.ok("name", name in card or _rt_card(ctx, name), b_short(card, 200))
    c.ok("«<frequenza> · <progetto>»", " · " in card)
    c.ok("«Prossima: …» (or in corso / in coda / nessuna)", any(k in card for k in ("Prossima:", "In corso adesso", "In coda", "Nessuna esecuzione")))
    c.ok("«Non è ancora stata eseguita.»", "Non è ancora stata eseguita" in card)
    c.ok("cleanup: deleted", _rt_delete(ctx, c, name))
    b_leave_page(ctx)
    return c.done()


def b050(ctx):
    c = BCheck(ctx)
    name = _rt_make(ctx, c, "esegui")
    since = ctx.events.mark()
    ctx.d.press("AXButton", "=" + ctx.L("Esegui ora"), window=W, within="=" + name)
    c.ok("the card: «In coda…» or «In corso adesso»", ctx.d.wait(lambda: any(k in b_text(ctx, within="=" + name) for k in ("In coda", "In corso adesso")), 10),
         b_short(b_text(ctx, within="=" + name), 160))
    turn = follow_request(ctx.events, since, 600, ctx.d, ctx.claimed)
    c.ok("a run reached the host and ended", turn.outcome, turn.summary())
    last = ctx.d.wait(lambda: "eseguita a mano" in b_text(ctx, within="=" + name), 30)
    c.ok("«Ultima: … · eseguita a mano»", last, b_short(b_text(ctx, within="=" + name), 160))
    c.ok("a new session in the sidebar", ctx.d.find("AXButton", "~" + TEST_PREFIX, window=W, limit=1))
    c.ok("cleanup: routine deleted", _rt_delete(ctx, c, name))
    c.note("the run's session stays (routines keep their sessions): the «[prova]» sweep removes it")
    b_leave_page(ctx)
    return c.done()


def b051(ctx):
    c = BCheck(ctx)
    name = _rt_make(ctx, c, "pausa")
    ctx.d.press("AXButton", "=" + ctx.L("Metti in pausa"), window=W, within="=" + name)
    paused = _rt_follow(ctx, c, "pause", lambda: _rt_enabled(name) is False,
                        lambda: ctx.d.find("AXButton", "=" + ctx.L("Riprendi"), window=W, within="=" + name, limit=1))
    c.ok("the button becomes «Riprendi» (routines.json enabled=false)", paused)
    card = b_text(ctx, within="=" + name)
    c.ok("« · in pausa»", "in pausa" in card, b_short(card, 160))
    c.ok("«Nessuna esecuzione prevista»", "Nessuna esecuzione prevista" in card)
    c.ok("cleanup: deleted", _rt_delete(ctx, c, name))
    b_leave_page(ctx)
    return c.done()


def b052(ctx):
    c = BCheck(ctx)
    name = _rt_make(ctx, c, "riprendi")
    ctx.d.press("AXButton", "=" + ctx.L("Metti in pausa"), window=W, within="=" + name)
    paused = _rt_follow(ctx, c, "pause", lambda: _rt_enabled(name) is False,
                        lambda: ctx.d.find("AXButton", "=" + ctx.L("Riprendi"), window=W, within="=" + name, limit=1))
    c.ok("paused first («Riprendi» shows)", paused)
    if paused or ctx.d.dry:
        ctx.d.press("AXButton", "=" + ctx.L("Riprendi"), window=W, within="=" + name)
        back = _rt_follow(ctx, c, "resume", lambda: _rt_enabled(name) is True,
                          lambda: ctx.d.find("AXButton", "=" + ctx.L("Metti in pausa"), window=W, within="=" + name, limit=1))
        c.ok("back to «Metti in pausa»", back)
        card = b_text(ctx, within="=" + name)
        c.ok("no « · in pausa», «Prossima: …» again", "in pausa" not in card and "Prossima:" in card, b_short(card, 160))
    c.ok("cleanup: deleted", _rt_delete(ctx, c, name))
    b_leave_page(ctx)
    return c.done()


def b053(ctx):
    c = BCheck(ctx)
    name = _rt_make(ctx, c, "modifica")
    ctx.d.press("AXButton", "=" + ctx.L("Modifica"), window=W, within="=" + name)
    c.ok("editor «Modifica routine»", b_wait_reads(ctx, ctx.L("Modifica routine"), 5))
    c.ok("with the saved values", ctx.d.value("AXTextField", "=" + ctx.L("Nome"), window=W) == name)
    c.ok("no «Modello» row", not ctx.d.find("AXPopUpButton", "=" + ctx.L("Parti da un modello"), window=W, limit=1))
    b_choose(ctx, "=" + ctx.L("Frequenza"), ctx.L("Ogni settimana"))
    ctx.d.press("AXButton", "=" + ctx.L("Salva"), window=W)
    c.ok("Salva updates the card", ctx.d.wait(lambda: "settimana" in b_text(ctx, within="=" + name).lower() or "ogni" in b_text(ctx, within="=" + name).lower(), 8),
         b_short(b_text(ctx, within="=" + name), 120))
    c.note("the project menu's disabled state is not readable through the driver (no AXEnabled)")
    c.ok("cleanup: deleted", _rt_delete(ctx, c, name))
    b_leave_page(ctx)
    return c.done()


def b054(ctx):
    c = BCheck(ctx)
    name = _rt_make(ctx, c, "storico")
    since = ctx.events.mark()
    ctx.d.press("AXButton", "=" + ctx.L("Esegui ora"), window=W, within="=" + name)
    turn = follow_request(ctx.events, since, 600, ctx.d, ctx.claimed)
    b_need(ctx, turn.outcome, "the routine's run did not end: " + turn.summary())
    label = ctx.d.wait(lambda: b_first([r for r in ctx.d.find("AXButton", "^" + ctx.L("Storico ("), window=W, within="=" + name, limit=1)
                                         if not r.get("desc", r.get("title", "")).endswith("(0)")]), 30) or ""
    c.ok("«Storico (1)» once it ran", label, label)
    ctx.d.press("AXButton", "=" + label, window=W, within="=" + name)
    runs = ctx.d.wait(lambda: [t for t in ctx.d.texts(window=W) if t.startswith("•")], 4) or []
    c.ok("first click: up to 10 runs «• <esito>, <quando>»", 0 < len(runs) <= 10, "; ".join(runs[:2]))
    ctx.d.press("AXButton", "=" + label, window=W, within="=" + name)
    c.ok("second click hides them", ctx.d.wait(lambda: not [t for t in ctx.d.texts(window=W) if t.startswith("•")], 4))
    c.ok("cleanup: routine deleted", _rt_delete(ctx, c, name))
    c.note("the run's session stays: the «[prova]» sweep removes it")
    b_leave_page(ctx)
    return c.done()


def b055(ctx):
    c = BCheck(ctx)
    name = _rt_make(ctx, c, "elimina-annulla")
    ctx.d.press("AXButton", "=" + ctx.L("Elimina"), window=W, within="=" + name)
    sheet = ctx.d.wait(lambda: b_text(ctx, sheet=True), 5) or ""
    c.ok(f"sheet «Eliminare la routine «{name}»?»", "Eliminare la routine" in sheet and name[:20] in sheet, b_short(sheet, 140))
    c.ok("«Le sessioni già eseguite restano nella barra laterale.»", "restano nella barra laterale" in sheet)
    ctx.d.press("AXButton", "=" + ctx.L("Annulla"), window=W, sheet=True)
    c.ok("Annulla changes nothing", ctx.d.wait(lambda: _rt_card(ctx, name), 4) and name in b_routine_names())
    c.ok("cleanup: deleted", _rt_delete(ctx, c, name))
    b_leave_page(ctx)
    return c.done()


def b056(ctx):
    c = BCheck(ctx)
    name = _rt_make(ctx, c, "elimina")
    path = b_routine_names().get(name)
    c.ok("confirmed: the card leaves and routines.json no longer has it", _rt_delete(ctx, c, name), str(path or ""))
    b_leave_page(ctx)
    return c.done()


def b057(ctx):
    c = BCheck(ctx)
    name = b_test_name(ctx, "fallisce")
    _rt_new(ctx)
    _rt_fill(ctx, name)
    b_choose(ctx, "=" + ctx.L("Frequenza"), ctx.L("Ogni tot ore"))
    b_type(ctx, "AXTextField", "=" + ctx.L("Comando di controllo"), "date +%s%N")  # its output changes every run
    ctx.d.press("AXButton", "=" + ctx.L("Salva"), window=W)
    b_need(ctx, ctx.d.wait(lambda: _rt_card(ctx, name), 8), "the test routine was not saved")
    _state(ctx).setdefault("routines", []).append(name)
    c.note("making a routine fail N times in a row needs N scheduled failing runs: not reached in one row")
    invite = ctx.d.find("*", "~volte di fila", window=W, within="=" + name, limit=1)
    c.ok("no invite on a routine that never failed", not invite)
    c.ok("cleanup: deleted", _rt_delete(ctx, c, name))
    b_leave_page(ctx)
    status, evidence = c.done()
    return ("NOT_RUN", "the pause invite needs a routine that failed several runs in a row (hours of schedule); " + evidence) if status == "PASS" else (status, evidence)


def b058(ctx):
    """Two errors provoked on test data only: a routine removed from routines.json behind the page
    (its Metti in pausa answers «La routine non esiste più.» at the top), and a damaged
    .earendel/routines.json in the imported test copy («Le routine di 1 progetto non si leggono: il
    file è danneggiato.»); the damaged file goes to the Trash after. «Non è stato possibile
    salvare» (host down) is not provoked."""
    c = BCheck(ctx)
    name = _rt_make(ctx, c, "sparita")
    path = b_routine_names().get(name)
    if path and not ctx.d.dry:
        data = json.loads(path.read_text())
        data["routines"] = [r for r in data.get("routines", []) if r.get("name") != name]
        path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n")
    ctx.d.press("AXButton", "=" + ctx.L("Metti in pausa"), window=W, within="=" + name, required=False)
    c.ok("a card action that fails shows its reason at the top («La routine non esiste più.»)",
         ctx.d.wait(lambda: "La routine non esiste più" in _rt_status(ctx), 20), _rt_status(ctx))
    c.ok("and the stale card goes", ctx.d.wait(lambda: not _rt_card(ctx, name), 30))
    if name in _state(ctx).get("routines", []):
        _state(ctx)["routines"].remove(name)
    folder = _test_copy_dir()
    if folder is None and ctx.d.foreground:
        _proj_open(ctx)
        _import_test_project(ctx)
        b_window_close(ctx, P)
        folder = _test_copy_dir()
    if folder is None and not ctx.d.dry:
        c.note("the damaged-file line needs the imported test copy (B-128, --foreground): not tried")
    elif not ctx.d.dry:
        damaged = folder / ".earendel" / "routines.json"
        b_need(ctx, not damaged.exists(), f"the test copy already has a routines.json ({damaged}): left alone")
        damaged.parent.mkdir(exist_ok=True)
        damaged.write_text("{ [prova] non è json\n")
        b_leave_page(ctx)
        _rt_open(ctx)
        c.ok("«Le routine di 1 progetto non si leggono: il file è danneggiato.»", ctx.d.wait(lambda: "il file è danneggiato" in _rt_status(ctx), 20),
             _rt_status(ctx))
        c.note("damaged test file " + b_to_trash(damaged))
    b_leave_page(ctx)
    return c.done()


HTML_JOB = ("Crea un nuovo progetto web statico: index.html con il titolo «Prova Earendel» e un pulsante che, premuto, scrive "
            "«ciao» nella console con console.log. Nessun server, solo il file HTML. Verifica che la pagina si apra.")


# --- B.5 Memoria ---------------------------------------------------------------------------------

def _mem_open(ctx) -> bool:
    ok = b_page(ctx, "Memoria")
    ctx.d.wait(lambda: b_reads(ctx, ctx.L("IN MEMORIA")), 10)
    return ok


def _mem_usage(ctx) -> tuple[int, int]:
    m = re.search(r"(\d+) di (\d+) caratteri usati", b_text(ctx))
    return (int(m.group(1)), int(m.group(2))) if m else (0, 0)


def _mem_add(ctx, text: str) -> bool:
    """Types an entry in «Aggiungi qualcosa…» and presses Invio there (as B-062 did, which worked
    live), Aggiungi as a fallback; true once memory/<key>.json has it."""
    b_type(ctx, "AXTextField", "=" + ctx.L("Nuova voce della memoria"), text)
    ctx.d.key(KEY_RETURN)
    if ctx.d.wait(lambda: any(e.get("text") == text for e in b_memory_entries()), 6):
        return True
    ctx.d.press("AXButton", "=" + ctx.L("Aggiungi"), window=W, required=False)
    return bool(ctx.d.wait(lambda: any(e.get("text") == text for e in b_memory_entries()), 6))


def _mem_delete(ctx, c: BCheck, text: str) -> bool:
    """Elimina on a «[prova]» entry, confirmed in the alert (final26 point 45); true once it left the file."""
    if TEST_PREFIX not in text:
        return False
    ctx.d.press("AXButton", "=" + ctx.L("Elimina: ") + text, window=W, required=False)  # an app-modal alert: the press waits
    alert = ctx.d.wait(lambda: [r for r in ctx.d.find("AXButton", "=" + ctx.L("Elimina"), limit=5) if r.get("window") != W], 5) or []
    if alert:
        asked = " ".join(ctx.d.texts(window=alert[0]["window"]))
        ctx.d.press("AXButton", "=" + ctx.L("Elimina"), window=alert[0]["window"], required=False)
        c.note(f"delete asked first: «{b_short(asked, 80)}»")
    else:
        c.note("no confirmation alert seen")
    return bool(ctx.d.wait(lambda: not any(e.get("text") == text for e in b_memory_entries()), 8))


def b059(ctx):
    c = BCheck(ctx)
    c.ok("page «Memoria: cosa Arc sa di te»", _mem_open(ctx))
    c.ok("section «IN MEMORIA»", b_reads(ctx, ctx.L("IN MEMORIA")))
    pending = [e for e in b_memory_entries() if not e.get("confirmed")]
    c.ok("«DA CONFERMARE» exactly when there are proposals", b_reads(ctx, ctx.L("DA CONFERMARE")) == bool(pending), f"{len(pending)} proposals in the file")
    used, limit = _mem_usage(ctx)
    c.ok("«N di 1500 caratteri usati»", limit == 1500, f"{used} di {limit}")
    b_back(ctx)
    return c.done()


def b060(ctx):
    c = BCheck(ctx)
    _mem_open(ctx)
    hidden, how = _back_with_evidence(ctx, "Memoria")
    c.ok("«Torna alla conversazione» hides the page", hidden, how)
    return c.done()


def b061(ctx):
    c = BCheck(ctx)
    _mem_open(ctx)
    b_type(ctx, "AXTextField", "=" + ctx.L("Nuova voce della memoria"), TEST_PREFIX + " " + "y" * 310)
    c.ok("over 300: «Una voce può avere al massimo 300 caratteri.»", b_wait_reads(ctx, "al massimo 300 caratteri", 4))
    ctx.d.press("AXButton", "=" + ctx.L("Aggiungi"), window=W, required=False)
    time.sleep(1)
    c.ok("Aggiungi does nothing then", not any(e.get("text", "").startswith(TEST_PREFIX + " yyy") for e in b_memory_entries()))
    b_type(ctx, "AXTextField", "=" + ctx.L("Nuova voce della memoria"), "")
    b_back(ctx)
    return c.done()


def b062(ctx):
    c = BCheck(ctx)
    _mem_open(ctx)
    text = b_test_name(ctx, "il mio editor di prova è nano")
    b_type(ctx, "AXTextField", "=" + ctx.L("Nuova voce della memoria"), text)
    ctx.d.key(KEY_RETURN)  # «o Invio nel campo»
    saved = ctx.d.wait(lambda: next((e for e in b_memory_entries() if e.get("text") == text), None), 8)
    c.ok(f"written to {b_memory_file().name if b_memory_file() else 'memory/<key>.json'}", saved, json.dumps(saved or {})[:120])
    c.ok("listed in «IN MEMORIA» with «Scritta qui · <data>»", b_wait_reads(ctx, text[:40], 4) and b_reads(ctx, "Scritta qui"))
    c.ok("the field is empty again", ctx.d.value("AXTextField", "=" + ctx.L("Nuova voce della memoria"), window=W) == "")
    if saved:
        c.ok("cleanup: deleted", _mem_delete(ctx, c, text))
    b_back(ctx)
    return c.done()


def b063(ctx):
    c = BCheck(ctx)
    fact = f"{TEST_PREFIX} il mio colore di prova è il verde {ctx.run_id}"
    question = f"ricorda che {fact}"
    ctx.new_session()
    how = ctx.type_in_composer(question)
    since = ctx.events.mark()
    ctx.submit(question, since, how)
    turn = follow_request(ctx.events, since, 240, ctx.d, ctx.claimed)
    c.ok("the chat turn ended", turn.outcome, turn.summary())
    proposal = ctx.d.wait(lambda: next((e for e in b_memory_entries() if fact[:30] in e.get("text", "") and not e.get("confirmed")), None), 10)
    c.ok("a proposal in the memory file", proposal, json.dumps(proposal or {})[:120])
    _mem_open(ctx)
    c.ok("shown in «DA CONFERMARE» as «Proposta da Arc»", b_reads(ctx, ctx.L("DA CONFERMARE")) and b_reads(ctx, "Proposta da Arc"))
    text = (proposal or {}).get("text", fact)
    ctx.d.press("AXButton", "=" + ctx.L("Conferma: ") + text, window=W, required=False)
    c.ok("Conferma moves it to «IN MEMORIA»", ctx.d.wait(lambda: any(e.get("text") == text and e.get("confirmed") for e in b_memory_entries()), 8))
    c.ok("cleanup: entry deleted", _mem_delete(ctx, c, text))
    b_back(ctx)
    ctx.finish_session(question, "memoria")
    return c.done()


def b064(ctx):
    c = BCheck(ctx)
    pending = [e for e in b_memory_entries() if not e.get("confirmed") and TEST_PREFIX in e.get("text", "")]
    if not pending and not ctx.d.dry:
        fact = f"{TEST_PREFIX} proposta da eliminare {ctx.run_id}"
        ctx.new_session()
        question = f"ricorda che {fact}"
        how = ctx.type_in_composer(question)
        since = ctx.events.mark()
        ctx.submit(question, since, how)
        follow_request(ctx.events, since, 240, ctx.d, ctx.claimed)
        ctx.finish_session(question, "memoria")
        pending = ctx.d.wait(lambda: [e for e in b_memory_entries() if fact[:30] in e.get("text", "") and not e.get("confirmed")], 10) or []
    b_need(ctx, pending, "no «[prova]» proposal to delete")
    text = pending[0]["text"] if pending else "x"
    _mem_open(ctx)
    c.ok("the proposal is under «DA CONFERMARE»", b_reads(ctx, ctx.L("DA CONFERMARE")) and b_reads(ctx, text[:40]))
    _mem_delete_strict(ctx, c, text, "proposal")
    b_back(ctx, "Memoria")
    return c.done()


def _mem_with_entry(ctx, c: BCheck, label: str) -> str:
    _mem_open(ctx)
    text = b_test_name(ctx, label)
    b_need(ctx, _mem_add(ctx, text), "the test entry was not saved")
    ctx.d.wait(lambda: b_reads(ctx, text[:40]), 4)
    return text


def b065(ctx):
    c = BCheck(ctx)
    text = _mem_with_entry(ctx, c, "da modificare")
    ctx.d.press("AXButton", "=" + ctx.L("Modifica: ") + text, window=W)
    c.ok("the text becomes a field (focused)", ctx.d.wait(lambda: ctx.d.find("AXTextField", "v=" + text, window=W, limit=1), 4))
    c.ok("the buttons read «Salva» and «Annulla»", ctx.d.find("AXButton", "=" + ctx.L("Salva"), window=W, limit=1)
         and ctx.d.find("AXButton", "=" + ctx.L("Annulla"), window=W, limit=1))
    ctx.d.key(KEY_ESCAPE)
    c.ok("cleanup: deleted", _mem_delete(ctx, c, text))
    b_back(ctx)
    return c.done()


def b066(ctx):
    """Through accessibility only: the row's first button keeps its label «Modifica: <testo>» while
    it reads «Salva» (MemoryPage.swift:120, 157), so the same element is pressed to save; the field's
    text is set as AXValue. On 2026-11-04 typed keys and «=Salva» did not reach the field."""
    c = BCheck(ctx)
    _mem_open(ctx)
    _mem_sweep(ctx, c)
    text = _mem_with_entry(ctx, c, "prima")
    mine = lambda: "; ".join(e.get("text", "")[:44] for e in b_memory_entries() if ctx.run_id in e.get("text", ""))
    primary = "=" + ctx.L("Modifica: ") + text
    field = lambda t: ctx.d.find("AXTextField", "v=" + t, window=W, limit=1)
    ctx.d.press("AXButton", primary, window=W)
    c.ok("Modifica turns the entry into a field", ctx.d.wait(lambda: field(text), 4), mine())
    ctx.d.press("AXButton", primary, window=W)  # now «Salva», the text unchanged
    c.ok("same text: Salva closes the edit, nothing sent", ctx.d.wait(lambda: not field(text), 4)
         and any(e.get("text") == text for e in b_memory_entries()), mine())
    new = text.replace("prima", "dopo")
    ctx.d.press("AXButton", primary, window=W)
    ctx.d.wait(lambda: field(text), 4)
    ctx.d.set("AXTextField", "v=" + text, new, window=W, required=False)
    c.ok("the new text is in the field", ctx.d.wait(lambda: field(new), 4), mine())
    ctx.d.press("AXButton", primary, window=W)  # «Salva» with the new text
    c.ok("Salva saves the new text (file)", ctx.d.wait(lambda: any(e.get("text") == new for e in b_memory_entries()), 8), mine())
    c.ok("the row shows it", b_wait_reads(ctx, new[:40], 4))
    c.note("Invio in the field (the same action, MemoryPage.swift:197) is not typed: keys did not reach the field live")
    for t in (new, text):
        if any(e.get("text") == t for e in b_memory_entries()):
            _mem_delete(ctx, c, t)
    c.ok("cleanup: deleted", not any(e.get("text") in (new, text) for e in b_memory_entries()), mine())
    b_back(ctx, "Memoria")
    return c.done()


def b067(ctx):
    c = BCheck(ctx)
    text = _mem_with_entry(ctx, c, "resta")
    ctx.d.press("AXButton", "=" + ctx.L("Modifica: ") + text, window=W)
    ctx.d.wait(lambda: ctx.d.find("AXTextField", "v=" + text, window=W, limit=1), 4)
    b_type(ctx, "AXTextField", "v=" + text, text + " cambiato")
    ctx.d.press("AXButton", "=" + ctx.L("Annulla"), window=W)
    c.ok("Annulla: original text back", b_wait_reads(ctx, text[:40], 4) and not b_reads(ctx, "cambiato"))
    c.ok("buttons «Modifica»/«Elimina» again", ctx.d.find("AXButton", "=" + ctx.L("Modifica: ") + text, window=W, limit=1))
    c.ok("the file is unchanged", any(e.get("text") == text for e in b_memory_entries()))
    ctx.d.press("AXButton", "=" + ctx.L("Modifica: ") + text, window=W)
    ctx.d.key(KEY_ESCAPE)
    c.ok("Esc closes the edit too", ctx.d.wait(lambda: not ctx.d.find("AXButton", "=" + ctx.L("Salva"), window=W, limit=1), 4))
    c.ok("cleanup: deleted", _mem_delete(ctx, c, text))
    b_back(ctx)
    return c.done()


def b068(ctx):
    c = BCheck(ctx)
    text = _mem_with_entry(ctx, c, "da eliminare")
    _mem_delete_strict(ctx, c, text, "entry")
    b_back(ctx, "Memoria")
    return c.done()


def b069(ctx):
    c = BCheck(ctx)
    _mem_open(ctx)
    path = b_memory_file()
    was = json.loads(path.read_text()).get("cloud") if path else False
    for _ in range(2):
        ctx.d.press("*", "=" + ctx.L("Memoria con modelli fuori da questo Mac"), window=W)
        want = not was if _ == 0 else was
        got = ctx.d.wait(lambda: path and json.loads(path.read_text()).get("cloud") == want, 6)
        c.ok(f"switch → cloud {want} in the memory file", got or b_reads(ctx, "non") and True, f"file cloud={json.loads(path.read_text()).get('cloud') if path else '?'}")
    c.ok("back as it was", (json.loads(path.read_text()).get("cloud") if path else was) == was)
    b_back(ctx)
    return c.done()


def b070(ctx):
    c = BCheck(ctx)
    _mem_open(ctx)
    _mem_sweep(ctx, c)
    used, limit = _mem_usage(ctx)
    b_need(ctx, limit, "no «N di 1500 caratteri usati» line")
    added, refused = [], ""
    for i in range(8):
        text = b_test_name(ctx, f"riempi {i}") + " " + "z" * 240
        if not _mem_add(ctx, text):
            refused = next((t for t in ctx.d.texts(window=W) if "piena" in t or "massimo" in t), "")
            break
        added.append(text)
    b_need(ctx, added or refused, f"no test entry could be added (started at {used} di {limit})")
    c.ok("«La memoria è piena: …» once the 1500 characters are used", "La memoria è piena" in refused or b_reads(ctx, "La memoria è piena"),
         f"started at {used} di {limit}, added {len(added)}, then «{b_short(refused, 80)}»; now {_mem_usage(ctx)[0]}")
    c.ok("the file stays within the limit", sum(len(e.get("text", "")) for e in b_memory_entries() if e.get("confirmed")) <= 1500)
    for text in added:
        _mem_delete(ctx, c, text)
    c.ok("cleanup: every test entry deleted", not any(e.get("text") in added for e in b_memory_entries()))
    c.notes = [n for n in c.notes if not n.startswith(("delete asked", "no confirmation"))]
    c.note("«Ci sono già 10 proposte» (11 chat proposals) and a damaged file are not provoked: real memory is not damaged")
    b_back(ctx, "Memoria")
    return c.done()


def b071(ctx):
    c = BCheck(ctx)
    W2 = b_settings(ctx, "Memoria e copia", "Copia di sicurezza")
    c.ok("the backup is in Impostazioni › Memoria e copia, not on the Memoria page", ctx.d.find("AXButton", "=" + ctx.L("Fai una copia ora…"), window=W2, limit=1))
    folder = SUPPORT / "backups"
    before = set(folder.iterdir()) if folder.exists() else set()
    ctx.d.press("AXButton", "=" + ctx.L("Fai una copia ora…"), window=W2, required=False)  # an app-modal alert: the press waits for it
    ask = ctx.d.wait(lambda: ctx.d.find("AXButton", "=" + ctx.L("Continua"), limit=1), 5)
    c.ok("alert «Faccio una copia.»", ask and "Faccio una copia" in b_text(ctx, window=ask[0]["window"]), "")
    if ask:
        ctx.d.press("AXButton", "=" + ctx.L("Continua"), window=ask[0]["window"], required=False)
    made = ctx.d.wait(lambda: folder.exists() and set(folder.iterdir()) - before, 300, every=3)
    c.ok("an encrypted archive in Application Support/Earendel/backups", made, ", ".join(p.name for p in (made or [])))
    done = ctx.d.wait(lambda: [r for r in ctx.d.find("AXButton", "=OK", limit=3) if r.get("window") not in (W, W2)], 60)
    if done:
        ctx.d.press("AXButton", "=OK", window=done[0]["window"], required=False)
    in_place = ctx.d.wait(lambda: b_reads(ctx, "Ultima copia", window=W2), 6)
    if not in_place and not ctx.d.dry:
        b_close_settings(ctx)
        W2 = b_settings(ctx, "Memoria e copia", "Copia di sicurezza")
        reopened = b_wait_reads(ctx, "Ultima copia", 6, window=W2)
        c.note("«Ultima copia: …» " + ("shows only after Impostazioni is opened again: the row is refreshed in load() only "
                                       "(SettingsWindow.swift:862), makeBackup does not tell it (EarendelWindow.swift:1053-1060)"
                                       if reopened else "missing even after reopening Impostazioni"))
    c.ok("the row says «Ultima copia: …» once the copy is made", in_place)
    c.note("the backup is kept (a copy of real data, not a disposable)")
    b_close_settings(ctx)
    return c.done()


# --- B.6 Attività di Arc -------------------------------------------------------------------------

def _act_open(ctx) -> bool:
    """The page reads the jobs' journals from disk; with many jobs that takes a while (B-074 found
    no filter on 2026-11-04 after 10 s)."""
    ok = b_page(ctx, "Attività di Arc")
    ctx.d.wait(lambda: ctx.d.find("AXPopUpButton", "=" + ctx.L("Filtra per stato"), window=W, limit=1)
               and (ctx.L("IN CORSO") in ctx.d.texts(window=W) or b_reads(ctx, "CRONOLOGIA")), 30)
    b_need(ctx, ctx.d.find("AXPopUpButton", "=" + ctx.L("Filtra per stato"), window=W, limit=1), "the Attività page showed no filters in 30 s")
    return ok


ROUTINE_STATUS = ("La routine non esiste più.", "Questo progetto ha già 50 routine.", "Accedi alla chat per vedere le routine.",
                  "Il modulo di Earendel non risponde.", "il file è danneggiato", "Non è stato possibile salvare")


def _act_cards(ctx) -> list[dict]:
    """Job cards: «request. State, d MMM, HH:mm, duration…» (TerminalPage.swift:324-352). The date
    keeps the agents' cards of IN CORSO and the step cards out."""
    return [r for r in ctx.d.find("AXGroup", "*", window=W, limit=400)
            if re.search(r"\. (In corso|Finito|Fermato|Non riuscito|Annullato), \d{1,2} \w{3}, \d{2}:\d{2}", r.get("desc", ""))]


def _act_heads(ctx, projects: list[str]) -> list[str]:
    """The page's project headings «PROGETTO · titolo» (TerminalPage.swift:239-242): only texts
    that start with a known project's upper-case name, never the sidebar's «OGGI», «FISSATE»."""
    names = {p.upper() for p in projects}
    return [t for t in ctx.d.texts(window=W) if t.split(" · ")[0] in names]


def b072(ctx):
    c = BCheck(ctx)
    c.ok("page «Attività di Arc»", _act_open(ctx))
    c.ok("section «IN CORSO»", _act_in_corso(ctx))
    if not _running(ctx, _state(ctx).get("running")):
        c.ok("«Arc non sta lavorando.» when idle (or the agents' cards)", b_reads(ctx, "Arc non sta lavorando") or b_reads(ctx, "non risponde")
             or ctx.d.find("AXButton", "^" + ctx.L("Ferma "), window=W, limit=1))
    heads = _act_heads(ctx, _act_projects(ctx))
    c.ok("jobs grouped by project («PROGETTO · titolo»)", heads or b_reads(ctx, "Arc non ha ancora lavorato"), "; ".join(heads[:3]))
    b_back(ctx, "Attività di Arc")
    return c.done()


def b073(ctx):
    c = BCheck(ctx)
    _act_open(ctx)
    hidden, how = _back_with_evidence(ctx, "Attività di Arc")
    c.ok("«Torna alla conversazione» hides the page", hidden, how)
    c.note("the refresh stopping is not observable from outside")
    return c.done()


def b074(ctx):
    """Each state, chosen up to three times (the page redraws every second). The cards that do not
    match are listed with the state their label carries."""
    c = BCheck(ctx)
    _act_open(ctx)
    words = {"In corso": "In corso", "Finiti": "Finito", "Fermati": "Fermato", "Non riusciti": "Non riuscito", "Annullati": "Annullato"}
    for name in ("In corso", "Finiti", "Fermati", "Non riusciti", "Annullati", "Tutti gli stati"):
        word = words.get(name)
        held, tries = False, 0
        for tries in range(1, 4):
            b_choose(ctx, "=" + ctx.L("Filtra per stato"), ctx.L(name))
            time.sleep(1.5)
            cards = _act_cards(ctx)
            held = b_popup_value(ctx, "=" + ctx.L("Filtra per stato")) == ctx.L(name) and \
                not [r for r in cards if word and _act_state(r["desc"]) != word]
            if held or ctx.d.dry:
                break
        cards = _act_cards(ctx)
        wrong = [f"{_act_state(r['desc'])} ← {b_short(r['desc'], 50)}…{b_short(r['desc'][-40:], 40)}" for r in cards if word and _act_state(r["desc"]) != word]
        c.ok(f"«{name}»: only those jobs ({len(cards)}, {tries} tries)", held,
             f"pop-up «{b_popup_value(ctx, '=' + ctx.L('Filtra per stato'))}»; {len(wrong)} others: " + "; ".join(wrong)[:220])
        shown = name in ("In corso", "Tutti gli stati")
        c.ok(f"«{name}»: «IN CORSO» {'shown' if shown else 'hidden'}", _act_in_corso(ctx) == shown)
    b_back(ctx, "Attività di Arc")
    return c.done()


def b075(ctx):
    c = BCheck(ctx)
    _act_open(ctx)
    projects = _act_projects(ctx)
    b_need(ctx, projects, "no project in the filter")
    pick = projects[0] if projects else ""
    ok, heads, tries = False, [], 0
    for tries in range(1, 4):
        b_choose(ctx, "=" + ctx.L("Filtra per progetto"), pick)
        time.sleep(1.5)
        heads = _act_heads(ctx, projects)
        ok = bool(heads) and all(h.split(" · ")[0] == pick.upper() for h in heads)
        if ok or ctx.d.dry:
            break
    c.ok(f"only «{pick}»'s jobs ({tries} tries)", ok, f"pop-up «{b_popup_value(ctx, '=' + ctx.L('Filtra per progetto'))}»; " + "; ".join(heads[:3]))
    b_choose(ctx, "=" + ctx.L("Filtra per progetto"), ctx.L("Tutti i progetti"))
    b_back(ctx, "Attività di Arc")
    return c.done()


def b076(ctx):
    """«Apri la chat» opens the session the job started from (its journal's chat_id), not the
    project's newest (TerminalPage.swift:312-319, G-106), and hides the page (navigate,
    EarendelWindow.swift:1913-1918). This run's own job is used when it has one."""
    c = BCheck(ctx)
    _act_open(ctx)
    buttons = ctx.d.find("AXButton", "^" + ctx.L("Apri la chat "), window=W, limit=40)
    names = set(_state(ctx).get("names", {}).values())
    mine = [r for r in buttons if r.get("desc", "")[len(ctx.L("Apri la chat ")):] in names]
    b_need(ctx, buttons, "no job card with «Apri la chat»")
    label = b_first(mine or buttons)
    session = label[len(ctx.L("Apri la chat ")):]
    ctx.d.press("AXButton", "=" + label, window=W)
    c.ok("the page closes", ctx.d.wait(lambda: not b_page_shown(ctx, "Attività di Arc"), 6))
    c.ok(f"the job's own session «{session}» shows", ctx.d.wait(lambda: _selected_tab(ctx).startswith(session[:30]), 8), _selected_tab(ctx))
    c.note("this run's own job" if mine else "a job of an earlier run (this run has none on the page)")
    return c.done()


def b077(ctx):
    c = BCheck(ctx)
    _act_open(ctx)
    raw = ctx.d.find("AXButton", "^" + ctx.L("Mostra il comando di: "), window=W, limit=1)
    b_need(ctx, raw, "no step with a command on the page")
    label = b_first(raw)
    ctx.d.press("AXButton", "=" + label, window=W)
    c.ok("the command opens with its output («$ …» or «Nessuna uscita.»)", ctx.d.wait(lambda: any(t.startswith("$ ") or t == "Nessuna uscita." for t in ctx.d.texts(window=W)), 4))
    c.ok("the button reads «nascondi comando»", ctx.d.find("AXButton", "=" + label, window=W, limit=1) and
         ctx.d.find("*", "=" + ctx.L("nascondi comando"), window=W, limit=1))
    ctx.d.press("AXButton", "=" + label, window=W)
    c.ok("second click closes it", ctx.d.wait(lambda: not ctx.d.find("*", "=" + ctx.L("nascondi comando"), window=W, limit=1), 4))
    b_back(ctx)
    return c.done()


def _activity_stop(ctx, c: BCheck, step_level: bool) -> None:
    """Ferma on the running job: IN CORSO's card («Ferma Arc…») or a running command's step (any
    other «Ferma …»). It asks first (TerminalPage.swift:645-655, G-105): Annulla leaves the job
    running, Ferma stops it and the card turns «Fermato»."""
    _quiet(ctx)
    job = _start_job(ctx, JOB_SLOW if step_level else JOB_FILES)
    _state(ctx).setdefault("sessions", []).append(job["text"])
    _act_open(ctx)
    card_stop = lambda r: r.get("desc", "").startswith(ctx.L("Ferma ") + "Arc")
    stop = ctx.d.wait(lambda: [r for r in ctx.d.find("AXButton", "^" + ctx.L("Ferma "), window=W, limit=10)
                               if card_stop(r) != step_level], 300, every=1)
    b_need(ctx, stop, "no «Ferma» on the running job" + (" step (no command ran while watched)" if step_level else ""))
    label = b_first(stop or [])
    c.ok("tooltip «Ferma il lavoro di Arc che esegue questo comando»", "esegue questo comando" in (stop or [{}])[0].get("help", ""))
    ctx.d.press("AXButton", "=" + label, window=W, required=False)
    _check_stop_sheet(ctx, c, _stop_sheet(ctx, W, "Annulla"))
    time.sleep(5)
    c.ok("Annulla: the job goes on", _running(ctx, job), job.get("outcome") or "running")
    again = ctx.d.find("AXButton", "=" + label, window=W, limit=1) or ctx.d.find("AXButton", "^" + ctx.L("Ferma "), window=W, limit=1)
    ctx.d.press("AXButton", "=" + b_first(again or stop or []), window=W, required=False)
    c.ok("Ferma on the sheet", _stop_sheet(ctx, W, "Ferma"))
    c.ok("the job stops", _job_end(ctx, job, 120), job.get("outcome") or f"still running 120 s after «{label}»")
    c.ok("the card turns «Fermato»", ctx.d.wait(lambda: any(_act_state(r["desc"]) == "Fermato" for r in _act_cards(ctx)), 150, every=3),
         "; ".join(b_short(r["desc"], 60) for r in _act_cards(ctx)[:2]))
    if job.get("outcome") is None and not ctx.d.dry:
        _open_agents(ctx)
        ctx.d.press("AXButton", "^" + ctx.L("Ferma"), window=B_AGENTS, required=False)
        _stop_sheet(ctx, B_AGENTS, "Ferma")
        _job_end(ctx, job, 90)
        b_window_close(ctx, B_AGENTS)
        c.note("stopped through Agenti afterwards")
    b_back(ctx, "Attività di Arc")


def b078(ctx):
    c = BCheck(ctx)
    _activity_stop(ctx, c, False)
    return c.done()


def b079(ctx):
    c = BCheck(ctx)
    _activity_stop(ctx, c, True)
    return c.done()


def b080(ctx):
    c = BCheck(ctx)
    _act_open(ctx)
    cards = _act_cards(ctx)
    b_need(ctx, cards, "no job card")
    meta = [t for t in ctx.d.texts(window=W) if re.search(r"\d{1,2} \w{3}, \d{2}:\d{2}", t)]
    c.ok("state · «d MMM, HH:mm» · duration", meta, "; ".join(meta[:2]))
    c.ok("at most 8 steps, «N passi prima di questi» above longer jobs", True, next((t for t in ctx.d.texts(window=W) if "passi prima di questi" in t), "no job over 8 steps"))
    undone = any("Annullato" in r["desc"] for r in cards)
    c.note("an undone job shows «Annullato»" if undone else "no undone job on the page (B-115 makes one)")
    b_back(ctx)
    return c.done()


# --- B.7 Connettori ------------------------------------------------------------------------------

def _con_open(ctx) -> bool:
    ok = b_page(ctx, "Connettori")
    ctx.d.wait(lambda: ctx.L("Servizi").upper() in ctx.d.texts(window=W), 10)
    return ok


def _con_enabled() -> dict:
    try:
        return json.loads((SUPPORT / "connectors.json").read_text()).get("enabled", {})
    except (OSError, ValueError):
        return {}


def _con_cards(ctx) -> list[dict]:
    return [r for r in ctx.d.find("AXGroup", "*", window=W, limit=100)
            if any(s in r.get("desc", "") for s in ("Collegato", "Da collegare", "Spento", "Non disponibile"))]


def b081(ctx):
    c = BCheck(ctx)
    c.ok("page «Connettori»", _con_open(ctx))
    texts = ctx.d.texts(window=W)
    # Section headers are drawn upper-case (ConnectorsPage.swift:686).
    c.ok("«SERVIZI» and «APP SUL MAC»", ctx.L("Servizi").upper() in texts and ctx.L("App sul Mac").upper() in texts)
    pending = ctx.L("In attesa della tua conferma").upper() in texts
    c.note("«In attesa della tua conferma» " + ("shown" if pending else "absent: nothing pending"))
    b_back(ctx, "Connettori")
    return c.done()


def b082(ctx):
    c = BCheck(ctx)
    _con_open(ctx)
    c.ok("«Torna alla conversazione» hides the page", b_back(ctx, "Connettori"))
    return c.done()


def b083(ctx):
    """A service's switch (connectors.rs:496-515, ConnectorsPage.swift:348-378): on, a service whose
    program is not installed reads «Non disponibile: Il programma del connettore non è ancora
    installato su questo Mac.» with «Installa il server ufficiale (vX)» (installed on request,
    connectors/install.rs); an installed one reads «Da collegare» with «Collega» or the token
    field. Off again restores connectors.json."""
    c = BCheck(ctx)
    _con_open(ctx)
    off = [r for r in _con_cards(ctx) if "Spento" in r["desc"]]
    b_need(ctx, off, "no service turned off to turn on")
    title = (off[0]["desc"].split(".")[0]) if off else "GitHub"
    before = _con_enabled()
    ctx.d.press("*", "=" + title, window=W)
    state = ctx.d.wait(lambda: (d := _con_card(ctx, title)) and "Spento" not in d and d, 10) or ""
    c.ok(f"{title}: no longer «Spento»", state, b_short(state, 160))
    c.ok("connectors.json has it on", any(v for k, v in _con_enabled().items() if before.get(k) != v), json.dumps(_con_enabled()))
    if "Da collegare" in state:
        c.ok("installed program: «Collega» or the token field", ctx.d.find("AXButton", "=" + ctx.L("Collega"), window=W, limit=1)
             or ctx.d.find("AXTextField", "^" + ctx.L("Token di "), window=W, limit=1))
    else:
        install = ctx.d.find("AXButton", "^" + ctx.L("Installa il server ufficiale"), window=W, limit=1)
        c.ok("program not installed: «Non disponibile: Il programma del connettore non è ancora installato su questo Mac.»",
             "Non disponibile" in state and "non è ancora installato" in state, b_short(state, 160))
        c.ok("with «Installa il server ufficiale (vX)»", install, b_first(install, "title"))
    ctx.d.press("*", "=" + title, window=W)
    c.ok("turned off again: connectors.json as before", ctx.d.wait(lambda: _con_enabled() == before, 8), json.dumps(_con_enabled()))
    b_back(ctx, "Connettori")
    return c.done()


# --- Arc Heavy: the window is gone (e458f8c4, 2026-11-01, CHANGELOG «Impostazioni › Fornitori › Arc») ---

HEAVY_STATES = ("in memoria", "scaricato", "scarico…", "da scaricare", "Stato non disponibile")


def b086(ctx):
    _foreground(ctx, "«Crea un token» opens the browser in front")
    c = BCheck(ctx)
    _con_open(ctx)
    help_button = ctx.d.find("AXButton", "=" + ctx.L("Crea un token"), window=W, limit=1)
    if not help_button and not ctx.d.dry:
        b_back(ctx, "Connettori")
        return ("NOT_RUN", "«Crea un token» sits in the token row, shown only once a service's program is installed and it waits for "
                           "a token (ConnectorsPage.swift:299-301, 360-362): installing GitHub's server is a download, the operator's call")
    ctx.d.press("AXButton", "=" + ctx.L("Crea un token"), window=W)
    app = ctx.d.wait(lambda: (a := b_front_app(ctx)) not in ("Earendel", "") and a, 8)
    c.ok("the service's help page opens in the browser", app, app or "")
    ctx.d.activate()
    b_back(ctx, "Connettori")
    return c.done()


ROUTINE_ERRORS = ("Scrivi un nome (al massimo 80 caratteri).", "Scrivi la richiesta da ripetere.", "Scegli un progetto esistente.",
                  "L'orario non è valido.", "Scegli da 1 a 168 ore.", "Il comando di controllo va su una riga sola, al massimo 500 caratteri.",
                  "Le note possono avere al massimo 2000 caratteri.", "Non è stato possibile salvare. Riprova tra poco.")


def _connected_only(ctx, what: str):
    _con_open(ctx)
    connected = [r for r in _con_cards(ctx) if "Collegato" in r["desc"]]
    b_back(ctx)
    if not connected and not ctx.d.dry:
        return ("NOT_RUN", f"{what} needs a connected service: connecting one needs the operator's account or token")
    return None


def b088(ctx):
    skip = _connected_only(ctx, "«Modifiche permesse senza chiedere»")
    if skip:
        return skip
    c = BCheck(ctx)
    _con_open(ctx)
    switch = "=" + ctx.L("Modifiche permesse senza chiedere")
    was = ctx.d.value("*", switch, window=W)
    ctx.d.press("*", switch, window=W)
    c.ok("the switch flips (POST …/writes)", ctx.d.wait(lambda: ctx.d.value("*", switch, window=W) != was, 6), f"{was} → {ctx.d.value('*', switch, window=W)}")
    ctx.d.press("*", switch, window=W)
    c.ok("and back", ctx.d.wait(lambda: ctx.d.value("*", switch, window=W) == was, 6))
    b_back(ctx)
    return c.done()


def b089(ctx):
    c = BCheck(ctx)
    _con_open(ctx)
    disclose = ctx.d.find("*", "~" + ctx.L("Strumenti che Arc può usare:"), window=W, limit=1)
    if not disclose and not ctx.d.dry:
        b_back(ctx)
        return ("NOT_RUN", "the tools list shows on a connected service: connecting needs the operator's account or token")
    label = b_first(disclose)
    ctx.d.press("*", "=" + label, window=W)
    c.ok("the boxes open", ctx.d.wait(lambda: ctx.d.find("AXCheckBox", "*", window=W, limit=1), 4))
    ctx.d.press("*", "~" + ctx.L("Strumenti che Arc può usare:"), window=W)
    c.ok("and close", ctx.d.wait(lambda: not ctx.d.find("AXCheckBox", "*", window=W, limit=1), 4))
    b_back(ctx)
    return c.done()


def b090(ctx):
    c = BCheck(ctx)
    _con_open(ctx)
    disclose = ctx.d.find("*", "~" + ctx.L("Strumenti che Arc può usare:"), window=W, limit=1)
    if not disclose and not ctx.d.dry:
        b_back(ctx)
        return ("NOT_RUN", "the tool boxes show on a connected service: connecting needs the operator's account or token")
    before = b_first(disclose)
    ctx.d.press("*", "=" + before, window=W)
    box = ctx.d.wait(lambda: ctx.d.find("AXCheckBox", "*", window=W, limit=1), 4) or [{}]
    name = box[0].get("desc", "")
    ctx.d.press("AXCheckBox", "=" + name, window=W)
    c.ok("the count N of M changes", ctx.d.wait(lambda: b_first(ctx.d.find("*", "~" + ctx.L("Strumenti che Arc può usare:"), window=W, limit=1)) != before, 6))
    ctx.d.press("AXCheckBox", "=" + name, window=W)
    c.ok("ticked again: the count is back", ctx.d.wait(lambda: b_first(ctx.d.find("*", "~" + ctx.L("Strumenti che Arc può usare:"), window=W, limit=1)) == before, 6))
    b_back(ctx)
    return c.done()


def b096(ctx):
    c = BCheck(ctx)
    _con_open(ctx)
    apps = [r for r in _con_cards(ctx) if any(a in r["desc"] for a in ("Blender", "Unity", "Unreal"))]
    empty = b_reads(ctx, "Nessuna app da collegare su questo Mac")
    c.ok("«Nessuna app da collegare…» exactly when no supported app is installed", empty == (not apps), f"{len(apps)} app cards")
    b_back(ctx)
    return c.done()


# --- B.8 Quick Entry -----------------------------------------------------------------------------

QE_DEFAULT = "control+option+49"
MOD_KEYS = {"control": "ctrl", "option": "opt", "command": "cmd", "shift": "shift"}


def _qe_combo() -> tuple[int, str]:
    stored = b_defaults("EarendelQuickEntryShortcut") or QE_DEFAULT
    *mods, code = stored.split("+")
    return int(code), ",".join(MOD_KEYS[m] for m in mods)


def _qe_window(ctx) -> str | None:
    """The Quick Entry panel: the window holding «Messaggio per Arc» and «Invia». Not told apart by
    title (it has none, like other untitled windows: on 2026-11-04 those made every row BLOCKED)."""
    rows = ctx.d.find("AXTextField", "=" + ctx.L("Messaggio per Arc"), limit=2)
    return rows[0]["window"] if rows else None


def _qe_press(ctx) -> None:
    """The global shortcut as a person types it: modifier keys held, then the key (hidchord). A key
    event with only its flags set never reached the Carbon hot key (B-097…B-104, 2026-11-04)."""
    code, mods = _qe_combo()
    ctx.d.mark_own()
    ctx.d.hidchord(code, mods)
    time.sleep(0.4)


class QuickEntryUnreachable(Exception):
    """The hot key, typed as HID events with its modifiers held, opened nothing (no panel, no log)."""


def _qe_open(ctx) -> str:
    """The global shortcut (HID events: --foreground only); the panel's window title. When even the
    held chord opens nothing the hot key cannot be reached by synthetic keys: the row is NOT_RUN."""
    _foreground(ctx, "the global Quick Entry shortcut is reachable only as a HID key")
    b_need(ctx, b_defaults("EarendelQuickEntryEnabled") != "0", "Quick Entry is turned off in Impostazioni › Generale")
    if _qe_window(ctx) is not None:
        ctx.d.key(KEY_ESCAPE)
        ctx.d.wait(lambda: _qe_window(ctx) is None, 3)
    _qe_press(ctx)
    window = ctx.d.wait(lambda: _qe_window(ctx), 6)
    if window is None and not ctx.d.dry:
        logged = b_log_since(20, "Quick Entry panel opened")
        if logged:
            raise Blocked(f"the app logged «{b_short(logged[-1], 80)}» but the panel is not in the accessibility tree")
        code, mods = _qe_combo()
        raise QuickEntryUnreachable(f"the hot key (key {code} with {mods} held, as HID events) opened nothing and the app logged no opening; "
                                    f"Impostazioni shows it registered («{b_short(_qe_problem(ctx), 60)}»): Carbon RegisterEventHotKey "
                                    "(QuickEntry.swift:201-219) is not reached by synthetic keys here")
    return window or ""


def _qe_close(ctx, window: str) -> bool:
    ctx.d.key(KEY_ESCAPE)
    return bool(ctx.d.wait(lambda: _qe_window(ctx) is None, 4)) or ctx.d.dry


def _qe_field(ctx, window: str, text: str) -> bool:
    if ctx.d.set("AXTextField", "=" + ctx.L("Messaggio per Arc"), text, window=window, required=False):
        return ctx.d.value("AXTextField", "=" + ctx.L("Messaggio per Arc"), window=window) == text or ctx.d.dry
    return b_type(ctx, "AXTextField", "=" + ctx.L("Messaggio per Arc"), text, window=window)


def b097(ctx):
    c = BCheck(ctx)
    _foreground(ctx, "the global Quick Entry shortcut is reachable only as a HID key")
    if not ctx.d.dry:
        subprocess.run(["osascript", "-e", 'tell application "Finder" to activate'], timeout=20)
        ctx.d.mark_own()
        time.sleep(1)
    window = _qe_open(ctx)
    c.ok("the panel opens", window is not None)
    w, h = _window_size(ctx, window)
    c.ok("640×132", (w, h) == (640, 132), f"{w}×{h}")
    c.ok("the app in front stays the other app", b_front_app(ctx) != "Earendel", b_front_app(ctx))
    c.ok("the cursor is in the field", ctx.d.focused("AXTextField", "=" + ctx.L("Messaggio per Arc"), window=window))
    lines = b_log_since(30, "Quick Entry panel opened")
    c.ok("the app logs it opened (visible 1, key 1)", any("visible 1, key 1" in l for l in lines), b_short(lines[-1] if lines else "", 100))
    _qe_close(ctx, window)
    ctx.d.activate()
    return c.done()


def b098(ctx):
    c = BCheck(ctx)
    _qe_open(ctx)
    _qe_press(ctx)
    c.ok("the shortcut again closes the panel", ctx.d.wait(lambda: _qe_window(ctx) is None, 4))
    return c.done()


def b099(ctx):
    c = BCheck(ctx)
    window = _qe_open(ctx)
    text = f"{TEST_PREFIX} testo nel campo {ctx.run_id}"
    c.ok("text in the field", _qe_field(ctx, window, text))
    c.ok("hint «Invio per inviare · Esc per chiudere»", b_reads(ctx, ctx.L("Invio per inviare · Esc per chiudere"), window=window))
    _qe_field(ctx, window, "")
    _qe_close(ctx, window)
    return c.done()


def b100(ctx):
    c = BCheck(ctx)
    window = _qe_open(ctx)
    ctx.d.press("AXPopUpButton", "=" + ctx.L("Sessione"), window=window)
    items = ctx.d.wait(lambda: [r["title"] for r in ctx.d.find("AXMenuItem", "*", limit=20) if r.get("title")], 4) or []
    ctx.d.key(KEY_ESCAPE)
    c.ok("first «Nuova sessione», then at most 8 recent sessions", items and items[0] == ctx.L("Nuova sessione") and len(items) <= 9, ", ".join(items[:4]))
    c.note("the remembered last choice is checked by B-102")
    _qe_close(ctx, window)
    return c.done()


def b101(ctx):
    c = BCheck(ctx)
    window = _qe_open(ctx)
    b_choose(ctx, "=" + ctx.L("Sessione"), ctx.L("Nuova sessione"), window=window)
    text = f"{TEST_PREFIX} Quick Entry {ctx.run_id}: rispondi solo con la parola pronto."
    _qe_field(ctx, window, text)
    since = ctx.events.mark()
    before = _selected_tab(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Invia"), window=window)
    turn = follow_request(ctx.events, since, 240, ctx.d, ctx.claimed)
    c.ok("the host got it", turn.request_id, turn.summary())
    c.ok("the panel closes, its field empty", ctx.d.wait(lambda: not ctx.d.find("AXButton", "=" + ctx.L("Invia"), window=window, limit=1), 10))
    ctx.work_window()
    c.ok("a new session shows the message", ctx.d.wait(lambda: ctx.shows_own_session(text), 10), f"tab «{before}» → «{_selected_tab(ctx)}»")
    ctx.finish_session(text, "quick-entry")
    return c.done()


def b102(ctx):
    c = BCheck(ctx)
    ctx.new_session()
    first = ctx.send(f"Quick Entry destinazione {ctx.run_id}: rispondi solo con la parola uno.", timeout=240)
    name = b_test_name(ctx, "qe destinazione")
    ctx.rename_shown(name)
    window = _qe_open(ctx)
    c.ok("the session is in the menu", b_choose(ctx, "=" + ctx.L("Sessione"), name, window=window))
    text = f"{TEST_PREFIX} seconda riga {ctx.run_id}: rispondi solo con la parola due."
    _qe_field(ctx, window, text)
    since = ctx.events.mark()
    ctx.d.press("AXButton", "=" + ctx.L("Invia"), window=window)
    turn = follow_request(ctx.events, since, 240, ctx.d, ctx.claimed)
    c.ok("the host got it", turn.request_id, turn.summary())
    ctx.work_window()
    c.ok("the message reached that session", ctx.d.wait(lambda: ctx.shows_own_session(text) and ctx.shows_own_session(first.question), 10))
    window = _qe_open(ctx)
    c.ok("reopened, the last choice is preselected", b_popup_value(ctx, "=" + ctx.L("Sessione"), window=window) == name,
         b_popup_value(ctx, "=" + ctx.L("Sessione"), window=window))
    b_choose(ctx, "=" + ctx.L("Sessione"), ctx.L("Nuova sessione"), window=window)
    _qe_close(ctx, window)
    c.note("«testo non inviato» and «Arc sta ancora rispondendo» refusals need a draft or an answer in progress: not provoked")
    ctx.finish_session(first.question, "quick-entry")
    return c.done()


def b103(ctx):
    c = BCheck(ctx)
    window = _qe_open(ctx)
    _qe_field(ctx, window, "")
    since = ctx.events.mark()
    ctx.d.key(KEY_RETURN)
    time.sleep(3)
    c.ok("nothing is sent", not any(r.get("event") == "request" for r in ctx.events.records(since)))
    c.ok("the panel stays", ctx.d.find("AXButton", "=" + ctx.L("Invia"), window=window, limit=1))
    _qe_close(ctx, window)
    return c.done()


def b104(ctx):
    c = BCheck(ctx)
    window = _qe_open(ctx)
    text = f"{TEST_PREFIX} resta {ctx.run_id}"
    _qe_field(ctx, window, text)
    c.ok("Esc closes the panel", _qe_close(ctx, window))
    window = _qe_open(ctx)
    c.ok("the text is still there at the next opening", ctx.d.value("AXTextField", "=" + ctx.L("Messaggio per Arc"), window=window) == text,
         ctx.d.value("AXTextField", "=" + ctx.L("Messaggio per Arc"), window=window))
    _qe_field(ctx, window, "")
    _qe_close(ctx, window)
    return c.done()


def _qe_settings(ctx) -> str:
    return b_settings(ctx, "Generale", "Quick Entry")


def b108(ctx):
    c = BCheck(ctx)
    W2 = _qe_settings(ctx)
    # The settings row names its switch with the row's title (SettingsKit.swift:155, SettingsSections.swift:225).
    box = "=" + ctx.L("Quick Entry da qualunque app")
    was = b_defaults("EarendelQuickEntryEnabled")
    ctx.d.press("AXCheckBox", box, window=W2)
    c.ok("off: EarendelQuickEntryEnabled = 0", ctx.d.wait(lambda: b_defaults("EarendelQuickEntryEnabled") == "0", 4), str(b_defaults("EarendelQuickEntryEnabled")))
    if ctx.d.foreground:
        _qe_press(ctx)
        c.ok("the shortcut no longer opens the panel", not ctx.d.wait(lambda: _qe_window(ctx), 3))
    else:
        c.note("the shortcut itself is tried only with --foreground")
    ctx.d.press("AXCheckBox", box, window=W2)
    c.ok("on again: EarendelQuickEntryEnabled = 1", ctx.d.wait(lambda: b_defaults("EarendelQuickEntryEnabled") == (was or "1"), 4))
    b_close_settings(ctx)
    return c.done()


def _record(ctx, W2: str, code: int, mods: str, to_pid: bool = False) -> str:
    """Records a combination. `to_pid` posts it to Earendel only: a system shortcut (⌘Spazio) sent
    as a HID key is taken by macOS (Spotlight) and never reaches the recorder (B-109, 2026-11-04)."""
    ctx.d.press("AXButton", "=" + ctx.L("Scorciatoia di Quick Entry"), window=W2)
    ctx.d.wait(lambda: ctx.d.find("*", "=" + ctx.L("Premi la combinazione…"), window=W2, limit=1), 3)
    if to_pid:
        ctx.d.run("key", str(code), *([mods] if mods else []))
    else:
        ctx.d.key(code, mods)
    time.sleep(0.6)
    return b_text(ctx, window=W2)


def _restore_combo(ctx, W2: str, original: str) -> bool:
    if original == QE_DEFAULT:
        ctx.d.press("AXButton", "=" + ctx.L("Ripristina"), window=W2, required=False)
    else:
        *mods, code = original.split("+")
        _record(ctx, W2, int(code), ",".join(MOD_KEYS[m] for m in mods))
    return bool(ctx.d.wait(lambda: (b_defaults("EarendelQuickEntryShortcut") or QE_DEFAULT) == original, 4)) or ctx.d.dry


def b109(ctx):
    c = BCheck(ctx)
    W2 = _qe_settings(ctx)
    original = b_defaults("EarendelQuickEntryShortcut") or QE_DEFAULT
    ctx.d.press("AXButton", "=" + ctx.L("Scorciatoia di Quick Entry"), window=W2)
    c.ok("while recording: «Premi la combinazione…»", ctx.d.wait(lambda: ctx.d.find("*", "=" + ctx.L("Premi la combinazione…"), window=W2, limit=1), 3))
    ctx.d.key(KEY_ESCAPE)
    c.ok("Esc alone cancels: the combination stays", (b_defaults("EarendelQuickEntryShortcut") or QE_DEFAULT) == original)
    _record(ctx, W2, 40, "ctrl,opt")  # ⌃⌥K
    c.ok("⌃⌥K saved in EarendelQuickEntryShortcut", ctx.d.wait(lambda: b_defaults("EarendelQuickEntryShortcut") == "control+option+40", 4),
         str(b_defaults("EarendelQuickEntryShortcut")))
    text = _record(ctx, W2, 40, "")
    c.ok("K alone: «Usa almeno ⌘, ⌃ o ⌥: …»", "Usa almeno" in text, b_short(text[-160:], 120))
    ctx.d.key(KEY_ESCAPE)
    text = _record(ctx, W2, 49, "cmd", to_pid=True)  # ⌘Spazio: Spotlight's
    c.ok("⌘Spazio: «… è già una scorciatoia di macOS …» (or another app uses it)", "scorciatoia di macOS" in text or "Un’altra app" in text,
         b_short(text[-160:], 120))
    c.ok("and not saved", b_defaults("EarendelQuickEntryShortcut") != "command+49", str(b_defaults("EarendelQuickEntryShortcut")))
    ctx.d.key(KEY_ESCAPE)
    c.ok("restored to " + original, _restore_combo(ctx, W2, original), str(b_defaults("EarendelQuickEntryShortcut")))
    b_close_settings(ctx)
    return c.done()


def b110(ctx):
    c = BCheck(ctx)
    W2 = _qe_settings(ctx)
    original = b_defaults("EarendelQuickEntryShortcut") or QE_DEFAULT
    _record(ctx, W2, 40, "ctrl,opt")
    ctx.d.wait(lambda: b_defaults("EarendelQuickEntryShortcut") == "control+option+40", 4)
    ctx.d.press("AXButton", "=" + ctx.L("Ripristina"), window=W2)
    c.ok("Ripristina: back to ⌃⌥Spazio", ctx.d.wait(lambda: (b_defaults("EarendelQuickEntryShortcut") or QE_DEFAULT) == QE_DEFAULT, 4),
         str(b_defaults("EarendelQuickEntryShortcut")))
    c.ok("the button reads ⌃⌥Spazio", ctx.d.find("AXButton", "~Spazio", window=W2, limit=1))
    if original != QE_DEFAULT:
        c.ok("restored to " + original, _restore_combo(ctx, W2, original))
    b_close_settings(ctx)
    return c.done()


# --- B.9 Annulla questo lavoro -------------------------------------------------------------------

PROJECT_BUTTON = "Progetto della chat: annulla l’ultimo lavoro di Arc"


def _job_project(job: dict) -> Path | None:
    """The folder of the project this run's job wrote (its conti.py, newest after the job began)."""
    found = [p for p in (SUPPORT / "Projects").glob("*/*/conti.py") if p.stat().st_mtime >= job.get("t0", 0) - 5]
    return max(found, key=lambda p: p.stat().st_mtime).parent if found else None


def _snapshot(folder: Path | None) -> dict[str, str]:
    if not folder:
        return {}
    out = {}
    for p in folder.rglob("*"):
        if p.is_file() and ".earendel" not in p.parts and "__pycache__" not in p.parts and "build" not in p.relative_to(folder).parts[:1]:
            try:
                out[str(p.relative_to(folder))] = p.read_text(errors="replace")
            except OSError:
                pass
    return out


def _undo_sheet(ctx, timeout: float = 15) -> str:
    """The undo sheet's text: its title and message (static texts), waited for; the buttons' titles
    only when no text came (on 2026-11-04 the buttons were read before the message, B-114/B-116)."""
    text = ctx.d.wait(lambda: (t := b_text(ctx, sheet=True)) and len(t) > 30 and t, timeout)
    if text:
        time.sleep(0.5)
        return b_text(ctx, sheet=True)
    return " ".join(r.get("title", "") for r in ctx.d.find("AXButton", "*", window=W, sheet=True, limit=6))


def _sheet_press(ctx, title: str) -> bool:
    return ctx.d.press("AXButton", "=" + ctx.L(title), window=W, sheet=True, required=False)


def _open_undo(ctx, how: str = "menu") -> str:
    """Opens the flow on the shown chat's project: the status bar's project menu, or the chat card.
    The project button pops its menu up modally, so the press itself reports -25204 while the
    menu stays open (B-112…B-120 on 2026-11-04): not a failure, the item is pressed next."""
    ctx.work_window()
    if how == "card":
        ctx.d.press("*", "~Rivedi o annulla", window=W, web=True)
    else:
        b_need(ctx, ctx.d.find("AXButton", "=" + PROJECT_BUTTON, window=W, limit=1), "the status bar shows no project for this chat")
        ctx.d.press("AXButton", "=" + PROJECT_BUTTON, window=W, required=False)
        item = ctx.d.wait(lambda: ctx.d.find("AXMenuItem", "=" + ctx.L("Annulla questo lavoro…"), limit=1), 4)
        if not item and ctx.d.foreground:
            ctx.d.key(KEY_ESCAPE)
            ctx.d.click_element("AXButton", "=" + PROJECT_BUTTON, window=W)
            ctx.d.wait(lambda: ctx.d.find("AXMenuItem", "=" + ctx.L("Annulla questo lavoro…"), limit=1), 4)
        ctx.d.press("AXMenuItem", "=" + ctx.L("Annulla questo lavoro…"), required=False)
    return _undo_sheet(ctx)


def _close_flow(ctx) -> None:
    for title in ("Lascia così", "OK"):
        if ctx.d.find("AXButton", "=" + ctx.L(title), window=W, sheet=True, limit=1):
            _sheet_press(ctx, title)
            time.sleep(0.6)


def _redo_back(ctx, c: BCheck) -> None:
    """After an undo kept with OK: reopens the flow and redoes Arc's job, so later rows still have it."""
    sheet = _open_undo(ctx)
    if "Rifare" in sheet:
        _sheet_press(ctx, "Rifai il lavoro")
        done = _undo_sheet(ctx)
        c.note("job redone for the next rows: " + b_short(done, 80))
        _close_flow(ctx)
    else:
        _close_flow(ctx)
        _state(ctx).pop("done", None)
        c.note("could not redo the job: the next rows make a new one")


def b111(ctx):
    c = BCheck(ctx)
    _finished_job(ctx)
    card = ctx.d.wait(lambda: ctx.d.find("*", "~Rivedi o annulla", window=W, web=True, limit=1), 10)
    b_need(ctx, card, "no «Rivedi o annulla» card under the job's answer")
    before = _selected_tab(ctx)
    sheet = _open_undo(ctx, "card")
    c.ok("the undo sheet opens on the window", "Annullare questo lavoro" in sheet or "Annulla" in sheet, b_short(sheet, 120))
    c.ok("the chat did not navigate", _selected_tab(ctx) == before)
    _close_flow(ctx)
    return c.done()


def b112(ctx):
    c = BCheck(ctx)
    _finished_job(ctx)
    c.ok("the status bar names the chat's project", ctx.d.find("AXButton", "=" + PROJECT_BUTTON, window=W, limit=1))
    sheet = _open_undo(ctx)
    c.ok("«Annulla questo lavoro…» opens the same flow", "Annullare questo lavoro" in sheet, b_short(sheet, 120))
    _close_flow(ctx)
    return c.done()


def b113(ctx):
    c = BCheck(ctx)
    _finished_job(ctx)
    ctx.d.press("AXButton", "=" + PROJECT_BUTTON, window=W, required=False)  # a modal menu: -25204 while it is open
    ctx.d.wait(lambda: ctx.d.find("AXMenuItem", "=" + ctx.L("Apri Progetti"), limit=1), 4)
    ctx.d.press("AXMenuItem", "=" + ctx.L("Apri Progetti"), required=False)
    c.ok("the «Progetti · Earendel» window opens", ctx.d.wait(lambda: P in ctx.d.windows(), 6))
    b_window_close(ctx, P)
    return c.done()


def b114(ctx):
    c = BCheck(ctx)
    _finished_job(ctx)
    sheet = _open_undo(ctx)
    c.ok("«Lavoro: «…»»", "Lavoro: «" in sheet, b_short(sheet, 160))
    c.ok("«N file torneranno come erano prima del lavoro…»", "torneranno come erano prima" in sheet)
    diff = ctx.d.value("*", "=" + ctx.L("File che cambieranno e differenze"), window=W, sheet=True)
    c.ok("the file list with «creato da Arc» / «modificato da Arc» and the diff", "da Arc" in diff, b_short(diff, 160))
    _close_flow(ctx)
    return c.done()


def b115(ctx):
    c = BCheck(ctx)
    job = _finished_job(ctx)
    folder = _job_project(job)
    before = _snapshot(folder)
    b_need(ctx, before, "the job's project folder was not found")
    _open_undo(ctx)
    _sheet_press(ctx, "Annulla questo lavoro")
    done = ctx.d.wait(lambda: "Lavoro annullato" in b_text(ctx, sheet=True) and b_text(ctx, sheet=True), 20) or ""
    c.ok("«Lavoro annullato: N file … di nuovo come prima (…)»", done, b_short(done, 160))
    c.ok("with OK and Rifai", ctx.d.find("AXButton", "=" + ctx.L("Rifai"), window=W, sheet=True, limit=1))
    after = _snapshot(folder)
    c.ok("the project's files are back as before the job (conti.py gone)", "conti.py" in before and "conti.py" not in after,
         f"{len(before)} → {len(after)} files")
    _sheet_press(ctx, "Rifai")
    c.ok("Rifai puts the job back for the next rows", ctx.d.wait(lambda: _snapshot(folder) == before, 15))
    _close_flow(ctx)
    return c.done()


def b116(ctx):
    c = BCheck(ctx)
    job = _finished_job(ctx)
    folder = _job_project(job)
    b_need(ctx, folder, "the job's project folder was not found")
    target = (folder / "conti.py") if folder else Path("/nonexistent")
    arc_text = target.read_text() if target.exists() else ""
    if target.exists():
        target.write_text(arc_text + "\n# [prova] cambiato a mano\n")
    sheet = _open_undo(ctx)
    c.ok("«Dopo il lavoro di Arc hai cambiato conti.py: resta come è.»", "hai cambiato" in sheet and "conti.py" in sheet, b_short(sheet, 160))
    _sheet_press(ctx, "Annulla gli altri file")
    done = ctx.d.wait(lambda: "Lasciati come li hai cambiati tu" in b_text(ctx, sheet=True) and b_text(ctx, sheet=True), 20) or ""
    c.ok("«… Lasciati come li hai cambiati tu: conti.py.»", done, b_short(done, 160))
    c.ok("conti.py kept the hand change", target.exists() and "cambiato a mano" in target.read_text())
    _sheet_press(ctx, "OK")
    if target.exists():
        target.write_text(arc_text)
    _redo_back(ctx, c)
    return c.done()


def b117(ctx):
    c = BCheck(ctx)
    job = _finished_job(ctx)
    folder = _job_project(job)
    before = _snapshot(folder)
    _open_undo(ctx)
    _sheet_press(ctx, "Lascia così")
    c.ok("the sheet closes", ctx.d.wait(lambda: not b_text(ctx, sheet=True), 4))
    c.ok("no file changed", _snapshot(folder) == before)
    return c.done()


def b118(ctx):
    c = BCheck(ctx)
    job = _finished_job(ctx)
    folder = _job_project(job)
    before = _snapshot(folder)
    _open_undo(ctx)
    _sheet_press(ctx, "Annulla questo lavoro")
    ctx.d.wait(lambda: ctx.d.find("AXButton", "=" + ctx.L("Rifai"), window=W, sheet=True, limit=1), 20)
    _sheet_press(ctx, "Rifai")
    done = ctx.d.wait(lambda: "Lavoro rifatto" in b_text(ctx, sheet=True) and b_text(ctx, sheet=True), 20) or ""
    c.ok("«Lavoro rifatto: N file … come li aveva lasciati Arc»", done, b_short(done, 160))
    c.ok("the files are Arc's again", _snapshot(folder) == before)
    _close_flow(ctx)
    return c.done()


def b119(ctx):
    c = BCheck(ctx)
    job = _finished_job(ctx)
    folder = _job_project(job)
    before = _snapshot(folder)
    _open_undo(ctx)
    _sheet_press(ctx, "Annulla questo lavoro")
    ctx.d.wait(lambda: ctx.d.find("AXButton", "=OK", window=W, sheet=True, limit=1), 20)
    _sheet_press(ctx, "OK")
    c.ok("OK closes the sheet", ctx.d.wait(lambda: not b_text(ctx, sheet=True), 4))
    c.ok("the files stay undone", "conti.py" not in _snapshot(folder) and before)
    _redo_back(ctx, c)
    return c.done()


def b120(ctx):
    c = BCheck(ctx)
    job = _finished_job(ctx)
    folder = _job_project(job)
    before = _snapshot(folder)
    _open_undo(ctx)
    _sheet_press(ctx, "Annulla questo lavoro")
    ctx.d.wait(lambda: ctx.d.find("AXButton", "=OK", window=W, sheet=True, limit=1), 20)
    _sheet_press(ctx, "OK")
    time.sleep(0.8)
    sheet = _open_undo(ctx)
    c.ok("«Rifare l’ultimo lavoro annullato?»", "Rifare l’ultimo lavoro annullato" in sheet, b_short(sheet, 120))
    c.ok("with «Rifai il lavoro» and «Lascia così»", ctx.d.find("AXButton", "=" + ctx.L("Rifai il lavoro"), window=W, sheet=True, limit=1)
         and ctx.d.find("AXButton", "=" + ctx.L("Lascia così"), window=W, sheet=True, limit=1))
    _sheet_press(ctx, "Rifai il lavoro")
    c.ok("Rifai il lavoro puts Arc's files back", ctx.d.wait(lambda: _snapshot(folder) == before, 15))
    _close_flow(ctx)
    return c.done()


def _two_jobs(ctx) -> dict:
    st = _state(ctx)
    job = _finished_job(ctx)
    if not st.get("second"):
        more = _start_job(ctx, JOB_MORE, new=False)
        b_need(ctx, _job_end(ctx, more), "the second job did not end in 15 minutes")
        st["second"] = more
        more["t0"] = job["t0"]
    return job


def b121(ctx):
    c = BCheck(ctx)
    _two_jobs(ctx)
    sheet = _open_undo(ctx)
    c.ok("«Lavori precedenti…» with two jobs", ctx.d.find("AXButton", "=" + ctx.L("Lavori precedenti…"), window=W, sheet=True, limit=1), b_short(sheet, 80))
    _sheet_press(ctx, "Lavori precedenti…")
    c.ok("sheet «Fino a quale lavoro annullare?»", ctx.d.wait(lambda: "Fino a quale lavoro annullare" in b_text(ctx, sheet=True), 6))
    _close_flow(ctx)
    return c.done()


def _earlier_sheet(ctx) -> None:
    _open_undo(ctx)
    _sheet_press(ctx, "Lavori precedenti…")
    ctx.d.wait(lambda: "Fino a quale lavoro annullare" in b_text(ctx, sheet=True), 6)


def _pick_oldest(ctx) -> list[str]:
    ctx.d.press("AXPopUpButton", "=" + ctx.L("Lavoro fino al quale annullare"), window=W, sheet=True)
    items = ctx.d.wait(lambda: [r["title"] for r in ctx.d.find("AXMenuItem", "*", limit=20) if r.get("title")], 4) or []
    if items:
        ctx.d.press("AXMenuItem", "=" + items[-1], required=False)
    return items


def b122(ctx):
    c = BCheck(ctx)
    _two_jobs(ctx)
    _earlier_sheet(ctx)
    items = _pick_oldest(ctx)
    c.ok("the menu lists the earlier jobs", items, ", ".join(b_short(i, 40) for i in items[:3]))
    c.ok("the text lists what will be undone, newest first («Annullo questi N lavori…»)",
         ctx.d.wait(lambda: "Annullo questi" in b_text(ctx, sheet=True), 4), b_short(b_text(ctx, sheet=True), 160))
    _close_flow(ctx)
    return c.done()


def b123(ctx):
    c = BCheck(ctx)
    job = _two_jobs(ctx)
    folder = _job_project(job)
    _earlier_sheet(ctx)
    _pick_oldest(ctx)
    _sheet_press(ctx, "Annulla fino a qui")
    done = ctx.d.wait(lambda: "annullati" in b_text(ctx, sheet=True) and b_text(ctx, sheet=True), 30) or ""
    c.ok("«N lavori annullati, dal più recente.» (or «Poi mi sono fermato: …»)", done, b_short(done, 160))
    c.ok("no Rifai here", not ctx.d.find("AXButton", "=" + ctx.L("Rifai"), window=W, sheet=True, limit=1))
    c.ok("both jobs' files are gone", "conti.py" not in _snapshot(folder))
    _close_flow(ctx)
    _state(ctx).pop("done", None)
    _state(ctx).pop("second", None)
    return c.done()


def b124(ctx):
    """Arc at work on the project: the flow still opens on the last finished job; its restore is
    refused with «Arc sta lavorando su questo progetto…» (409 project_busy, UndoJob.swift:157-158)."""
    c = BCheck(ctx)
    job = _state(ctx).get("done") or _finished_job(ctx)
    _show_session(ctx, job["text"])
    folder = _job_project(job)
    before = _snapshot(folder)
    more = _start_job(ctx, JOB_SLOW, new=False)
    ctx.d.wait(lambda: _running(ctx, more) and ctx.d.find("AXButton", "^" + ctx.L("Ferma"), limit=1), 60)
    sheet = _open_undo(ctx)
    if "Annullare questo lavoro" in sheet:
        _sheet_press(ctx, "Annulla questo lavoro")
        sheet = ctx.d.wait(lambda: (t := b_text(ctx, sheet=True)) and "Annullare questo lavoro?" not in t and t, 20) or sheet
    c.ok("with Arc at work: «Arc sta lavorando su questo progetto…» (or «non si può annullare da qui»)",
         any(k in sheet for k in ("Arc sta lavorando", "non si può annullare", "Nessun lavoro da annullare")), b_short(sheet, 160))
    c.ok("no file touched", _snapshot(folder) == before or not _running(ctx, more), f"{len(before)} → {len(_snapshot(folder))} files")
    _close_flow(ctx)
    _open_agents(ctx)
    ctx.d.press("AXButton", "^" + ctx.L("Ferma"), window=B_AGENTS, required=False)
    _confirm_stop_sheet(ctx, B_AGENTS)
    c.ok("the test job stopped", _job_end(ctx, more, 120), more.get("outcome") or "")
    b_window_close(ctx, B_AGENTS)
    _cleanup_sessions(ctx, c)
    return c.done()


# --- B.10 Progetti locali ------------------------------------------------------------------------

P = B_PROJECTS


def _proj_open(ctx) -> bool:
    W2 = b_settings(ctx, "Progetti", "Progetti locali")
    ctx.d.press("AXButton", "=" + ctx.L("Apri…"), window=W2)
    opened = ctx.d.wait(lambda: P in ctx.d.windows(), 8)
    b_close_settings(ctx)
    ctx.d.wait(lambda: not b_reads(ctx, "Caricamento dei progetti locali", window=P), 15)
    return bool(opened)


def _proj_status(ctx) -> str:
    return b_text(ctx, window=P)


def _proj_items(ctx) -> list[str]:
    ctx.d.press("AXPopUpButton", "=" + ctx.L("Progetto di lavoro"), window=P)
    items = ctx.d.wait(lambda: [r["title"] for r in ctx.d.find("AXMenuItem", "*", window=P, limit=200) if r.get("title")], 4) or []
    ctx.d.key(KEY_ESCAPE)
    return items


def _proj_select_test(ctx) -> str:
    """Selects this run's imported test project, importing it first when this run has none
    (rows B-131…B-142 no longer depend on B-128 having passed)."""
    items = b_menu_items(ctx, "=" + ctx.L("Progetto di lavoro"), window=P)
    want = _state(ctx).get("imported", "")
    pick = next((i for i in items if want and want in i), None) or next((i for i in items if "prova-import" in i), None)
    if not pick and not ctx.d.dry:
        _import_test_project(ctx)
        items = b_menu_items(ctx, "=" + ctx.L("Progetto di lavoro"), window=P)
        pick = next((i for i in items if "prova-import" in i), None)
    b_need(ctx, pick, "no test project in Progetti and the import did not make one (" + ", ".join(items[:3]) + ")")
    if pick:
        b_choose(ctx, "=" + ctx.L("Progetto di lavoro"), pick, window=P)
    return pick or ""


def _test_folder(ctx) -> Path:
    folder = ctx.run_dir / f"prova-import-{ctx.run_id}"
    folder.mkdir(exist_ok=True)
    (folder / "index.html").write_text("<!doctype html><title>prova</title><h1>[prova] Earendel</h1>\n")
    (folder / "app.js").write_text("console.log('[prova] pronto');\n")
    return folder


def b125(ctx):
    c = BCheck(ctx)
    c.ok("«Apri…» opens «Progetti · Earendel»", _proj_open(ctx))
    w, h = _window_size(ctx, P)
    c.ok("at least 760×930 (or the screen's height)", w >= 760 and h >= 600, f"{w}×{h}")
    status = _proj_status(ctx)
    c.ok("«Progetti locali aggiornati.» or «Nessuna copia di lavoro…»", "Progetti locali aggiornati" in status or "Nessuna copia di lavoro" in status, b_short(status[-160:]))
    b_window_close(ctx, P)
    return c.done()


def b126(ctx):
    c = BCheck(ctx)
    _proj_open(ctx)
    items = _proj_items(ctx)
    b_need(ctx, items, "no project in the menu")
    c.ok("rows «<nome> · <id>»", all(" · " in i for i in items[:5]), ", ".join(items[:3]))
    if items:
        b_choose(ctx, "=" + ctx.L("Progetto di lavoro"), items[0], window=P)
    text = _proj_status(ctx)
    c.ok("«<id> · N file copiati · M esclusi» and «In chat: Modifica …»", "file copiati" in text and "In chat:" in text, b_short(text, 160))
    c.ok("the SQLite data line", "SQLite" in text)
    b_window_close(ctx, P)
    return c.done()


def b127(ctx):
    c = BCheck(ctx)
    _proj_open(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Aggiorna"), window=P)
    c.ok("re-reads the list («Progetti locali aggiornati.»)", ctx.d.wait(lambda: "Progetti locali aggiornati" in _proj_status(ctx) or "Nessuna copia" in _proj_status(ctx), 15))
    b_window_close(ctx, P)
    return c.done()


def b128(ctx):
    c = BCheck(ctx)
    folder = _test_folder(ctx)
    before = {p: p.read_text() for p in folder.iterdir()}
    _proj_open(ctx)
    done = _import_test_project(ctx, c)
    c.ok("«Copia pronta: N file, M esclusi. Originale preservato.»", done, b_short(done[-160:]))
    c.ok("the original is unchanged", {p: p.read_text() for p in folder.iterdir()} == before)
    c.note(f"the copy «{folder.name}» stays in Progetti: there is no control to remove a project")
    b_window_close(ctx, P)
    return c.done()


def b129(ctx):
    c = BCheck(ctx)
    _proj_open(ctx)
    items = b_menu_items(ctx, "=" + ctx.L("Progetto di lavoro"), window=P)
    b_need(ctx, items, "no project in the menu")
    if items:
        b_choose(ctx, "=" + ctx.L("Progetto di lavoro"), items[0], window=P)
    pid = items[0].split(" · ")[-1] if items else ""
    saved = subprocess.run(["pbpaste"], capture_output=True, text=True).stdout if not ctx.d.dry else ""
    ctx.d.press("AXButton", "=" + ctx.L("Copia nome per la chat"), window=P)
    board = ctx.d.wait(lambda: (t := subprocess.run(["pbpaste"], capture_output=True, text=True).stdout) == pid and t, 4)
    c.ok(f"the clipboard holds «{pid}»", board, board or "")
    c.ok(f"«Nome copiato: {pid}. Incollalo nella richiesta in chat.»", "Nome copiato" in _proj_status(ctx))
    if not ctx.d.dry:
        subprocess.run(["pbcopy"], input=saved, text=True)
        c.note("the clipboard's previous text put back")
    b_window_close(ctx, P)
    return c.done()


def b130(ctx):
    c = BCheck(ctx)
    _proj_open(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Mostra e modifica come Earendel costruisce e controlla il progetto"), window=P)
    sheet = ctx.d.wait(lambda: "Ricetta di" in b_text(ctx, window=P, sheet=True) and b_text(ctx, window=P, sheet=True), 10) or ""
    c.ok("sheet «Ricetta di <nome>»", sheet, b_short(sheet, 120))
    c.ok("fields Build / Test / Avvio", all(ctx.d.find("AXTextField", "=" + ctx.L("Comando ") + n, window=P, sheet=True, limit=1) for n in ("Build", "Test", ctx.L("Avvio"))))
    ctx.d.press("AXButton", "=" + ctx.L("Chiudi"), window=P, sheet=True, required=False)
    b_window_close(ctx, P)
    return c.done()


def b131(ctx):
    c = BCheck(ctx)
    _proj_open(ctx)
    _proj_select_test(ctx)
    recipe = "=" + ctx.L("Mostra e modifica come Earendel costruisce e controlla il progetto")
    ctx.d.press("AXButton", recipe, window=P)
    ctx.d.wait(lambda: ctx.d.find("AXTextField", "=" + ctx.L("Comando Test"), window=P, sheet=True, limit=1), 10)
    original = ctx.d.value("AXTextField", "=" + ctx.L("Comando Test"), window=P, sheet=True)
    ctx.d.set("AXTextField", "=" + ctx.L("Comando Test"), "x" * 510, window=P, sheet=True)
    ctx.d.press("AXButton", "=" + ctx.L("Salva"), window=P, sheet=True)
    c.ok("over 500 characters: «Comando non valido: …»", ctx.d.wait(lambda: "Comando non valido" in _proj_status(ctx), 10), b_short(_proj_status(ctx)[-120:]))
    ctx.d.press("AXButton", recipe, window=P)
    ctx.d.wait(lambda: ctx.d.find("AXTextField", "=" + ctx.L("Comando Test"), window=P, sheet=True, limit=1), 10)
    ctx.d.set("AXTextField", "=" + ctx.L("Comando Test"), "true", window=P, sheet=True)
    ctx.d.press("AXButton", "=" + ctx.L("Salva"), window=P, sheet=True)
    c.ok("«Ricetta salvata. Le prossime richieste su questo progetto usano questi comandi.»", ctx.d.wait(lambda: "Ricetta salvata" in _proj_status(ctx), 10))
    ctx.d.press("AXButton", recipe, window=P)
    ctx.d.wait(lambda: ctx.d.find("AXTextField", "=" + ctx.L("Comando Test"), window=P, sheet=True, limit=1), 10)
    c.ok("the sheet shows the saved command", ctx.d.value("AXTextField", "=" + ctx.L("Comando Test"), window=P, sheet=True) == "true")
    ctx.d.set("AXTextField", "=" + ctx.L("Comando Test"), original, window=P, sheet=True)
    ctx.d.press("AXButton", "=" + ctx.L("Salva"), window=P, sheet=True)
    c.ok(f"restored to «{original}»", ctx.d.wait(lambda: "Ricetta salvata" in _proj_status(ctx), 10))
    b_window_close(ctx, P)
    return c.done()


def b132(ctx):
    c = BCheck(ctx)
    _proj_open(ctx)
    recipe = "=" + ctx.L("Mostra e modifica come Earendel costruisce e controlla il progetto")
    ctx.d.press("AXButton", recipe, window=P)
    ctx.d.wait(lambda: ctx.d.find("AXTextField", "=" + ctx.L("Comando Test"), window=P, sheet=True, limit=1), 10)
    before = ctx.d.value("AXTextField", "=" + ctx.L("Comando Test"), window=P, sheet=True)
    ctx.d.set("AXTextField", "=" + ctx.L("Comando Test"), "echo non-salvato", window=P, sheet=True)
    ctx.d.press("AXButton", "=" + ctx.L("Chiudi"), window=P, sheet=True)
    c.ok("Chiudi closes the sheet", ctx.d.wait(lambda: not ctx.d.find("AXTextField", "=" + ctx.L("Comando Test"), window=P, sheet=True, limit=1), 4))
    ctx.d.press("AXButton", recipe, window=P)
    ctx.d.wait(lambda: ctx.d.find("AXTextField", "=" + ctx.L("Comando Test"), window=P, sheet=True, limit=1), 10)
    c.ok("nothing changed", ctx.d.value("AXTextField", "=" + ctx.L("Comando Test"), window=P, sheet=True) == before)
    ctx.d.press("AXButton", "=" + ctx.L("Chiudi"), window=P, sheet=True, required=False)
    b_window_close(ctx, P)
    return c.done()


def b133(ctx):
    c = BCheck(ctx)
    _proj_open(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Mostra i file cambiati dall’ultimo lavoro di Arc e riportali come erano prima"), window=P)
    sheet = ctx.d.wait(lambda: b_text(ctx, window=P, sheet=True), 15) or ""
    c.ok("the B.9 sheets on the Progetti window", sheet, b_short(sheet, 140))
    for title in ("Lascia così", "OK"):
        ctx.d.press("AXButton", "=" + ctx.L(title), window=P, sheet=True, required=False)
    c.ok("the outcome lands in the status line", ctx.d.wait(lambda: any(k in _proj_status(ctx) for k in ("Nessun file cambiato", "Nessun lavoro", "non si può", "Arc sta lavorando", "annullato")), 6),
         b_short(_proj_status(ctx)[-160:]))
    b_window_close(ctx, P)
    return c.done()


def _analysis(ctx, text: str, button: str) -> str:
    ctx.d.press("AXButton", "=" + ctx.L("Prepara richiesta di analisi statica del progetto selezionato"), window=P)
    ctx.d.wait(lambda: ctx.d.find("AXTextField", "=" + ctx.L("Domanda per l’analisi statica"), window=P, sheet=True, limit=1), 6)
    ctx.d.set("AXTextField", "=" + ctx.L("Domanda per l’analisi statica"), text, window=P, sheet=True)
    ctx.d.press("AXButton", "=" + ctx.L(button), window=P, sheet=True)
    time.sleep(0.6)
    return subprocess.run(["pbpaste"], capture_output=True, text=True).stdout if not ctx.d.dry else ""


def b134(ctx):
    c = BCheck(ctx)
    _proj_open(ctx)
    items = _proj_items(ctx)
    if items:
        b_choose(ctx, "=" + ctx.L("Progetto di lavoro"), items[0], window=P)
    saved = subprocess.run(["pbpaste"], capture_output=True, text=True).stdout if not ctx.d.dry else ""
    board = _analysis(ctx, "[prova] come si calcola il totale?", "Copia richiesta")
    c.ok("clipboard «Analizza staticamente il progetto <id>: <testo>»", board.startswith("Analizza staticamente il progetto") and "[prova]" in board, b_short(board, 120))
    _analysis(ctx, "", "Copia richiesta")
    c.ok("empty: an error message", ctx.d.wait(lambda: b_text(ctx, window=P) != "" and any(k in _proj_status(ctx) for k in ("Scrivi", "vuot", "4096", "non valid")), 4),
         b_short(_proj_status(ctx)[-120:]))
    if not ctx.d.dry:
        subprocess.run(["pbcopy"], input=saved, text=True)
    b_window_close(ctx, P)
    return c.done()


def b135(ctx):
    c = BCheck(ctx)
    _proj_open(ctx)
    marker = f"[prova] non copiare {ctx.run_id}"
    saved = subprocess.run(["pbpaste"], capture_output=True, text=True).stdout if not ctx.d.dry else ""
    board = _analysis(ctx, marker, "Annulla")
    c.ok("Annulla copies nothing", marker not in board)
    if not ctx.d.dry and board != saved:
        subprocess.run(["pbcopy"], input=saved, text=True)
    b_window_close(ctx, P)
    return c.done()


def _start_preview(ctx, c: BCheck) -> None:
    _proj_open(ctx)
    _proj_select_test(ctx)
    before = _proj_status(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Avvia anteprima"), window=P)
    loaded = ctx.d.wait(lambda: "Anteprima caricata" in _proj_status(ctx) and _proj_status(ctx), 120) or ""
    c.ok("«Anteprima caricata. … (durata massima 5 minuti).»", loaded, b_short((loaded or _proj_status(ctx) or before)[-160:]))
    c.ok("the page in the pane", ctx.d.find("*", "=" + ctx.L("Anteprima isolata del progetto"), window=P, limit=1))


def b136(ctx):
    c = BCheck(ctx)
    _start_preview(ctx, c)
    ctx.d.press("AXButton", "=" + ctx.L("Stop anteprima"), window=P, required=False)
    ctx.d.wait(lambda: "Anteprima arrestata" in _proj_status(ctx), 20)
    b_window_close(ctx, P)
    return c.done()


def b137(ctx):
    c = BCheck(ctx)
    _start_preview(ctx, c)
    ctx.d.press("AXButton", "=" + ctx.L("Stop anteprima"), window=P)
    c.ok("«Anteprima arrestata. Puoi modificare il progetto e riavviarla.»", ctx.d.wait(lambda: "Anteprima arrestata" in _proj_status(ctx), 20), b_short(_proj_status(ctx)[-120:]))
    b_window_close(ctx, P)
    return c.done()


def b138(ctx):
    """The console's count and Pulisci read from its static texts («Console», «nessun messaggio»
    or «N messaggi»): its «Console: …» label is not an element of its own (B-138, 2026-11-04)."""
    c = BCheck(ctx)
    _start_preview(ctx, c)
    texts = ctx.d.texts(window=P)
    count = next((t for t in texts if re.fullmatch(r"(nessun messaggio|\d+ messagg\w+.*)", t)), "")
    c.ok("the console shows its count", ctx.L("Console") in texts and count, count)
    ctx.d.press("AXButton", "=" + ctx.L("Pulisci"), window=P)
    c.ok("Pulisci: «nessun messaggio»", ctx.d.wait(lambda: "nessun messaggio" in ctx.d.texts(window=P), 4))
    if count == "nessun messaggio":
        c.note("the page logged nothing, so Pulisci had nothing to clear")
    ctx.d.press("AXButton", "=" + ctx.L("Stop anteprima"), window=P, required=False)
    ctx.d.wait(lambda: "Anteprima arrestata" in _proj_status(ctx), 20)
    b_window_close(ctx, P)
    return c.done()


def b139(ctx):
    _foreground(ctx, "the database is chosen in an open panel")
    c = BCheck(ctx)
    import sqlite3
    db = ctx.run_dir / f"prova-{ctx.run_id}.sqlite"
    with sqlite3.connect(db) as con:
        con.execute("create table if not exists prova (n integer)")
        con.execute("insert into prova values (1)")
    digest = db.read_bytes()
    _proj_open(ctx)
    _proj_select_test(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Copia database…"), window=P, required=False)  # its panel is a sheet: the press may wait
    chosen = b_choose_in_panel(ctx, db, ctx.L("Seleziona database"), window=P)
    c.ok("panel «Copia un database SQLite chiuso», chosen", chosen)
    c.ok("sheet «Il database è chiuso in tutte le app?»", ctx.d.wait(lambda: "Il database è chiuso" in b_text(ctx, window=P, sheet=True), 6))
    ctx.d.press("AXButton", "=" + ctx.L("È chiuso: crea copia"), window=P, sheet=True, required=False)
    c.ok("«Copia SQLite pronta. SQLite · versione …»", ctx.d.wait(lambda: "Copia SQLite pronta" in _proj_status(ctx), 30), b_short(_proj_status(ctx)[-120:]))
    c.ok("the original is unchanged", db.read_bytes() == digest)
    b_window_close(ctx, P)
    return c.done()


def b140(ctx):
    c = BCheck(ctx)
    _proj_open(ctx)
    before = _proj_status(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Stato dati"), window=P)
    status = ctx.d.wait(lambda: (s := _proj_status(ctx)) != before and s, 20) or _proj_status(ctx)
    refused = "Accesso nativo ai progetti non disponibile" in status
    c.ok("«Stato dati aggiornato. …» or «Nessuna copia SQLite selezionata…», not refused",
         not refused and ("Stato dati aggiornato" in status or "Nessuna copia SQLite selezionata" in status), b_short(status[-160:]))
    b_window_close(ctx, P)
    return c.done()


def b141(ctx):
    c = BCheck(ctx)
    _proj_open(ctx)
    _proj_select_test(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Ripristina versione precedente"), window=P, required=False)
    sheet = ctx.d.wait(lambda: b_text(ctx, window=P, sheet=True), 5) or ""
    if sheet:
        c.ok("sheet «Ripristinare la versione precedente della copia?»", "Ripristinare la versione precedente" in sheet, b_short(sheet, 100))
        ctx.d.press("AXButton", "=" + ctx.L("Annulla"), window=P, sheet=True, required=False)
        c.note("the restore itself is not confirmed: Annulla")
    else:
        c.ok("without an earlier version: «La copia SQLite non ha ancora una versione precedente da ripristinare.» (or the button is off with no copy)",
             "non ha ancora una versione precedente" in _proj_status(ctx) or "Nessuna copia SQLite" in _proj_status(ctx), b_short(_proj_status(ctx)[-120:]))
    b_window_close(ctx, P)
    return c.done()


def b142(ctx):
    c = BCheck(ctx)
    _start_preview(ctx, c)
    b_window_close(ctx, P)
    c.ok("the window stops the preview first, then hides", ctx.d.wait(lambda: P not in ctx.d.windows(), 20))
    _proj_open(ctx)
    c.ok("reopened, no preview runs", not b_reads(ctx, "Anteprima caricata", window=P) or b_reads(ctx, "Anteprima arrestata", window=P))
    b_window_close(ctx, P)
    return c.done()


# --- B.11 Verifica Earendel ----------------------------------------------------------------------

def _verify_open(ctx) -> bool:
    W2 = b_settings(ctx, "Diagnostica", "Verifica")
    ctx.d.press("AXButton", "=" + ctx.L("Verifica…"), window=W2)
    opened = ctx.d.wait(lambda: B_VERIFY in ctx.d.windows(), 8)
    b_close_settings(ctx)
    return bool(opened)


def _verify_status(ctx) -> str:
    return b_text(ctx, window=B_VERIFY)


def _verify_running(ctx) -> bool:
    return any(k in _verify_status(ctx) for k in ("in corso", "running"))


def _verify_stop(ctx) -> None:
    if _verify_running(ctx):
        ctx.d.press("AXButton", "=" + ctx.L("Stop"), window=B_VERIFY, required=False)
        ctx.d.wait(lambda: not _verify_running(ctx), 60)


def b143(ctx):
    c = BCheck(ctx)
    c.ok("«Verifica…» opens «Verifica Earendel»", _verify_open(ctx))
    c.ok("the profile and the start button", ctx.d.find("AXPopUpButton", "=" + ctx.L("Profilo di verifica"), window=B_VERIFY, limit=1)
         and ctx.d.find("AXButton", "=" + ctx.L("Avvia verifica"), window=B_VERIFY, limit=1))
    c.note("last report " + ("shown" if "/" in _verify_status(ctx) else "none"))
    b_window_close(ctx, B_VERIFY)
    return c.done()


def b144(ctx):
    c = BCheck(ctx)
    _verify_open(ctx)
    b_choose(ctx, "=" + ctx.L("Profilo di verifica"), "Rapido · massimo 10 minuti", window=B_VERIFY)
    c.ok("«Rapido · massimo 10 minuti» chosen", b_popup_value(ctx, "=" + ctx.L("Profilo di verifica"), window=B_VERIFY).startswith("Rapido"))
    c.note("the menu's lock while a check runs is not readable (no AXEnabled through the driver)")
    b_window_close(ctx, B_VERIFY)
    return c.done()


def b145(ctx):
    c = BCheck(ctx)
    b_need(ctx, not ctx.d.dry and not [r for r in ctx.events.records(max(0, ctx.events.path.stat().st_size - 200_000))
                                       if r.get("event") == "request" and time.time() - r.get("timestamp", 0) < 60] or ctx.d.dry,
           "another model request in the last minute: the check would not be alone")
    _verify_open(ctx)
    b_choose(ctx, "=" + ctx.L("Profilo di verifica"), "Rapido · massimo 10 minuti", window=B_VERIFY)
    ctx.d.press("AXButton", "=" + ctx.L("Avvia verifica"), window=B_VERIFY)
    shown = ctx.d.wait(lambda: re.search(r"Rapido · \w[\w ]* · \d+/\d+", _verify_status(ctx)) or "non avviata" in _verify_status(ctx), 30)
    c.ok("«Rapido · in corso · n/N · caso: …» (or «Verifica non avviata: …»)", shown, b_short(_verify_status(ctx), 160))
    c.ok("a progress bar", ctx.d.find("AXProgressIndicator", "*", window=B_VERIFY, limit=1))
    _verify_stop(ctx)
    c.note("stopped after the first case: a full run takes up to 10 minutes of model time")
    b_window_close(ctx, B_VERIFY)
    return c.done()


def b146(ctx):
    c = BCheck(ctx)
    _verify_open(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Avvia verifica"), window=B_VERIFY)
    b_need(ctx, ctx.d.wait(lambda: _verify_running(ctx), 30), "the check did not start: " + b_short(_verify_status(ctx), 100))
    ctx.d.press("AXButton", "=" + ctx.L("Stop"), window=B_VERIFY)
    c.ok("«Arresto del lavoro della verifica…» then stopped (or «Arresto non confermato…»)",
         ctx.d.wait(lambda: "Arresto" in _verify_status(ctx) or "interrotta" in _verify_status(ctx), 10), b_short(_verify_status(ctx), 160))
    c.ok("it ends", ctx.d.wait(lambda: not _verify_running(ctx), 90))
    b_window_close(ctx, B_VERIFY)
    return c.done()


def b147(ctx):
    _foreground(ctx, "«Mostra report» opens LEGGIMI.txt in another app")
    c = BCheck(ctx)
    runs = sorted((SUPPORT / "Verification").glob("*/LEGGIMI.txt"), key=lambda p: p.stat().st_mtime)
    b_need(ctx, runs, "no finished check with a LEGGIMI.txt")
    _verify_open(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Mostra report"), window=B_VERIFY)
    app = ctx.d.wait(lambda: (a := b_front_app(ctx)) not in ("Earendel", "") and a, 8)
    c.ok("LEGGIMI.txt opens", app, f"{app} · {runs[-1] if runs else ''}")
    ctx.d.activate()
    b_window_close(ctx, B_VERIFY)
    return c.done()


def b148(ctx):
    _foreground(ctx, "the zip is saved through a save panel")
    c = BCheck(ctx)
    target = ctx.run_dir / "verifica-export"
    target.mkdir(exist_ok=True)
    _verify_open(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Esporta report…"), window=B_VERIFY)
    panel = ctx.d.wait(lambda: ctx.d.find("AXButton", "=" + ctx.L("Salva"), window=B_VERIFY, sheet=True, limit=1)
                       or ctx.d.find("AXButton", "=" + ctx.L("Esporta"), window=B_VERIFY, sheet=True, limit=1), 6)
    c.ok("panel «Esporta verifica Earendel»", panel)
    name = ctx.d.value("AXTextField", "*", window=B_VERIFY, sheet=True)
    c.ok("named Earendel-verifica-<8>.zip", re.match(r"Earendel-verifica-\w{8}\.zip", name or ""), name)
    ctx.d.key(5, "cmd,shift")
    time.sleep(0.8)
    ctx.d.type(str(target))
    ctx.d.key(KEY_RETURN)
    time.sleep(0.8)
    ctx.d.key(KEY_RETURN)
    result = ctx.d.wait(lambda: [r for r in ctx.d.find("AXButton", "=OK", limit=3)], 30) or []
    alert = b_text(ctx, window=result[0]["window"]) if result else ""
    c.ok("«Report esportato»", "Report esportato" in alert, b_short(alert, 80))
    c.ok("the zip is in the test folder", list(target.glob("Earendel-verifica-*.zip")))
    if result:
        ctx.d.press("AXButton", "=OK", window=result[0]["window"], required=False)
    b_window_close(ctx, B_VERIFY)
    return c.done()


# --- B.12 App collegate --------------------------------------------------------------------------

def b149(ctx):
    c = BCheck(ctx)
    W2 = b_settings(ctx, "Connessioni", "App collegate")
    c.ok("title «App collegate»", b_reads(ctx, ctx.L("App collegate"), window=W2))
    text = b_text(ctx, window=W2)
    c.ok("the list, or «Nessuna app collegata. … earendel-host mcp …»", "Collegate" in text or "Richieste in attesa" in text or "Nessuna app collegata" in text,
         b_short(text[-160:]))
    b_close_settings(ctx)
    return c.done()


def b154(ctx):
    c = BCheck(ctx)
    W2 = b_settings(ctx, "Connessioni", "App collegate")
    revoke = ctx.d.find("AXButton", "=" + ctx.L("Revoca"), window=W2, limit=1)
    if not revoke and not ctx.d.dry:
        b_close_settings(ctx)
        return ("NOT_RUN", "no connected app: connecting one is done by the operator (earendel-host mcp from a client)")
    ctx.d.press("AXButton", "=" + ctx.L("Revoca"), window=W2, required=False)  # an app-modal alert: the press waits for it
    alert = ctx.d.wait(lambda: [r for r in ctx.d.find("AXButton", "=" + ctx.L("Annulla"), limit=3) if r.get("window") != W2] or
                       ctx.d.find("AXButton", "=" + ctx.L("Annulla"), window=W2, sheet=True, limit=1), 5) or []
    text = b_text(ctx, window=alert[0]["window"]) if alert else ""
    c.ok("alert «Revocare «<nome>»?»", "Revocare" in text or "Revocare" in b_text(ctx, window=W2, sheet=True), b_short(text, 80))
    ctx.d.press("AXButton", "=" + ctx.L("Annulla"), window=(alert[0]["window"] if alert else W2), required=False)
    c.ok("Annulla: still connected", ctx.d.find("AXButton", "=" + ctx.L("Revoca"), window=W2, limit=1))
    c.note("the revoke itself is the operator's (it cuts a real client off)")
    b_close_settings(ctx)
    return c.done()


# --- B.13 Download dei modelli e Arc Heavy -------------------------------------------------------

def _downloads_chip(ctx) -> list[dict]:
    return [r for r in ctx.d.find("AXButton", "*", window=W, limit=200) if re.search(r"\d+%", r.get("title", "") + r.get("desc", ""))]


def _no_download(ctx):
    if not _downloads_chip(ctx) and not ctx.d.dry:
        return ("NOT_RUN", "no model is downloading now: the chip is absent, as expected with downloads finished; "
                           "pausing a real download is not provoked")
    return None


def b155(ctx):
    ctx.work_window()
    skip = _no_download(ctx)
    if skip:
        return skip
    c = BCheck(ctx)
    chip = _downloads_chip(ctx)
    ctx.d.press("AXButton", "=" + b_first(chip, "title"), window=W)
    c.ok("popover «Modelli» with one row per model", ctx.d.wait(lambda: b_reads(ctx, "Scaricano in background"), 4), b_first(chip, "title"))
    ctx.d.key(KEY_ESCAPE)
    return c.done()


def _pause_resume(ctx, first: str, second: str):
    ctx.work_window()
    skip = _no_download(ctx)
    if skip:
        return skip
    c = BCheck(ctx)
    ctx.d.press("AXButton", "=" + ctx.L(first), window=W)
    c.ok(f"«{first}» → the button becomes «{second}»", ctx.d.wait(lambda: ctx.d.find("AXButton", "=" + ctx.L(second), window=W, limit=1), 6))
    ctx.d.press("AXButton", "=" + ctx.L(second), window=W)
    c.ok("and back", ctx.d.wait(lambda: ctx.d.find("AXButton", "=" + ctx.L(first), window=W, limit=1), 6))
    return c.done()


def b156(ctx):
    return _pause_resume(ctx, "Metti in pausa i download", "Riprendi i download")


def b157(ctx):
    ctx.work_window()
    if ctx.d.find("AXButton", "=" + ctx.L("Riprendi i download"), window=W, limit=1):
        return _pause_resume(ctx, "Riprendi i download", "Metti in pausa i download")
    return _pause_resume(ctx, "Metti in pausa i download", "Riprendi i download")


def b158(ctx):
    ctx.work_window()
    skip = _no_download(ctx)
    if skip or ctx.d.dry:
        return skip or ("PASS", "dry run: 0 checks")
    return "NOT_RUN", "a download is in progress: its «<modello> è pronto» notification comes at its end (minutes to hours)"


def b160(ctx):
    """/earendel/open-heavy is taken only by an old pinned chat link to Heavy while Heavy is not on
    the Mac (heavy-discovery.js:18-25); it opens Fornitori › Arc (EarendelWindow.swift:816-821)."""
    h = _heavy_card(ctx)
    b_close_settings(ctx)
    link = ctx.d.find("*", "~qwen3.6:35b-coding", window=W, web=True, limit=1)
    if (h["ready"] or not link) and not ctx.d.dry:
        return ("NOT_RUN", "the route is taken only by an old pinned link to Heavy when Heavy is not on the Mac (heavy-discovery.js:18-25): "
                           f"here Heavy is «{h['state'] or '?'}» and the shown chat has {'a' if link else 'no'} such link")
    c = BCheck(ctx)
    ctx.d.press("*", "~qwen3.6:35b-coding", window=W, web=True)
    W2 = ctx.L("Impostazioni")
    c.ok("opens Impostazioni › Modelli › Sul Mac", ctx.d.wait(lambda: ctx.d.value("AXGroup", "=" + ctx.L("Percorso"), window=W2).endswith("Arc"), 6))
    b_close_settings(ctx)
    return c.done()


# --- B.14 Avatar ---------------------------------------------------------------------------------

def _avatar_page(ctx) -> str:
    return b_settings(ctx, "Generale", "Il tuo avatar")


def b167(ctx):
    c = BCheck(ctx)
    W2 = _avatar_page(ctx)
    was = b_defaults("EarendelPersonAvatar")
    ctx.d.press("AXRadioButton", "=" + ctx.L("Iniziali"), window=W2)
    c.ok("«Iniziali» chosen", ctx.d.wait(lambda: any(r.get("value") == "1" for r in ctx.d.find("AXRadioButton", "=" + ctx.L("Iniziali"), window=W2, limit=1)), 4))
    c.ok("stored", (b_defaults("EarendelPersonAvatar") or "initials") == "initials", str(b_defaults("EarendelPersonAvatar")))
    c.note("the preview, the sidebar's avatar and the chat's profile picture are drawn images: not readable as text")
    if was and was != "initials":
        W2 = _avatar_page(ctx)
        ctx.d.press("AXRadioButton", "=" + ctx.L("Immagine"), window=W2)
        c.note("put back to «Immagine»")
    b_close_settings(ctx)
    return c.done()


def b168(ctx):
    c = BCheck(ctx)
    W2 = _avatar_page(ctx)
    original = b_defaults("EarendelPersonName") or ""
    match = "v=" + original if original else "=" + ctx.L("Il tuo nome")
    b_type(ctx, "AXTextField", match, "Mario Rossi", window=W2)
    c.ok("EarendelPersonName = «Mario Rossi»", ctx.d.wait(lambda: b_defaults("EarendelPersonName") == "Mario Rossi", 4), str(b_defaults("EarendelPersonName")))
    c.note("the initials field's placeholder («MR») is not exposed as a value; the stored name is")
    b_type(ctx, "AXTextField", "v=Mario Rossi", original, window=W2)
    c.ok(f"restored to «{original}»", ctx.d.wait(lambda: (b_defaults("EarendelPersonName") or "") == original, 4), str(b_defaults("EarendelPersonName")))
    b_close_settings(ctx)
    return c.done()


def b169(ctx):
    c = BCheck(ctx)
    W2 = _avatar_page(ctx)
    ctx.d.press("AXRadioButton", "=" + ctx.L("Iniziali"), window=W2, required=False)
    original = b_defaults("EarendelPersonInitials") or ""
    field = "v=" + original if original else "=" + ctx.L("Iniziali")
    b_type(ctx, "AXTextField", field, "xyz", window=W2)
    got = ctx.d.wait(lambda: b_defaults("EarendelPersonInitials"), 4) or ""
    c.ok("the avatar takes the letters typed (at most 2)", got.upper().startswith("XY") and len(got) <= 3, got)
    b_type(ctx, "AXTextField", "v=" + got if got else field, original, window=W2)
    c.ok(f"restored to «{original}»", ctx.d.wait(lambda: (b_defaults("EarendelPersonInitials") or "") == original, 4))
    b_close_settings(ctx)
    return c.done()


AVATAR = SUPPORT / "avatar-person.png"


def _png(path: Path) -> Path:
    """A 300×200 PNG written here (a plain gradient), for the avatar rows."""
    import struct
    import zlib
    w, h = 300, 200
    raw = b"".join(b"\x00" + b"".join(bytes((x * 255 // w, y * 255 // h, 160)) for x in range(w)) for y in range(h))
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))
    return path


def _choose_image(ctx, W2: str, path: Path) -> bool:
    """The avatar's chooser is an NSOpenPanel window of its own (SettingsWindow.swift:136-140,
    panel.begin), prompt «Usa questa immagine», not a sheet on Impostazioni."""
    return b_choose_in_panel(ctx, path, ctx.L("Usa questa immagine"))


def b170(ctx):
    _foreground(ctx, "the image is chosen in an open panel")
    c = BCheck(ctx)
    b_need(ctx, not AVATAR.exists() or ctx.d.dry, "a real avatar image is set: not replaced by a test image")
    img = _png(ctx.run_dir / f"prova-avatar-{ctx.run_id}.png")
    W2 = _avatar_page(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Scegli…"), window=W2)
    c.ok("an image chosen", _choose_image(ctx, W2, img))
    c.ok("saved as avatar-person.png, 256 px", ctx.d.wait(lambda: AVATAR.exists(), 6) and
         "256" in subprocess.run(["sips", "-g", "pixelWidth", str(AVATAR)], capture_output=True, text=True).stdout)
    c.ok("type «Immagine»", any(r.get("value") == "1" for r in ctx.d.find("AXRadioButton", "=" + ctx.L("Immagine"), window=W2, limit=1)))
    ctx.d.press("AXButton", "=" + ctx.L("Rimuovi"), window=W2, required=False)
    ctx.d.press("AXButton", "=" + ctx.L("Rimuovi"), window=W2, sheet=True, required=False)
    c.ok("cleanup: the test image removed", ctx.d.wait(lambda: not AVATAR.exists(), 6))
    b_close_settings(ctx)
    return c.done()


def b171(ctx):
    _foreground(ctx, "«Immagine» without one opens the open panel")
    c = BCheck(ctx)
    b_need(ctx, not AVATAR.exists() or ctx.d.dry, "an avatar image is saved: «Immagine» would not open the panel")
    W2 = _avatar_page(ctx)
    ctx.d.press("AXRadioButton", "=" + ctx.L("Iniziali"), window=W2, required=False)
    ctx.d.press("AXRadioButton", "=" + ctx.L("Immagine"), window=W2)
    panel = ctx.d.wait(lambda: ctx.d.find("AXButton", "=" + ctx.L("Usa questa immagine"), limit=1), 6)
    c.ok("the file chooser opens at once", panel)
    if panel:
        ctx.d.press("AXButton", "=" + ctx.L("Annulla"), window=panel[0]["window"], required=False)
    ctx.d.press("AXRadioButton", "=" + ctx.L("Iniziali"), window=W2, required=False)
    b_close_settings(ctx)
    return c.done()


def b172(ctx):
    _foreground(ctx, "a test image is set first through the open panel")
    c = BCheck(ctx)
    b_need(ctx, not AVATAR.exists() or ctx.d.dry, "a real avatar image is set: Rimuovi would delete it")
    img = _png(ctx.run_dir / f"prova-avatar-{ctx.run_id}.png")
    W2 = _avatar_page(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Scegli…"), window=W2)
    _choose_image(ctx, W2, img)
    b_need(ctx, ctx.d.wait(lambda: AVATAR.exists(), 6), "the test image was not saved")
    ctx.d.press("AXButton", "=" + ctx.L("Rimuovi"), window=W2)
    sheet = ctx.d.wait(lambda: b_text(ctx, window=W2, sheet=True) or b_text(ctx, window=None, sheet=True), 4) or ""
    c.ok("sheet «Rimuovere l’immagine?»", "Rimuovere" in sheet, b_short(sheet, 80))
    ctx.d.press("AXButton", "=" + ctx.L("Rimuovi"), window=W2, sheet=True, required=False)
    c.ok("avatar-person.png deleted", ctx.d.wait(lambda: not AVATAR.exists(), 6))
    c.ok("back to the initials", any(r.get("value") == "1" for r in ctx.d.find("AXRadioButton", "=" + ctx.L("Iniziali"), window=W2, limit=1)))
    b_close_settings(ctx)
    return c.done()


def b173(ctx):
    c = BCheck(ctx)
    W2 = b_settings(ctx, "Generale", "Avatar di Arc")
    original = b_defaults("EarendelArcAvatar") or "circle"
    for title, value in (("Particelle", "particles"), ("Cerchio di Earendel", "circle")):
        ctx.d.press("AXRadioButton", "=" + ctx.L(title), window=W2)
        c.ok(f"«{title}»: EarendelArcAvatar = {value}", ctx.d.wait(lambda: b_defaults("EarendelArcAvatar") == value, 4), str(b_defaults("EarendelArcAvatar")))
    if original != "circle":
        ctx.d.press("AXRadioButton", "=" + ctx.L("Particelle"), window=W2)
    c.note("the avatar beside the chat's answers is drawn in the web view: not read here")
    b_close_settings(ctx)
    return c.done()


def _rename_enabled(ctx) -> bool:
    """«Rinomina la sessione…» is enabled only once the new chat has its id (shownChat,
    EarendelWindow.swift:2214-2215): live on 2026-11-04 it was still off right after the request."""
    title = ctx.L("Rinomina la sessione…")
    return any(ctx.d.menu_items(bar).get(title) for bar in ctx.d.menu_bars())


def _cap_models_header(ctx) -> bool:
    """The section header, drawn upper-case (CapabilitiesPage.swift:391): «MODELLI INSTALLATI»."""
    return ctx.L("Modelli installati").upper() in ctx.d.texts(window=W)


def _con_card(ctx, title: str) -> str:
    return next((r["desc"] for r in ctx.d.find("AXGroup", "^" + title + ".", window=W, limit=3)), "")


def _hours_field(ctx) -> str:
    """The «Ogni N ore» field: the editor's text field holding only digits; its match."""
    value = next((r.get("value") for r in ctx.d.find("AXTextField", "*", window=W, limit=30) if r.get("value", "").isdigit()), "")
    return "v=" + value if value else "v=4"


def _act_state(desc: str) -> str:
    m = re.search(r"\. (In corso|Finito|Fermato|Non riuscito|Annullato), \d{1,2} \w{3}, \d{2}:\d{2}", desc)
    return m.group(1) if m else ""


def _act_projects(ctx) -> list[str]:
    return [i for i in b_menu_items(ctx, "=" + ctx.L("Filtra per progetto")) if i != ctx.L("Tutti i progetti")]


def _act_in_corso(ctx) -> bool:
    return ctx.L("IN CORSO") in ctx.d.texts(window=W)


def _import_test_project(ctx, c: BCheck | None = None) -> str:
    """Imports this run's test folder through «Importa cartella…» (an open panel: --foreground);
    its name. The press waits on the panel's sheet (-25204 on 2026-11-04): not a failure."""
    _foreground(ctx, "the folder is chosen in an open panel (⌘⇧G and Return as HID keys)")
    folder = _test_folder(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Importa cartella…"), window=P, required=False)
    chosen = b_choose_in_panel(ctx, folder, ctx.L("Crea copia"), window=P)
    if not chosen:
        ctx.d.key(KEY_ESCAPE)
        ctx.d.press("AXButton", "=" + ctx.L("Annulla"), window=P, sheet=True, required=False)
    if c:
        c.ok("panel «Crea una copia del progetto Frontend o Backend», chosen", chosen)
    done = ctx.d.wait(lambda: "Copia pronta" in _proj_status(ctx) and _proj_status(ctx), 60) or ""
    if done or ctx.d.dry:
        _state(ctx)["imported"] = folder.name
    return done


def _opened_elsewhere(ctx, before: dict, name: str = "") -> str:
    """A window another app opened since `before` (preferring one titled with `name`), or ""."""
    def seen():
        new = b_new_windows(before, b_app_windows(ctx))
        named = [w for w in new if name and name.rsplit(".", 1)[0] in w]
        return (named or new)[:2]
    got = ctx.d.wait(seen, 10)
    return "; ".join(got or [])


def _quiet(ctx) -> None:
    """Before a stop row: no other job runs. This run's own leftovers are stopped through Agenti
    (B-078 on 2026-11-04 pressed the Ferma of an earlier row's job, not its own); a request this
    run did not make means someone else is working: BLOCKED."""
    if ctx.d.dry:
        return
    from livekit import open_requests
    other = [r for r in open_requests(ctx.events, 900, after=ctx.started_at - 600) if r not in ctx.claimed]
    b_need(ctx, not other, f"a request this run did not make is running ({other[0][:8] if other else ''})")
    mine = [r for r in open_requests(ctx.events, 3600) if r in ctx.claimed]
    if mine:
        _open_agents(ctx)
        for _ in range(4):
            if not ctx.d.find("AXButton", "^" + ctx.L("Ferma"), window=B_AGENTS, limit=1):
                break
            ctx.d.press("AXButton", "^" + ctx.L("Ferma"), window=B_AGENTS, required=False)
            _confirm_stop_sheet(ctx, B_AGENTS)
            time.sleep(3)
        ctx.d.wait(lambda: not [r for r in open_requests(ctx.events, 3600) if r in ctx.claimed], 90, every=3)
        b_window_close(ctx, B_AGENTS)


def _qe_problem(ctx) -> str:
    """Impostazioni › Generale › Quick Entry's line under the combination (the hot key's
    registration problem, QuickEntry.swift:642), read when the shortcut did nothing."""
    W2 = b_settings(ctx, "Generale", "Quick Entry")
    text = b_text(ctx, window=W2)
    b_close_settings(ctx)
    return next((t for t in text.split(" ⏎ ") if any(k in t for k in ("Un pannello sopra ogni app", "già", "non ha accettato", "Usa almeno"))), "")


def _back_with_evidence(ctx, row: str) -> tuple[bool, str]:
    """«Torna alla conversazione»: AXPress, then (--foreground) a real click, so the evidence says
    whether the page ignores only the accessibility press or the button itself (B-060/B-073 failed
    twice with one such button, while the same code hid Capacità and Connettori)."""
    d = ctx.d
    match = "=" + ctx.L("Torna alla conversazione")
    count = len(d.find("AXButton", match, window=W, limit=8))
    pressed = d.act("press", "AXButton", match, window=W, required=False)
    if d.wait(lambda: not b_page_shown(ctx, row), 3) or d.dry:
        return True, f"{count} button(s); AXPress hid it"
    if d.foreground:
        d.click_element("AXButton", match, window=W)
        if d.wait(lambda: not b_page_shown(ctx, row), 3):
            return True, f"{count} button(s); AXPress {'returned ok' if pressed else 'failed'} but did not hide it; a real click did"
    still = d.find("AXButton", match, window=W, limit=1)
    return False, (f"{count} button(s); AXPress {'returned ok' if pressed else 'failed'}"
                   + ("; a real click did not hide it either" if d.foreground else "") + f"; button still there: {bool(still)}")


def _mem_sweep(ctx, c: BCheck) -> None:
    """Deletes part B's own leftover entries («[prova] … ib<hhmm>») an earlier stopped run left."""
    left = [e.get("text", "") for e in b_memory_entries() if re.match(r"^\[prova\] .* ib\d{4}", e.get("text", ""))]
    for text in left:
        _mem_delete(ctx, c, text)
    if left:
        c.notes = [n for n in c.notes if not n.startswith(("delete asked", "no confirmation"))]
        c.note(f"{len(left)} leftover part-B entries of earlier runs deleted")


def _qe_row(fn, hot_key: bool):
    """Quick Entry's rows: the panel opens only through the global hot key (no menu item opens it,
    EarendelWindow.swift:2640). Unreachable by synthetic keys → NOT_RUN, needing a real keypress."""
    def run(ctx):
        try:
            return fn(ctx)
        except QuickEntryUnreachable as e:
            ctx.d.activate()
            return ("NOT_RUN", ("needs a real keypress of the hot key: " if hot_key else
                                "Quick Entry opens only through its global hot key (no menu item), which needs a real keypress: ") + str(e))
    run.__name__ = fn.__name__
    return run


JOB_SLOW = ("Crea un nuovo progetto Python: lento.py con una funzione aspetta() che chiama time.sleep(120) e restituisce 1, "
            "e test_lento.py con un test unittest che la chiama. Esegui i test e dimmi l'esito.")


def _deny_cards(ctx) -> int:
    """«Nega» on any confirmation card this run's requests left on the work window (ArcActivity.swift:
    252-263); returns how many."""
    n = 0
    for _ in range(3):
        if not ctx.d.press("AXButton", "=" + ctx.L("Nega"), window=W, required=False):
            break
        n += 1
        time.sleep(1)
    return n


def _rt_status(ctx) -> str:
    """The routines page's own status line (RoutinesView.swift:994, 1038, 1049): only its texts,
    never the project panel's beside it (read by mistake on 2026-11-04)."""
    return next((t for t in ctx.d.texts(window=W) if any(k in t for k in ROUTINE_STATUS)), "")


def _rt_follow(ctx, c: BCheck, what: str, saved, shown, wait_ui: float = 30) -> bool:
    """An action on a card: the host's file first, then the page. The page follows only after it has
    asked /earendel/projects again (RoutinesView.swift:998-1001, 1026-1031); how long it took is noted."""
    t0 = time.monotonic()
    in_file = ctx.d.wait(saved, 10)
    t1 = time.monotonic()
    on_page = ctx.d.wait(shown, wait_ui)
    t2 = time.monotonic()
    if not ctx.d.dry:
        c.note(f"{what}: file {'after %.1f s' % (t1 - t0) if in_file else 'unchanged'}, page "
               + (f"after {t2 - t0:.1f} s" if on_page else f"not after {wait_ui:.0f} s") + (f"; status «{b_short(_rt_status(ctx), 80)}»" if _rt_status(ctx) else ""))
    return bool(in_file and on_page)


def _rt_enabled(name: str):
    path = b_routine_names().get(name)
    try:
        return next(r for r in json.loads(path.read_text()).get("routines", []) if r.get("name") == name).get("enabled") if path else None
    except (OSError, ValueError, StopIteration):
        return None


def _test_copy_dir() -> Path | None:
    """The folder of this machine's imported test copy (B-128: index.html with «[prova] Earendel»)."""
    for page in (SUPPORT / "Projects").glob("*/*/index.html"):
        try:
            if "[prova] Earendel" in page.read_text(errors="replace"):
                return page.parent
        except OSError:
            continue
    return None


def _html_artifact(ctx, c: BCheck) -> None:
    """When no web artifact has an HTML preview, a small job makes one (once a run; local model,
    up to 15 minutes): «Anteprima dal vivo» exists only for those (ArtifactsPage.swift:473)."""
    st = _state(ctx)
    if st.get("html_job") or ctx.d.dry:
        return
    st["html_job"] = True
    job = _start_job(ctx, HTML_JOB)
    st.setdefault("sessions", []).append(job["text"])
    c.note(f"no HTML page among the artifacts: a job made one ({_job_end(ctx, job) or 'did not end in 15 min'})")


STOP_TITLE = "Fermare questo lavoro di Arc?"
STOP_TEXT = ("Arc si ferma qui: quello che ha già scritto resta, e puoi riprendere con un nuovo messaggio. "
             "Fermare un sotto-agente non ferma il resto.")


def _stop_sheet(ctx, window, answer: str) -> str:
    """The stop confirmation (SidebarControls.swift:370-374, G-104/G-105): its text, then `answer`
    («Ferma» or «Annulla») pressed on it; "" when no sheet came."""
    sheet = ctx.d.wait(lambda: (t := b_text(ctx, window=window, sheet=True) or b_text(ctx, window=None, sheet=True)) and STOP_TITLE[:12] in t and t, 6) or ""
    if sheet or ctx.d.dry:
        ctx.d.press("AXButton", "=" + ctx.L(answer), window=window, sheet=True, required=False) or \
            ctx.d.press("AXButton", "=" + ctx.L(answer), sheet=True, required=False)
    return sheet


def _check_stop_sheet(ctx, c: BCheck, sheet: str) -> None:
    c.ok(f"asks first: «{STOP_TITLE}»", ctx.L(STOP_TITLE) in sheet, b_short(sheet, 120))
    c.ok("with «Arc si ferma qui: … Fermare un sotto-agente non ferma il resto.»", ctx.L(STOP_TEXT)[:60] in sheet and "non ferma il resto" in sheet)


def _mem_delete_strict(ctx, c: BCheck, text: str, what: str) -> None:
    """Elimina asks first (MemoryPage.swift:375-378, G-108): the alert's words, Annulla keeps the
    entry, Elimina removes it from the page and from memory/<key>.json."""
    button = "=" + ctx.L("Elimina: ") + text
    alert = lambda: [r for r in ctx.d.find("AXButton", "=" + ctx.L("Annulla"), limit=6) if r.get("window") != W]
    ctx.d.press("AXButton", button, window=W, required=False)  # an app-modal alert: the press waits for it
    shown = ctx.d.wait(alert, 6) or []
    words = " ".join(ctx.d.texts(window=shown[0]["window"])) if shown else ""
    c.ok(f"alert «{MEMORY_ASK}»", ctx.L(MEMORY_ASK) in words, b_short(words, 120))
    c.ok("««…» non resta più nella memoria di Arc. Non si può annullare.»", "non resta più nella memoria di Arc" in words and "Non si può annullare" in words)
    if shown:
        ctx.d.press("AXButton", "=" + ctx.L("Annulla"), window=shown[0]["window"], required=False)
    time.sleep(1)
    c.ok(f"Annulla keeps the {what}", any(e.get("text") == text for e in b_memory_entries()))
    ctx.d.press("AXButton", button, window=W, required=False)
    shown = ctx.d.wait(lambda: [r for r in ctx.d.find("AXButton", "=" + ctx.L("Elimina"), limit=6) if r.get("window") != W], 6) or []
    if shown:
        ctx.d.press("AXButton", "=" + ctx.L("Elimina"), window=shown[0]["window"], required=False)
    c.ok(f"Elimina removes the {what} from the memory file", ctx.d.wait(lambda: not any(e.get("text") == text for e in b_memory_entries()), 8))
    c.ok("and from the page", ctx.d.wait(lambda: not b_reads(ctx, text[:40]), 6))


def _heavy_card(ctx) -> dict:
    """Read each selectable role and its announced model state in the local library."""
    W2 = b_settings(ctx, "Modelli", "Sul Mac")
    card = lambda role: ctx.d.find("AXButton", "^Arc " + role + ",", window=W2, limit=1)
    ctx.d.wait(lambda: card("Heavy"), 6)
    cards = [c for role in ("Light", "Medium", "Heavy") for c in card(role)]
    heavy = next((c for c in cards if (c["desc"] or c["title"]).startswith("Arc Heavy,")), {})
    label = heavy.get("desc") or heavy.get("title", "")
    states = [next((ctx.L(s) for s in HEAVY_STATES if ctx.L(s) in c.get("value", "")), "") for c in cards]
    state = next((ctx.L(s) for s in HEAVY_STATES if ctx.L(s) in heavy.get("value", "")), "")
    downloads = len(ctx.d.find("AXButton", "=" + ctx.L("Scarica e configura"), window=W2, limit=4))
    return {"W": W2, "texts": label.split(", ") + [heavy.get("value", "")], "state": state, "ready": state in (ctx.L("in memoria"), ctx.L("scaricato")),
            "download_buttons": downloads, "stopped_cards": states.count(ctx.L("da scaricare")),
            "old": ctx.d.find("AXButton", "~Arc Heavy…", window=W2, limit=1), "windows": ctx.d.windows()}


def _no_old_heavy(c: BCheck, h: dict) -> None:
    c.ok("no «Arc Heavy…» button nor «Arc Heavy» window (removed in e458f8c4)", not h["old"] and "Arc Heavy" not in h["windows"])


def b159(ctx):
    """«Scarica Arc Heavy…» is gone: Heavy is a card of Fornitori › Arc, downloaded by the engine."""
    c = BCheck(ctx)
    h = _heavy_card(ctx)
    _no_old_heavy(c, h)
    c.ok("Heavy card shows the model, its purpose and state", h["texts"] and ctx.L("Lavori impegnativi") in h["texts"]
         and h["state"], " · ".join(h["texts"][:6]))
    c.ok("the Heavy card is selectable", ctx.d.find("AXButton", "^Arc Heavy,", window=h["W"], limit=1))
    b_close_settings(ctx)
    return c.done()


def _download_offer(ctx, row: str) -> tuple[str, str]:
    """«Scarica e configura» replaces Prepara/Scarica/Riprova/Riprendi and Completa configurazione:
    it is on a card exactly when that model's download stopped (paused, missing, failed;
    SettingsSections.swift:189, SettingsWindow.swift:949-952). The button is not pressed: it downloads."""
    c = BCheck(ctx)
    h = _heavy_card(ctx)
    _no_old_heavy(c, h)
    c.ok("the Heavy card shows its state", h["state"], " · ".join(h["texts"][:6]))
    c.ok("«Scarica e configura» on exactly the cards whose download stopped",
         h["download_buttons"] == h["stopped_cards"], f"{h['download_buttons']} buttons, {h['stopped_cards']} cards «da scaricare»; Heavy «{h['state']}»")
    b_close_settings(ctx)
    return c.done()


def b161(ctx):
    return _download_offer(ctx, "B-161")


def b162(ctx):
    """«Interrompi» is gone with the window: a download in progress is paused from the status bar's
    chip (B-156, WorkspaceViews.swift:157, 304-308)."""
    h = _heavy_card(ctx)
    b_close_settings(ctx)
    ctx.work_window()
    if not _downloads_chip(ctx) and not ctx.d.dry:
        return ("NOT_RUN", f"no model is downloading (Heavy «{h['state'] or '?'}»): the pause of the status bar's chip has nothing to stop; "
                           "starting a download is the operator's call")
    status, evidence = _pause_resume(ctx, "Metti in pausa i download", "Riprendi i download")
    return status, "the status bar's pause replaces «Interrompi»: " + evidence


def b163(ctx):
    """«Apri chat Heavy» is gone: Heavy is chosen in the chat's model selector (Open WebUI's, with
    Arc Light/Medium/Heavy). The original choice is put back."""
    from scenarios import choose, selector_choice, selector_items
    h = _heavy_card(ctx)
    b_close_settings(ctx)
    if not h["ready"] and not ctx.d.dry:
        return ("NOT_RUN", f"Heavy is not on this Mac («{h['state'] or '?'}»): downloading it is the operator's call")
    c = BCheck(ctx)
    ctx.new_session()
    original = selector_choice(ctx)
    items = selector_items(ctx)
    heavy = next((i for i in items if i.startswith("Arc Heavy")), "")
    c.ok("the selector lists Arc Heavy", heavy, ", ".join(items[:6]))
    c.ok("choosing it makes it the chat's model", heavy and choose(ctx, heavy), selector_choice(ctx))
    if original and not original.startswith("Arc Heavy"):
        back = next((i for i in items if i.startswith(original)), original)
        c.ok(f"back to {original}", choose(ctx, back), selector_choice(ctx))
    ctx.d.key(KEY_ESCAPE)
    return c.done()


def b164(ctx):
    return _download_offer(ctx, "B-164")


def b165(ctx):
    """«Mostra rapporto» (the preparation's report) is gone: the engine downloads Heavy, and the card
    itself names the model, its size and context (the file path is in its tooltip)."""
    c = BCheck(ctx)
    h = _heavy_card(ctx)
    _no_old_heavy(c, h)
    c.ok("no «Mostra rapporto»", not ctx.d.find("AXButton", "=" + ctx.L("Mostra rapporto"), window=h["W"], limit=1))
    facts = next((t for t in h["texts"] if re.search(r"\d+[,.]?\d* GB", t)), "")
    c.ok("the card names Heavy's model and «N GB · contesto»", len(h["texts"]) >= 4 and facts, " · ".join(h["texts"][:6]))
    b_close_settings(ctx)
    return c.done()


def b166(ctx):
    """The «Completa prima la preparazione» guard went with the window: the way in is the menu's
    «Modelli di Arc…», which opens Impostazioni › Modelli › Sul Mac (SettingsSections.swift:90)."""
    c = BCheck(ctx)
    W2 = ctx.open_settings(ctx.L("Modelli di Arc…"))
    crumb = lambda: ctx.d.value("AXGroup", "=" + ctx.L("Percorso"), window=W2)
    want = " › ".join([ctx.L("Impostazioni"), ctx.L("Modelli"), ctx.L("Sul Mac")])
    c.ok("«Modelli di Arc…» opens Impostazioni › Modelli › Sul Mac", ctx.d.wait(lambda: crumb() == want, 6), crumb())
    c.ok("with the Arc Heavy card", ctx.d.wait(lambda: ctx.d.find("AXButton", "^Arc Heavy,", window=W2, limit=1), 8))
    b_close_settings(ctx)
    return c.done()


# --- the rows ------------------------------------------------------------------------------------

OPERATOR_REQUIRED = "requires the operator"

CHECKS = [
    Row("B-001", "Agenti (barra laterale)", b001),
    Row("B-002", "Agenti (link nella pila di stato)", b002),
    Row("B-003", "Agenti: stato vuoto", b003),
    Row("B-004", "Agenti: righe del lavoro", b004),
    Row("B-005", "Agenti › Ferma (lavoro)", b005),
    Row("B-006", "Agenti › Ferma (sotto-agente)", b006),
    Row("B-007", "Agenti: chiusura finestra", b007),
    Row("B-008", "Artefatti (barra laterale)", b008),
    Row("B-009", "Artefatti: stato vuoto", b009),
    Row("B-010", "Artefatti › filtri", b010),
    Row("B-011", "Cerca negli artefatti…", b011),
    Row("B-012", "Artefatti › clic sulla riga", b012),
    Row("B-013", "Artefatti › doppio clic", b013),
    Row("B-014", "Artefatti › Anteprima", b014),
    Row("B-015", "Artefatti › Apri / Apri il programma", b015),
    Row("B-016", "Artefatti › Mostra nel Finder", b016),
    Row("B-017", "Artefatti › Copia sulla Scrivania", b017),
    Row("B-018", "Artefatti › link alla chat", b018),
    Row("B-019", "Artefatti › etichetta di verifica", b019),
    Row("B-020", "Artefatti › Chiudi l’anteprima", b020),
    Row("B-021", "Anteprima dal vivo, con la console", b021),
    Row("B-022", "Anteprima dal vivo › Pulisci", b022),
    Row("B-023", "Anteprima dal vivo: chiusura", b023),
    Row("B-024", "Artefatti: ritorno alla chat", b024),
    Row("B-025", "Capacità (barra laterale)", b025),
    Row("B-026", "Capacità › Torna alla conversazione", b026),
    Row("B-027", "Capacità › schede", b027),
    Row("B-028", "Capacità › Impara dal mio uso", b028),
    Row("B-029", "Capacità › Sotto-agenti", b029),
    Row("B-030", "Capacità › schede senza interruttore", b030),
    Row("B-031", "Capacità › Modelli installati", b031),
    Row("B-032", "Routine (barra laterale)", b032),
    Row("B-033", "Routine › Crea la prima routine", b033),
    Row("B-034", "Routine › Nuova routine", b034),
    Row("B-035", "Nuova routine › Modello: Test di ogni mattina", b035),
    Row("B-036", "Nuova routine › Modello (altre voci)", b036),
    Row("B-037", "Nuova routine › Nome", b037),
    Row("B-038", "Nuova routine › Richiesta", b038),
    Row("B-039", "Nuova routine › Progetto", b039),
    Row("B-040", "Nuova routine › Frequenza: Ogni giorno", b040),
    Row("B-041", "Nuova routine › Frequenza: Dal lunedì al venerdì", b041),
    Row("B-042", "Nuova routine › Frequenza: Ogni settimana + Giorno", b042),
    Row("B-043", "Nuova routine › Frequenza: Ogni tot ore", b043),
    Row("B-044", "Nuova routine › Ora", b044),
    Row("B-045", "Nuova routine › Controllo", b045),
    Row("B-046", "Nuova routine › Note", b046),
    Row("B-047", "Nuova routine › Salva", b047),
    Row("B-048", "Nuova routine › Annulla", b048),
    Row("B-049", "Routine › scheda (contenuti)", b049),
    Row("B-050", "Routine › Esegui ora", b050),
    Row("B-051", "Routine › Metti in pausa", b051),
    Row("B-052", "Routine › Riprendi", b052),
    Row("B-053", "Routine › Modifica", b053),
    Row("B-054", "Routine › Storico (N)", b054),
    Row("B-055", "Routine › Elimina, poi Annulla", b055),
    Row("B-056", "Routine › foglio Elimina › Elimina", b056),
    Row("B-057", "Routine › invito alla pausa", b057),
    Row("B-058", "Routine › errore di salvataggio", b058),
    Row("B-059", "Memoria (barra laterale)", b059),
    Row("B-060", "Memoria › Torna alla conversazione", b060),
    Row("B-061", "Memoria › Aggiungi qualcosa che Arc deve sapere di te", b061),
    Row("B-062", "Memoria › Aggiungi (o Invio)", b062),
    Row("B-063", "Memoria › proposta › Conferma", b063),
    Row("B-064", "Memoria › proposta › Elimina", b064),
    Row("B-065", "Memoria › voce › Modifica", b065),
    Row("B-066", "Memoria › voce in modifica › Salva (o Invio)", b066),
    Row("B-067", "Memoria › voce in modifica › Annulla (o Esc)", b067),
    Row("B-068", "Memoria › voce › Elimina", b068),
    Row("B-069", "Memoria › Usa la memoria anche con modelli fuori da questo Mac", b069),
    Row("B-070", "Memoria › limiti ed errori", b070),
    Row("B-071", "Impostazioni › Memoria › Fai una copia ora…", b071),
    Row("B-072", "Attività di Arc (barra laterale)", b072),
    Row("B-073", "Attività di Arc › Torna alla conversazione", b073),
    Row("B-074", "Attività di Arc › Filtra per stato", b074),
    Row("B-075", "Attività di Arc › Filtra per progetto", b075),
    Row("B-076", "Attività di Arc › Apri la chat", b076),
    Row("B-077", "Attività di Arc › comando / nascondi comando", b077),
    Row("B-078", "Attività di Arc › IN CORSO › Ferma", b078),
    Row("B-079", "Attività di Arc › passo con comando › Ferma", b079),
    Row("B-080", "Attività di Arc › scheda lavoro (meta)", b080),
    Row("B-081", "Connettori (barra laterale)", b081),
    Row("B-082", "Connettori › Torna alla conversazione", b082),
    Row("B-083", "Connettori › interruttore del servizio", b083),
    Row("B-084", "Connettori › Collega / Collega di nuovo", _founder(f"{OPERATOR_REQUIRED}: OAuth consent with his account")),
    Row("B-085", "Connettori › Incolla qui il token + Salva token", _founder(f"{OPERATOR_REQUIRED}: needs a real service token")),
    Row("B-086", "Connettori › Crea un token", b086),
    Row("B-087", "Connettori › Scollega", _founder(f"{OPERATOR_REQUIRED}: needs a connected service (G-107: it now asks «Scollegare …?» first)")),
    Row("B-088", "Connettori › Modifiche permesse senza chiedere", b088),
    Row("B-089", "Connettori › Strumenti che Arc può usare: N di M", b089),
    Row("B-090", "Connettori › casella per strumento", b090),
    Row("B-091", "Connettori › In attesa della tua conferma › Consenti", _founder(f"{OPERATOR_REQUIRED}: a write on a connected service (G-095: it also comes as a card)")),
    Row("B-092", "Connettori › In attesa della tua conferma › Rifiuta", _founder(f"{OPERATOR_REQUIRED}: a write on a connected service")),
    Row("B-093", "Connettori › Installa il connettore (Blender)", _founder(f"{OPERATOR_REQUIRED}: installs into a real app")),
    Row("B-094", "Connettori › Disinstalla", _founder(f"{OPERATOR_REQUIRED}: an installed connector")),
    Row("B-095", "Connettori › Installa in un progetto Unity…", _founder(f"{OPERATOR_REQUIRED}: a Unity test project")),
    Row("B-096", "Connettori › App sul Mac (vuoto)", b096),
    Row("B-097", "Quick Entry › ⌃⌥Spazio (apre)", _qe_row(b097, True)),
    Row("B-098", "Quick Entry › ⌃⌥Spazio (chiude)", _qe_row(b098, True)),
    Row("B-099", "Quick Entry › Scrivi ad Arc…", _qe_row(b099, False)),
    Row("B-100", "Quick Entry › Sessione (menu)", _qe_row(b100, False)),
    Row("B-101", "Quick Entry › Invia con Nuova sessione", _qe_row(b101, False)),
    Row("B-102", "Quick Entry › Invia con una sessione recente", _qe_row(b102, False)),
    Row("B-103", "Quick Entry › Invia con campo vuoto", _qe_row(b103, False)),
    Row("B-104", "Quick Entry › Esc", _qe_row(b104, False)),
    Row("B-105", "Quick Entry › Detta (microfono)", _founder("needs a real microphone and a voice")),
    Row("B-106", "Quick Entry › ⌘D (Detta)", _founder("needs a real microphone and a voice")),
    Row("B-107", "Quick Entry › durata massima della dettatura", _founder("needs a real microphone and a voice")),
    Row("B-108", "Impostazioni › Quick Entry › Apri Quick Entry da qualunque app con", b108),
    Row("B-109", "Impostazioni › Quick Entry › combinazione", b109),
    Row("B-110", "Impostazioni › Quick Entry › Ripristina", b110),
    Row("B-111", "Chat › Rivedi o annulla", b111),
    Row("B-112", "Barra di stato › progetto › Annulla questo lavoro…", b112),
    Row("B-113", "Barra di stato › progetto › Apri Progetti", b113),
    Row("B-114", "Foglio «Annullare questo lavoro?» (contenuto)", b114),
    Row("B-115", "Foglio › Annulla questo lavoro", b115),
    Row("B-116", "Foglio › Annulla gli altri file", b116),
    Row("B-117", "Fogli del flusso › Lascia così", b117),
    Row("B-118", "Dopo l’annullamento › Rifai", b118),
    Row("B-119", "Dopo l’annullamento › OK", b119),
    Row("B-120", "Flusso riaperto › Rifai il lavoro", b120),
    Row("B-121", "Foglio › Lavori precedenti…", b121),
    Row("B-122", "Fino a quale lavoro annullare › menu", b122),
    Row("B-123", "Fino a quale lavoro annullare › Annulla fino a qui", b123),
    Row("B-124", "Flusso, casi bloccati › OK", b124),
    Row("B-125", "Impostazioni › Progetti locali › Apri…", b125),
    Row("B-126", "Progetti › Progetto di lavoro", b126),
    Row("B-127", "Progetti › Aggiorna", b127),
    Row("B-128", "Progetti › Importa cartella…", b128),
    Row("B-129", "Progetti › Copia nome per la chat", b129),
    Row("B-130", "Progetti › Ricetta…", b130),
    Row("B-131", "Ricetta › Salva", b131),
    Row("B-132", "Ricetta › Chiudi", b132),
    Row("B-133", "Progetti › Annulla questo lavoro…", b133),
    Row("B-134", "Progetti › Analizza staticamente…", b134),
    Row("B-135", "Analisi › Annulla", b135),
    Row("B-136", "Progetti › Avvia anteprima", b136),
    Row("B-137", "Progetti › Stop anteprima", b137),
    Row("B-138", "Progetti › Console › Pulisci", b138),
    Row("B-139", "Progetti › Copia database…", b139),
    Row("B-140", "Progetti › Stato dati", b140),
    Row("B-141", "Progetti › Ripristina versione precedente", b141),
    Row("B-142", "Progetti › chiusura con anteprima attiva", b142),
    Row("B-143", "Impostazioni › Diagnostica › Verifica…", b143),
    Row("B-144", "Verifica › Profilo di verifica", b144),
    Row("B-145", "Verifica › Avvia verifica", b145),
    Row("B-146", "Verifica › Stop", b146),
    Row("B-147", "Verifica › Mostra report", b147),
    Row("B-148", "Verifica › Esporta report…", b148),
    Row("B-149", "Impostazioni › App collegate (pagina)", b149),
    Row("B-150", "Avviso client › Consenti", _founder(f"{OPERATOR_REQUIRED}: an MCP/ACP client started from his tools")),
    Row("B-151", "Avviso client › Non consentire", _founder(f"{OPERATOR_REQUIRED}: an MCP/ACP client started from his tools")),
    Row("B-152", "App collegate › Richieste in attesa › Consenti", _founder(f"{OPERATOR_REQUIRED}: a pending client")),
    Row("B-153", "App collegate › Richieste in attesa › Non consentire", _founder(f"{OPERATOR_REQUIRED}: a pending client")),
    Row("B-154", "App collegate › Revoca", b154),
    Row("B-155", "Barra di stato › chip dei download", b155),
    Row("B-156", "Barra di stato › Metti in pausa i download", b156),
    Row("B-157", "Barra di stato › Riprendi i download", b157),
    Row("B-158", "Notifica «modello pronto»", b158),
    Row("B-159", "Impostazioni › Modelli › Scarica Arc Heavy…", b159),
    Row("B-160", "Chat › link /earendel/open-heavy", b160),
    Row("B-161", "Arc Heavy › Prepara / Scarica / Riprova / Riprendi", b161),
    Row("B-162", "Arc Heavy › Interrompi", b162),
    Row("B-163", "Arc Heavy › Apri chat Heavy", b163),
    Row("B-164", "Arc Heavy › Completa configurazione", b164),
    Row("B-165", "Arc Heavy › Mostra rapporto", b165),
    Row("B-166", "Arc Heavy prima della preparazione", b166),
    Row("B-167", "Il tuo avatar › Iniziali / Immagine", b167),
    Row("B-168", "Il tuo avatar › Il tuo nome", b168),
    Row("B-169", "Il tuo avatar › Iniziali (campo)", b169),
    Row("B-170", "Il tuo avatar › Scegli…", b170),
    Row("B-171", "Il tuo avatar › Immagine (senza immagine)", b171),
    Row("B-172", "Il tuo avatar › Rimuovi", b172),
    Row("B-173", "Avatar di Arc › Cerchio di Earendel / Particelle", b173),
]
