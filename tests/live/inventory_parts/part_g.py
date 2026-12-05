"""Inventory part G: the final26 additions (output/final26-inventario.md, G-001…G-144), one live
check per row, on the app as ai/final27 builds it (checked against the code at 83436338).

Each check performs the row's action on the running app and reads the effect back from something
observable: the accessibility tree, `defaults read com.formray.earendel`, the files in Application
Support/Earendel (cloud.json, arc-settings.json, cloud-usage.json), the engine's API, the host's
events. A row whose control changed by design since final26 returns CHANGED with what the app does
now (file:line of the current code) once the app has shown it. Rows that need an account, a key, a
sign-in, a purchase, a download or the founder's own data return NOT_RUN with the reason; nothing
here downloads a model, types or reads a key, or presses a confirmation that changes real data.
Every check restores what it changed (settings, layout, theme, shortcuts, test sessions), so rows
are independent and a run can resume with --from.

Righe di A-F da rivedere (the inventory's last section: final26 changed these rows; the coordinator
tells the parts' authors). «→» names the G rows that replace them.
  A-004, D-014  Modelli di Arc… opens Fornitori › Arc                               → G-001
  A-007, D-017  Modelli cloud… opens Fornitori › Chiavi API                         → G-002
  A-022         ⌘W closes the front window when it is not the main one             → G-016
  A-029, C-002  Vista › Mostra il terminale; with Sviluppo the terminal is at the bottom → G-005, G-086
  A-031         one Ingrandisci (⌘=); the zoom step does not depend on the key     → G-014
  A-081, A-082  Rinomina and Elimina in the sidebar row's menu                     → G-101, G-102
  A-101, D-088  no block «during the Heavy download» (only during setup)           → G-051
  A-108…A-114   Sviluppo puts the terminal at the bottom; new description          → G-076, G-086
  A-113, E-031  the layout chosen in la presentazione applies at once; Salta restores → G-126, G-127
  A-120, D-061  24 shortcuts: plus the terminal, ⌘M, ⇧⌘/                         → G-013
  B-005, B-006  Ferma asks for confirmation                                       → G-104
  B-064, B-068, D-120, D (anomaly 6)  Elimina in Memoria asks for confirmation    → G-108
  B-076, C-073  «Apri la chat» opens the job's own session (B anomaly 3 solved)   → G-106
  B-078, B-079, C-062, C-067  Ferma asks for confirmation                         → G-105
  B-087, D-104  Scollega asks for confirmation                                    → G-107
  B-091, D-108  service writes also come as a card inside the chat               → G-095, G-098
  B-159…B-166   the «Arc Heavy» window is gone                                     → G-051, G-052, G-064
  B (anomaly 4) Verifica's timer stops when the window closes                     → G-110
  C-005, D-052  new description of Sviluppo                                       → G-076
  C-033, C-034, C-036  tab bar with «Comandi di Arc» first, «+» in it, widths by title → G-090
  C-058         the shells end when Earendel quits                                → G-092
  D-001         Impostazioni has a fixed size; the search field has the focus     → G-017, G-020
  D-002         16 sections, Fornitori between Sessioni and Modelli               → G-018
  D-003         every subsection is a page (D anomaly 3 to recheck)               → G-019
  D-004, D-007  breadcrumb and search with Fornitori                              → G-023, G-024
  D-009, D-010  Esporta and Importa on separate lines                             → G-021
  D-011         Ripristina has two actions with always-allowed commands (D anomaly 1 solved) → G-022
  D-038, D-039  Sistema/Chiaro/Scuro pills, the gallery of 11 themes, «Del tema»  → G-071, G-072, G-075
  D-049, F-052  Prodotto names the tools in words («Ha usato: …»)                 → G-119
  D-054, D-055  Prova notifica's new texts; Approvazione richiesta opens the card's chat → G-077…G-080, G-099, G-100
  D-074…D-077   the local models moved to Fornitori › Arc; no «Scarica Arc Heavy…» → G-051, G-052, G-053
  D-078…D-085   the cloud page moved to Fornitori › Chiavi API; prices from the table after
                Collega; no hand-written model; budget menu 1/5/20 $ + Altro…     → G-035…G-045
  D-086, D-087  Modelli › Riserva and Modelli › Aiutanti pages                    → G-065…G-070
  D-094         the Terminale group has «Carattere del terminale» and a new field → G-081, G-085
  D-096, F-070  one card for commands, services and questions, inside the chat;
                another chat shows the line «Apri» (2026-11-23, no native sheet) → G-093…G-098
  D-100…D-107   Impostazioni's own controls on the Connettori page                → G-109
  E-020, E-023, E-032, E-033, E-046  la presentazione: chat hidden, Salta restores the layout,
                Sì/No stay, Salva no longer applies the layout                    → G-125, G-127, G-129, G-131
  F-006…F-012   «+» menu items renamed or removed                                 → G-114…G-117
  F-014         Chat and project routing across sessions                                        → G-118
  F-015, F-017…F-020  the reasoning menu: own layer, «QUANTO RAGIONA», renamed levels → G-111…G-113
  F-021, F-023  selector groups «Sul Mac» / «Nel cloud»; the chip's ChatGPT items → G-120, G-122, G-123
  F-022         the host's message points to a window that is gone (G anomaly 2) → G-064
Also seen in the code of ai/final27 (after final26) while writing these checks, for the same authors:
  A-029, C-002, G-005, G-013, G-089  the terminal's key is ⌃⌘T, not ⌃` (AppShortcuts.swift:59-60)
  D-087, G-024, G-065…G-069, G-139  «Aiutanti» is now «Sotto-agenti»; «Normale (come oggi)» is «Normale»
  D-001, G-017  Impostazioni follows the main window's size less 50 pt a side, at least 1100×760
                (SettingsWindow.swift:181-193, SettingsControls.swift:28-29), not 920×640
  G-026, G-033  Fornitori › Account is «Collega un account» / «Collegati» / «Collega un altro fornitore»
  G-049…G-054  Fornitori › Arc: Motore locale, Questo Mac, Arc Light/Medium/Heavy, one «Modelli»
                catalogue with «Scarica · N GB» and «Usa per…», Trova altri modelli, I tuoi modelli
  F-017…F-020, G-113  the reasoning menu has «Automatico» first and it is the default (loader.js:296-303)
"""
from __future__ import annotations

import re
import subprocess
import time
from pathlib import Path

import scenarios as sc
from inventory_parts.common_cf import open_session
from inventory import Row
from inventory_parts.common_g import (
    HELP, KEY_COMMA, KEY_DOWN, KEY_J, KEY_M, KEY_MINUS, KEY_N, KEY_SLASH, KEY_T, KEY_W, SET, WORK,
    g_blob, g_blob_if, g_cancel_sheet, g_composer_ready, g_send, g_type_send, g_zoom_back, g_shot, g_approval_card, g_popup_set, g_card_shown, g_card_answer, g_job_end, project_session, g_tool_events, g_choose_layout, g_clear_field, g_close_settings, g_close_shell, g_close_window,
    g_alert_press, g_alert_text, g_context_pick, g_crumb, g_downloading, g_finish, g_frames, g_json, g_layout, g_missing, g_new_shell, g_ok,
    g_onboarding, g_onboarding_continue, g_onboarding_skip, g_onboarding_step, g_pick, g_popup, g_popup_items,
    g_record_shortcut, g_saved_shortcuts, g_settings, g_sheet_text, g_shell_run, g_short, g_shortcut_rows,
    g_show_terminal, g_status_line, g_switch, g_terminal_tabs, g_test_session, g_tree, g_wait_text, g_window_frame,
)
from inventory_parts.common_b import b_choose_in_panel, b_memory_entries
from livekit import KEY_ESCAPE, KEY_RETURN, SUPPORT, TEST_PREFIX, Blocked, defaults_read

CHECKS: list[Row] = []


def row(rid: str, title: str):
    def register(fn):
        CHECKS.append(Row(rid, title, fn))
        return fn
    return register


def not_run(rid: str, title: str, reason: str) -> None:
    CHECKS.append(Row(rid, title, lambda ctx: ("NOT_RUN", reason)))


FOUNDER = "requires the operator"


# --- G.1 Menu, scorciatoie, Aiuto ------------------------------------------------------------

@row("G-001", "Modelli di Arc… (Earendel menu)")
def g001(ctx):
    try:
        g_settings(ctx, item="Modelli di Arc…")
        want = "Impostazioni › Modelli › Sul Mac"
        ctx.d.wait(lambda: g_crumb(ctx) == want, 5)
        crumb, growing = g_crumb(ctx), g_downloading()
        return g_ok(ctx, crumb == want and not growing,
                    f"breadcrumb «{crumb}»; model files growing on disk: {growing or 'none'}")
    finally:
        g_close_settings(ctx)


@row("G-002", "Modelli cloud… (Earendel menu)")
def g002(ctx):
    try:
        g_settings(ctx, item="Modelli cloud…")
        want = "Impostazioni › Modelli › Fornitori cloud"
        ctx.d.wait(lambda: g_crumb(ctx) == want, 5)
        return g_ok(ctx, g_crumb(ctx) == want, f"breadcrumb «{g_crumb(ctx)}»")
    finally:
        g_close_settings(ctx)


@row("G-003", "Vista › Rinomina la sessione…")
def g003(ctx):
    ctx.new_session()
    off = ctx.d.menu_items("Vista").get("Rinomina la sessione…")
    marker = g_test_session(ctx, "rinomina", new=False)
    try:
        ctx.d.menu("Rinomina la sessione…", bar="Vista")
        text = g_sheet_text(ctx)
        field = ctx.d.value("AXTextField", "*", window=WORK, sheet=True)
        buttons = [b["title"] for b in ctx.d.find("AXButton", "*", window=WORK, sheet=True)]
        tab = ctx.selected_tab()
        g_cancel_sheet(ctx)
        miss = g_missing(text + " " + " ".join(buttons), ["Rinomina la sessione", "Il nuovo nome compare nella barra laterale e nelle schede.", "Rinomina", "Annulla"])
        ok = off is False and not miss and bool(field) and (tab.startswith(field[:20]) or field.startswith(tab[:20]))
        return g_ok(ctx, ok, f"disabled on an empty session: {off is False}; sheet «{g_short(text, 120)}»; buttons {buttons}; "
                             f"field «{field}» vs tab «{tab}»; missing {miss or 'none'}")
    finally:
        g_finish(ctx, marker, "g003")


@row("G-004", "Vista › Elimina la sessione…")
def g004(ctx):
    marker = g_test_session(ctx, "elimina")
    try:
        ctx.d.menu("Elimina la sessione…", bar="Vista")
        text = g_sheet_text(ctx)
        buttons = [b["title"] for b in ctx.d.find("AXButton", "*", window=WORK, sheet=True)]
        g_cancel_sheet(ctx)
        still = ctx.shows_own_session(marker)
        miss = g_missing(text + " " + " ".join(buttons), ["Eliminare «", "La sessione e i suoi messaggi vengono cancellati. I progetti e i loro file restano sul Mac.", "Elimina", "Annulla"])
        return g_ok(ctx, not miss and still, f"sheet «{g_short(text, 140)}»; buttons {buttons}; after Annulla the session is still shown: {still}; missing {miss or 'none'}")
    finally:
        g_finish(ctx, marker, "g004")


def _terminal_item(ctx) -> str:
    return next((t for t in ctx.d.menu_items("Vista") if t in ("Mostra il terminale", "Nascondi il terminale")), "")


@row("G-005", "Vista › Mostra il terminale / Nascondi il terminale (⌃⌘T)")
def g005(ctx):
    """Since 41d8635e the item's key is ⌃⌘T (⌃` needs ⌥ on the Italian layout): the menu item and
    the key each open and close the terminal, and the title follows the state."""
    ctx.work_window()
    first = _terminal_item(ctx)
    before = bool(g_terminal_tabs(ctx))
    ctx.d.menu(first or "Mostra il terminale", bar="Vista")
    time.sleep(1.0)
    middle, second = bool(g_terminal_tabs(ctx)), _terminal_item(ctx)
    ctx.d.menu(second or "Mostra il terminale", bar="Vista")
    time.sleep(1.0)
    after = bool(g_terminal_tabs(ctx))
    ctx.work_window()
    ctx.d.key(KEY_T, "cmd,ctrl")
    by_key = ctx.d.wait(lambda: bool(g_terminal_tabs(ctx)) != before, 3) is not None or bool(g_terminal_tabs(ctx)) != before
    ctx.d.key(KEY_T, "cmd,ctrl")
    key_back = ctx.d.wait(lambda: bool(g_terminal_tabs(ctx)) == before, 3) is not None or bool(g_terminal_tabs(ctx)) == before
    try:
        g_settings(ctx, "Scorciatoie")
        keys = dict(g_shortcut_rows(ctx)).get("Mostra o nascondi il terminale", "")
    finally:
        g_close_settings(ctx)
    titles = {True: "Nascondi il terminale", False: "Mostra il terminale"}
    menu_ok = middle != before and after == before and first == titles[before] and second == titles[middle]
    return g_ok(ctx, menu_ok and by_key and key_back and keys == "⌃⌘T",
                f"layout {g_layout(ctx)}: «{first}» → terminal {before}→{middle}, «{second}» → {after}; ⌃⌘T toggled it {by_key}, again back {key_back}; "
                f"Scorciatoie shows {keys or '?'} (41d8635e, AppShortcuts.swift:59-60, EarendelWindow.swift:166)")


@row("G-006", "Finestra › Riduci a icona (⌘M)")
def g006(ctx):
    try:
        g_settings(ctx)
        ctx.d.key(KEY_M, "cmd")
        mini = lambda: any(l.startswith(SET + "\t") and re.search(r"minimized=(1|true)", l) for l in ctx.d.run("windows", quiet=True)[1].splitlines())
        got = ctx.d.wait(mini, 4)
        ctx.d.menu(SET, bar="Finestra")  # macOS lists the window there; choosing it brings it back
        back = ctx.d.wait(lambda: not mini(), 4)
        return g_ok(ctx, got and back, f"Impostazioni minimized after ⌘M: {bool(got)}; back from Finestra › Impostazioni: {bool(back)}")
    finally:
        g_close_settings(ctx)


@row("G-007", "Finestra › Zoom")
def g007(ctx):
    ctx.work_window()
    before = g_window_frame(ctx, WORK)
    ctx.d.menu("Zoom", bar="Finestra")
    time.sleep(1.0)
    zoomed = g_window_frame(ctx, WORK)
    ctx.d.menu("Zoom", bar="Finestra")
    time.sleep(1.0)
    after = g_window_frame(ctx, WORK)
    return g_ok(ctx, before and zoomed and zoomed != before and after == before,
                f"main window {before} → Zoom {zoomed} → Zoom again {after}")


@row("G-008", "Finestra › Porta tutto in primo piano; elenco finestre")
def g008(ctx):
    agents = ctx.L("Agenti")
    try:
        ctx.work_window()
        ctx.d.press("AXButton", "=" + agents, window=WORK, required=False)
        ctx.d.wait(lambda: agents in ctx.d.windows(), 6)
        ctx.d.menu(HELP, bar="Aiuto")
        ctx.d.wait(lambda: HELP in ctx.d.windows(), 4)
        ctx.open_settings(ctx.L("Impostazioni…"))  # last: work_window would close it
        opened = [w for w in (SET, agents, HELP) if w in ctx.d.windows()]
        items = ctx.d.menu_items("Finestra")
        listed = [w for w in (SET, agents, HELP) if w in items]
        ctx.d.menu("Porta tutto in primo piano", bar="Finestra")
        time.sleep(0.6)
        still = [w for w in (SET, agents, HELP) if w in ctx.d.windows()]
    finally:
        g_close_window(ctx, HELP)
        g_close_window(ctx, agents)
        g_close_settings(ctx)
    return g_ok(ctx, len(listed) == 3 and len(still) == 3,
                f"open {opened}; Finestra lists {listed}; after «Porta tutto in primo piano» open {still}. "
                "Agenti and Aiuto are NSPanels (WindowChrome.swift:19-20, AgentsPanel.swift:330, HelpWindow.swift:50), "
                "which macOS leaves out of the Window menu")


@row("G-009", "Aiuto › Aiuto di Earendel (⇧⌘/)")
def g009(ctx):
    sections = ["Cosa fa Earendel", "Iniziare", "Lavorare su un progetto", "Vedere cosa fa Arc", "File e terminale", "Sessioni", "Impostazioni"]
    try:
        ctx.work_window()
        ctx.d.menu(HELP, bar="Aiuto")
        opened = ctx.d.wait(lambda: HELP in ctx.d.windows(), 4)
        # The whole text: `tree` cuts each value at 300 characters (live.swift line()).
        text = ctx.d.value("AXTextArea", "*", window=HELP) + " " + g_blob(ctx, HELP)
        frame = g_window_frame(ctx, HELP)
        miss = g_missing(text, sections)
        g_close_window(ctx, HELP)
        ctx.work_window()
        ctx.d.key(KEY_SLASH, "cmd,shift")  # ⇧⌘/ by its key code; on the Italian layout that key is «-»
        by_key = ctx.d.wait(lambda: HELP in ctx.d.windows(), 4)
    finally:
        g_close_window(ctx, HELP)
    return g_ok(ctx, opened and not miss and by_key,
                f"menu opens it: {bool(opened)}, frame {frame}; sections missing {miss or 'none'}; ⇧⌘/ (key code 44 with ⇧⌘) opens it: {bool(by_key)} "
                "(the item's key is «?», EarendelWindow.swift:213: on the Italian layout that key types «-»/«_», final26 defect still open)")


not_run("G-010", "Aiuto › campo di ricerca di macOS",
        "macOS's own search field in the Help menu works only with the menu opened by the pointer; the suite never opens menus by pointer")


@row("G-011", "Aiuto › Rivedi la presentazione")
def g011(ctx):
    shown = g_onboarding(ctx)
    step = g_onboarding_step(ctx)
    closed = g_onboarding_skip(ctx)
    return g_ok(ctx, shown and closed, f"la presentazione shown over the chat: {shown} («{step}»); Salta closed it: {closed}")


@row("G-012", "Aiuto › Scorciatoie da tastiera")
def g012(ctx):
    try:
        ctx.work_window()
        ctx.d.menu("Scorciatoie da tastiera", bar="Aiuto")
        ctx.d.wait(lambda: SET in ctx.d.windows(), 4) or ctx.d.raise_window(SET)
        ctx.d.wait(lambda: g_crumb(ctx) == "Impostazioni › Scorciatoie", 4)
        return g_ok(ctx, g_crumb(ctx) == "Impostazioni › Scorciatoie", f"breadcrumb «{g_crumb(ctx)}»")
    finally:
        g_close_settings(ctx)


@row("G-013", "Impostazioni › Scorciatoie: elenco (24 comandi)")
def g013(ctx):
    try:
        g_settings(ctx, "Scorciatoie")
        rows = g_shortcut_rows(ctx)
    finally:
        g_close_settings(ctx)
    keys = dict(rows)
    term, mini, helpk = keys.get("Mostra o nascondi il terminale", ""), keys.get("Riduci a icona", ""), keys.get("Aiuto di Earendel", "")
    ok = len(rows) == 24 and mini == "⌘M" and helpk == "⇧⌘/" and term == "⌃⌘T"
    return g_ok(ctx, ok, f"{len(rows)} commands; terminal {term or '?'} (⌃⌘T since 41d8635e), Riduci a icona {mini or '?'}, Aiuto {helpk or '?'}")


@row("G-014", "Vista › Ingrandisci / Rimpicciolisci / Dimensione reale dopo un cambio di scorciatoia")
def g014(ctx):
    raw = ctx.d.run("menuitems", "Vista", quiet=True)[1]
    ingrandisci = sum(1 for l in raw.splitlines() if l.startswith("Ingrandisci\t"))
    saved0 = g_saved_shortcuts()
    scale = lambda: float(defaults_read("EarendelInterfaceScale") or 100)
    s0, s1, s2, keys = scale(), None, None, ""
    try:
        g_settings(ctx, "Scorciatoie")
        # ⌃⌘J: a letter with no macOS meaning (⌃⌥⌘- of the first run did nothing on the Mac).
        g_record_shortcut(ctx, "Rimpicciolisci", KEY_J, "cmd,ctrl")
        keys = dict(g_shortcut_rows(ctx)).get("Rimpicciolisci", "")
        g_close_settings(ctx)
        ctx.work_window()
        ctx.d.key(KEY_J, "cmd,ctrl")
        ctx.d.wait(lambda: scale() != s0, 3)
        s1 = scale()
        ctx.d.menu("Ingrandisci", bar="Vista")
        ctx.d.wait(lambda: scale() != s1, 3)
        s2 = scale()
    finally:
        g_settings(ctx, "Scorciatoie")
        g_record_shortcut(ctx, "Rimpicciolisci", KEY_MINUS, "cmd")
        restored = dict(g_shortcut_rows(ctx)).get("Rimpicciolisci", "")
        g_close_settings(ctx)
        g_zoom_back(ctx, s0)
    ok = ingrandisci == 1 and keys == "⌃⌘J" and s1 is not None and s1 < s0 and s2 == s0
    return g_ok(ctx, ok, f"Vista has {ingrandisci} «Ingrandisci»; Rimpicciolisci recorded as {keys or '?'}; scale {s0} → {s1} with ⌃⌘J → {s2} after "
                         f"Ingrandisci; keys back to {restored} (saved before «{g_short(saved0, 60)}», now «{g_short(g_saved_shortcuts(), 60)}»); "
                         f"scale now {scale()}")


@row("G-015", "Barra laterale: tasti accanto a «Nuova sessione»")
def g015(ctx):
    helps = lambda: [r["help"] for r in ctx.d.find("AXButton", "=Nuova sessione", window=WORK) if r.get("web") == "0"]
    before = helps()
    try:
        g_settings(ctx, "Scorciatoie")
        g_record_shortcut(ctx, "Nuova sessione", KEY_N, "cmd,opt")
        g_close_settings(ctx)
        ctx.work_window()
        during = ctx.d.wait(lambda: (h := helps()) and any("⌥⌘N" in x for x in h) and h, 4) or helps()
    finally:
        g_settings(ctx, "Scorciatoie")
        g_record_shortcut(ctx, "Nuova sessione", KEY_N, "cmd")
        g_close_settings(ctx)
    after = helps()
    return g_ok(ctx, any("⌥⌘N" in x for x in during) and any("⌘N" in x and "⌥" not in x for x in after),
                f"sidebar «Nuova sessione» help: before {before}, with ⌥⌘N {during}, after restoring ⌘N {after}")


@row("G-016", "⌘W con Impostazioni davanti")
def g016(ctx):
    tabs = lambda: ctx.d.find("AXRadioButton", "*", window=WORK, within="=" + ctx.L("Sessioni aperte"))
    before = len(tabs())
    g_settings(ctx)
    ctx.d.key(KEY_W, "cmd")
    gone = ctx.d.wait(lambda: SET not in ctx.d.windows(), 4)
    after = len(tabs())
    g_close_settings(ctx)
    return g_ok(ctx, gone and after == before, f"Impostazioni closed by ⌘W: {bool(gone)}; session tabs {before} → {after}")


# --- G.2 Impostazioni: finestra, sezioni, pagine ---------------------------------------------

@row("G-017", "Impostazioni: dimensione dalla finestra principale, non ridimensionabile")
def g017(ctx):
    """Since fc687116 Impostazioni opens as large as the work window less 50 pt a side, at least
    1100×760 and never more than its screen (SettingsWindow.swift:181-193), and keeps that size:
    contentMinSize = contentMaxSize. In --foreground a drag of its corner must not change it."""
    dragged = None
    try:
        ctx.work_window()
        main = g_window_frame(ctx, WORK)
        g_settings(ctx)
        frame = g_window_frame(ctx, SET)
        if ctx.d.foreground and frame:
            x, y, w, h = frame
            ctx.d.drag(x + w - 3, y + h - 3, x + w - 103, y + h - 83)
            time.sleep(0.8)
            dragged = g_window_frame(ctx, SET)
    finally:
        g_close_settings(ctx)
    if not main or not frame:
        return g_ok(ctx, False, f"frames not readable: main {main}, settings {frame}")
    screen = next((d for d in ctx.d.displays() if d.contains((main[0] + main[2] / 2, main[1] + main[3] / 2))), None)
    want_w, want_h = max(1100, main[2] - 100), max(760, main[3] - 100)
    if screen:
        want_w, want_h = min(want_w, screen.w), min(want_h, screen.h)
    sized = abs(frame[2] - want_w) <= 2 and abs(frame[3] - want_h) <= 2
    fixed = dragged is None or dragged[2:] == frame[2:]
    return g_ok(ctx, sized and fixed, f"Impostazioni {frame[2]}×{frame[3]} with the main window {main[2]}×{main[3]} (expected {want_w:.0f}×{want_h:.0f}); "
                                      f"after a corner drag {dragged[2:] if dragged else 'not tried (background)'}")


SECTIONS = ["Generale", "Aspetto", "Notifiche", "Scorciatoie", "Chat", "Sessioni", "Modelli", "Progetti",
            "Spazio di lavoro", "Sicurezza", "Connessioni", "Voce", "Memoria e copia", "Diagnostica", "Avanzate"]


@row("G-018", "Impostazioni › colonna sinistra: 15 sezioni")
def g018(ctx):
    try:
        g_settings(ctx)
        seen = []
        for r in g_tree(ctx, SET):
            name = r["title"] or r["desc"] or r["value"]
            if name in SECTIONS and name not in seen:
                seen.append(name)
    finally:
        g_close_settings(ctx)
    return g_ok(ctx, seen == SECTIONS, f"order seen: {', '.join(seen)}")


@row("G-019", "Impostazioni: una pagina per sottosezione")
def g019(ctx):
    out, ok = [], True
    try:
        for section, sub in (("Aspetto", "Codice"), ("Aspetto", "Finestra"), ("Sessioni", "Archiviate"),
                             ("Spazio di lavoro", "Terminale"), ("Sicurezza", "Segreti")):
            crumb = g_settings(ctx, section, sub)
            titled = sub in [r["value"] for r in g_tree(ctx, SET) if r["role"] == "AXStaticText"]
            ok &= crumb == f"Impostazioni › {section} › {sub}" and titled
            out.append(f"{section} › {sub}: «{crumb}», page title shown {titled}")
    finally:
        g_close_settings(ctx)
    return g_ok(ctx, ok, "; ".join(out))


@row("G-020", "Impostazioni: fuoco sulla ricerca all'apertura")
def g020(ctx):
    try:
        ctx.work_window()
        ctx.d.key(KEY_COMMA, "cmd")
        if not ctx.d.wait(lambda: SET in ctx.d.windows(), 4):
            ctx.d.raise_window(SET)
        time.sleep(0.5)
        ctx.d.type("tema")
        value = ctx.d.value("AXTextField", "=Cerca (⌘F)", window=SET)
        results = g_wait_text(ctx, "Chiaro o scuro", timeout=4)
        ok = value == "tema" and "Chiaro o scuro" in results
        g_clear_field(ctx)
        return g_ok(ctx, ok, f"after ⌘, and «tema» typed at once: search field «{value}»; result «Chiaro o scuro» listed: {'Chiaro o scuro' in results}")
    finally:
        ctx.d.key(KEY_ESCAPE)
        g_close_settings(ctx)


@row("G-021", "Impostazioni › piè di pagina: Esporta / Importa separati")
def g021(ctx):
    try:
        g_settings(ctx)
        f = {n: (g_frames(ctx, SET, "AXButton", n) or [None])[0] for n in ("Esporta le impostazioni", "Importa le impostazioni", "Ripristina i predefiniti")}
    finally:
        g_close_settings(ctx)
    e, i, r = f.values()
    if not (e and i and r):
        return g_ok(ctx, False, f"footer buttons not all found: {[k for k, v in f.items() if not v]}")
    gap1, gap2 = i[1] - (e[1] + e[3]), r[1] - (i[1] + i[3])
    return g_ok(ctx, e[1] < i[1] < r[1] and gap2 > gap1 >= 0,
                f"y Esporta {e[1]}, Importa {i[1]}, Ripristina {r[1]}; gaps {gap1} pt then {gap2} pt")


@row("G-022", "Impostazioni › Ripristina i predefiniti… con comandi sempre permessi")
def g022(ctx):
    allowed = len(g_json("arc-settings.json").get("allow_commands") or [])
    try:
        g_settings(ctx)
        ctx.d.press("AXButton", "=Ripristina i predefiniti", window=SET)
        text = g_sheet_text(ctx, SET)
        buttons = [b["title"] for b in ctx.d.find("AXButton", "*", window=SET, sheet=True)]
        g_cancel_sheet(ctx, SET)
        kept = len(g_json("arc-settings.json").get("allow_commands") or []) == allowed
    finally:
        g_close_settings(ctx)
    seen = f"sheet «{g_short(text, 160)}», buttons {buttons}; Annulla pressed, nothing reset: {kept}"
    if allowed == 0:
        ok = "sempre permessi" not in text and "Ripristina e togli i comandi permessi" not in buttons and "Annulla" in buttons
        return ("NOT_RUN", f"no command in «Consenti sempre» (arc-settings.json): checked the case without: {seen}") if (ok or ctx.d.dry) \
            else ("FAIL", f"without allowed commands: {seen}")
    ok = f"I comandi sempre permessi ({allowed}) restano" in text and "Ripristina e togli i comandi permessi" in buttons
    return g_ok(ctx, ok and kept, f"{allowed} allowed commands: {seen}")


@row("G-023", "Impostazioni › percorso in Fornitori")
def g023(ctx):
    try:
        first = g_settings(ctx, "Modelli", "Fornitori cloud")
        ctx.d.press("AXButton", "=Modelli", window=SET, within="=Percorso")
        ctx.d.wait(lambda: g_crumb(ctx) != first, 3)
        second = g_crumb(ctx)
        ctx.d.press("AXButton", "=Impostazioni", window=SET, within="=Percorso")
        ctx.d.wait(lambda: g_crumb(ctx) != second, 3)
        third = g_crumb(ctx)
    finally:
        g_close_settings(ctx)
    ok = first == "Impostazioni › Modelli › Fornitori cloud" and second == "Impostazioni › Modelli › Sul Mac" and third.startswith("Impostazioni › Generale")
    return g_ok(ctx, ok, f"«{first}» → Fornitori: «{second}» → Impostazioni: «{third}»")


def _search(ctx, word: str) -> str:
    ctx.d.focus("AXTextField", "=Cerca (⌘F)", window=SET, required=False)
    g_clear_field(ctx)
    ctx.d.type(word)
    time.sleep(0.6)
    before = g_crumb(ctx)
    ctx.d.key(KEY_RETURN)
    ctx.d.wait(lambda: g_crumb(ctx) != before, 3)
    return g_crumb(ctx)


@row("G-024", "Impostazioni › ricerca: budget, chatgpt, endpoint, sotto-agente")
def g024(ctx):
    """«Aiutanti» is «Sotto-agenti» since 6da74329 (founder, 2026-11-02): the search finds the page
    by the word now in use."""
    want = {"budget": "Impostazioni › Modelli › Fornitori cloud", "chatgpt": "Impostazioni › Modelli › Fornitori cloud",
            "endpoint": "Impostazioni › Modelli › Fornitori cloud", "sotto-agente": "Impostazioni › Modelli › Sotto-agenti"}
    got = {}
    try:
        g_settings(ctx, "Generale")
        for word in want:
            got[word] = _search(ctx, word)
        ctx.d.focus("AXTextField", "=Cerca (⌘F)", window=SET, required=False)
        g_clear_field(ctx)
    finally:
        g_close_settings(ctx)
    return g_ok(ctx, all(got[w] == want[w] for w in want), "; ".join(f"«{w}» → «{c}»" for w, c in got.items()))


@row("G-025", "Impostazioni: controlli propri (interruttori, menu, pulsanti, campi)")
def g025(ctx):
    try:
        g_settings(ctx, "Modelli", "Fornitori cloud")
        shots = g_shot(ctx, "chiavi-api")
        roles = sorted({r["role"] for r in g_tree(ctx, SET)} & {"AXCheckBox", "AXPopUpButton", "AXButton", "AXTextField"})
    finally:
        g_close_settings(ctx)
    return "NOT_RUN", f"{FOUNDER} (visual): pill shapes and accent colours need eyes; pictures {shots or 'none'} in {ctx.run_dir.name}; roles seen {roles}"


# --- G.3 Fornitori › Account -----------------------------------------------------------------

def _accounts(ctx, others: bool = True) -> str:
    """Fornitori › Account, with «Collega un altro fornitore» opened when asked; returns its text."""
    g_settings(ctx, "Modelli", "Fornitori cloud")
    if others and not ctx.d.find("AXButton", "=Chiudi", window=SET, limit=1):
        ctx.d.press("AXButton", "=Collega un altro fornitore", window=SET, required=False)
        time.sleep(0.6)
    return g_wait_text(ctx, "ChatGPT (Plus/Pro)", timeout=4)


def _chatgpt_connected(blob: str) -> bool:
    return "Collegato come" in blob or "Collegato." in blob


@row("G-026", "Fornitori › Account: pagina")
def g026(ctx):
    """The page of fc687116: «Collega un account» (Esegui i modelli in locale, Hai una chiave API?),
    «Collegati», and «Collega un altro fornitore», which shows ChatGPT/Anthropic/xAI and becomes Chiudi."""
    try:
        closed = (g_settings(ctx, "Modelli", "Fornitori cloud"), g_blob(ctx))[1]
        opened = _accounts(ctx)
        chiudi = bool(ctx.d.find("AXButton", "=Chiudi", window=SET, limit=1))
        ctx.d.press("AXButton", "=Chiudi", window=SET, required=False)
        time.sleep(0.6)
        again = g_blob(ctx)
        local = bool(ctx.d.find("AXButton", "=Esegui i modelli in locale", window=SET, limit=1))
        ctx.d.press("AXButton", "=Esegui i modelli in locale", window=SET, required=False)
        to_arc = ctx.d.wait(lambda: g_crumb(ctx) == "Impostazioni › Modelli › Sul Mac", 4)
    finally:
        g_close_settings(ctx)
    need = ["Collega un account", "Esegui i modelli in locale", "Hai una chiave API?", "Collegati", "Collega un altro fornitore"]
    miss = g_missing(closed, need) + g_missing(opened, ["ChatGPT (Plus/Pro)", "Anthropic (Claude)", "xAI (Grok)", "Portachiavi"])
    hidden = "Anthropic (Claude)" not in again
    return g_ok(ctx, not miss and chiudi and hidden and local and to_arc,
                f"missing {miss or 'none'}; «Collega un altro fornitore» → «Chiudi» {chiudi}, closed again hides the others {hidden}; "
                f"«Esegui i modelli in locale» opens Fornitori › Arc {bool(to_arc)} (ProviderAccounts.swift:140-240)")


@row("G-027", "Fornitori › Account › ChatGPT: stato iniziale")
def g027(ctx):
    try:
        blob = _accounts(ctx)
    finally:
        g_close_settings(ctx)
    if _chatgpt_connected(blob) and not ctx.d.dry:
        return "NOT_RUN", "a ChatGPT account is connected: the not-connected state shows only after Scollega (requires the operator)"
    ok = "Usa il tuo abbonamento ChatGPT Plus o Pro nelle chat, senza chiave API." in blob and "Continua con ChatGPT" in blob
    no_cloud = "Il motore dei modelli in uso non ha il cloud" in blob
    return g_ok(ctx, ok, f"not connected: text and «Continua con ChatGPT» shown {ok}; «motore senza cloud» note shown {no_cloud} (expected only with another engine)")


not_run("G-028", "Fornitori › Account › ChatGPT: Continua con ChatGPT", f"{FOUNDER}: ChatGPT account and sign-in in the browser")
not_run("G-029", "Fornitori › Account › ChatGPT: avviso alla prima connessione", f"{FOUNDER}: shows once after the first sign-in (G-028)")


@row("G-030", "Fornitori › Account › ChatGPT: Gestisci l’utilizzo")
def g030(ctx):
    try:
        blob = _accounts(ctx)
        shown = bool(ctx.d.find("AXButton", "=Gestisci l’utilizzo", window=SET, limit=1))
    finally:
        g_close_settings(ctx)
    if _chatgpt_connected(blob):
        return "NOT_RUN", f"needs the account: pressing opens chatgpt.com in the browser ({FOUNDER}); the button is shown: {shown}"
    return ("NOT_RUN", f"needs a connected ChatGPT account; checked: hidden while not connected ({not shown})") if (not shown or ctx.d.dry) \
        else ("FAIL", "«Gestisci l’utilizzo» shown with no account connected")


@row("G-031", "Fornitori › Account › ChatGPT: Scollega (fino alla conferma)")
def g031(ctx):
    try:
        blob = _accounts(ctx)
        if not _chatgpt_connected(blob) and not ctx.d.dry:
            return "NOT_RUN", "needs a connected ChatGPT account (requires the operator)"
        ctx.d.press("AXButton", "=Scollega", window=SET)
        text = g_sheet_text(ctx, SET)
        g_cancel_sheet(ctx, SET)
        still = _chatgpt_connected(g_blob(ctx))
    finally:
        g_close_settings(ctx)
    ok = "Scollegare ChatGPT?" in text and "Earendel revoca l’accesso e lo toglie dal Portachiavi." in text
    return g_ok(ctx, ok and still, f"sheet «{g_short(text, 160)}»; Annulla pressed, still connected: {still}")


not_run("G-032", "Fornitori › Account › ChatGPT: stati di errore", "only when they happen (expired sign-in, plan not allowed, limit reached): not provoked")


@row("G-033", "Fornitori › Account: Anthropic (Claude) / xAI (Grok)")
def g033(ctx):
    try:
        blob = _accounts(ctx)
        ctx.d.press("AXButton", "=Chiudi", window=SET, required=False)
    finally:
        g_close_settings(ctx)
    now = ["Anthropic non consente di usare l’abbonamento Claude in altre app: per Claude serve una chiave API, nella pagina Fornitori › Chiavi API.",
           "Non disponibile: xAI non ha pubblicato una regola per l’accesso con l’abbonamento. Puoi usare una chiave API, nella pagina Fornitori › Chiavi API."]
    miss = g_missing(blob, now)
    return g_ok(ctx, not miss, f"both rows without buttons, texts end «nella pagina Fornitori › Chiavi API» instead of «qui sotto» "
                                    f"(ProviderAccounts.swift:45-48); missing {miss or 'none'}")


# --- G.4 Fornitori › Chiavi API ---------------------------------------------------------------

def _cloud(ctx) -> str:
    g_settings(ctx, "Modelli", "Fornitori cloud")
    return g_wait_text(ctx, "Budget", timeout=5)


@row("G-034", "Fornitori › Chiavi API: pagina")
def g034(ctx):
    try:
        blob = _cloud(ctx)
    finally:
        g_close_settings(ctx)
    miss = g_missing(blob, ["Chiavi API", "Anthropic, OpenAI e xAI con le tue chiavi: incolli la chiave, premi Collega, scegli i modelli. Arc Light, Medium e Heavy restano sul Mac.",
                            "Anthropic", "OpenAI", "xAI (Grok)", "Budget"])
    return g_ok(ctx, not miss, f"missing {miss or 'none'}")


@row("G-035", "Fornitori › Chiavi API › Usa i modelli cloud")
def g035(ctx):
    before = g_json("cloud.json").get("enabled")
    seen = []
    try:
        _cloud(ctx)
        for _ in range(2):
            ctx.d.press("AXCheckBox", "=Usa i modelli cloud", window=SET)
            time.sleep(1.2)
            seen.append((g_json("cloud.json").get("enabled"), "Accesi: ogni chat" in g_blob(ctx), "Spenti: tutto resta sul Mac" in g_blob(ctx)))
    finally:
        if g_json("cloud.json").get("enabled") != before and not ctx.d.dry:
            ctx.d.press("AXCheckBox", "=Usa i modelli cloud", window=SET, required=False)
            time.sleep(1.0)
        g_close_settings(ctx)
    flipped = len(seen) == 2 and seen[0][0] != before and seen[1][0] == before
    texts = all((on and a) or (not on and s) for on, a, s in seen)
    return g_ok(ctx, flipped and texts, f"cloud.json enabled {before} → {[s[0] for s in seen]}; texts now «Accesi: ogni chat può scegliere…» / "
                                             f"«Spenti: tutto resta sul Mac finché non li accendi.» (CloudSettingsView.swift:187-188) shown {texts}; restored {g_json('cloud.json').get('enabled') == before}")


@row("G-036", "Fornitori › Chiavi API › fornitore: Attivo")
def g036(ctx):
    cloud = g_json("cloud.json")
    if not cloud.get("enabled") and not ctx.d.dry:
        return "NOT_RUN", "cloud models are off: turning them on is G-035; this row needs them on"
    provider, nth = next(((p, i) for i, p in enumerate(("anthropic", "openai", "xai"), 1) if (cloud.get(p) or {}).get("enabled")), ("xai", 3))
    label = {"anthropic": "Anthropic", "openai": "OpenAI", "xai": "xAI (Grok)"}[provider]
    seen = []
    try:
        _cloud(ctx)
        for _ in range(2):
            ctx.d.act("press", "AXCheckBox", "=Attivo", window=SET, nth=nth)
            time.sleep(1.2)
            seen.append(((g_json("cloud.json").get(provider) or {}).get("enabled"), g_blob(ctx)))
    finally:
        if (g_json("cloud.json").get(provider) or {}).get("enabled") is not True and not ctx.d.dry:
            ctx.d.act("press", "AXCheckBox", "=Attivo", window=SET, nth=nth, required=False)
        g_close_settings(ctx)
    off_text = f"{label} spento." in (seen[0][1] if seen else "")
    on_text = f"{label} acceso: scegli il modello di ogni chat dal selettore" in (seen[1][1] if len(seen) > 1 else "")
    ok = [s[0] for s in seen] == [False, True]
    return g_ok(ctx, ok and off_text and on_text, f"{label} enabled → {[s[0] for s in seen]} in cloud.json; messages «{label} spento.» {off_text}, "
                                                       f"«{label} acceso: …» {on_text} instead of «Salvato.» (CloudSettingsView.swift:295)")


@row("G-037", "Fornitori › Chiavi API › fornitore: Chiave API · Salva chiave")
def g037(ctx):
    try:
        _cloud(ctx)
        ctx.d.act("press", "AXButton", "=Salva chiave", window=SET, nth=2)  # OpenAI's, with its field empty
        blob = g_wait_text(ctx, "Incolla prima la chiave.", timeout=3)
    finally:
        g_close_settings(ctx)
    ok = "Incolla prima la chiave." in blob
    return ("NOT_RUN", f"{FOUNDER}: saving a key; checked: Salva chiave with the field empty says «Incolla prima la chiave.»") if ok or ctx.d.dry \
        else ("FAIL", "Salva chiave with the field empty did not say «Incolla prima la chiave.»")


PROVIDERS = {"anthropic": "Anthropic", "openai": "OpenAI", "xai": "xAI (Grok)"}


def _keyed(cloud: dict) -> str | None:
    """The first provider whose key is saved and whose models are chosen (cloud.json): Collega
    with it lists the provider's models and, models being chosen already, changes nothing
    (CloudSettingsView.swift:317-331). The key itself is never typed or read."""
    return next((p for p in ("anthropic", "openai", "xai") if (cloud.get(p) or {}).get("models")), None)


def _collega(ctx, provider: str) -> str:
    """Fornitori › Chiavi API › the provider's Collega; returns the page's text once it answered."""
    _cloud(ctx)
    ctx.d.act("press", "AXButton", "=Collega", window=SET, nth=("anthropic", "openai", "xai").index(provider) + 1)
    label = PROVIDERS[provider]
    return ctx.d.wait(lambda: g_blob_if(ctx, lambda b: "modelli per la tua chiave" in b or "Non collegato:" in b or f"{label} non offre" in b), 30) or g_blob(ctx)


@row("G-038", "Fornitori › Chiavi API › fornitore: Collega")
def g038(ctx):
    cloud = g_json("cloud.json")
    provider = _keyed(cloud)
    if not provider and not ctx.d.dry:
        return "NOT_RUN", f"{FOUNDER}: no provider has a saved key with chosen models"
    provider = provider or "anthropic"
    before = (cloud.get(provider) or {}).get("models")
    try:
        blob = _collega(ctx, provider)
    finally:
        g_close_settings(ctx)
    keyless = [PROVIDERS[p] for p in ("anthropic", "openai", "xai") if not (cloud.get(p) or {}).get("models")]
    said = re.search(r"\d+ modelli per la tua chiave\. Accendi quelli che vuoi nel selettore della chat\.", blob)
    unchanged = (g_json("cloud.json").get(provider) or {}).get("models") == before
    nokey = not keyless or "Incolla prima la chiave e premi Salva chiave." in blob
    return g_ok(ctx, said and unchanged and nokey, f"{PROVIDERS[provider]} Collega → «{said.group(0) if said else g_short(blob[-160:], 160)}»; chosen models unchanged {unchanged}; "
                                                    f"without a key ({keyless or 'none'}) «Incolla prima la chiave e premi Salva chiave.» {nokey}")


@row("G-039", "Fornitori › Chiavi API › fornitore: elenco dei modelli con prezzo")
def g039(ctx):
    provider = _keyed(g_json("cloud.json"))
    if not provider and not ctx.d.dry:
        return "NOT_RUN", f"{FOUNDER}: no provider has a saved key with chosen models"
    try:
        blob = _collega(ctx, provider or "anthropic")
    finally:
        g_close_settings(ctx)
    prices = re.findall(r"[\d,]+ \$ / [\d,]+ \$ per milione di token \(ingresso / uscita\)(?:, prezzo prudente)?", blob)
    return g_ok(ctx, len(prices) >= 1 and "Consigliato dal fornitore." in blob,
                f"{len(prices)} priced rows (e.g. «{prices[0] if prices else '?'}»); «Consigliato dal fornitore.» shown {'Consigliato dal fornitore.' in blob}")
@row("G-040", "Fornitori › Chiavi API › fornitore › modello: interruttore")
def g040(ctx):
    cloud = g_json("cloud.json")
    provider = _keyed(cloud)
    if not provider and not ctx.d.dry:
        return "NOT_RUN", f"{FOUNDER}: no provider has a saved key with chosen models"
    provider = provider or "anthropic"
    ids = lambda: [m.get("id") for m in (g_json("cloud.json").get(provider) or {}).get("models", [])]
    before, picked, during, said = ids(), "", [], False
    try:
        _collega(ctx, provider)
        chosen = {m.get("label") for m in (cloud.get(provider) or {}).get("models", [])}
        off = [r for r in ctx.d.find("AXCheckBox", "*", window=SET)
               if r["value"] == "0" and (r["desc"] or r["title"]) not in chosen | {"Usa i modelli cloud", "Attivo"}]
        picked = (off[0]["desc"] or off[0]["title"]) if off else ""
        if picked:
            ctx.d.press("AXCheckBox", "=" + picked, window=SET)
            ctx.d.wait(lambda: len(ids()) > len(before), 4)
            during = ids()
            said = f"Modelli di {PROVIDERS[provider]} salvati: compaiono nel selettore della chat, nel gruppo «Nel cloud»." in g_blob(ctx)
    finally:
        if picked and ids() != before and not ctx.d.dry:
            ctx.d.press("AXCheckBox", "=" + picked, window=SET, required=False)
            ctx.d.wait(lambda: ids() == before, 4)
        g_close_settings(ctx)
    return g_ok(ctx, picked and len(during) == len(before) + 1 and said and ids() == before,
                f"turned on «{picked or '?'}»: cloud.json models {before} → {during}; message shown {said}; turned off again → {ids()}")


@row("G-041", "Fornitori › Chiavi API › fornitore: riga «Scelti: …»")
def g041(ctx):
    cloud = g_json("cloud.json")
    lines = {p: "Scelti: " + ", ".join(m.get("label") or m.get("id") for m in (cloud.get(p) or {}).get("models", [])) + ". Premi Collega per cambiarli."
             for p in ("anthropic", "openai", "xai") if (cloud.get(p) or {}).get("models")}
    if not lines and not ctx.d.dry:
        return "NOT_RUN", "no provider has chosen models in cloud.json (needs G-038, G-040 by the founder)"
    try:
        blob = _cloud(ctx)
    finally:
        g_close_settings(ctx)
    # After a Collega in the same app session (G-038) the row says what Collega answered instead.
    miss = [l for l in lines.values() if l not in blob]
    collega = re.findall(r"\d+ modelli per la tua chiave\.", blob)
    return g_ok(ctx, len(miss) <= len(collega), f"expected from cloud.json {list(lines.values())}; missing {miss or 'none'}; "
                                                f"rows showing a Collega answer instead {len(collega)}")


@row("G-042", "Fornitori › Chiavi API › fornitore: Rimuovi (fino alla conferma)")
def g042(ctx):
    cloud = g_json("cloud.json")
    keyed = [p for p in ("anthropic", "openai", "xai") if (cloud.get(p) or {}).get("models")]
    if not keyed and not ctx.d.dry:
        return "NOT_RUN", "no saved key: «Rimuovi» shows only beside a key"
    label = {"anthropic": "Anthropic", "openai": "OpenAI", "xai": "xAI (Grok)"}[keyed[0] if keyed else "anthropic"]
    try:
        _cloud(ctx)
        ctx.d.press("AXButton", "=Rimuovi", window=SET)  # the first «Rimuovi»: the first provider with a key
        text = g_sheet_text(ctx, SET)
        g_cancel_sheet(ctx, SET)
        blob = g_blob(ctx)
    finally:
        g_close_settings(ctx)
    ok = f"Rimuovere la chiave di {label}?" in text and f"Le chat che usano {label} risponderanno con Arc sul Mac finché non ne salvi un’altra." in text
    kept = "Salvata nel Portachiavi di macOS: non si vede più." in blob
    return g_ok(ctx, ok and kept, f"sheet «{g_short(text, 180)}»; Annulla pressed, key still saved: {kept}")


def _budget(ctx) -> str:
    """The daily budget popup by the title it shows: its row's label sits on the stack of popup,
    field and Salva (CloudSettingsView.swift:153), so the popup itself has none (second run
    2026-11-04: G-043 read no items and G-044 typed into the sidebar's search)."""
    for r in ctx.d.find("AXPopUpButton", "*", window=SET):
        if r["value"].endswith("al giorno") or r["value"] == "Altro…":
            return "v=" + r["value"]
    return "v~al giorno"


def _budget_restore(ctx, value) -> None:
    """Puts the daily budget back through the page: a menu choice, or Altro… with the value."""
    if value is None or ctx.d.dry or g_json("cloud.json").get("daily_budget_usd") == value:
        return
    title = {1.0: "1,00 $ al giorno", 5.0: "5,00 $ al giorno", 20.0: "20,00 $ al giorno"}.get(float(value))
    if title:
        g_pick(ctx, "Budget giornaliero", title, match=_budget(ctx))
    else:
        g_pick(ctx, "Budget giornaliero", "Altro…", match=_budget(ctx))
        g_clear_field(ctx)
        ctx.d.type(f"{float(value):.2f}".replace(".", ","))
        ctx.d.press("AXButton", "=Salva", window=SET, required=False)
    time.sleep(1.0)


@row("G-043", "Fornitori › Chiavi API › Budget: budget giornaliero (menu)")
def g043(ctx):
    before = g_json("cloud.json").get("daily_budget_usd")
    try:
        _cloud(ctx)
        items = g_popup_items(ctx, "Budget giornaliero", match=_budget(ctx))
        target = "5,00 $ al giorno" if before != 5 else "1,00 $ al giorno"
        g_pick(ctx, "Budget giornaliero", target, match=_budget(ctx))
        blob = g_wait_text(ctx, "Budget salvato.", timeout=4)
        saved = g_json("cloud.json").get("daily_budget_usd")
        line = re.search(r"Oggi [\d,]+ \$ di [\d,]+ \$ · \d+ richieste", blob)
    finally:
        _budget_restore(ctx, before)
        g_close_settings(ctx)
    ok = items[:4] == ["1,00 $ al giorno", "5,00 $ al giorno", "20,00 $ al giorno", "Altro…"] and "Budget salvato." in blob and saved == float(target[:target.index(",")]) and line
    return g_ok(ctx, ok, f"items {items}; chose «{target}» → cloud.json {saved}; «Budget salvato.» shown; row «{line.group(0) if line else '?'}»; "
                         f"restored to {g_json('cloud.json').get('daily_budget_usd')} (was {before})")


@row("G-044", "Fornitori › Chiavi API › Budget: Altro… · campo · Salva")
def g044(ctx):
    before = g_json("cloud.json").get("daily_budget_usd")
    try:
        _cloud(ctx)
        g_pick(ctx, "Budget giornaliero", "Altro…", match=_budget(ctx))
        ctx.d.type("2,50")
        ctx.d.press("AXButton", "=Salva", window=SET)
        ctx.d.wait(lambda: g_json("cloud.json").get("daily_budget_usd") == 2.5, 4)
        first = g_json("cloud.json").get("daily_budget_usd")
        # After a save the field may hide again: Altro… once more puts the cursor in it (the 4th run
        # typed «600» into another field and never saw the message).
        g_pick(ctx, "Budget giornaliero", "Altro…", match=_budget(ctx))
        g_clear_field(ctx)
        ctx.d.type("600")
        ctx.d.press("AXButton", "=Salva", window=SET)
        blob = g_wait_text(ctx, "Scrivi un budget da 0 a 500 dollari", timeout=3)
        second = g_json("cloud.json").get("daily_budget_usd")
    finally:
        _budget_restore(ctx, before)
        g_close_settings(ctx)
    ok = first == 2.5 and second == 2.5 and "Scrivi un budget da 0 a 500 dollari, per esempio 2 o 2,50." in blob
    return g_ok(ctx, ok, f"«2,50» typed in the field that took the focus → cloud.json {first}; «600» refused with the message, file still {second}; "
                         f"restored to {g_json('cloud.json').get('daily_budget_usd')} (was {before})")


@row("G-045", "Fornitori › Chiavi API › Budget: Speso oggi")
def g045(ctx):
    try:
        blob = _cloud(ctx)
        bars = ctx.d.find("AXProgressIndicator", "*", window=SET) or ctx.d.find("AXLevelIndicator", "*", window=SET)
    finally:
        g_close_settings(ctx)
    note = "I fornitori fatturano in dollari. Arrivato al budget, le chat cloud rispondono con Arc sul Mac fino a domani." in blob
    usage, budget = g_json("cloud-usage.json"), g_json("cloud.json").get("daily_budget_usd", 0)
    spent = usage.get("spent_usd", 0.0) if usage.get("date") == time.strftime("%Y-%m-%d") else 0.0
    return g_ok(ctx, note and bars, f"bar value {[b['value'] for b in bars]} for {spent:.2f} $ of {budget} $ (cloud-usage.json); note shown {note}")


# --- G.5 Fornitori › Endpoint personalizzati --------------------------------------------------

def _endpoint(ctx) -> str:
    g_settings(ctx, "Modelli", "Fornitori cloud")
    return g_wait_text(ctx, "Il tuo endpoint", timeout=5)


@row("G-046", "Fornitori › Endpoint personalizzati: pagina")
def g046(ctx):
    try:
        blob = _endpoint(ctx)
    finally:
        g_close_settings(ctx)
    miss = g_missing(blob, ["Endpoint personalizzati", "Un server compatibile con OpenAI (LM Studio, un proxy della tua azienda…)",
                            "Earendel non verifica questi server:", "Il tuo endpoint"])
    return g_ok(ctx, not miss, f"missing {miss or 'none'}")


@row("G-047", "Fornitori › Endpoint › Indirizzo · Salva indirizzo")
def g047(ctx):
    before = (g_json("cloud.json").get("custom") or {}).get("base_url")
    try:
        _endpoint(ctx)
        ctx.d.focus("AXTextField", "*", window=SET, nth=2, required=False)  # the page's first field after the sidebar search
        g_clear_field(ctx)
        ctx.d.type("ftp://x")
        ctx.d.press("AXButton", "=Salva indirizzo", window=SET)
        blob = g_wait_text(ctx, "L’indirizzo inizia con https://", timeout=3)
        g_clear_field(ctx)
    finally:
        g_close_settings(ctx)
    after = (g_json("cloud.json").get("custom") or {}).get("base_url")
    ok = "L’indirizzo inizia con https://, oppure con http://127.0.0.1 per un server su questo Mac." in blob and after == before
    return ("NOT_RUN", f"partial: «ftp://x» refused with the message, cloud.json unchanged ({after!r}); saving a valid address not run: "
                       "the page cannot clear it again (CloudSettingsView.swift:349-355)") if ok or ctx.d.dry \
        else ("FAIL", f"«ftp://x»: message shown {'L’indirizzo inizia con https://' in blob}, base_url {before!r} → {after!r}")


@row("G-048", "Fornitori › Endpoint › Chiave API (facoltativa) · Collega")
def g048(ctx):
    base = (g_json("cloud.json").get("custom") or {}).get("base_url")
    try:
        blob = _endpoint(ctx)
    finally:
        g_close_settings(ctx)
    ok = "Facoltativa: solo se il server la chiede." in blob and (base or "Scrivi prima l’indirizzo e premi Salva indirizzo." in blob)
    return ("NOT_RUN", f"partial: without an address «Scrivi prima l’indirizzo e premi Salva indirizzo.» and the key row «Facoltativa…» shown; "
                       "Collega needs a local OpenAI-compatible server running (none is part of the suite)") if ok or ctx.d.dry \
        else ("FAIL", f"texts not shown (address {base!r})")


# --- G.6 Fornitori › Arc ----------------------------------------------------------------------

def _arc(ctx) -> str:
    g_settings(ctx, "Modelli", "Sul Mac")
    return g_wait_text(ctx, "Questo Mac", timeout=6)


@row("G-049", "Modelli › Sul Mac: pagina")
def g049(ctx):
    try:
        blob = _arc(ctx)
    finally:
        g_close_settings(ctx)
    order = ["Arc Light,", "Arc Medium,", "Arc Heavy,", "Questo Mac", "Libreria dei modelli", "Trova altri modelli", "Aggiungi file modello…"]
    pos = [blob.find(t) for t in order]
    return g_ok(ctx, all(p >= 0 for p in pos) and pos == sorted(pos), f"local library and GGUF on the same page, positions {pos}")


@row("G-050", "Modelli › Sul Mac › Questo Mac: memoria")
def g050(ctx):
    try:
        _arc(ctx)
        ctx.d.press("AXDisclosureTriangle", "=Questo Mac", window=SET)
        blob = g_wait_text(ctx, "per i modelli di Arc insieme", timeout=4)
    finally:
        g_close_settings(ctx)
    size = int(subprocess.run(["sysctl", "-n", "hw.memsize"], capture_output=True, text=True).stdout or 0)
    total = f"{size / 1e9:.1f}".replace(".", ",") + " GB"
    budget = re.search(r"Fino a ([\d,]+) GB per i modelli di Arc insieme", blob)
    within = budget and float(budget.group(1).replace(",", ".")) < size / 1e9
    return g_ok(ctx, total in blob and within, f"sysctl {total}; budget {budget.group(1) if budget else '?'} GB")


@row("G-051", "Modelli › Sul Mac › Light / Medium / Heavy")
def g051(ctx):
    try:
        _arc(ctx)
        cards = [r for role in ("Light", "Medium", "Heavy")
                 for r in ctx.d.find("AXButton", "^Arc " + role + ",", window=SET, limit=1)]
    finally:
        g_close_settings(ctx)
    valid = [r for r in cards if len((r["desc"] or r["title"]).split(", ")) >= 3 and
             any(state in r["value"] for state in ("in memoria", "scaricato", "da scaricare", "scarico…"))]
    return g_ok(ctx, len(valid) == 3, f"three selectable roles announce model, purpose and state: {len(valid)}/3")


@row("G-052", "Modelli › Sul Mac › Modelli di Arc: Scarica e configura")
def g052(ctx):
    try:
        shown = "Scarica e configura" in _arc(ctx)
    finally:
        g_close_settings(ctx)
    return "NOT_RUN", f"would download (POST /earendel/downloads/resume); the button is shown now: {shown}"


@row("G-053", "Modelli › Sul Mac › catalogo con badge")
def g053(ctx):
    try:
        blob = _arc(ctx)
    finally:
        g_close_settings(ctx)
    columns = ["RAM", "Disco", "Contesto", "Quant."]
    filters = ["Tutti i modelli", "Su disco", "In download", "Incompatibili"]
    return g_ok(ctx, all(t in blob for t in columns + filters), f"catalog metrics {columns} and compatibility/availability filters {filters}")


@row("G-054", "Modelli › Sul Mac › catalogo: stato a destra")
def g054(ctx):
    try:
        blob = _arc(ctx)
        actions = ctx.d.find("AXButton", "^Usa come ", window=SET)
    finally:
        g_close_settings(ctx)
    states = [s for s in ("In memoria", "Assegnato a", "Da scaricare", "Non riuscito:") if s in blob]
    return g_ok(ctx, bool(actions) and bool(states), f"model actions {len(actions)}; row states {states}")


@row("G-055", "Modelli › Sul Mac › catalogo: Scarica")
def g055(ctx):
    text, buttons = "", []
    try:
        _arc(ctx)
        rows = ctx.d.find("AXButton", "^Usa come ", window=SET)
        buttons = [(i, r["desc"] or r["title"]) for i, r in enumerate(rows, 1)
                   if r["help"] == "Scarica e scegli questo modello"]
        if buttons:
            ctx.d.press("AXButton", "^Usa come ", window=SET, nth=buttons[0][0])
            text = g_sheet_text(ctx, SET)
            g_cancel_sheet(ctx, SET)  # never «Scarica e usa»: nothing is downloaded
        growing = g_downloading()
    finally:
        g_close_settings(ctx)
    if not buttons and not ctx.d.dry:
        return "NOT_RUN", "no catalog model to download (all on the Mac or too large)"
    ok = text.startswith("Scaricare ") and "da Hugging Face, controllati con la loro impronta SHA-256" in text and not growing
    return g_ok(ctx, ok, f"«{buttons[0] if buttons else '?'}» asks first: «{g_short(text, 200)}»; Annulla pressed, files growing {growing or 'none'} "
                              "(SettingsWindow.swift:1102-1110: «Scarica e usa come …» confirms with the GB)")


not_run("G-056", "Modelli › Sul Mac › catalogo: Annulla durante il download", f"{FOUNDER}: needs a download running (GB from Hugging Face)")


def _use_and_back(ctx, button_match: str) -> dict:
    """Presses a «Usa come …» (or «Usa per …») of a model on the Mac, reads what the page and
    model-engine.json say, then «Torna al modello di Arc» on the card that changed. Returns what was
    seen; the levels end as they were."""
    roles = lambda: g_json("model-engine.json").get("roles", {})
    seen = {"before": roles(), "button": "", "said": "", "during": None, "back_said": "", "after": None}
    rows = ctx.d.find("AXButton", button_match, window=SET)
    # Do not mutate an existing assignment; restoring the default only reverses a new assignment.
    if ctx.d.find("AXButton", "=Torna al modello di Arc", window=SET, limit=1):
        return seen
    choices = [(i, r) for i, r in enumerate(rows, 1)
               if button_match != "^Usa come " or r["help"] == "Scegli questo modello"]
    if not choices:
        return seen
    index, chosen = choices[0]
    seen["button"] = chosen["desc"] or chosen["title"]
    ctx.d.press("AXButton", button_match, window=SET, nth=index)
    said = ctx.d.wait(lambda: g_blob_if(ctx, lambda b: bool(re.search(r"Arc \w+ usa [^⏐]+(da ora|si applica|dal prossimo avvio)|Non scelto:", b))), 20) or ""
    seen["said"] = (re.search(r"(Arc \w+ usa [^⏐]+?(?:da ora\.|lavoro in corso\.|di Earendel\.)|Non scelto:[^⏐]*)", said) or [""])[0] if said else ""
    seen["during"] = roles()
    if ctx.d.wait(lambda: ctx.d.find("AXButton", "=Torna al modello di Arc", window=SET, limit=1), 10):
        ctx.d.press("AXButton", "=Torna al modello di Arc", window=SET)
        back = ctx.d.wait(lambda: g_blob_if(ctx, lambda b: "torna al modello di Arc" in b), 20) or ""
        seen["back_said"] = (re.search(r"Arc \w+ torna al modello di Arc[^⏐]*", back) or [""])[0] if back else ""
    ctx.d.wait(lambda: roles() == seen["before"], 10)
    seen["after"] = roles()
    return seen


@row("G-057", "Modelli › Sul Mac › catalogo: Usa per Light/Medium/Heavy")
def g057(ctx):
    try:
        _arc(ctx)
        seen = _use_and_back(ctx, "^Usa come ")
    finally:
        g_close_settings(ctx)
    if not seen["button"] and not ctx.d.dry:
        return "NOT_RUN", "no catalog model on the Mac that a level does not use already (needs a download)"
    ok = seen["said"].startswith("Arc ") and seen["after"] == seen["before"]
    return g_ok(ctx, ok, f"«{seen['button']}» → «{seen['said']}», model-engine.json roles {seen['before']} → {seen['during']}; "
                              f"«Torna al modello di Arc» → «{seen['back_said']}», roles {seen['after']} (the button is «Usa come …» now: commit 3313df7c)")


@row("G-058", "Modelli › Sul Mac › catalogo: Torna al modello di Arc")
def g058(ctx):
    try:
        _arc(ctx)
        seen = _use_and_back(ctx, "^Usa come ")
    finally:
        g_close_settings(ctx)
    if not seen["button"] and not ctx.d.dry:
        return "NOT_RUN", "no catalog model on the Mac to switch to (needs a download)"
    ok = "torna al modello di Arc" in seen["back_said"] and seen["after"] == seen["before"]
    return g_ok(ctx, ok, f"after «{seen['button']}»: «Torna al modello di Arc» on the level's card → «{seen['back_said']}»; roles {seen['during']} → {seen['after']}")


def _hf_search(ctx, words: str) -> str:
    """Types `words` in «Cerca su Hugging Face» and presses Cerca. The field is the text field on
    the line of the «Cerca» button (the page has others; the sidebar's search comes first)."""
    fields = g_frames(ctx, SET, "AXTextField")
    cerca = [f for f in g_frames(ctx, SET, "AXButton") if " AXButton · Cerca · " in f[4]]
    if not ctx.d.dry:
        if not cerca:
            raise AssertionError("Hugging Face search button is missing")
        y = cerca[0][1] + cerca[0][3] / 2
        near = [i for i, f in enumerate(fields, 1) if abs(f[1] + f[3] / 2 - y) < 20]
        if len(near) != 1:
            raise AssertionError(f"expected exactly one field next to the Hugging Face search button, got {len(near)}")
        ctx.d.set("AXTextField", "*", words, window=SET, nth=near[0])
    ctx.d.press("AXButton", "=Cerca", window=SET)
    done = lambda: g_blob_if(ctx, lambda b: any(t in b for t in ("Non provati da Earendel: leggi la licenza prima di usarli.", "Nessun modello GGUF", "Hugging Face non ha risposto")))
    return ctx.d.wait(done, 30) or g_blob(ctx)


@row("G-059", "Modelli › Sul Mac › Trova altri modelli: campo e Cerca")
def g059(ctx):
    try:
        _arc(ctx)
        blob = _hf_search(ctx, "qwen coder")
        badges = blob.count("Non provato da Earendel")
        licences = sorted(set(re.findall(r"Licenza [^⏐]{1,30}", blob)))[:4]
        files = len(ctx.d.find("AXButton", "=File…", window=SET))
    finally:
        g_close_settings(ctx)
    ok = "Non provati da Earendel: leggi la licenza prima di usarli." in blob and 0 < files <= 20
    return g_ok(ctx, ok, f"{files} repositories with «File…», «Non provato da Earendel» ×{badges}, licences {licences}; row «Solo file GGUF. Non provati da "
                              f"Earendel: leggi la licenza…» and «Da leggere: non è Apache 2.0 né MIT.» replace final26's wording (ModelSearch.swift:185-196)")


@row("G-060", "Modelli › Sul Mac › Trova altri modelli: File…")
def g060(ctx):
    try:
        _arc(ctx)
        _hf_search(ctx, "qwen coder")
        ctx.d.press("AXButton", "=File…", window=SET)
        blob = g_wait_text(ctx, "impronta SHA-256 di Hugging Face, controllata alla fine", timeout=20)
        downloads = len(ctx.d.find("AXButton", "=Scarica", window=SET))
    finally:
        g_close_settings(ctx)
    return g_ok(ctx, "impronta SHA-256 di Hugging Face, controllata alla fine" in blob and downloads > 0,
                f"files listed with «repo · impronta SHA-256 di Hugging Face, controllata alla fine», {downloads} «Scarica» buttons (not pressed)")


not_run("G-061", "Modelli › Sul Mac › Trova altri modelli: Scarica (file trovato)", "would download a model file from Hugging Face")


@row("G-062", "Modelli › Sul Mac › I tuoi modelli: Aggiungi file modello…")
def g062(ctx):
    if not ctx.d.foreground and not ctx.d.dry:
        return "NOT_RUN", "the open panel shows only with Earendel in front (--foreground)"
    gguf = next(iter(sorted((SUPPORT / "models" / "offers").glob("*/*.gguf"))), None)
    text, added, read = "", False, ""
    try:
        _arc(ctx)
        before = set(ctx.d.windows())
        ctx.d.press("AXButton", "=Aggiungi file modello…", window=SET)
        panel = ctx.d.wait(lambda: [w for w in ctx.d.windows() if w not in before] or
                           (ctx.d.find("AXButton", "=Aggiungi", sheet=True, limit=1) and [SET]), 6) or []
        where = panel[0] if panel else None
        text = " ".join(ctx.d.texts(window=where)) + " " + " ".join(ctx.d.texts(window=where, sheet=True))
        if gguf and panel:
            added = b_choose_in_panel(ctx, gguf, "Aggiungi")
            blob = ctx.d.wait(lambda: g_blob_if(ctx, lambda b: "GB caricato" in b or "non si legge" in b), 30) or g_blob(ctx)
            read = (re.search(r"[^⏐]{0,40}GB caricato[^⏐]{0,40}", blob) or [""])[0]
        elif panel:
            ctx.d.press("AXButton", "=Annulla", window=where, required=False) or ctx.d.key(KEY_ESCAPE)
    finally:
        if not ctx.d.dry and ctx.d.find("AXButton", "=Aggiungi", limit=1):
            ctx.d.key(KEY_ESCAPE)  # never leave the panel open
        g_close_settings(ctx)
    ok = "Un file .gguf di un modello. Earendel lo legge e dice se ci sta su questo Mac." in text and (not gguf or (added and read))
    return g_ok(ctx, ok, f"panel text «{g_short(text, 120)}»; added {gguf.name if gguf else 'no .gguf on this Mac'}: {added}, read «{read}» "
                         "(a model already on the Mac: nothing copied or downloaded)")


@row("G-063", "Modelli › Sul Mac › I tuoi modelli: Usa per (file proprio)")
def g063(ctx):
    try:
        _arc(ctx)
        seen = _use_and_back(ctx, "^Usa per ")
    finally:
        g_close_settings(ctx)
    if not seen["button"] and not ctx.d.dry:
        return "NOT_RUN", "no model under «I tuoi modelli» with «Usa per …» (needs a .gguf read, G-062)"
    ok = seen["said"].startswith("Arc ") and seen["after"] == seen["before"]
    return g_ok(ctx, ok, f"«{seen['button']}» → «{seen['said']}» (written in the search row: ModelSearch.swift:129); roles {seen['before']} → {seen['during']}; "
                         f"back «{seen['back_said']}», roles {seen['after']}")
not_run("G-064", "Chat: link «open-heavy»", "the link shows only in a host message when Arc Heavy is missing; not provoked (the current code opens Fornitori › Arc, EarendelWindow.swift:813)")


# --- G.7 Modelli › Sotto-agenti e Riserva ------------------------------------------------------

def _limit_row(ctx, label: str, key: str, target: str, want) -> tuple[bool, str]:
    """Sets a popup of Modelli › Sotto-agenti and checks arc-settings.json; puts the old choice back."""
    before_title, before_value = g_popup(ctx, label), g_json("arc-settings.json").get(key)
    items = g_popup_items(ctx, label)
    picked = g_pick(ctx, label, target)
    ctx.d.wait(lambda: g_json("arc-settings.json").get(key) == want, 4)
    saved = g_json("arc-settings.json").get(key)
    if before_title:
        g_pick(ctx, label, before_title)
        ctx.d.wait(lambda: g_json("arc-settings.json").get(key) == before_value, 4)
    back = g_json("arc-settings.json").get(key)
    return picked and saved == want, f"«{label}» items {items}; «{target}» → arc-settings.json {key}={saved!r}; back to «{before_title}» ({key}={back!r}, was {before_value!r})"


@row("G-065", "Modelli › Aiutanti: pagina")
def g065(ctx):
    try:
        crumb = g_settings(ctx, "Modelli", "Sotto-agenti")
        blob = g_blob(ctx)
    finally:
        g_close_settings(ctx)
    note = "Il motore li lancia insieme solo se la memoria libera basta; altrimenti uno alla volta. Valgono dal prossimo lavoro." in blob
    return g_ok(ctx, crumb == "Impostazioni › Modelli › Sotto-agenti" and note,
                     f"the page is «Sotto-agenti» («{crumb}»), not «Aiutanti» (SettingsSections.swift:57, SettingsArcPages.swift:287-297); note shown {note}")


@row("G-066", "Modelli › Aiutanti: Aiutanti in parallelo")
def g066(ctx):
    try:
        g_settings(ctx, "Modelli", "Sotto-agenti")
        ok, ev = _limit_row(ctx, "Sotto-agenti in parallelo", "max_helpers", "2", 2)
    finally:
        g_close_settings(ctx)
    return g_ok(ctx, ok, ev + " (named «Sotto-agenti in parallelo» now: ArcSettings.swift:28)")


@row("G-067", "Modelli › Aiutanti: Passi massimi di un aiutante")
def g067(ctx):
    try:
        g_settings(ctx, "Modelli", "Sotto-agenti")
        ok, ev = _limit_row(ctx, "Passi massimi di un sotto-agente", "helper_turns", "4", 4)
    finally:
        g_close_settings(ctx)
    return g_ok(ctx, ok, ev + " (named «…di un sotto-agente» now: ArcSettings.swift:29)")


@row("G-068", "Modelli › Aiutanti: Tempo massimo di un aiutante (minuti)")
def g068(ctx):
    # Founder, 2026-11-29: no time cap cuts a slow model. The minutes row is gone; turns, the
    # conversation and Stop bound a helper (developer_subagent.rs Subagent::budget).
    try:
        g_settings(ctx, "Modelli", "Sotto-agenti")
        blob = g_blob(ctx)
    finally:
        g_close_settings(ctx)
    gone = "Tempo massimo di un sotto-agente" not in blob and "Maximum time of a subagent" not in blob
    return g_ok(ctx, gone, f"no minutes row on the page ({gone}): a helper has no wall clock since 2026-11-29")


@row("G-069", "Modelli › Aiutanti: Quanto pensa un aiutante")
def g069(ctx):
    label = "Quanto pensa un sotto-agente"
    try:
        g_settings(ctx, "Modelli", "Sotto-agenti")
        before = g_popup(ctx, label)
        items = g_popup_items(ctx, label)
        seen = []
        for title, want in (("Spento: risponde subito", "off"), ("Profondo: pensa di più", "deep")):
            g_pick(ctx, label, title)
            ctx.d.wait(lambda: g_json("arc-settings.json").get("helper_effort") == want, 4)
            seen.append(f"«{title}» → helper_effort={g_json('arc-settings.json').get('helper_effort')!r}")
        if before:
            g_pick(ctx, label, before)
    finally:
        g_close_settings(ctx)
    ok = items == ["Normale", "Spento: risponde subito", "Profondo: pensa di più"] and "'off'" in seen[0] and "'deep'" in seen[1]
    return g_ok(ctx, ok, f"items {items} («Normale», no «(come oggi)»: ArcSettings.swift:35); {'; '.join(seen)}; back to «{before}»")


@row("G-070", "Modelli › Riserva: Modello di riserva")
def g070(ctx):
    before = g_json("cloud.json").get("fallback_model")
    names = {"qwen3.5:9b": "Arc Light", "qwen3.8:27b": "Arc Medium", "qwen3.6:35b-coding": "Arc Heavy"}
    try:
        crumb = g_settings(ctx, "Modelli", "Riserva")
        blob = g_blob(ctx)
        items = g_popup_items(ctx, "Modello di riserva")
        target = "Arc Medium" if before != "qwen3.8:27b" else "Arc Light"
        g_pick(ctx, "Modello di riserva", target)
        ctx.d.wait(lambda: names.get(g_json("cloud.json").get("fallback_model")) == target, 4)
        saved = g_json("cloud.json").get("fallback_model")
    finally:
        if before in names and g_json("cloud.json").get("fallback_model") != before and not ctx.d.dry:
            g_pick(ctx, "Modello di riserva", names[before])
            ctx.d.wait(lambda: g_json("cloud.json").get("fallback_model") == before, 4)
        g_close_settings(ctx)
    ok = crumb == "Impostazioni › Modelli › Riserva" and "Chi risponde quando un modello cloud non può." in blob and \
        "Il modello di riserva genera la risposta sul Mac anche quando una richiesta al cloud fallisce." in blob and items == ["Arc Light", "Arc Medium", "Arc Heavy"] and names.get(saved) == target
    return g_ok(ctx, ok, f"«{crumb}»; items {items}; «{target}» → cloud.json fallback_model={saved!r}; restored {g_json('cloud.json').get('fallback_model') == before}")


# --- G.8 Aspetto ------------------------------------------------------------------------------

THEMES = [("Earendel", "earendel"), ("Notte", "notte"), ("Carta", "carta"), ("Ardesia", "ardesia"), ("Catppuccin", "catppuccin"),
          ("Solarized", "solarized"), ("Everforest", "everforest"), ("Nord", "nord"), ("Rosé Pine", "rosepine"),
          ("Tokyo Night", "tokyonight"), ("One", "one")]


def _theme() -> str:
    return defaults_read("EarendelTheme") or "earendel"


def _set_theme(ctx, raw: str) -> None:
    title = next((t for t, r in THEMES if r == raw), "Earendel")
    ctx.d.press("AXRadioButton", "=" + title, window=SET, required=False)
    ctx.d.wait(lambda: _theme() == raw, 3)


@row("G-071", "Aspetto › Tema e colore: Chiaro o scuro")
def g071(ctx):
    before = defaults_read("EarendelAppearance") or "dark"
    seen = []
    try:
        g_settings(ctx, "Aspetto", "Tema e colore")
        for title, raw in (("Sistema", "system"), ("Chiaro", "light"), ("Scuro", "dark")):
            ctx.d.press("AXRadioButton", "=" + title, window=SET, required=False) or ctx.d.press("AXButton", "=" + title, window=SET, required=False)
            ctx.d.wait(lambda: defaults_read("EarendelAppearance") == raw, 3)
            seen.append(f"{title}→{defaults_read('EarendelAppearance')}")
    finally:
        back = {"system": "Sistema", "light": "Chiaro", "dark": "Scuro"}.get(before, "Scuro")
        ctx.d.press("AXRadioButton", "=" + back, window=SET, required=False)
        ctx.d.wait(lambda: (defaults_read("EarendelAppearance") or "dark") == before, 3)
        g_close_settings(ctx)
    return g_ok(ctx, seen == ["Sistema→system", "Chiaro→light", "Scuro→dark"], f"{seen}; back to {defaults_read('EarendelAppearance')} (was {before})")


@row("G-072", "Aspetto › Tema e colore: galleria di 11 temi")
def g072(ctx):
    before = _theme()
    seen, wrong = [], []
    try:
        g_settings(ctx, "Aspetto", "Tema e colore")
        cards = [r for r in ctx.d.find("AXRadioButton", "*", window=SET) if r["desc"] in dict(THEMES) or r["title"] in dict(THEMES)]
        for title, raw in THEMES:
            ctx.d.press("AXRadioButton", "=" + title, window=SET, required=False)
            if ctx.d.wait(lambda: _theme() == raw, 3):
                seen.append(title)
            else:
                wrong.append(title)
    finally:
        _set_theme(ctx, before)
        g_close_settings(ctx)
    lines = sum(1 for c in cards if c.get("help"))
    return g_ok(ctx, len(cards) == 11 and not wrong and lines == 11,
                f"{len(cards)} cards with a line each ({lines}); chosen and saved as EarendelTheme: {len(seen)}; not saved: {wrong or 'none'}; back to {_theme()} (was {before})")


@row("G-073", "Aspetto › Tema e colore: galleria con la tastiera")
def g073(ctx):
    before = _theme()
    order = [r for _, r in THEMES]
    try:
        g_settings(ctx, "Aspetto", "Tema e colore")
        _set_theme(ctx, "earendel")
        ctx.d.focus("*", "=Tema", window=SET, required=False)
        ctx.d.key(124)  # →
        right = ctx.d.wait(lambda: _theme() == order[1] and _theme(), 3) or _theme()
        ctx.d.key(KEY_DOWN)  # ↓: four to a row
        down = ctx.d.wait(lambda: _theme() == order[5] and _theme(), 3) or _theme()
    finally:
        _set_theme(ctx, before)
        g_close_settings(ctx)
    return g_ok(ctx, right == order[1] and down == order[5], f"from Earendel: → {right}, ↓ {down} (expected {order[1]}, {order[5]}); back to {_theme()}")


@row("G-074", "Aspetto › Tema non Earendel su chat e barra laterale")
def g074(ctx):
    before = _theme()
    try:
        g_settings(ctx, "Aspetto", "Tema e colore")
        _set_theme(ctx, "nord")
        g_close_settings(ctx)
        ctx.work_window()
        shots = g_shot(ctx, "nord")
    finally:
        g_settings(ctx, "Aspetto", "Tema e colore")
        _set_theme(ctx, before)
        g_close_settings(ctx)
    return "NOT_RUN", f"{FOUNDER} (visual): the chat's greys and the sidebar in Nord need eyes; pictures {shots or 'none'} in {ctx.run_dir.name}; theme back to {_theme()}"


@row("G-075", "Aspetto › Colore d’accento con un tema non Earendel")
def g075(ctx):
    before = _theme()
    try:
        g_settings(ctx, "Aspetto", "Tema e colore")
        _set_theme(ctx, "catppuccin")
        other = (g_popup_items(ctx, "Colore d’accento") or ["?"])[0]
        _set_theme(ctx, "earendel")
        own = (g_popup_items(ctx, "Colore d’accento") or ["?"])[0]
    finally:
        _set_theme(ctx, before)
        g_close_settings(ctx)
    return g_ok(ctx, other == "Del tema" and own == "Earendel", f"first accent item with Catppuccin «{other}», with Earendel «{own}»; back to {_theme()}")


@row("G-076", "Aspetto › Finestra: Sviluppo")
def g076(ctx):
    before = g_layout(ctx)
    try:
        g_settings(ctx, "Aspetto", "Finestra")
        tile = [r["desc"] or r["title"] for r in ctx.d.find("AXRadioButton", "^Sviluppo:", window=SET, limit=1)]
        chosen = g_choose_layout(ctx, "Sviluppo")
        g_close_settings(ctx)
        ctx.work_window()
        tabs = ctx.d.wait(lambda: g_terminal_tabs(ctx), 4) or []
        bottom = defaults_read("EarendelTerminalBottom")
    finally:
        if before in ("Semplice", "Concentrato", "Sviluppo"):
            g_choose_layout(ctx, before)
        g_close_settings(ctx)
    ok = tile == ["Sviluppo: Sessioni, chat, file a destra e terminale in basso a tutta larghezza."] and chosen and tabs and bottom == "1"
    return g_ok(ctx, ok, f"tile «{tile[0] if tile else '?'}»; chosen {chosen}; terminal tabs {tabs}; EarendelTerminalBottom={bottom}; layout back to {g_layout(ctx)} (was {before})")


# --- G.9 Notifiche ---------------------------------------------------------------------------

@row("G-077", "Notifiche › Prova notifica")
def g077(ctx):
    outcomes = ["Inviata: la vedi in alto a destra e nel Centro Notifiche.", "macOS non permette le notifiche a Earendel.",
                "Permesse, ma con lo stile «Nessuno»", "macOS non l’ha mostrata", "Non inviata:"]
    try:
        g_settings(ctx, "Notifiche", "Notifiche di macOS")
        ctx.d.press("AXButton", "=Prova notifica", window=SET)
        blob = ctx.d.wait(lambda: g_blob_if(ctx, lambda b: any(o in b for o in outcomes)), 6) or g_blob(ctx)
    finally:
        g_close_settings(ctx)
    said = next((o for o in outcomes if o in blob), "nothing")
    return g_ok(ctx, said == outcomes[0], f"after Prova notifica the row says «{said}»")


not_run("G-078", "Notifiche › Prova notifica con permesso negato", f"{FOUNDER}: turning Earendel's notifications off in System Settings")
not_run("G-079", "Notifiche › Prova notifica con stile «Nessuno» o Full immersion", f"{FOUNDER}: macOS notification style and Focus")


@row("G-080", "Notifiche › Per tipo: Approvazione richiesta")
def g080(ctx):
    try:
        g_settings(ctx, "Notifiche", "Per tipo")
        blob = g_blob(ctx)
        value = g_switch(ctx, "Approvazione richiesta")
    finally:
        g_close_settings(ctx)
    stored = defaults_read("EarendelNotify.approval")
    text = "Un comando di Arc o una modifica a un servizio collegato aspetta il tuo sì: la carta compare nella sua chat." in blob
    return g_ok(ctx, text and (stored is not None or value == "0"), f"description shown {text}; switch {value} (stored {stored!r}: off unless the person turned it on)")


# --- G.10 Spazio di lavoro › Terminale ---------------------------------------------------------

@row("G-081", "Spazio di lavoro › Terminale: Carattere del terminale")
def g081(ctx):
    try:
        g_settings(ctx, "Spazio di lavoro", "Terminale")
        # The row's label sits on the stack that holds the popup and its preview, not on the popup
        # (SettingsArcPages.swift:212-230): the page's only popup is found by its role.
        items = g_popup_items(ctx, "Carattere del terminale", match="*")
    finally:
        g_close_settings(ctx)
    tail = [i for i in items if i in ("SF Mono", "Menlo", "Monaco")]
    return g_ok(ctx, items[:1] == ["JetBrainsMono Nerd Font Mono (incluso)"] and tail == ["SF Mono", "Menlo", "Monaco"] and items[-3:] == tail,
                f"{len(items)} items: first «{items[0] if items else '?'}», last {items[-3:]}")


@row("G-082", "Spazio di lavoro › Terminale: anteprima del prompt")
def g082(ctx):
    try:
        g_settings(ctx, "Spazio di lavoro", "Terminale")
        shots = g_shot(ctx, "anteprima")
    finally:
        g_close_settings(ctx)
    return "NOT_RUN", f"{FOUNDER} (visual): the drawn prompt and its glyphs need eyes; pictures {shots or 'none'} in {ctx.run_dir.name}"


@row("G-083", "Spazio di lavoro › Terminale: cambio del carattere a terminale aperto")
def g083(ctx):
    tab, font, target = g_new_shell(ctx), "", ""
    before = after = ""
    try:
        cols = lambda: g_shell_run(ctx, "echo colonne=$(tput cols)=", r"colonne=(\d+)=")
        before = cols()
        g_settings(ctx, "Spazio di lavoro", "Terminale")
        font = ctx.d.value("AXPopUpButton", "*", window=SET)
        target = "Menlo" if font != "Menlo" else "Monaco"
        g_pick(ctx, "Carattere del terminale", target, match="*")
        g_close_settings(ctx)
        time.sleep(1.0)
        after = cols()
    finally:
        if font:
            g_settings(ctx, "Spazio di lavoro", "Terminale")
            g_pick(ctx, "Carattere del terminale", font, match="*")
            g_close_settings(ctx)
        g_close_shell(ctx, tab)
    return g_ok(ctx, before and after and before != after, f"tput cols {before} with «{font}», {after} with «{target}»; font back to «{font}»")


not_run("G-084", "Terminale: prompt con glifi Nerd Font", f"{FOUNDER}: needs his Powerline/Starship zsh theme and eyes on the glyphs")


@row("G-085", "Spazio di lavoro › Terminale: Variabili del terminale")
def g085(ctx):
    try:
        g_settings(ctx, "Spazio di lavoro", "Terminale")
        blob = g_blob(ctx)
        areas = ctx.d.find("AXTextArea", "*", window=SET)
    finally:
        g_close_settings(ctx)
    note = "Le variabili valgono per i terminali che apri da adesso." in blob
    return g_ok(ctx, note and areas, f"multi-line field present ({len(areas)} text area); note shown {note}; the accent border while typing is visual, not checked")


# --- G.11 Disposizione Sviluppo: terminale in basso -------------------------------------------

def _with_develop(ctx, body):
    """Runs body() with the Sviluppo layout, then puts the person's layout back."""
    before = g_layout(ctx)
    try:
        g_choose_layout(ctx, "Sviluppo")
        g_close_settings(ctx)
        ctx.work_window()
        return body(before)
    finally:
        if before != "Sviluppo" and before in ("Semplice", "Concentrato"):
            g_choose_layout(ctx, before)
        g_close_settings(ctx)


@row("G-086", "Sviluppo: terminale in basso a tutta larghezza")
def g086(ctx):
    def body(before):
        win = g_window_frame(ctx, WORK)
        bar = (g_frames(ctx, WORK, "*", "Terminali") or [None])[0]
        height = defaults_read("EarendelTerminalHeight")
        if not (win and bar):
            return g_ok(ctx, False, f"frames not readable: window {win}, terminal bar {bar}")
        lower_half = bar[1] > win[1] + win[3] / 2
        wide = bar[2] > win[2] * 0.8
        return g_ok(ctx, lower_half and wide, f"window {win[2]}×{win[3]} at y {win[1]}; terminal tab bar at y {bar[1]}, {bar[2]} pt wide; "
                                              f"EarendelTerminalHeight={height}; layout before {before}")
    return _with_develop(ctx, body)


@row("G-087", "Terminale in basso: bordo superiore")
def g087(ctx):
    if not ctx.d.foreground:
        return "NOT_RUN", "a pointer drag: runs with --foreground only"

    def body(before):
        # The bottom terminal's edge is the window's one splitter without a label (WorkspaceViews.swift:1415-1423).
        splitters = ctx.d.find("AXSplitter", "*", window=WORK)
        nth = next((i for i, r in enumerate(splitters, 1) if not (r["desc"] or r["title"])), 0) or (1 if ctx.d.dry else 0)
        if not nth:
            return g_ok(ctx, False, f"no unlabelled splitter: {[r['desc'] for r in splitters]}")
        height = lambda: float(defaults_read("EarendelTerminalHeight") or 0)
        h0 = height()
        ctx.d.drag_element("AXSplitter", "*", 0, -80, window=WORK, nth=nth)
        ctx.d.wait(lambda: height() != h0, 3)
        h1 = height()
        ctx.d.double_click_element("AXSplitter", "*", window=WORK, nth=nth)
        ctx.d.wait(lambda: height() != h1, 3)
        h2 = height()
        if h0 and h2 != h0:
            ctx.d.drag_element("AXSplitter", "*", 0, h2 - h0, window=WORK, nth=nth)  # back to the person's height
            ctx.d.wait(lambda: abs(height() - h0) < 4, 3)
        return g_ok(ctx, h1 > h0 and h2 == 220, f"EarendelTerminalHeight {h0 or 'default'} → {h1} after dragging the edge 80 pt up → {h2} after a "
                                                 f"double click (220 expected) → {height()} put back")
    return _with_develop(ctx, body)
@row("G-088", "Terminale in basso: finestra bassa")
def g088(ctx):
    if not ctx.d.foreground:
        return "NOT_RUN", "a window resize by its corner: runs with --foreground only"

    def body(before):
        win = g_window_frame(ctx, WORK) or ((100, 100, 1200, 800) if ctx.d.dry else None)
        if not win:
            return g_ok(ctx, False, "the main window's frame is not readable")
        x, y, w, h = win
        corner = (x + w - 3, y + h - 3)
        bar = lambda: (g_frames(ctx, WORK, "*", "Terminali") or [None])[0]
        tall = bar()
        ctx.d.drag(*corner, corner[0], y + 520)  # the window 520 pt high: 420 for the chat leaves under 120
        time.sleep(1.0)
        short_bar, short = bar(), g_window_frame(ctx, WORK)
        ctx.d.drag(corner[0], y + (short[3] if short else 520) - 3, *corner)  # back to the person's size
        time.sleep(1.0)
        back = g_window_frame(ctx, WORK)
        return g_ok(ctx, tall and not short_bar and back == win,
                    f"window {w}×{h} with the terminal bar {tall[:4] if tall else None}; at {short[2:] if short else '?'} the bar is "
                    f"{'gone' if not short_bar else short_bar[:4]}; window back to {back[2:] if back else '?'}")
    return _with_develop(ctx, body)


@row("G-089", "Terminale in basso: ⌃` due volte")
def g089(ctx):
    def body(before):
        tab = g_new_shell(ctx)
        try:
            tabs0 = g_terminal_tabs(ctx)
            ctx.d.key(KEY_T, "cmd,ctrl")
            hidden = ctx.d.wait(lambda: not g_terminal_tabs(ctx), 3) is not None or not g_terminal_tabs(ctx)
            ctx.d.key(KEY_T, "cmd,ctrl")
            tabs2 = ctx.d.wait(lambda: g_terminal_tabs(ctx), 3) or []
            alive = g_shell_run(ctx, "echo vivo-$((6*7))", r"vivo-42")
        finally:
            g_close_shell(ctx, tab)
        return g_ok(ctx, hidden and tabs2 == tabs0 and alive, f"⌃⌘T (⌃` in final26: AppShortcuts.swift:59-60) hid the terminal {hidden}, "
                                                                    f"showed it again with the same tabs {tabs2 == tabs0} ({tabs2}); the shell still answers {bool(alive)}")
    return _with_develop(ctx, body)


@row("G-090", "Terminale: barra delle schede")
def g090(ctx):
    g_show_terminal(ctx)
    made = []
    try:
        for _ in range(3):
            made.append(g_new_shell(ctx, show=False))
        tabs = g_terminal_tabs(ctx)
        widths = [f[2] for f in g_frames(ctx, WORK, "AXRadioButton") if any(t and t in f[4] for t in tabs)]
        closable_first = bool(ctx.d.find("AXButton", "=Chiudi la tab", window=WORK, within="=Comandi di Arc", limit=1))
    finally:
        for tab in made:
            g_close_shell(ctx, tab)
    ok = tabs[:1] == ["Comandi di Arc"] and len(tabs) >= 4 and not closable_first and all(64 <= w <= 160 for w in widths)
    return g_ok(ctx, ok, f"tabs {tabs}; widths {widths}; «Comandi di Arc» has a close button: {closable_first}; the three shells closed again")


@row("G-091", "Terminale: passaggio fra disposizioni")
def g091(ctx):
    shells = lambda: [t for t in g_terminal_tabs(ctx) if t != "Comandi di Arc"]

    def body(before):
        tab = g_new_shell(ctx)
        try:
            tabs0, all0 = shells(), g_terminal_tabs(ctx)
            g_choose_layout(ctx, "Semplice")
            g_close_settings(ctx)
            ctx.work_window()
            g_show_terminal(ctx)
            tabs1, all1 = shells(), g_terminal_tabs(ctx)
            g_choose_layout(ctx, "Sviluppo")
            g_close_settings(ctx)
            ctx.work_window()
            tabs2 = ctx.d.wait(lambda: shells(), 3) or []
            alive = g_shell_run(ctx, "echo ancora-$((5*5))", r"ancora-25")
        finally:
            g_close_shell(ctx, tab)
        return g_ok(ctx, tabs0 == tabs1 == tabs2 and alive,
                    f"shell tabs Sviluppo {tabs0}, Semplice {tabs1}, Sviluppo {tabs2}; all tabs {all0} / {all1} («Comandi di Arc» may be "
                    f"scrolled out of a narrow bar, afa747a4); the shell still answers {bool(alive)}")
    return _with_develop(ctx, body)


not_run("G-092", "Uscita da Earendel: shell chiuse all'uscita", "quits Earendel (⌘Q): run by hand at the end of the live run")


# --- G.12 Carta di conferma ------------------------------------------------------------------

@row("G-093", "Carta per un comando")
def g093(ctx):
    nonce = f"{ctx.rng.randint(10000, 99999)}"
    mode = g_popup_set(ctx, "Sicurezza", "Comandi di Arc", "Approvazione dei comandi", "Solo rischiosi (consigliato)")
    card = {}
    try:
        card = g_approval_card(ctx, nonce)
        answered = g_card_answer(ctx, "Nega") if card["card"] else False
        turn = g_job_end(ctx, card["since"])
        kept = Path(card["file"]).exists()
    finally:
        if card.get("card") and g_card_shown(ctx):
            g_card_answer(ctx, "Nega")

        g_popup_set(ctx, "Sicurezza", "Comandi di Arc", "Approvazione dei comandi", mode or "Mai")
    text = card.get("card", "")
    need = ["Arc vuole eseguire un comando", f"prova-{nonce}.txt", "Perché te lo chiedo:", "finché rispondi", "vale come Nega"]
    miss = g_missing(text, need)
    line = answered and g_closed_line(ctx, "Negato")
    return g_ok(ctx, not miss and card.get("buttons", [])[:2] == ["Nega", "Consenti una volta"] and answered and line and kept and not card.get("native"),
                f"card in the chat «{g_short(text, 200)}»; buttons {card.get('buttons')}; missing {miss or 'none'}; native sheet {card.get('native')}; "
                f"Nega closed it {answered}, line «Negato» {line}; the file was kept {kept}; {turn.summary()}; approval mode back to «{mode or 'Mai'}»")
not_run("G-094", "Carta: comando troppo lungo", "no reliable way to make Arc propose a command over 1500 characters (the model writes the command)")
not_run("G-095", "Carta per una scrittura su un servizio collegato", f"{FOUNDER}: needs a connected service (account)")
@row("G-096", "Carta: in un'altra chat, la riga «Apri» porta alla scheda")
def g096(ctx):
    # Founder's choice 2026-11-23: the chat on screen is never changed by itself; a line above its
    # composer says a card waits elsewhere, and «Apri» shows that chat with the card.
    nonce = f"{ctx.rng.randint(10000, 99999)}"
    mode = g_popup_set(ctx, "Sicurezza", "Comandi di Arc", "Approvazione dei comandi", "Solo rischiosi (consigliato)")
    card, stayed, opened, cards = {}, "", "", 0
    try:
        card = g_approval_card(ctx, nonce, other_session=True)
        stayed = ctx.selected_tab()
        if card.get("banner"):
            ctx.d.press("AXButton", "=Apri", window=WORK, web=True, required=False)
            card["card"] = ctx.d.wait(lambda: g_card_shown(ctx), 30, every=1) or ""
            opened = ctx.selected_tab()
            cards = len(ctx.d.find("AXButton", "=Nega", window=WORK, web=True))
        g_card_answer(ctx, "Nega") if card.get("card") else None
        turn = g_job_end(ctx, card["since"])
    finally:
        if card.get("card") and g_card_shown(ctx):
            g_card_answer(ctx, "Nega")

        within = "=" + ctx.L("Sessioni aperte")
        if ctx.d.find("AXRadioButton", "=" + ctx.L("Nuova sessione"), window=WORK, within=within, limit=1):
            ctx.d.press("AXRadioButton", "=" + ctx.L("Nuova sessione"), window=WORK, within=within, required=False)
            ctx.d.key(KEY_W, "cmd")
        g_popup_set(ctx, "Sicurezza", "Comandi di Arc", "Approvazione dei comandi", mode or "Mai")
    session = card.get("session", "?")[:30]
    kept = bool(card.get("banner")) and not stayed.startswith(session)
    back = opened.startswith(session)
    return g_ok(ctx, kept and bool(card.get("card")) and back and cards == 1 and not card.get("native"),
                f"a new session was shown after sending; the line «{g_short(card.get('banner', ''), 120)}» came and the shown tab stayed «{stayed}» ({kept}); "
                f"Apri showed «{opened}» (the project's «{card.get('session')}»: {back}) with the card; cards on screen {cards}; native sheet {card.get('native')}; {turn.summary()}")
@row("G-097", "Carta: scadenza")
def g097(ctx):
    nonce = f"{ctx.rng.randint(10000, 99999)}"
    mode = g_popup_set(ctx, "Sicurezza", "Comandi di Arc", "Approvazione dei comandi", "Solo rischiosi (consigliato)")
    wait = g_popup_set(ctx, "Sicurezza", "Comandi di Arc", "Attesa dell’approvazione", "2 minuti")
    card, gone_after = {}, None
    try:
        card = g_approval_card(ctx, nonce)
        t0 = time.monotonic()
        gone = ctx.d.wait(lambda: not g_card_shown(ctx), 180, every=2) if card["card"] else None
        gone_after = time.monotonic() - t0 if gone else None
        turn = g_job_end(ctx, card["since"])
        kept = Path(card["file"]).exists()
    finally:
        if card.get("card") and g_card_shown(ctx):
            g_card_answer(ctx, "Nega")

        g_popup_set(ctx, "Sicurezza", "Comandi di Arc", "Attesa dell’approvazione", wait or "30 minuti")
        g_popup_set(ctx, "Sicurezza", "Comandi di Arc", "Approvazione dei comandi", mode or "Mai")
    expired = gone_after is not None and g_closed_line(ctx, "Tempo scaduto")
    ok = bool(card.get("card")) and "tra 2 min" in card.get("card", "") and gone_after is not None and 100 <= gone_after <= 170 and expired and kept
    return g_ok(ctx, ok, f"card «{g_short(card.get('card', ''), 120)}»; unanswered, it went after {gone_after and round(gone_after)} s, line «Tempo scaduto» {expired}; "
                         f"file kept {kept}; {turn.summary()}; settings back to «{mode}», «{wait}»")
@row("G-098", "Carta: Nega / Consenti una volta / Consenti sempre")
def g098(ctx):
    nonce = f"{ctx.rng.randint(10000, 99999)}"
    allowed0 = list(g_json("arc-settings.json").get("allow_commands") or [])
    mode = g_popup_set(ctx, "Sicurezza", "Comandi di Arc", "Approvazione dei comandi", "Solo rischiosi (consigliato)")
    card, line = {}, False
    try:
        card = g_approval_card(ctx, nonce)
        answered = g_card_answer(ctx, "Consenti una volta") if card["card"] else False
        line = answered and g_closed_line(ctx, "Consentito una volta")
        turn = g_job_end(ctx, card["since"])
        removed = not Path(card["file"]).exists()
    finally:
        if card.get("card") and g_card_shown(ctx):
            g_card_answer(ctx, "Nega")

        g_popup_set(ctx, "Sicurezza", "Comandi di Arc", "Approvazione dei comandi", mode or "Mai")
    same = list(g_json("arc-settings.json").get("allow_commands") or []) == allowed0
    return g_ok(ctx, answered and line and removed and same,
                f"Consenti una volta: line «Consentito una volta» {line}; the rm ran, prova-{nonce}.txt removed {removed}; {turn.summary()}; Nega is G-093; «Consenti sempre» not pressed: it adds to "
                f"the person's own list (allowed commands unchanged {same})")
not_run("G-099", "Notifica della carta con «Apri»", "the card's notification is macOS's banner: the suite can neither read the Notification Centre nor find the banner to click")
not_run("G-100", "Notifica della carta: Apri", "needs a click on macOS's notification banner (G-099)")


# --- G.13 Sessioni: Rinomina, Elimina, menu delle schede ---------------------------------------

def _sidebar_row(ctx, name: str) -> list[dict]:
    return [r for r in ctx.d.find("AXButton", "=" + name, window=WORK) if r.get("web") == "0"]


@row("G-101", "Barra laterale › clic destro › Rinomina…")
def g101(ctx):
    marker = g_test_session(ctx, "rinomina")
    first = f"{TEST_PREFIX} g101 {ctx.run_id}"
    new = f"{TEST_PREFIX} Prova rinomina {ctx.run_id}"
    try:
        ctx.rename_shown(first)
        g_context_pick(ctx, "AXButton", "=" + first, 4)  # Apri, Fissa in alto, Archivia, Rinomina…
        text = g_sheet_text(ctx)
        ctx.d.set("AXTextField", "*", new, window=WORK, sheet=True, required=False)
        ctx.d.press("AXButton", "=Rinomina", window=WORK, sheet=True, required=False)
        side = ctx.d.wait(lambda: _sidebar_row(ctx, new), 8)
        tab = ctx.selected_tab()
    finally:
        g_finish(ctx, marker, "g101")
    return g_ok(ctx, "Rinomina la sessione" in text and side and tab.startswith(new[:30]),
                f"sheet «{g_short(text, 80)}»; «{new}» in the sidebar {bool(side)} and the tab «{tab}»")


@row("G-102", "Barra laterale › clic destro › Elimina…")
def g102(ctx):
    marker = g_test_session(ctx, "elimina")
    name = f"{TEST_PREFIX} g102 {ctx.run_id}"
    ctx.rename_shown(name)
    g_context_pick(ctx, "AXButton", "=" + name, 5)  # …, Rinomina…, (separator), Elimina…
    text = g_sheet_text(ctx)
    if TEST_PREFIX not in text and not ctx.d.dry:
        g_cancel_sheet(ctx)
        g_finish(ctx, marker, "g102")
        return "FAIL", f"the delete sheet did not name the test session: «{g_short(text, 120)}»"
    ctx.d.press("AXButton", "=Elimina", window=WORK, sheet=True)
    gone = ctx.d.wait(lambda: not _sidebar_row(ctx, name), 10)
    return g_ok(ctx, "La sessione e i suoi messaggi vengono cancellati." in text and gone, f"sheet «{g_short(text, 140)}»; confirmed on the test session, gone from the sidebar: {bool(gone)}")


@row("G-103", "Scheda in alto › clic destro: Rinomina… / Elimina… / Chiudi tab")
def g103(ctx):
    marker = g_test_session(ctx, "schede")
    name = f"{TEST_PREFIX} g103 {ctx.run_id}"
    try:
        ctx.rename_shown(name)
        within = "=" + ctx.L("Sessioni aperte")
        tab_match = "^" + name[:30]
        g_context_pick(ctx, "AXRadioButton", tab_match, 1, within=within)
        rename = g_sheet_text(ctx)
        g_cancel_sheet(ctx)
        g_context_pick(ctx, "AXRadioButton", tab_match, 2, within=within)
        delete = g_sheet_text(ctx)
        g_cancel_sheet(ctx)
        ctx.d.key(KEY_N, "cmd")
        ctx.d.wait(lambda: ctx.selected_tab() == ctx.L("Nuova sessione"), 6)
        count = len(ctx.d.find("AXRadioButton", "*", window=WORK, within=within))
        g_context_pick(ctx, "AXRadioButton", "=" + ctx.L("Nuova sessione"), 1, within=within)
        closed = ctx.d.wait(lambda: len(ctx.d.find("AXRadioButton", "*", window=WORK, within=within)) == count - 1, 4)
        ctx.d.press("AXRadioButton", tab_match, window=WORK, within=within, required=False)
    finally:
        g_finish(ctx, marker, "g103")
    ok = "Rinomina la sessione" in rename and "Eliminare «" in delete and closed
    return g_ok(ctx, ok, f"tab menu: 1st item opened «{g_short(rename, 60)}», 2nd «{g_short(delete, 60)}» (both cancelled); "
                         f"on an empty «Nuova sessione» tab the first item closed it: {bool(closed)}")


# --- G.14 Conferme in Agenti, Attività, Connettori, Memoria, Verifica --------------------------

def _as_in(part: str, fn: str, row: str, note: str):
    """A G row that is the same control and effect as a row of another part: runs that check."""
    def run(ctx):
        import importlib
        status, evidence = getattr(importlib.import_module(f"inventory_parts.part_{part}"), fn)(ctx)
        return status, f"as {row}: {evidence} ({note})"
    return run


CHECKS.append(Row("G-104", "Finestra Agenti: Ferma", _as_in("b", "b005", "B-005", "Ferma asks «Fermare questo lavoro di Arc?» first")))
CHECKS.append(Row("G-105", "Attività di Arc / Comandi di Arc: Ferma", _as_in("b", "b078", "B-078", "the same sheet before the stop")))
CHECKS.append(Row("G-106", "Attività di Arc › scheda lavoro: Apri la chat", _as_in("b", "b076", "B-076", "the job's own session from its journal")))


@row("G-107", "Connettori › servizio collegato: Scollega (fino alla conferma)")
def g107(ctx):
    try:
        g_settings(ctx, "Connessioni", "Connettori")
        found = ctx.d.wait(lambda: ctx.d.find("AXButton", "=Scollega", window=SET, limit=1), 5)
        if not found and not ctx.d.dry:
            return "NOT_RUN", f"{FOUNDER}: no connected service (needs an account)"
        ctx.d.press("AXButton", "=Scollega", window=SET, required=False)  # an app-modal alert: the press returns late
        text = g_alert_text(ctx)
        g_alert_press(ctx, "Annulla") or ctx.d.key(KEY_ESCAPE)
        still = ctx.d.wait(lambda: ctx.d.find("AXButton", "=Scollega", window=SET, limit=1), 4)
    finally:
        g_close_settings(ctx)
    ok = "Scollegare " in text and "Earendel dimentica l’accesso a " in text and still
    return g_ok(ctx, ok, f"alert «{g_short(text, 160)}»; Annulla pressed, still connected: {bool(still)}")


@row("G-108", "Memoria › voce: Elimina (fino alla conferma)")
def g108(ctx):
    nonce = f"{ctx.rng.randint(10000, 99999)}"
    entry = f"{TEST_PREFIX} voce di prova g108 {nonce}"
    try:
        g_settings(ctx, "Memoria e copia", "Memoria")
        ctx.d.set("*", "=Nuova voce della memoria", entry, window=SET, required=False)
        ctx.d.press("AXButton", "=Aggiungi", window=SET)
        added = ctx.d.wait(lambda: ctx.d.find("AXButton", "^Elimina: " + entry[:40], window=SET, limit=1), 8)
        if not added and not ctx.d.dry:
            return "BLOCKED", "the test entry did not appear in Memoria (Aggiungi)"
        ctx.d.press("AXButton", "^Elimina: " + entry[:40], window=SET, required=False)  # runModal alert
        text = g_alert_text(ctx)
        g_alert_press(ctx, "Annulla") or ctx.d.key(KEY_ESCAPE)
        kept = ctx.d.wait(lambda: ctx.d.find("AXButton", "^Elimina: " + entry[:40], window=SET, limit=1), 4)
    finally:
        # The test entry goes: Elimina again, confirmed only when the alert names it.
        if not ctx.d.dry and ctx.d.find("AXButton", "^Elimina: " + entry[:40], window=SET, limit=1):
            ctx.d.press("AXButton", "^Elimina: " + entry[:40], window=SET, required=False)
            g_alert_press(ctx, "Elimina" if nonce in g_alert_text(ctx) else "Annulla")
        g_close_settings(ctx)
    ok = "Eliminare questo ricordo?" in text and "non resta più nella memoria di Arc. Non si può annullare." in text and kept
    return g_ok(ctx, ok, f"alert «{g_short(text, 160)}»; Annulla kept the entry {bool(kept)}; the test entry was then deleted")



@row("G-109", "Connettori: interruttori e caselle degli strumenti")
def g109(ctx):
    try:
        g_settings(ctx, "Connessioni", "Connettori")
        time.sleep(1.0)
        shots = g_shot(ctx, "connettori")
        switches = len(ctx.d.find("AXCheckBox", "*", window=SET))
    finally:
        g_close_settings(ctx)
    return "NOT_RUN", f"{FOUNDER} (visual): Impostazioni's own switches versus macOS's need eyes; {switches} switches; pictures {shots or 'none'} in {ctx.run_dir.name}"
not_run("G-110", "Finestra Verifica: chiusura ferma l'aggiornamento", "the once-a-second refresh leaves no record (the host does not log requests)")


# --- G.15 Chat: composer, selettore, strumenti --------------------------------------------------

def _thinking_open(ctx) -> None:
    """Opens the reasoning menu. Its button has aria-haspopup="menu", so WebKit shows it as a
    pop-up button, not AXButton (night run 2026-11-04: «'^Ragionamento' not found»)."""
    g_composer_ready(ctx)
    if not _thinking_shown(ctx):
        ctx.d.press("*", "^Ragionamento", window=WORK, web=True)
    ctx.d.wait(lambda: _thinking_shown(ctx), 4)


def _thinking_shown(ctx) -> bool:
    return bool(ctx.d.find("*", "~QUANTO RAGIONA", window=WORK, web=True, limit=1) or
                ctx.d.find("AXStaticText", "v~QUANTO RAGIONA", window=WORK, web=True, limit=1))


def _thinking_close(ctx) -> None:
    ctx.d.key(KEY_ESCAPE)
    if not ctx.d.dry and not ctx.d.wait(lambda: not _thinking_shown(ctx), 2):
        ctx.d.press("*", "^Ragionamento", window=WORK, web=True, required=False)
        ctx.d.wait(lambda: not _thinking_shown(ctx), 2)


@row("G-111", "Chat › composer › menu del ragionamento: aspetto")
def g111(ctx):
    ctx.work_window()
    try:
        _thinking_open(ctx)
        trigger = (g_frames(ctx, WORK, "*", "Ragionamento:", web=True) or g_frames(ctx, WORK, "*", "Ragionamento spento", web=True) or [None])[0]
        menu = (g_frames(ctx, WORK, "*", "#earendel-thinking-menu", web=True) or [None])[0]
        page = (g_frames(ctx, WORK, "AXWebArea", web=True) or [None])[0]
    finally:
        _thinking_close(ctx)
    if not (trigger and menu):
        return g_ok(ctx, False, f"frames: trigger {trigger}, menu {menu}")
    aligned = abs((menu[0] + menu[2]) - (trigger[0] + trigger[2])) <= 6
    # loader.js menuSpot: right edge on the button's, but never closer than 8 px to the page's left.
    clamped = bool(page) and abs(menu[0] - (page[0] + 8)) <= 3 and trigger[0] + trigger[2] - menu[2] < page[0] + 8
    return g_ok(ctx, aligned or clamped, f"menu x {menu[0]}…{menu[0] + menu[2]}, button right edge {trigger[0] + trigger[2]}, page left {page[0] if page else '?'}: "
                                         f"aligned {aligned}, held 8 px inside the page {clamped} (loader.js:405-414); opacity and stacking are visual, not checked")


@row("G-112", "Chat › menu del ragionamento: «OPZIONI», «QUANTO RAGIONA», Automatico e quattro livelli")
def g112(ctx):
    """The menu of b6ae4da5 (automatic thinking level): OPZIONI with the Ragionamento switch, then
    QUANTO RAGIONA with Automatico and the four levels, each with its hint (loader.js:296-301, 466-487)."""
    ctx.work_window()
    try:
        _thinking_open(ctx)
        blob = g_blob(ctx, WORK, web=True, within="#earendel-thinking-menu") + " ⏐ " + \
            " ⏐ ".join(ctx.d.texts(window=WORK, web=True, within="#earendel-thinking-menu"))
    finally:
        _thinking_close(ctx)
    need = ["OPZIONI", "QUANTO RAGIONA", "Automatico", "pensa quanto serve alla domanda", "Rapido", "risponde quasi subito · fino a 128 token",
            "Equilibrato", "pensa un poco · fino a 384 token", "Accurato", "pensa di più · fino a 768 token",
            "Profondo", "pensa a fondo · fino a 1536 token, il tetto della chat"]
    miss = g_missing(blob, need)
    return g_ok(ctx, not miss and "SFORZO" not in blob, f"missing {miss or 'none'}; «SFORZO» gone {'SFORZO' not in blob}")


def _thinking_title(ctx) -> str:
    found = ctx.d.wait(lambda: ctx.d.find("*", "^Ragionamento", window=WORK, web=True, limit=1), 8) or []
    return next((r["desc"] or r["title"] for r in found), "")


def _thinking_pick(ctx, name: str) -> None:
    _thinking_open(ctx)
    ctx.d.press("*", "^" + name, window=WORK, web=True, within="#earendel-thinking-menu", required=False)
    ctx.d.wait(lambda: _thinking_title(ctx).startswith(f"Ragionamento: {name}"), 3)
    _thinking_close(ctx)


@row("G-113", "Chat › menu del ragionamento: una sessione nuova parte dall'ultima scelta")
def g113(ctx):
    """Since b6ae4da5 the default is Automatico and a new chat starts from the last choice
    (loader.js:303-305, «earendel-thinking-next»): Rapido chosen in a new session shows again in
    the next new one; the person's level is put back."""
    ctx.new_session()
    g_composer_ready(ctx)
    first = _thinking_title(ctx)
    original = re.match(r"Ragionamento: (\w+)", first)
    target = "Rapido" if not (original and original.group(1) == "Rapido") else "Equilibrato"
    next_title = ""
    try:
        _thinking_pick(ctx, target)
        picked = _thinking_title(ctx)
        ctx.d.key(KEY_W, "cmd")
        ctx.new_session()
        g_composer_ready(ctx)
        next_title = _thinking_title(ctx)
    finally:
        if original:
            _thinking_pick(ctx, original.group(1))
        back = _thinking_title(ctx)
        ctx.d.key(KEY_W, "cmd")
    valid = re.match(r"Ragionamento: (Automatico|Rapido|Equilibrato|Accurato|Profondo) \(", first) or first.startswith("Ragionamento spento")
    ok = bool(valid) and picked.startswith(f"Ragionamento: {target}") and next_title.startswith(f"Ragionamento: {target}")
    return g_ok(ctx, ok, f"a new session said «{first}»; chose {target} → «{picked}»; the next new session «{next_title}»; put back «{back}»")


def _plus_shown(ctx) -> bool:
    return bool(ctx.d.find("*", "~" + ctx.L("Allega un file"), window=WORK, web=True, limit=1))


def _plus_items(ctx) -> str:
    """The «+» menu's text; opened only when closed (a press on an open menu closes it: G-115…G-117
    read nothing after G-114 on 2026-11-04) and checked closed again at the end."""
    ctx.work_window()
    g_composer_ready(ctx)
    if not _plus_shown(ctx):
        ctx.d.press("AXPopUpButton", "^" + ctx.L("Altro"), window=WORK, web=True, required=False)
    ctx.d.wait(lambda: _plus_shown(ctx), 4)
    blob = g_blob(ctx, WORK, web=True)
    ctx.d.key(KEY_ESCAPE)
    if not ctx.d.dry and not ctx.d.wait(lambda: not _plus_shown(ctx), 2):
        ctx.d.press("AXPopUpButton", "^" + ctx.L("Altro"), window=WORK, web=True, required=False)
        ctx.d.wait(lambda: not _plus_shown(ctx), 2)
    return blob


@row("G-114", "Chat › «+»: Allega un file dal Mac")
def g114(ctx):
    blob = _plus_items(ctx)
    return g_ok(ctx, "Allega un file dal Mac" in blob and "Carica File" not in blob,
                f"«Allega un file dal Mac» listed {'Allega un file dal Mac' in blob}; «Carica File» gone {'Carica File' not in blob}; "
                "the file picker itself is the live suite's attach scenario (--foreground)")


@row("G-115", "Chat › «+»: Allega una pagina web (indirizzo)")
def g115(ctx):
    blob = _plus_items(ctx)
    return g_ok(ctx, "Allega una pagina web (indirizzo)" in blob, f"listed {'Allega una pagina web (indirizzo)' in blob}")


@row("G-116", "Chat › «+»: Allega un'altra chat")
def g116(ctx):
    blob = _plus_items(ctx)
    listed = "Allega un'altra chat" in blob.replace("’", "'")
    return g_ok(ctx, listed and "Riferimenti chat" not in blob, f"listed {listed}; using a chat as context not tried")


@row("G-117", "Chat › «+»: voci tolte")
def g117(ctx):
    blob = _plus_items(ctx)
    present = [w for w in ("Cattura", "Capture", "Allega file", "Allega note", "Allega conoscenza") if re.search(r"(^|⏐ )" + re.escape(w) + r"( ⏐|$)", blob)]
    shown = "Allega un file dal Mac" in blob
    return g_ok(ctx, shown and not present, f"menu shown {shown}; removed items still present: {present or 'none'}")


def _selector(ctx, tries: int = 2) -> list[str]:
    """The model selector's rows in a session just opened: its button may come a moment after the
    page (G-121 read an empty list on 2026-11-04); an empty read is tried again."""
    items = []
    for _ in range(tries):
        ctx.d.wait(lambda: ctx.d.find("AXPopUpButton", "^" + ctx.L("Modello scelto:"), window=WORK, web=True, limit=1), 10)
        items = sc.selector_items(ctx)
        if items or ctx.d.dry:
            break
        ctx.d.key(KEY_ESCAPE)
        time.sleep(1.0)
    return items


def _selector_close(ctx) -> None:
    ctx.d.key(KEY_ESCAPE)
    if not ctx.d.dry and not ctx.d.wait(lambda: not ctx.d.find("*", "^" + sc._row_head(ctx), window=WORK, web=True, limit=1), 2):
        ctx.d.press("AXPopUpButton", "^" + ctx.L("Modello scelto:"), window=WORK, web=True, required=False)


@row("G-118", "Chat e progetto: instradamento dopo un cambio di sessione")
def g118(ctx):
    state = project_session(ctx, "g")
    ctx.new_session()
    number = ctx.rng.randrange(1000, 100000)
    question = f"Quanto fa {number} + 7? Rispondi con il solo numero."
    try:
        reply = g_send(ctx, question, timeout=300)
    finally:
        g_finish(ctx, f"{TEST_PREFIX} {question}", "g118-chat")
    if not open_session(ctx, state["session"]):
        return g_ok(ctx, False, "could not reopen this run's project chat")
    name = f"ritorno-{ctx.rng.randrange(1 << 40):010x}.txt"
    path = Path(state["folder"]) / name
    absent = not path.exists()
    change = g_send(ctx, f"Aggiungi al progetto {name} con la sola riga ritorno.", timeout=1500)
    delivered = absent and path.is_file() and path.read_bytes().strip() == b"ritorno"
    plain = reply.route == "chat" and reply.outcome == "succeeded" and reply.answer.strip() == str(number + 7)
    return g_ok(ctx, plain and change.route in ("develop", "project") and change.outcome == "succeeded" and delivered,
                f"new chat {reply.summary()}, answer {reply.answer!r}; reopened project {change.summary()}, file matches: {delivered}")


@row("G-119", "Chat › risposta con strumenti, vista Prodotto: nomi in parole")
def g119(ctx):
    view = defaults_read("EarendelToolView") or "product"
    if view != "product" and not ctx.d.dry:
        return "NOT_RUN", f"Aspetto › Chiamate degli strumenti is «{view}»: this row reads the Prodotto view as the person set it"
    ctx.new_session()
    since = ctx.events.mark()
    turn = g_send(ctx, "Usa la ricerca sul web: qual è la versione stabile più recente di Python? Dimmi solo il numero.", timeout=300)
    tools = g_tool_events(ctx, since)
    try:
        page = " ".join(ctx.page_texts())
    finally:
        g_finish(ctx, turn.question, "g119")
    said = re.findall(r"(Ha usato: [^⏐]{0,40}|Sta usando: [^⏐]{0,40})", page)
    if not tools and not ctx.d.dry:
        return "BLOCKED", f"the model answered without a tool (no «tool» event for the request): nothing to name; {turn.summary()}"
    return g_ok(ctx, any("Ricerca sul web" in s for s in said), f"{turn.summary()}; host tool events {tools}; tool lines on the page: {said[:3] or 'none'}")


@row("G-120", "Chat › selettore del modello: gruppi «Sul Mac» e «Nel cloud»")
def g120(ctx):
    ctx.new_session()
    try:
        items = _selector(ctx)
        chips = [t for t in ("Sul Mac", "Nel cloud", "Nel cloud · ChatGPT") if ctx.d.find("*", "=" + t, window=WORK, web=True, limit=1)]
        text = g_blob(ctx, WORK, web=True)
        _selector_close(ctx)
    finally:
        ctx.d.key(KEY_W, "cmd")
    arc = [i for i in items if i.startswith("Arc ")]
    cloud = [i for i in items if not i.startswith("Arc ")]
    named = all(i.endswith("· esce dal Mac") for i in cloud)
    groups = [t for t in ("Sul Mac", "Nel cloud") if t in chips or f"⏐ {t} ⏐" in f"⏐ {text} ⏐"]
    missing = [l for l in sc.cloud_labels() if not any(l in c for c in cloud)]
    return g_ok(ctx, len(arc) >= 3 and named and groups == ["Sul Mac", "Nel cloud"],
                f"Arc {arc}; cloud {cloud[:5]} (all «… · esce dal Mac» {named}); group labels seen {groups or 'none'} "
                f"(pin_chat_models.rs / cloud_gate.rs:362-370 tag them «Sul Mac» / «Nel cloud»); turned on in cloud.json but not listed "
                f"(no key in the engine?) {missing or 'none'}")


@row("G-121", "Chat › selettore del modello: segue subito un cambio cloud")
def g121(ctx):
    cloud = g_json("cloud.json")
    order = ("anthropic", "openai", "xai")
    provider = next((p for p in order if (cloud.get(p) or {}).get("enabled") and (cloud.get(p) or {}).get("models")), None)
    if (not cloud.get("enabled") or not provider) and not ctx.d.dry:
        return "NOT_RUN", "no cloud provider turned on with models (needs keys: founder)"
    provider = provider or "xai"
    label = ((cloud.get(provider) or {}).get("models") or [{}])[0].get("label", "?")
    nth = order.index(provider) + 1

    def listed() -> tuple[bool, int]:
        ctx.new_session()
        try:
            items = _selector(ctx)
            return any(label in i for i in items), len(items)
        finally:
            _selector_close(ctx)
            ctx.d.key(KEY_W, "cmd")

    before = listed()
    try:
        g_settings(ctx, "Modelli", "Fornitori cloud")
        ctx.d.act("press", "AXCheckBox", "=Attivo", window=SET, nth=nth)
        ctx.d.wait(lambda: (g_json("cloud.json").get(provider) or {}).get("enabled") is False, 4)
        g_close_settings(ctx)
        off = listed()
        for _ in range(2):  # the host rewrites the selector on its status poll (cloud_gate.rs selector_due)
            if not off[0] or ctx.d.dry:
                break
            time.sleep(5)
            off = listed()
    finally:
        if (g_json("cloud.json").get(provider) or {}).get("enabled") is False and not ctx.d.dry:
            g_settings(ctx, "Modelli", "Fornitori cloud")
            ctx.d.act("press", "AXCheckBox", "=Attivo", window=SET, nth=nth, required=False)
            ctx.d.wait(lambda: (g_json("cloud.json").get(provider) or {}).get("enabled") is True, 4)
        g_close_settings(ctx)
    on = listed()
    for _ in range(2):
        if on[0] or ctx.d.dry:
            break
        time.sleep(5)
        on = listed()
    return g_ok(ctx, before[0] and not off[0] and on[0] and off[1] > 0,
                f"«{label}» in the selector (rows read): before {before}, {provider} turned off {off}, on again {on} "
                "(through the provider's Attivo: single model switches need Collega, founder)")


def _chip(ctx) -> dict:
    """The status bar's cloud chip (WorkspaceViews.swift:153, 318-324): «Sul Mac», «Cloud: …», «ChatGPT: …»."""
    rows = [r for r in ctx.d.find("AXButton", "*", window=WORK) if r.get("web") == "0"
            and re.match(r"(Sul Mac|Cloud: |ChatGPT: |Dati in uscita)", r["title"] or r["desc"])]
    return rows[0] if rows else {}


def _chip_menu(ctx) -> list[str]:
    """Opens the chip's menu and returns its items (left open: the caller picks one or presses Escape)."""
    chip = _chip(ctx)
    if not chip and not ctx.d.dry:
        raise Blocked("no cloud chip in the status bar (cloud models off?)")
    ctx.d.press("AXButton", "=" + (chip.get("title") or chip.get("desc") or "Sul Mac"), window=WORK)
    rows = ctx.d.wait(lambda: ctx.d.find("AXMenuItem", "*", window=WORK, limit=40) or ctx.d.find("AXMenuItem", "*", limit=40), 4) or []
    return [r["title"] for r in rows if r.get("title")]


def _plan_connected(ctx) -> bool:
    return any("con il tuo piano" in i for i in _selector(ctx))


@row("G-122", "Barra di stato › chip del cloud: menu con il piano ChatGPT")
def g122(ctx):
    ctx.new_session()
    try:
        if not _plan_connected(ctx) and not ctx.d.dry:
            _selector_close(ctx)
            return "NOT_RUN", f"{FOUNDER}: needs ChatGPT connected (no «con il tuo piano» model in the selector)"
        _selector_close(ctx)
        items = _chip_menu(ctx)
        ctx.d.key(KEY_ESCAPE)
    finally:
        ctx.d.key(KEY_W, "cmd")
    plan = [i for i in items if i.endswith("(con il tuo piano, esce dal Mac)")]
    ok = items[:1] == ["Sul Mac (Arc, niente esce dal Mac)"] and "Nel cloud · ChatGPT" in items and plan and \
        items.index("Nel cloud · ChatGPT") < items.index(plan[0])
    return g_ok(ctx, ok, f"chip menu {items}")
@row("G-123", "Barra di stato › chip del cloud: testo con il piano ChatGPT")
def g123(ctx):
    ctx.new_session()
    chosen, text, help_, back = "", "", "", ""
    try:
        if not _plan_connected(ctx) and not ctx.d.dry:
            _selector_close(ctx)
            return "NOT_RUN", f"{FOUNDER}: needs ChatGPT connected (no «con il tuo piano» model in the selector)"
        _selector_close(ctx)
        items = _chip_menu(ctx)
        chosen = next((i for i in items if i.endswith("(con il tuo piano, esce dal Mac)")), "")
        if chosen:
            ctx.d.press("AXMenuItem", "=" + chosen, required=False)
            ctx.d.wait(lambda: (_chip(ctx).get("title") or "").startswith("ChatGPT: "), 6)
            chip = _chip(ctx)
            text, help_ = chip.get("title", ""), chip.get("help", "")
        else:
            ctx.d.key(KEY_ESCAPE)
    finally:
        # Back to the Mac: the choice of a chat not made yet is kept for the next new one (cloud_gate.rs NEW_CHAT).
        if chosen and not ctx.d.dry:
            _chip_menu(ctx)
            ctx.d.press("AXMenuItem", "=Sul Mac (Arc, niente esce dal Mac)", required=False)
            ctx.d.wait(lambda: (_chip(ctx).get("title") or "") == "Sul Mac", 6)
            back = _chip(ctx).get("title", "")
        ctx.d.key(KEY_W, "cmd")
    label = chosen.replace(" (con il tuo piano, esce dal Mac)", "")
    ok = text == f"ChatGPT: {label} · Usa il tuo piano" and f"Questa chat usa {label} con il tuo piano ChatGPT: i messaggi escono dal Mac verso OpenAI." in help_
    return g_ok(ctx, ok and back == "Sul Mac", f"chose «{chosen}»: chip «{text}», help «{g_short(help_, 140)}»; back to «{back}»")
@row("G-124", "Chat in un progetto: richiesta esplicita di cambiare file")
def g124(ctx):
    state = project_session(ctx, "g")

    folder = Path(state["folder"])
    source = next((p.name for p in sorted(folder.glob("*.py")) if not p.name.startswith("test_")), "saluta.py")
    target = f"rinominato_{ctx.rng.randint(100, 999)}.py"
    change = g_send(ctx, f"Nel progetto rinomina {source} in {target} usando mv", timeout=1500)
    question = g_send(ctx, "cosa fa rm -r?", timeout=300)
    moved = (folder / target).exists()
    return g_ok(ctx, change.route == "develop" and question.route == "chat" and moved,
                f"«rinomina … usando mv» routed {change.route!r} ({change.summary()}), {target} there {moved}; «cosa fa rm -r?» routed {question.route!r}")


# --- G.16 La presentazione -------------------------------------------------------------------

@row("G-125", "Presentazione aperta: la chat non riceve i tasti")
def g125(ctx):
    before = ctx.composer_text()
    if not g_onboarding(ctx):
        return g_ok(ctx, False, "la presentazione did not open")
    try:
        ctx.d.type("zq")
        time.sleep(0.6)
        during = ctx.composer_text()
        name = ctx.d.value("AXTextField", "*", window=WORK, within="=Presentazione di Arc")
    finally:
        g_onboarding_skip(ctx)
    return g_ok(ctx, during == before, f"composer unchanged while it showed: {during == before}; the name field holds «{name}» (keys go there); "
                                       "clicks and scrolling need the pointer, not tried")


def _to_step(ctx, label: str, limit: int = 8) -> str:
    """Continua until the step whose controls include `label`; answers a step that waits for one."""
    for _ in range(limit):
        if ctx.d.dry or ctx.d.find("*", label, window=WORK, within="=Presentazione di Arc", limit=1):
            break
        step = g_onboarding_continue(ctx)
        if not ctx.d.find("*", label, window=WORK, within="=Presentazione di Arc", limit=1) and g_onboarding_step(ctx) == step:
            for answer in ("=No, mostrami tutto", "=No"):
                ctx.d.press("*", answer, window=WORK, within="=Presentazione di Arc", required=False)
    return g_onboarding_step(ctx)


@row("G-126", "Presentazione › Finestra: anteprima dal vivo della disposizione")
def g126(ctx):
    before = g_layout(ctx)
    seen = []
    if not g_onboarding(ctx):
        return g_ok(ctx, False, "la presentazione did not open")
    try:
        _to_step(ctx, "^Sviluppo:")
        for name in ("Sviluppo", "Concentrato"):
            ctx.d.press("AXRadioButton", f"^{name}:", window=WORK, within="=Presentazione di Arc", required=False)
            seen.append((name, ctx.d.wait(lambda: g_layout(ctx) == name, 3) is not None or g_layout(ctx) == name))
    finally:
        g_onboarding_skip(ctx)
    restored = ctx.d.wait(lambda: g_layout(ctx) == before, 4) is not None or g_layout(ctx) == before
    return g_ok(ctx, all(ok for _, ok in seen), f"applied at once: {seen}; after Salta the layout is back to {g_layout(ctx)} ({restored})")


@row("G-127", "Presentazione › Finestra: Salta dopo una scelta")
def g127(ctx):
    before = g_layout(ctx)
    if not g_onboarding(ctx):
        return g_ok(ctx, False, "la presentazione did not open")
    try:
        _to_step(ctx, "^Concentrato:")
        target = "Concentrato" if before != "Concentrato" else "Sviluppo"
        ctx.d.press("AXRadioButton", f"^{target}:", window=WORK, within="=Presentazione di Arc", required=False)
        applied = ctx.d.wait(lambda: g_layout(ctx) == target, 3)
    finally:
        g_onboarding_skip(ctx)
    back = ctx.d.wait(lambda: g_layout(ctx) == before, 4)
    return g_ok(ctx, applied and back, f"{target} applied {bool(applied)}; after Salta {g_layout(ctx)} (was {before})")


@row("G-128", "Presentazione › Colore e Tema: anteprima senza salvare")
def g128(ctx):
    saved = (defaults_read("EarendelAccent"), defaults_read("EarendelAppearance"))
    if not g_onboarding(ctx):
        return g_ok(ctx, False, "la presentazione did not open")
    try:
        _to_step(ctx, "=Prugna")
        accent = "Prugna" if saved[0] != "plum" else "Salvia"
        ctx.d.press("AXRadioButton", "=" + accent, window=WORK, within="=Presentazione di Arc", required=False)
        chosen = [r["value"] for r in ctx.d.find("AXRadioButton", "=" + accent, window=WORK, within="=Presentazione di Arc", limit=1)]
        _to_step(ctx, "=Chiaro")
        ctx.d.press("*", "=Chiaro" if saved[1] != "light" else "=Scuro", window=WORK, within="=Presentazione di Arc", required=False)
        during = (defaults_read("EarendelAccent"), defaults_read("EarendelAppearance"))
    finally:
        g_onboarding_skip(ctx)
    after = (defaults_read("EarendelAccent"), defaults_read("EarendelAppearance"))
    return g_ok(ctx, after == saved, f"{accent} dot marked {chosen}; saved accent/appearance {saved}, during the preview {during}, after Salta {after}; "
                                     "the live recolouring of app and chat is visual, not checked")


@row("G-129", "Presentazione › App: Sì / No restano")
def g129(ctx):
    if not g_onboarding(ctx):
        return g_ok(ctx, False, "la presentazione did not open")
    both = lambda: [b for b in ("Sì, dai un’occhiata", "No, mostrami tutto") if ctx.d.find("AXButton", "=" + b, window=WORK, within="=Presentazione di Arc", limit=1)]
    try:
        _to_step(ctx, "=Sì, dai un’occhiata")
        ctx.d.press("AXButton", "=Sì, dai un’occhiata", window=WORK, within="=Presentazione di Arc")
        time.sleep(1.5)
        after_yes = both()
        ctx.d.press("AXButton", "=Indietro", window=WORK, within="=Presentazione di Arc", required=False)
        time.sleep(0.6)
        g_onboarding_continue(ctx)
        after_back = both()
    finally:
        g_onboarding_skip(ctx)
    return g_ok(ctx, len(after_yes) == 2 and len(after_back) == 2, f"after «Sì» {after_yes}; after Indietro and Continua {after_back}")


@row("G-130", "Presentazione con pannello aperto: larghezza")
def g130(ctx):
    def body(before):
        if not g_onboarding(ctx):
            return g_ok(ctx, False, "la presentazione did not open")
        try:
            _to_step(ctx, "^Sviluppo:")
            win = g_window_frame(ctx, WORK)
            group = (g_frames(ctx, WORK, "AXGroup", "Presentazione di Arc") or [None])[0]
            tiles = g_frames(ctx, WORK, "AXRadioButton", "Sviluppo:") + g_frames(ctx, WORK, "AXRadioButton", "Semplice:")
        finally:
            g_onboarding_skip(ctx)
        if not (win and group):
            return g_ok(ctx, False, f"frames: window {win}, presentazione {group}")
        inside = all(win[0] <= f[0] and f[0] + f[2] <= win[0] + win[2] for f in [group] + tiles)
        return g_ok(ctx, inside, f"window x {win[0]}…{win[0] + win[2]}; presentazione x {group[0]}…{group[0] + group[2]}; layout tiles inside: {inside}")
    return _with_develop(ctx, body)


not_run("G-131", "Presentazione › Salva: disposizione", f"{FOUNDER}: Salva writes the person's name, memory and choices")


@row("G-132", "Presentazione dal menu Aiuto")
def g132(ctx):
    shown = g_onboarding(ctx)
    step = g_onboarding_step(ctx)
    closed = g_onboarding_skip(ctx)
    return g_ok(ctx, shown and closed and bool(step), f"Aiuto › Rivedi la presentazione opened it at «{step}»; Salta closed it {closed}")


@row("G-133", "Presentazione, ogni passo: solo controlli dell'app")
def g133(ctx):
    if not g_onboarding(ctx):
        return g_ok(ctx, False, "la presentazione did not open")
    uneven, steps = [], []
    try:
        for _ in range(12):
            step = g_onboarding_step(ctx)
            steps.append(step)
            heights = {n: f[3] for n in ("Salta", "Indietro", "Continua", "Salva") for f in g_frames(ctx, WORK, "AXButton", n)[:1]}
            if len(set(heights.values())) > 1:
                uneven.append(f"{step}: {heights}")
            if step == "Riepilogo" or ctx.d.dry:
                break
            _to_step(ctx, "=__never__", limit=1)
    finally:
        g_onboarding_skip(ctx)
    return g_ok(ctx, not uneven and steps and steps[-1] == "Riepilogo",
                f"steps {steps}; buttons of different heights: {uneven or 'none'}; whether a control is macOS's own is visual, not checked")


@row("G-134", "Chat dopo un reset pulito: niente «Novità» di Open WebUI")
def g134(ctx):
    ctx.work_window()
    shown = any("Note di Rilascio" in t or "Novità in Earendel" in t for t in ctx.d.texts(window=WORK, web=True))
    return "NOT_RUN", f"needs a clean reset (the founder's data); on the running chat the release-notes box is shown: {shown}"


@row("G-135", "Diagnostica della preparazione: nessuna credenziale nel registro")
def g135(ctx):
    runs = sorted((Path.home() / "Library" / "Logs" / "Earendel" / "Setup").glob("*/events.jsonl"))
    if not runs:
        return "NOT_RUN", "no setup log under ~/Library/Logs/Earendel/Setup"
    last = runs[-1]
    text = last.read_text(errors="replace")
    hits = [m.group(0)[:60] for m in re.finditer(r"(?i)(set password to|password\s*[:=]\s*\S+|\bpassword\b[^\"]{0,40})", text)]
    return ("PASS" if not hits else "FAIL"), f"{last.parent.name}/events.jsonl ({len(text)} bytes): password mentions {len(hits)}" + \
        (f" (e.g. «{hits[0]}», value not copied here)" if hits else "") + "; a new clean reset is the founder's"


not_run("G-136", "Primo avvio dopo un reset pulito: tempo fino alla chat pronta", f"{FOUNDER}: needs a clean reset of the app's data")


@row("G-137", "Ogni finestra si apre sullo schermo in uso (due schermi)")
def g137(ctx):
    displays = ctx.d.displays()
    if len(displays) < 2 and not ctx.d.dry:
        return "NOT_RUN", f"needs two screens ({len(displays)} connected)"
    agents = ctx.L("Agenti")
    seen, opened = {}, []
    try:
        ctx.work_window()
        main = g_window_frame(ctx, WORK)
        home = next((d for d in displays if main and d.contains((main[0] + main[2] / 2, main[1] + main[3] / 2))), None)
        g_settings(ctx)
        ctx.work_window()
        ctx.d.press("AXButton", "=" + agents, window=WORK, required=False)
        ctx.d.menu(HELP, bar="Aiuto")
        ctx.d.wait(lambda: agents in ctx.d.windows() and HELP in ctx.d.windows(), 6)
        for title in (SET, agents, HELP):
            f = g_window_frame(ctx, title)
            opened.append(title)
            seen[title] = f
    finally:
        g_close_window(ctx, HELP)
        g_close_window(ctx, agents)
        g_close_settings(ctx)
    inside = {t: bool(home and f and home.contains((f[0] + 1, f[1] + 1)) and home.contains((f[0] + f[2] - 1, f[1] + f[3] - 1)))
              for t, f in seen.items()}
    return g_ok(ctx, home and all(inside.values()) and len(inside) == 3,
                f"main window on display {home}; frames {seen}; inside that display {inside}")


@row("G-138", "Impostazioni › Sicurezza: «Oscura i segreti» acceso di partenza")
def g138(ctx):
    try:
        g_settings(ctx, "Sicurezza", "Segreti")
        value = g_switch(ctx, "Oscura i segreti")
    finally:
        g_close_settings(ctx)
    stored = g_json("arc-settings.json").get("redact_secrets")
    return g_ok(ctx, value == "1" and stored is not False, f"switch {value}; arc-settings.json redact_secrets={stored!r} (only an «off» is written); "
                                                           "a clean reset is the founder's")


@row("G-139", "Impostazioni: etichette senza «(come oggi)»; temi con nome, riga e stato")
def g139(ctx):
    try:
        g_settings(ctx, "Modelli", "Sotto-agenti")
        effort = g_popup_items(ctx, "Quanto pensa un sotto-agente")
        g_settings(ctx, "Sicurezza", "Comandi di Arc")
        approval = g_popup_items(ctx, "Approvazione dei comandi")
        g_settings(ctx, "Aspetto", "Tema e colore")
        cards = [r for r in ctx.d.find("AXRadioButton", "*", window=SET) if (r["desc"] or r["title"]) in dict(THEMES)]
    finally:
        g_close_settings(ctx)
    old = [i for i in effort + approval if "(come oggi)" in i]
    described = sum(1 for c in cards if c.get("help") and c.get("value") in ("0", "1"))
    return g_ok(ctx, not old and len(cards) == 11 and described == 11,
                f"items with «(come oggi)»: {old or 'none'} ({effort + approval}); {len(cards)} theme cards as radio buttons, {described} with a line and a state")


@row("G-140", "Barra di stato: lavoro in corso")
def g140(ctx):
    ctx.new_session()
    text = f"{TEST_PREFIX} Scrivi tre frasi su un faro."
    since = g_type_send(ctx, text)
    seen = []
    end = time.monotonic() + 180
    while time.monotonic() < end and not ctx.d.dry:
        line = g_status_line(ctx)
        if line and (not seen or seen[-1] != line):
            seen.append(line)
        if any("al lavoro" in s for s in seen) and "pronto" in line:
            break
        time.sleep(0.3)
    turn = sc.follow_request(ctx.events, since, 120, ctx.d, ctx.claimed)
    g_finish(ctx, text, "g140")
    working = any("Arc al lavoro" in s for s in seen)
    return g_ok(ctx, working and seen and "Arc pronto" in seen[-1], f"status bar: {seen[:6]}; {turn.summary()}")


@row("G-141", "Vista › Rinomina la sessione: titolo in cima alla chat")
def g141(ctx):
    marker = g_test_session(ctx, "titolo")
    name = f"{TEST_PREFIX} g141 titolo {ctx.run_id}"
    try:
        ctx.rename_shown(name)
        tab = ctx.d.wait(lambda: ctx.selected_tab().startswith(name[:30]) and ctx.selected_tab(), 6) or ctx.selected_tab()
        side = bool(_sidebar_row(ctx, name))
        title = ctx.d.wait(lambda: any(name in t for t in ctx.d.texts(window=WORK, web=True)), 10)
    finally:
        g_finish(ctx, marker, "g141")
    return g_ok(ctx, tab.startswith(name[:30]) and side and title, f"tab «{tab}», sidebar {side}, chat title {bool(title)}")


@row("G-142", "Chat con ricerca in rete: avanzamento e pagine lette")
def g142(ctx):
    ctx.new_session()
    text = f"{TEST_PREFIX} Controlla in rete qual è oggi la versione stabile più recente di Rust e dimmi solo il numero."
    since = g_type_send(ctx, text)
    seen, end = [], time.monotonic() + 240
    while time.monotonic() < end and not ctx.d.dry:
        for t in ctx.d.texts(window=WORK, web=True, within="#messages-container"):
            if ("Cerco in rete" in t or re.search(r"Leggo \d+ pagin", t)) and t not in seen:
                seen.append(t)
        if any(r.get("event") == "terminal" for r in ctx.events.records(since)):
            break
        time.sleep(0.5)
    turn = sc.follow_request(ctx.events, since, 60, ctx.d, ctx.claimed)
    g_finish(ctx, text, "g142")
    pages = [int(m.group(1)) for s in seen for m in [re.search(r"Leggo (\d+)", s)] if m]
    tools = g_tool_events(ctx, since)
    if not tools and not seen and not ctx.d.dry:
        return "BLOCKED", f"the model answered without searching (no «tool» event for the request); {turn.summary()}"
    return g_ok(ctx, any("Cerco in rete" in s for s in seen) and pages and max(pages) <= 2,
                f"progress lines {[g_short(s, 40) for s in seen[:4]]}; pages read {pages}; host tool events {tools}; {turn.summary()}")


@row("G-143", "Chat › «ricorda che…» e pagina Memoria: una sola memoria")
def g143(ctx):
    nonce = f"{ctx.rng.randint(10000, 99999)}"
    fact = f"il mio colore di prova è il turchese {nonce}"
    ctx.new_session()
    since = ctx.events.mark()
    turn = g_send(ctx, f"D'ora in poi tieni a mente che {fact}.", timeout=240)
    tools = g_tool_events(ctx, since)
    stored = [e.get("text", "")[:80] for e in b_memory_entries() if nonce in e.get("text", "")]
    g_finish(ctx, turn.question, "g143")
    try:
        g_settings(ctx, "Memoria e copia", "Memoria")
        proposal = ctx.d.wait(lambda: [r for r in ctx.d.find("AXButton", "^Elimina: ", window=SET) if nonce in r["desc"]], 20) or []
    finally:
        # The test proposal goes: Elimina, confirmed only when the alert names it.
        if proposal and not ctx.d.dry:
            ctx.d.press("AXButton", "=" + proposal[0]["desc"], window=SET, required=False)
            g_alert_press(ctx, "Elimina" if nonce in g_alert_text(ctx) else "Annulla")
        g_close_settings(ctx)
    return g_ok(ctx, bool(proposal), f"{turn.summary()}; host tool events {tools}; memory file entries with it {stored}; "
                                     f"a Memoria entry with «{nonce}»: {bool(proposal)} (then deleted); "
                                     "Open WebUI's own memory being off is not visible from the app")


not_run("G-144", "Aperti, NON integrati (2026-11-02)", "not a control: the list of branches still open on 2026-11-02")
