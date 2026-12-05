"""Inventory part D (output/final26-inventario.md, D-001…D-130): Impostazioni page by page, the
search, Esporta / Importa / Ripristina, and the Earendel menu entries that open a page.

Every check changes a control on the real app through accessibility, reads the effect where the
app keeps it (UserDefaults, arc-settings.json, cloud.json, developer-settings.json, the page
itself), puts the original value back and reads that too. Rows that need a key, an account, a
microphone or the operator's real data return NOT_RUN with the reason; rows whose control moved or
changed by design since final26 return CHANGED with what the app does now, after looking at it.
Files a check makes («[prova]» data, exports, test images) stay in the run's folder."""
from __future__ import annotations

import hashlib
import json
import shutil
import time

import settings_pages
from inventory import Row
from livekit import KEY_ESCAPE, KEY_RETURN, KEY_TAB, SUPPORT, TEST_PREFIX
from scenarios import WORK

from inventory_parts.common_d import (D_KEYS, DRun, d_at, d_cancel_panel, d_choose, d_close, d_crumb, d_crumb_for,
                                    d_default, d_dialog_text, d_fill, d_flip, d_goto, d_json, d_open, d_panel,
                                    d_pick, d_pill, d_popup, d_press_opening, d_close_panels, d_dismiss, d_press_row, d_pref_diff, d_prefs, d_search, d_search_field,
                                    d_settings_window, d_sheet_button, d_shows, d_store, d_switch, d_tiny_png,
                                    d_wait_store)

SOURCE_CASES = settings_pages._cases(settings_pages.SOURCE.read_text())
PAGES = settings_pages.pages()
SECTION_TITLE = dict(zip(SOURCE_CASES, [title for title, _ in PAGES]))
AVATAR = SUPPORT / "avatar-person.png"


def not_run(reason: str):
    return lambda ctx: ("NOT_RUN", reason)


def _same(before, after) -> bool:
    return before == after


# --- generic round trips -------------------------------------------------------------------------

def popup_round(section, sub, title, candidates, kind, key, expect=None, note="", change="", match=None):
    """A menu row: pick the first candidate that differs from what it shows, read the store, pick
    the original again, read the store again."""
    def run(ctx):
        r, L = DRun(ctx), ctx.L
        d_open(ctx, section, sub)
        shown = lambda: ctx.d.value("AXPopUpButton", match, window=d_settings_window(ctx)) if match else d_popup(ctx, title)
        original = shown()
        stored = d_store(kind, key)
        r.ok(f"«{title}» shows a value", original, original)
        target = next((L(c) for c in candidates if L(c) != original), L(candidates[0]))
        try:
            r.ok(f"chose «{target}»", d_choose(ctx, title, target, match=match))
            want = (lambda v: v == expect) if expect is not None else (lambda v: v != stored)
            got = d_wait_store(ctx, kind, key, want)
            r.ok(f"{key} saved", want(got), f"{stored!r} → {got!r}")
        finally:
            if original:
                r.ok(f"put back «{original}»", d_choose(ctx, title, original, match=match), shown())
                back = d_wait_store(ctx, kind, key, lambda v: v == stored)
                r.ok(f"{key} back", _same(stored, back), f"{back!r}")
        if note:
            r.note(note)
        if change:
            r.changed(change)
        return r.verdict()
    return run


def switch_round(section, sub, title, kind, key, note="", change="", within=None, window=None):
    """An on/off row: flip, read the store, flip back, read it again."""
    def run(ctx):
        r, L = DRun(ctx), ctx.L
        d_open(ctx, section, sub)
        kw = {"within": within} if within else {}
        if window:
            kw["window"] = window
        name = L(title)
        original = d_switch(ctx, name, **kw)
        stored = d_store(kind, key)
        r.ok(f"«{title}» found", original in ("0", "1"), original)
        try:
            now = d_flip(ctx, name, **kw)
            r.ok("switch flipped", now and now != original, f"{original} → {now}")
            got = d_wait_store(ctx, kind, key, lambda v: v != stored)
            r.ok(f"{key} saved", got != stored, f"{stored!r} → {got!r}")
        finally:
            if d_switch(ctx, name, **kw) != original:
                d_flip(ctx, name, **kw)
            r.ok("switch back", d_switch(ctx, name, **kw) == original, original)
            back = d_wait_store(ctx, kind, key, lambda v: v == stored)
            r.ok(f"{key} back", _same(stored, back), f"{back!r}")
        if note:
            r.note(note)
        if change:
            r.changed(change)
        return r.verdict()
    return run


def pill_round(section, sub, labels, kind, key, note="", change="", row=None):
    """A row of pills: pick another, read the store, pick the original, read it again."""
    def run(ctx):
        r, L = DRun(ctx), ctx.L
        d_open(ctx, section, sub)
        names = [L(x) for x in labels]
        title = L(row) if row else None
        original = d_pill(ctx, names, title)
        stored = d_store(kind, key)
        r.ok("a pill is chosen", original, original)
        targets = [n for n in names if n != original] or names
        try:
            for target in targets:
                r.ok(f"chose «{target}»", d_pick(ctx, target, names, title))
                got = d_wait_store(ctx, kind, key, lambda v: v != stored)
                r.ok(f"{key} saved for «{target}»", got != stored, f"{stored!r} → {got!r}")
        finally:
            if original:
                r.ok(f"put back «{original}»", d_pick(ctx, original, names, title))
                back = d_wait_store(ctx, kind, key, lambda v: v == stored)
                r.ok(f"{key} back", _same(stored, back), f"{back!r}")
        if note:
            r.note(note)
        if change:
            r.changed(change)
        return r.verdict()
    return run


def menu_entry(item, parts, gone="", change=""):
    """An Earendel menu entry: it opens Impostazioni on its page. `gone` is a title final26 had."""
    def run(ctx):
        r, d = DRun(ctx), ctx.d
        if gone:
            items = d.menu_items("Earendel")
            r.ok(f"«{gone}» is no longer in the menu", d.dry or gone not in items, ", ".join(items)[:200])
        ctx.open_settings(ctx.L(item))
        r.ok(f"«{item}» → {' › '.join(parts)}", d_at(ctx, *parts), d_crumb(ctx))
        if change:
            r.changed(change)
        return r.verdict()
    return run


# --- D.0 Finestra, navigazione, ricerca, percorso, piè di pagina -------------------------------------

def d001(ctx):
    r, d = DRun(ctx), ctx.d
    W = d_settings_window(ctx)
    last = SECTION_TITLE.get(d_default("settingsLastSection") or "general", "Generale")
    if W in d.windows():
        d_close(ctx)
        d.wait(lambda: W not in d.windows(), 3)
    ctx.work_window()
    d.key(D_KEYS["comma"], "cmd")
    opened = d.wait(lambda: W in d.windows(), 6)
    if not opened and not d.dry:
        d.raise_window(W)
        opened = d.wait(lambda: W in d.windows(), 3)
    r.ok("⌘, opens Impostazioni", opened)
    r.ok(f"on the last section ({last})", d_crumb(ctx).startswith(d_crumb_for(ctx, last)), d_crumb(ctx))
    r.ok("the first key goes to the search", d.focused("AXTextField", d_search_field(ctx), window=W))
    sizes = _window_sizes(ctx)
    if not d.dry:
        main, own = sizes.get(WORK), sizes.get(W)
        want = (max(1100, main[0] - 100), max(760, main[1] - 100)) if main else None
        r.ok("as large as the main window less 50 pt a side, at least 1100×760 (or the screen)",
             own and want and (all(abs(o - w) <= 2 for o, w in zip(own, want)) or (own[0] >= 1100 and own[1] >= 760 and own[0] < want[0] + 2)),
             f"Impostazioni {own}, main window {main}, expected {want}")
    r.changed(*("the window is not resizable: it follows the main window less a margin, never under 1100×760 (SettingsControls.swift windowSize, SettingsWindow.swift «Not resizable by hand»); the search has the focus on opening (final26 #38)", "SettingsWindow.swift", "Not resizable by hand"))
    return r.verdict()


def _window_sizes(ctx) -> dict:
    """{window title: (width, height)} from the window server (cgwindows), on-screen windows only."""
    code, out = ctx.d.run("cgwindows", quiet=True)
    sizes = {}
    for line in out.splitlines() if code == 0 else []:
        parts = line.split("\t")
        if len(parts) >= 4 and parts[3] == "onscreen=true" and "x" in parts[2]:
            w, h = parts[2].split("x")
            try:
                sizes.setdefault(parts[1], (float(w), float(h)))
            except ValueError:
                pass
    return sizes


def d002(ctx):
    r, d = DRun(ctx), ctx.d
    W = d_open(ctx)
    titles = [ctx.L(t) for t, _ in PAGES]
    shown = [x["desc"] or x["title"] for x in d.find("AXButton", "*", window=W)]
    # The open section's subsections sit among the sections (Aspetto › Chat before the section Chat)
    # and the breadcrumb repeats one: the sections must appear in order, others may come between.
    rest = iter(shown)
    in_order = all(any(t == x for x in rest) for t in titles)
    r.ok(f"{len(titles)} sections in the source's order", d.dry or in_order, " · ".join(t for t in shown if t in titles))
    for title, subs in PAGES:
        d_goto(ctx, title)
        r.ok(f"{title}", d_crumb(ctx).startswith(d_crumb_for(ctx, title)), d_crumb(ctx))
        if len(subs) > 1:
            listed = [s for s in subs if d.exists("AXButton", "=" + ctx.L(s), window=W)]
            r.ok(f"{title} expands to {len(subs)} subsections", len(listed) == len(subs), ", ".join(listed))
    r.changed(*("15 sections: Modelli holds Fornitori cloud, Sotto-agenti and Riserva (the section enum)", "SettingsSections.swift", "case general, appearance, notifications, shortcuts, chat, sessions, models"))
    return r.verdict()


def d003(ctx):
    r = DRun(ctx)
    d_open(ctx)
    for title, subs in PAGES:
        if len(subs) < 2:
            continue
        for sub in subs:
            d_goto(ctx, title, sub)
            r.ok(f"{title} › {sub}", d_at(ctx, title, sub, timeout=2), d_crumb(ctx))
    r.changed(*("every subsection is a page of its own (final26 #6), so no page scrolls to a group and anomaly 3 is gone", "SettingsSections.swift", "Every subsection is a page of its own (final26 #6"))
    return r.verdict()


def d004(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Modelli", "Fornitori cloud")
    r.ok("breadcrumb of a subsection", d_at(ctx, "Modelli", "Fornitori cloud"), d_crumb(ctx))
    d.press("AXButton", "=" + L("Modelli"), window=W, within="=" + L("Percorso"))
    r.ok("«Modelli» in the breadcrumb → its first page", d_at(ctx, "Modelli", "Sul Mac"), d_crumb(ctx))
    d.press("AXButton", "=" + L("Impostazioni"), window=W, within="=" + L("Percorso"))
    r.ok("«Impostazioni» → Generale › Lingua", d_at(ctx, "Generale", "Lingua"), d_crumb(ctx))
    d_goto(ctx, "Progetti")
    r.ok("a section with one subsection stops at the section", d_at(ctx, "Progetti"), d_crumb(ctx))
    r.changed(*("the row's example Modelli › Nel cloud is now Fornitori › Chiavi API; «Fornitori» opens Account, its first page", "SettingsSections.swift", "func settingsBreadcrumb"))
    return r.verdict()


def d005(ctx):
    r, d = DRun(ctx), ctx.d
    W = d_open(ctx, "Aspetto", "Testo")
    for key in ("f", "k"):
        d.focus("AXPopUpButton", "=" + ctx.L("Carattere dell’interfaccia"), window=W, required=False)
        d.key(D_KEYS[key], "cmd")
        r.ok(f"⌘{key.upper()} puts the cursor in the search", d.wait(lambda: d.focused("AXTextField", d_search_field(ctx), window=W), 2))
    return r.verdict()


def _results(ctx) -> list[str]:
    W = d_settings_window(ctx)
    return [x["desc"] for x in ctx.d.find("AXButton", "~, ", window=W)]


def d006(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    d_open(ctx)
    try:
        d_search(ctx, "prugna")
        want = f"{L('Colore d’accento')}, {L('Aspetto')} › {L('Tema e colore')}"
        r.ok("«prugna» finds the accent with its place", d.wait(lambda: want in _results(ctx), 3), "; ".join(_results(ctx))[:200])
        d_search(ctx, "PRUGNA")
        r.ok("capitals do not matter", d.wait(lambda: want in _results(ctx), 3))
        # «attivita» (the inventory's word) is in no row now; «personalita» finds «Personalità di Arc».
        d_search(ctx, "personalita")
        want = f"{L('Personalità di Arc')}, {L('Chat')} › {L('Personalità')}"
        r.ok("«personalita» without the accent finds «Personalità di Arc»", d.wait(lambda: want in _results(ctx), 3),
             "; ".join(_results(ctx))[:200])
        d_search(ctx, "accento zzz")
        r.ok("every word must appear", d.wait(lambda: not _results(ctx), 3))
        d_search(ctx, "zzz")
        r.ok("«zzz»: nothing found", d_shows(ctx, L("Nessuna impostazione trovata. Prova con un’altra parola.")))
    finally:
        d_search(ctx, "")
    return r.verdict()


def d007(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx)
    d_search(ctx, "interlinea")
    d.wait(lambda: _results(ctx), 3)
    d.key(KEY_RETURN)
    r.ok("Return opens the first result: Aspetto › Testo", d_at(ctx, "Aspetto", "Testo"), d_crumb(ctx))
    r.ok("the search field empties", d.wait(lambda: not d.value("AXTextField", d_search_field(ctx), window=W), 2))
    r.note("the 1.2 s flash of «Interlinea della chat» is drawn, not readable by accessibility")
    d_search(ctx, "budget")
    d.wait(lambda: _results(ctx), 3)
    d.press("AXButton", "~, ", window=W)
    r.ok("«budget» opens Fornitori › Chiavi API", d_at(ctx, "Modelli", "Fornitori cloud"), d_crumb(ctx))
    r.changed(*("«budget» lands on Fornitori › Chiavi API (the cloud row moved to Fornitori), not Modelli › Nel cloud", "SettingsSections.swift", "SettingsItem(id: \"cloud\""))
    return r.verdict()


def d008(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Aspetto", "Codice")
    before = d_crumb(ctx)
    d_search(ctx, "ripristina")
    hit = f"{L('Ripristina i predefiniti')}, {L('In basso a sinistra, sotto le sezioni')}"
    r.ok("the footer action is a result", d.wait(lambda: hit in _results(ctx), 3), "; ".join(_results(ctx))[:200])
    d.press("AXButton", "=" + hit, window=W, required=False)
    time.sleep(1.5)
    r.ok("no page change", d_crumb(ctx) == before, d_crumb(ctx))
    r.ok("no sheet opened", d.dry or not d.find("AXButton", "=" + L("Annulla"), window=W, sheet=True, limit=1))
    r.note("the 1.2 s highlight of the button is drawn, not readable by accessibility")
    return r.verdict()


def _export_file(ctx):
    return ctx.run_dir / ctx.L("Impostazioni Earendel.json")


def _export(ctx, r) -> dict:
    """Esporta into the run's folder; returns the file's JSON ({} when it did not arrive)."""
    d, L = ctx.d, ctx.L
    W = d_open(ctx)
    target = _export_file(ctx)
    if target.exists():
        target.unlink()
    d.press("AXButton", "=" + L("Esporta le impostazioni"), window=W)
    d_panel(ctx, ctx.run_dir)
    arrived = d.wait(target.exists, 6)
    r.ok(f"the file arrived in the chosen folder ({target.name})", arrived)
    r.ok("footer says it", d_shows(ctx, L(f"Impostazioni esportate in {target.name}.")))
    try:
        return json.loads(target.read_text()) if arrived else {}
    except ValueError:
        return {}


def d009(ctx):
    r, L = DRun(ctx), ctx.L
    data = _export(ctx, r)
    if not r.dry:
        r.ok("format and version", data.get("format") in ("earendel-impostazioni", L("earendel-impostazioni")) and data.get("version") == 1,
             f"{data.get('format')!r} v{data.get('version')!r}")
        r.ok("settings, one_plan_per_round, arc", all(k in data for k in ("settings", "one_plan_per_round", "arc")), ", ".join(data))
        settings = data.get("settings", {})
        r.ok("no «Consenti sempre» in arc", "allow_commands" not in data.get("arc", {}))
        r.ok("no terminal variables, no avatar image", "EarendelTerminalEnv" not in settings and not any("image" in k.lower() for k in settings),
             f"{len(settings)} settings")
    return r.verdict()


def d010(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    target = _export_file(ctx)
    if not target.exists():
        _export(ctx, r)
    accent0 = d_default("EarendelAccent")
    W = d_open(ctx, "Aspetto", "Tema e colore")
    shown = d_popup(ctx, "Colore d’accento")
    other = next(L(c) for c in ("Grafite", "Salvia", "Indaco") if L(c) != shown)
    r.ok(f"accent changed to {other}", d_choose(ctx, "Colore d’accento", other))

    def import_(path):
        d.press("AXButton", "=" + L("Importa le impostazioni"), window=W)
        d_panel(ctx, path)
        return d_sheet_button(ctx, L("Importa e sostituisci"))

    try:
        r.ok("sheet «Importare queste impostazioni?» confirmed", import_(target))
        r.ok("footer: N impostazioni importate", d_shows(ctx, L("impostazioni importate"), 5) or d_shows(ctx, L("1 impostazione importata.")))
        r.ok("the accent is the file's again", d_wait_store(ctx, "defaults", "EarendelAccent", lambda v: v == accent0) == accent0)
        foreign = ctx.run_dir / f"{TEST_PREFIX} estraneo.json"
        foreign.write_text(json.dumps({"format": "altro", "version": 1}))
        import_(foreign)
        r.ok("a foreign file is refused", d_shows(ctx, L("Questo file non è un’esportazione delle impostazioni di Earendel."), 5))
        big = ctx.run_dir / f"{TEST_PREFIX} grande.json"
        big.write_text(json.dumps({"format": "earendel-impostazioni", "pad": "x" * 1_100_000}))
        import_(big)
        r.ok("a file over 1 MB does not open", d_shows(ctx, L("Il file non si apre."), 5))
    finally:
        d_cancel_panel(ctx)
        if d_default("EarendelAccent") != accent0:
            original = next((L(c) for c in ("Earendel", "Indaco", "Salvia", "Prugna", "Grafite")
                             if c.lower() == (accent0 or "earendel")[:len(c)].lower()), shown)
            d_goto(ctx, "Aspetto", "Tema e colore")
            d_choose(ctx, "Colore d’accento", original)
        r.ok("accent back", d_default("EarendelAccent") == accent0, f"{d_default('EarendelAccent')!r}")
    r.note("the chat's reload for the language is not readable here (part F reads the chat)")
    return r.verdict()


def d011(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx)
    prefs, arc, dev = d_prefs(), d_json("arc-settings.json"), d_json("developer-settings.json")
    d.press("AXButton", "=" + L("Ripristina i predefiniti"), window=W)
    r.ok("sheet «Ripristinare i predefiniti?»", d_dialog_text(ctx, L("Ripristinare i predefiniti?")))
    r.ok("its «Ripristina» button", d.dry or d.find("AXButton", "=" + L("Ripristina", ), window=W, sheet=True, limit=1)
         or d.find("AXButton", "=" + L("Ripristina"), limit=1))
    if arc.get("allow_commands"):
        r.ok("two actions with allowed commands", d.dry or d.find("AXButton", "=" + L("Ripristina e togli i comandi permessi"), limit=1))
    r.ok("Annulla closes it", d_sheet_button(ctx, L("Annulla")))
    time.sleep(1)
    diff = d_pref_diff(prefs, d_prefs())
    r.ok("nothing changed after Annulla", not diff and d_json("arc-settings.json") == arc and d_json("developer-settings.json") == dev,
         ", ".join(diff))
    r.note("the confirmed reset is the operator's (it resets his real settings)")
    return r.verdict()


# The Earendel menu entries (SettingsSections.swift settingsMenuEntries).
d012 = menu_entry("Lingua", ["Generale", "Lingua"])
d013 = menu_entry("Copia di sicurezza", ["Memoria e copia", "Copia di sicurezza"])
d014 = menu_entry("Modelli di Arc…", ["Modelli", "Sul Mac"], gone="Scarica Arc Heavy…",
                  change=("«Scarica Arc Heavy…» is gone; «Modelli di Arc…» opens Modelli › Sul Mac", "SettingsSections.swift", "L(\"Modelli di Arc…\"), section: .models, pane: 0"))
d015 = menu_entry("Esporta diagnostica runtime (24 ore)…", ["Diagnostica", "Diagnostica runtime"])
d016 = menu_entry("Verifica Earendel…", ["Diagnostica", "Verifica"])
d017 = menu_entry("Modelli cloud…", ["Modelli", "Fornitori cloud"],
                  change=("opens the Fornitori page", "SettingsSections.swift", "L(\"Modelli cloud…\"), section: .models, pane: 1"))
d018 = menu_entry("Progetti locali…", ["Progetti"])
d019 = menu_entry("App collegate…", ["Connessioni", "App collegate"])
d020 = menu_entry("Sviluppo con un piano per giro…", ["Avanzate", "Motore dei progetti"])
d021 = menu_entry("Avvisa quando Arc finisce un lavoro…", ["Notifiche", "Notifiche di macOS"])
d022 = menu_entry("Tieni sveglio il Mac mentre Arc lavora…", ["Generale", "Lavoro di Arc"])


# --- D.1 Generale ------------------------------------------------------------------------------------

LANGUAGE_TITLES = {"it": "Italiano", "en": "English", "system": "Come il Mac"}  # L10n.swift:7-18, the same in both languages


def _language_popup(ctx) -> str:
    """The language popup's value: the row has no label, its value is one of the three titles."""
    titles = {ctx.L(t) for t in LANGUAGE_TITLES.values()} | set(LANGUAGE_TITLES.values())
    return next((x["value"] for x in ctx.d.find("AXPopUpButton", "*", window=d_settings_window(ctx)) if x.get("value") in titles), "")


def _pick_language(ctx, choice: str) -> bool:
    """Chooses `choice` ("it", "en", "system") and waits until appLanguage says so."""
    d, W = ctx.d, d_settings_window(ctx)
    title = LANGUAGE_TITLES[choice]
    for attempt in (1, 2):
        current = _language_popup(ctx)
        if not current and not d.dry:
            return False
        d.press("AXPopUpButton", "v=" + current, window=W)
        names = [title, ctx.L(title)]
        d.wait(lambda: any(d.find("AXMenuItem", "=" + n, window=W, limit=1) for n in names), 3)
        name = next((n for n in names if d.find("AXMenuItem", "=" + n, window=W, limit=1)), title)
        if attempt == 2 and d.foreground:
            d.click_element("AXMenuItem", "=" + name, window=W)
        else:
            d.press("AXMenuItem", "=" + name, window=W, required=False)
        if d.dry or d_wait_store(ctx, "defaults", "appLanguage", lambda v: v == choice) == choice:
            return True
        d.key(KEY_ESCAPE)
    return False


def d023(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    d_open(ctx, "Generale", "Lingua")
    language = SUPPORT / "language"
    saved0 = d_default("appLanguage")
    host0 = language.read_text() if language.exists() else None
    original = saved0 if saved0 in LANGUAGE_TITLES else "system"
    other = "en" if original != "en" else "it"
    try:
        r.ok(f"chose {LANGUAGE_TITLES[other]}", _pick_language(ctx, other), _language_popup(ctx))
        r.ok("the host's language file follows", d.dry or d.wait(lambda: language.exists() and language.read_text() != host0, 3))
        r.ok("«Riavvia ora» offered for windows and menus", d.wait(lambda: d.find("AXButton", "=" + L("Riavvia ora"), window=d_settings_window(ctx), limit=1), 3))
    finally:
        r.ok(f"back to {LANGUAGE_TITLES[original]} through the popup", _pick_language(ctx, original), _language_popup(ctx))
        back = d_default("appLanguage")
        r.ok("appLanguage back", back == saved0 or (saved0 is None and back == "system"), f"{saved0!r} → {back!r}")
        r.ok("the language file back", d.dry or (language.read_text() if language.exists() else None) == host0)
        # The guard (guarded) writes appLanguage, chatLocale, AppleLanguages and the file back if not.
    r.changed(*("menus and windows change language after «Riavvia ora» (they are built at launch), not «stay in the Mac's language»; the restart itself is the suite's «language» scenario", "SettingsWindow.swift", "windows and menus are built at launch"))
    return r.verdict()


d024 = switch_round("Generale", "Lavoro di Arc", "Tieni sveglio il Mac", "defaults", "keepMacAwakeWhileArcWorks",
                    note="the switch persists; the pmset assertion during a long Arc job is not run here (it needs a model job)")


def _preview(text):
    def run(ctx):
        r = DRun(ctx)
        W = d_open(ctx, "Generale", "Il tuo avatar" if "compari" in text else "Avatar di Arc")
        r.ok(f"«{text}» row", d_shows(ctx, ctx.L(text)))
        shot = ctx.run_dir / f"{ctx.result.name}-preview.png"
        if not r.dry:
            r.note(f"the disc is drawn: picture {shot.name}" if ctx.d.screenshot(shot) else "no picture of the window")
        return r.verdict()
    return run


d025 = _preview("Così compari in chat.")


def d026(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Generale", "Il tuo avatar")
    names = [L("Iniziali"), L("Immagine")]
    original, stored = d_pill(ctx, names, L("Tipo di avatar")), d_default("EarendelPersonAvatar")
    r.ok("a kind is chosen", original, original)
    if AVATAR.exists() or r.dry:
        return pill_round("Generale", "Il tuo avatar", ["Iniziali", "Immagine"], "defaults", "EarendelPersonAvatar", row="Tipo di avatar",
                          note="sidebar and message avatars follow the same preference")(ctx)
    before = set(d.windows())
    d.press("AXRadioButton", "=" + L("Immagine"), window=W, within="=" + L("Tipo di avatar"))
    r.ok("Immagine without a photo opens the file chooser", d.wait(lambda: set(d.windows()) - before or
                                                                   d.find("*", "*", window=W, sheet=True, limit=1), 4))
    d_close_panels(ctx)  # Escape went to Impostazioni, not to the chooser (night run 2026-11-04)
    time.sleep(0.8)
    now = d_pill(ctx, names, L("Tipo di avatar"))
    r.ok("cancelled: kind unchanged", d_default("EarendelPersonAvatar") == stored and now == original, now)
    return r.verdict()


def d027(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Generale", "Il tuo avatar")
    field = "=" + L("Nome")
    original = d.value("AXTextField", field, window=W)
    new = "Prova Test" if original != "Prova Test" else "Altra Prova"
    try:
        d_fill(ctx, "AXTextField", field, new)
        r.ok("name saved", d_wait_store(ctx, "defaults", "EarendelPersonName", lambda v: v == new) == new)
        # The sidebar's Impostazioni row carries the name in its help («Nome · Scorciatoia ⌘,», SidebarControls.swift:180-186).
        r.ok("the sidebar's Impostazioni row names it", d.wait(lambda: d.find("*", "~" + new, window=WORK, limit=1), 3))
    finally:
        d_fill(ctx, "AXTextField", field, original)
        back = d_wait_store(ctx, "defaults", "EarendelPersonName", lambda v: (v or "") == original)
        r.ok("name back", (back or "") == original, f"{back!r}")
    r.note("the placeholder initials («PT») are not exposed by accessibility")
    return r.verdict()


def d028(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Generale", "Il tuo avatar")
    if d_default("EarendelPersonAvatar") == "image" and not r.dry:
        return "NOT_RUN", "the avatar is the operator's image: the initials field is off by design and his kind is not changed"
    field = "=" + L("Iniziali")
    original = d.value("AXTextField", field, window=W)
    try:
        d_fill(ctx, "AXTextField", field, "xyz")
        got = d_wait_store(ctx, "defaults", "EarendelPersonInitials", lambda v: v == "XY")
        r.ok("only two capitals saved", got == "XY", f"{got!r}")
    finally:
        d_fill(ctx, "AXTextField", field, original)
        r.ok("initials back", (d_default("EarendelPersonInitials") or "") == original.upper()[:2], f"{d_default('EarendelPersonInitials')!r}")
    return r.verdict()


def _digest(path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()[:12] if path.exists() else ""


def _choose_image(ctx, path) -> None:
    W = d_open(ctx, "Generale", "Il tuo avatar")
    ctx.d.press("AXButton", "=" + ctx.L("Scegli…"), window=W)
    d_panel(ctx, path)


def d029(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    d_open(ctx, "Generale", "Il tuo avatar")
    kind0 = d_pill(ctx, [L("Iniziali"), L("Immagine")], L("Tipo di avatar"))
    real = ctx.run_dir / "avatar-before.png"
    had = AVATAR.exists()
    if had:
        shutil.copy2(AVATAR, real)
    digest0 = _digest(AVATAR)
    test = d_tiny_png(ctx.run_dir / f"{TEST_PREFIX} avatar.png")
    broken = ctx.run_dir / f"{TEST_PREFIX} rotta.png"
    broken.write_bytes(b"not an image")
    try:
        _choose_image(ctx, test)
        r.ok("avatar-person.png written from the chosen file", d.wait(lambda: _digest(AVATAR) not in ("", digest0), 5), _digest(AVATAR))
        _choose_image(ctx, broken)
        r.ok("a broken file is refused", d_shows(ctx, L("Questa immagine non si apre. Scegline un’altra."), 4))
    finally:
        d_cancel_panel(ctx)
        if had:
            _choose_image(ctx, real)
            r.ok("the operator's image back (re-cropped from the saved copy)", d.wait(AVATAR.exists, 4))
            r.note(f"his image before the check is kept as {real}")
        elif AVATAR.exists():
            W = d_open(ctx, "Generale", "Il tuo avatar")
            d.press("AXButton", "=" + L("Rimuovi"), window=W)
            d_sheet_button(ctx, L("Rimuovi"))
            r.ok("test image removed", d.wait(lambda: not AVATAR.exists(), 4))
        if kind0 and d_pill(ctx, [L("Iniziali"), L("Immagine")], L("Tipo di avatar")) != kind0:
            d_pick(ctx, kind0, [L("Iniziali"), L("Immagine")], L("Tipo di avatar"))
        r.ok("kind back", d.dry or d_pill(ctx, [L("Iniziali"), L("Immagine")], L("Tipo di avatar")) == kind0, kind0)
    return r.verdict()


def d030(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Generale", "Il tuo avatar")
    kind0 = d_pill(ctx, [L("Iniziali"), L("Immagine")], L("Tipo di avatar"))
    if AVATAR.exists() and not r.dry:
        d.press("AXButton", "=" + L("Rimuovi"), window=W)
        r.ok("sheet «Rimuovere l’immagine?»", d_dialog_text(ctx, L("Rimuovere l’immagine?")))
        r.ok("Annulla", d_sheet_button(ctx, L("Annulla")))
        r.ok("the operator's image is still there", AVATAR.exists())
        r.note("Rimuovi confirmed is not run on the operator's real photo")
        return r.verdict()
    _choose_image(ctx, d_tiny_png(ctx.run_dir / f"{TEST_PREFIX} avatar.png"))
    r.ok("test image set", d.wait(AVATAR.exists, 5))
    W = d_open(ctx, "Generale", "Il tuo avatar")
    d.press("AXButton", "=" + L("Rimuovi"), window=W)
    r.ok("sheet «Rimuovere l’immagine?»", d_dialog_text(ctx, L("Rimuovere l’immagine?")))
    r.ok("Rimuovi confirmed", d_sheet_button(ctx, L("Rimuovi")))
    r.ok("the file is deleted", d.wait(lambda: not AVATAR.exists(), 4))
    r.ok("the avatar is back to the initials", d.dry or d_pill(ctx, [L("Iniziali"), L("Immagine")], L("Tipo di avatar")) == L("Iniziali"))
    if kind0 and d_pill(ctx, [L("Iniziali"), L("Immagine")], L("Tipo di avatar")) != kind0:
        d_pick(ctx, kind0, [L("Iniziali"), L("Immagine")], L("Tipo di avatar"))
    return r.verdict()


d031 = _preview("Così compare Arc.")
d032 = pill_round("Generale", "Avatar di Arc", ["Cerchio di Earendel", "Particelle"], "defaults", "EarendelArcAvatar", row="Avatar di Arc",
                  note="the avatar beside Arc's answers is drawn in the chat (part F)")
d033 = switch_round("Generale", "Quick Entry", "Quick Entry da qualunque app", "defaults", "EarendelQuickEntryEnabled",
                    note="the global combination in another app is not pressed: it would type into the operator's apps",
                    change=("row titled «Quick Entry da qualunque app»", "SettingsSections.swift", "SettingsItem(id: \"quickEntry\""))


def _qe_button(ctx, combo):
    return ctx.d.exists("AXButton", "=" + combo, window=d_settings_window(ctx))


def _record_qe(ctx, r):
    """Records ⌃⌥K on Quick Entry's combination; True when the app shows and saves it."""
    d, L = ctx.d, ctx.L
    W = d_open(ctx, "Generale", "Quick Entry")
    standard = "⌃⌥" + L("Spazio")
    r.ok(f"button shows {standard}", _qe_button(ctx, standard))
    d.press("AXButton", "=" + standard, window=W)
    r.ok("«Premi la combinazione…» while recording", d.wait(lambda: _qe_button(ctx, L("Premi la combinazione…")), 3))
    d.key(40, "ctrl,opt")  # K
    return r.ok("⌃⌥K recorded", d.wait(lambda: _qe_button(ctx, "⌃⌥K"), 3)) and \
        r.ok("saved", d_wait_store(ctx, "defaults", "EarendelQuickEntryShortcut", lambda v: v is not None) is not None)


QE_STANDARD = "control+option+49"  # ⌃⌥Spazio as QuickEntryShortcut.stored writes it (QuickEntry.swift:39-42)


def _qe_custom() -> bool:
    """the operator's own combination: saved and not the standard one (fourth pass 2026-11-04: the
    standard one was saved explicitly, and D-034/D-035 had not run for that)."""
    return d_default("EarendelQuickEntryShortcut") not in (None, QE_STANDARD)


def _qe_put_back(ctx, stored, r) -> None:
    """Ripristina removes the saved choice; an explicitly saved standard one is written back."""
    import subprocess
    if stored is not None and not ctx.d.dry:
        subprocess.run(["defaults", "write", "com.formray.earendel", "EarendelQuickEntryShortcut", stored], capture_output=True)
    back = d_default("EarendelQuickEntryShortcut")
    r.ok("standard combination back", back == stored, f"{back!r}")


def _qe_reset(ctx):
    W = d_open(ctx, "Generale", "Quick Entry")
    ctx.d.press("AXButton", "=" + ctx.L("Ripristina"), window=W, required=False)


def d034(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    if _qe_custom() and not r.dry:
        return "NOT_RUN", "the operator chose his own Quick Entry combination: the check records only over the standard one"
    stored = d_default("EarendelQuickEntryShortcut")
    try:
        if _record_qe(ctx, r):
            W = d_settings_window(ctx)
            d.press("AXButton", "=⌃⌥K", window=W)
            d.key(40)  # K alone
            r.ok("without ⌘/⌃/⌥: refused", d_shows(ctx, L("Usa almeno ⌘, ⌃ o ⌥: senza, la combinazione si scriverebbe in ogni campo di testo."), 3))
            d.key(KEY_ESCAPE)
            r.ok("Esc keeps ⌃⌥K", d.wait(lambda: _qe_button(ctx, "⌃⌥K"), 3))
    finally:
        _qe_reset(ctx)
        d_wait_store(ctx, "defaults", "EarendelQuickEntryShortcut", lambda v: v is None)
        _qe_put_back(ctx, stored, r)
    return r.verdict()


def d035(ctx):
    r, L = DRun(ctx), ctx.L
    if _qe_custom() and not r.dry:
        return "NOT_RUN", "the operator chose his own Quick Entry combination: Ripristina would discard it"
    stored = d_default("EarendelQuickEntryShortcut")
    try:
        _record_qe(ctx, r)
    finally:
        _qe_reset(ctx)
    r.ok("Ripristina: back to ⌃⌥Spazio", ctx.d.wait(lambda: _qe_button(ctx, "⌃⌥" + L("Spazio")), 3))
    r.ok("saved choice removed", d_wait_store(ctx, "defaults", "EarendelQuickEntryShortcut", lambda v: v is None) is None)
    _qe_put_back(ctx, stored, r)
    return r.verdict()


def d036(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Generale", "Presentazione")
    prefs = d_prefs()
    d.press("AXButton", "=" + L("Rifai…"), window=W)
    shown = d.wait(lambda: d.find("AXButton", "=" + L("Salta"), window=WORK, limit=1), 6)
    r.ok("the presentation opens over the work window's chat", shown)
    d.press("AXButton", "=" + L("Salta"), window=WORK, required=False)
    r.ok("Salta closes it", d.dry or d.wait(lambda: not d.find("AXButton", "=" + L("Salta"), window=WORK, limit=1), 4))
    time.sleep(1)
    diff = d_pref_diff(prefs, d_prefs())
    r.ok("Salta changes nothing", not diff, ", ".join(diff))
    return r.verdict()



# --- D.2 Aspetto -------------------------------------------------------------------------------------

def d037(ctx):
    r, d = DRun(ctx), ctx.d
    W = d_open(ctx, "Aspetto", "Anteprima")
    r.ok("the drawn preview is on the page", d.exists("AXImage", "=" + ctx.L("Anteprima dell’aspetto"), window=W))
    shot = ctx.run_dir / f"{ctx.result.name}-preview.png"
    if not r.dry:
        r.note(f"its drawing is checked by eye: picture {shot.name}" if d.screenshot(shot) else "no picture of the window")
    return r.verdict()


_d038_pills = pill_round("Aspetto", "Tema e colore", ["Sistema", "Chiaro", "Scuro"], "defaults", "EarendelAppearance", row="Chiaro o scuro",
                  note="the windows' and the chat's colours are drawn, not read here",
                  change=("row titled «Chiaro o scuro» above an 11-theme gallery «Tema» (final26 #9)", "SettingsWindow.swift", "above the gallery (final26 #9)"))
THEMES = ["Earendel", "Notte", "Carta", "Ardesia", "Catppuccin", "Solarized", "Everforest", "Nord", "Rosé Pine", "Tokyo Night", "One"]


def d038(ctx):
    """The three pills (round trip in _d038_pills), then the gallery «Tema» beneath: 11 cards, one chosen."""
    status, evidence = _d038_pills(ctx)
    r, d = DRun(ctx), ctx.d
    W = d_open(ctx, "Aspetto", "Tema e colore")
    cards = d.find("AXRadioButton", "*", window=W, within="=" + ctx.L("Tema"))
    names = [c.get("desc") or c.get("title") for c in cards]
    r.ok("gallery «Tema» with the 11 themes", d.dry or all(ctx.L(t) in names for t in THEMES), ", ".join(names))
    r.ok("one theme chosen", d.dry or sum(c.get("value") == "1" for c in cards) == 1)
    status2, evidence2 = r.verdict()
    return ("FAIL" if "FAIL" in (status, status2) else status), evidence + "; " + evidence2


d039 = popup_round("Aspetto", "Tema e colore", "Colore d’accento", ["Prugna", "Grafite"], "defaults", "EarendelAccent",
                   note="with a theme other than Earendel the first item is «Del tema» (G-075)")
d040 = popup_round("Aspetto", "Testo", "Carattere dell’interfaccia", ["Serif (New York)", "Charter"], "defaults", "EarendelInterfaceFont")


def d041(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    status, evidence = popup_round("Aspetto", "Testo", "Scala dell’interfaccia", ["125 %", "110 %"], "defaults", "EarendelInterfaceScale")(ctx)
    if status == "FAIL":
        return status, evidence
    r.note("menu round trip: " + evidence)
    d_open(ctx, "Aspetto", "Testo")
    original = d_popup(ctx, "Scala dell’interfaccia")
    stored = d_default("EarendelInterfaceScale")
    try:
        # Vista › Ingrandisci / Rimpicciolisci, the items ⌘+ and ⌘− call (ZoomStep, AppShortcuts.swift:23-33):
        # key code 24 is «=» only on a US layout; on this Mac's Italian layout it types «ì» and no
        # item answers (second night pass 2026-11-04). ⌘0 (key 29) is «0» on both.
        ctx.work_window()
        d.menu(L("Ingrandisci"), bar=L("Vista"))
        up = d_wait_store(ctx, "defaults", "EarendelInterfaceScale", lambda v: v != stored)
        r.ok("Ingrandisci (⌘+) is one step up", up != stored, f"{stored!r} → {up!r}")
        d.menu(L("Rimpicciolisci"), bar=L("Vista"))
        down = d_wait_store(ctx, "defaults", "EarendelInterfaceScale", lambda v: v == stored)
        r.ok("Rimpicciolisci (⌘−) one step back", down == stored, f"{down!r}")
        d.key(D_KEYS["zero"], "cmd")
        zero = d_wait_store(ctx, "defaults", "EarendelInterfaceScale", lambda v: v == "100")
        r.ok("⌘0 is 100 %", zero == "100", f"{zero!r}")
        d_open(ctx, "Aspetto", "Testo")
        r.ok("the page's menu follows", d.dry or d_popup(ctx, "Scala dell’interfaccia") == "100 %", d_popup(ctx, "Scala dell’interfaccia"))
    finally:
        d_open(ctx, "Aspetto", "Testo")
        if original and d_popup(ctx, "Scala dell’interfaccia") != original:
            d_choose(ctx, "Scala dell’interfaccia", original)
        r.ok("scale back", d_wait_store(ctx, "defaults", "EarendelInterfaceScale", lambda v: v == stored) == stored)
    return r.verdict()


d042 = popup_round("Aspetto", "Testo", "Testo della chat", ["130 %", "115 %"], "defaults", "EarendelChatTextSize",
                   note="the size of the messages is drawn in the chat (part F)")
d043 = pill_round("Aspetto", "Testo", ["Stretta", "Normale", "Ariosa"], "defaults", "EarendelLineSpacing", row="Interlinea della chat")
d044 = popup_round("Aspetto", "Codice", "Carattere del codice", ["Courier New", "Menlo"], "defaults", "EarendelCodeFont")
d045 = popup_round("Aspetto", "Codice", "Dimensione del codice", ["18 pt", "16 pt"], "defaults", "EarendelCodeSize")
d046 = pill_round("Aspetto", "Densità", ["Comoda", "Compatta"], "defaults", "EarendelDensity", row="Densità")
d047 = pill_round("Aspetto", "Chat", ["Stretta", "Media", "Piena"], "defaults", "EarendelChatWidth", row="Larghezza dei messaggi")
d048 = switch_round("Aspetto", "Chat", "Mostra il ragionamento aperto", "defaults", "EarendelReasoningOpen",
                    note="Open WebUI's «expand details» and the chat's reload are not read here")
d049 = pill_round("Aspetto", "Chat", ["Tecnica", "Prodotto"], "defaults", "EarendelToolView", row="Chiamate degli strumenti",
                  note="«Ha usato: …» in Prodotto is part G-119")
d050 = pill_round("Aspetto", "Chat", ["Aperti", "Chiusi", "Nascosti"], "defaults", "EarendelDiffView", row="Diff dei file")


def d051(ctx):
    import subprocess
    status, evidence = switch_round("Aspetto", "Movimento", "Riduci le animazioni", "defaults", "EarendelReduceMotion")(ctx)
    r = DRun(ctx)
    r.note("switch: " + evidence)
    if status == "FAIL":
        return status, evidence
    mac = subprocess.run(["defaults", "read", "com.apple.universalaccess", "reduceMotion"], capture_output=True, text=True).stdout.strip()
    line = ctx.L("Riduci movimento è acceso sul Mac: le animazioni sono già ridotte.")
    if mac == "1":
        r.ok("the Mac's Reduce motion is said", d_shows(ctx, line))
    else:
        r.ok("no line while the Mac's Reduce motion is off", r.dry or not d_shows(ctx, line, 1))
        r.note("the Mac's own Reduce motion is a system setting: not switched by the check")
    return r.verdict()


LAYOUTS = ["Semplice", "Sviluppo", "Concentrato"]


def _layout_chosen(ctx) -> str:
    W = d_settings_window(ctx)
    for name in LAYOUTS:
        rows = ctx.d.find("AXRadioButton", "^" + ctx.L(name) + ":", window=W, limit=1)
        if rows and rows[0].get("value") == ctx.L("scelto"):
            return name
    return ""


def d052(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Aspetto", "Finestra")
    original = _layout_chosen(ctx)
    if not original and not r.dry:
        return "NOT_RUN", "the window is arranged by hand (no preset chosen): a preset would replace the operator's arrangement"
    keys = ["EarendelViewMode", "EarendelSessionsHidden", "EarendelRightColumn"]
    before = {k: d_default(k) for k in keys}
    try:
        for name in [n for n in LAYOUTS if n != original] + [original or LAYOUTS[0]]:
            d.press("AXRadioButton", "^" + L(name) + ":", window=W)
            r.ok(f"{name} chosen", d.wait(lambda: _layout_chosen(ctx) == name, 3))
            hidden = d_default("EarendelSessionsHidden")
            r.ok(f"{name}: sessions {'hidden' if name == 'Concentrato' else 'shown'}", (hidden == "1") == (name == "Concentrato"), f"{hidden!r}")
    finally:
        if original and _layout_chosen(ctx) != original:
            d.press("AXRadioButton", "^" + L(original) + ":", window=W, required=False)
        after = {k: d_default(k) for k in keys}
        r.ok("layout keys back", d.dry or after == before, f"{after}")
    return r.verdict()


# --- D.3 Notifiche -----------------------------------------------------------------------------------

d053 = switch_round("Notifiche", "Notifiche di macOS", "Notifiche di Earendel", "defaults", "notifyWhenArcFinishes",
                    note="the greyed «Per tipo» switches are drawn: accessibility here does not expose AXEnabled")


def d054(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Notifiche", "Notifiche di macOS")
    d.press("AXButton", "=" + L("Prova notifica"), window=W)
    answers = {"shown": L("Inviata: la vedi in alto a destra e nel Centro Notifiche."),
               "denied": L("macOS non permette le notifiche a Earendel"), "style": L("Permesse, ma con lo stile"),
               "focus": L("macOS non l’ha mostrata")}
    got = d.wait(lambda: next(((k, l) for l in d.texts(window=W) for k, t in answers.items() if t in l), None), 8)
    if r.dry:
        return r.verdict()
    if not got:
        return "FAIL", "no answer under «Prova notifica» within 8 s: " + " | ".join(l for l in d.texts(window=W) if "notific" in l.lower())[:300]
    kind, line = got
    r.note(f"answer: «{line}»")
    r.changed(*("new texts: «Controllo il permesso di macOS…» then the delivery check (G-077…G-079)", "SettingsArcPages.swift", "Controllo il permesso di macOS"))
    if kind != "shown":
        return "NOT_RUN", f"macOS did not show it («{line}»): the operator's System Settings decide (G-078, G-079); the app's answer is the designed one"
    return r.verdict()


def _notice(kind, title, note="", change=""):
    return switch_round("Notifiche", "Per tipo", title, "defaults", "EarendelNotify." + kind,
                        note=note or "the switch persists; the notification itself needs an Arc job (not run here)", change=change)


d055 = _notice("approval", "Approvazione richiesta",
               change=("the notification says «Arc aspetta un’approvazione» and sends to the chat where the card is, not to Connettori", "ArcActivity.swift", "Arc aspetta un’approvazione"))
d056 = _notice("needsAnswer", "Arc ha bisogno di una risposta")
d057 = _notice("replyReady", "Risposta pronta")
d058 = _notice("failed", "Lavoro non riuscito")
d059 = _notice("background", "Lavoro in background finito")


# --- D.4 Scorciatoie ---------------------------------------------------------------------------------

SHORTCUTS = [("Impostazioni", "⌘,"), ("Nascondi Earendel", "⌘H"), ("Esci da Earendel", "⌘Q"), ("Annulla", "⌘Z"),
             ("Ripristina", "⇧⌘Z"), ("Taglia", "⌘X"), ("Copia", "⌘C"), ("Incolla", "⌘V"), ("Seleziona tutto", "⌘A"),
             ("Trova…", "⌘F"), ("Trova successivo", "⌘G"), ("Trova precedente", "⇧⌘G"), ("Vai alla riga…", "⌘L"),
             ("Nuova sessione", "⌘N"), ("Chiudi tab", "⌘W"), ("Tab successiva", "⌃Tab"), ("Tab precedente", "⌃⇧Tab"),
             ("Vista semplice", "⌘1"), ("Vista avanzata", "⌘2"), ("Mostra o nascondi le sessioni", "⌃⌘S"),
             ("Mostra o nascondi il pannello", "⌥⌘B"), ("Mostra o nascondi il terminale", "⌃⌘T"), ("Pannello: Modifiche", "⌥⌘1"),
             ("Pannello: Browser", "⌥⌘2"), ("Pannello: File", "⌥⌘3"), ("Pannello: Terminale", "⌥⌘4"), ("Pannello: Attività in background", "⌥⌘5"), ("Ingrandisci", "⌘="),
             ("Rimpicciolisci", "⌘-"), ("Dimensione reale", "⌘0"), ("A capo automatico", "⌥⌘Z"), ("Riduci a icona", "⌘M"), ("Aiuto di Earendel", "⇧⌘/"),
             ("Detta in Quick Entry", "⌘D")]  # AppShortcuts.swift: AppShortcuts.all, in order


def _shortcut_search(ctx, text):
    d_fill(ctx, "AXTextField", "=" + ctx.L("Cerca una scorciatoia"), text, end=None)
    time.sleep(0.5)


def _listed(ctx, name) -> bool:
    return bool(ctx.d.find("AXStaticText", "v=" + ctx.L(name), window=d_settings_window(ctx), limit=1))


def d060(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    d_open(ctx, "Scorciatoie")
    try:
        _shortcut_search(ctx, "tab")
        r.ok("«tab»: the three tab commands", all(d.wait(lambda n=n: _listed(ctx, n), 2) for n in ("Chiudi tab", "Tab successiva", "Tab precedente")))
        r.ok("«tab»: Copia is filtered out", d.dry or not _listed(ctx, "Copia"))
        _shortcut_search(ctx, "⌘W")
        r.ok("«⌘W»: Chiudi tab", d.wait(lambda: _listed(ctx, "Chiudi tab"), 2) and (d.dry or not _listed(ctx, "Nuova sessione")))
        _shortcut_search(ctx, "sessióne")
        r.ok("accents do not matter", d.wait(lambda: _listed(ctx, "Nuova sessione"), 2))
        _shortcut_search(ctx, "zzz")
        r.ok("«zzz»: none", d_shows(ctx, L("Nessuna scorciatoia con queste parole.")))
    finally:
        _shortcut_search(ctx, "")
    return r.verdict()


def d061(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Scorciatoie")
    custom = d_default("EarendelShortcuts")
    buttons = {x["desc"] or x["title"] for x in d.find("AXButton", "*", window=W)}
    for name, combo in SHORTCUTS:
        r.ok(f"{name} {combo}", _listed(ctx, name) and (combo in buttons or custom is not None), "")
    if custom is not None:
        r.note("the operator changed some combinations (EarendelShortcuts): only the names are checked")
    r.changed(*(f"{len(SHORTCUTS)} commands, not 21: also «Mostra o nascondi il terminale» ⌃⌘T (⌃` could not be pressed on the Italian layout, final27c), «Riduci a icona» ⌘M, «Aiuto di Earendel» ⇧⌘/", "AppShortcuts.swift", "AppShortcut(\"toggleTerminal\""))
    return r.verdict()


def _record(ctx, combo_now, key, mods=""):
    d, W = ctx.d, d_settings_window(ctx)
    d.press("AXButton", "=" + combo_now, window=W)
    d.wait(lambda: d.exists("AXButton", "=" + ctx.L("Premi la combinazione…"), window=W), 3)
    d.key(key, mods)
    time.sleep(0.5)


def _custom_shortcuts(ctx) -> bool:
    return d_default("EarendelShortcuts") is not None and not ctx.d.dry


def d062(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    if _custom_shortcuts(ctx):
        return "NOT_RUN", "the operator changed some combinations (EarendelShortcuts): the check records only over the defaults"
    W = d_open(ctx, "Scorciatoie")
    try:
        _record(ctx, "⌘N", D_KEYS["n"], "cmd,opt")
        r.ok("button shows ⌥⌘N", d.wait(lambda: d.exists("AXButton", "=⌥⌘N", window=W), 3))
        r.ok("saved", d_wait_store(ctx, "defaults", "EarendelShortcuts", lambda v: v is not None) is not None)
        r.note("the View menu's key equivalent is not exposed by the menu listing; ⌥⌘N itself is pressed next")
        ctx.work_window()
        d.key(D_KEYS["n"], "cmd,opt")
        opened = d.wait(lambda: ctx.selected_tab() == L("Nuova sessione"), 6)
        r.ok("⌥⌘N opens a new session", opened, ctx.selected_tab())
        if opened:
            d.key(D_KEYS["w"], "cmd")  # the empty tab it opened
    finally:
        W = d_open(ctx, "Scorciatoie")
        if d.exists("AXButton", "=⌥⌘N", window=W):
            _record(ctx, "⌥⌘N", D_KEYS["n"], "cmd")
        r.ok("⌘N back, nothing saved", d_wait_store(ctx, "defaults", "EarendelShortcuts", lambda v: v is None) is None)
    return r.verdict()


def d063(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    if _custom_shortcuts(ctx):
        return "NOT_RUN", "the operator changed some combinations (EarendelShortcuts): the check records only over the defaults"
    W = d_open(ctx, "Scorciatoie")
    # A refusal ends the recording (SettingsArcPages.swift:618-626): each try presses ⌘N again.
    qe_code, qe_mods = _quick_entry_keys()
    try:
        _record(ctx, "⌘N", D_KEYS["n"])
        r.ok("a key alone is refused", d_shows(ctx, L("Usa almeno ⌘, ⌃ o ⌥: senza, il tasto si scriverebbe nel testo.")))
        _record(ctx, "⌘N", D_KEYS["c"], "cmd")
        r.ok("⌘C is Copia's", d_shows(ctx, L("⌘C è già «Copia». Cambia prima quella.")))
        if d_default("EarendelQuickEntryEnabled") == "0":
            r.note("Quick Entry's global combination is off: no conflict with it to show")
        else:
            windows = set(d.windows())
            _record(ctx, "⌘N", qe_code, qe_mods)
            refused = d_shows(ctx, L("apre già Quick Entry da qualunque app."))
            opened = [w for w in d.windows() if w not in windows]
            if opened:
                d.key(KEY_ESCAPE)  # Quick Entry's panel: Esc closes it
                time.sleep(0.6)
                d.key(KEY_ESCAPE)  # and the recording, if it still waits
            r.ok("Quick Entry's combination is refused", refused,
                 f"keys {qe_mods}+{qe_code}" + (f"; a window without a title (Quick Entry's panel) opened instead of the refusal: the global hotkey took the keys "
                                                f"(QuickEntry.swift RegisterEventHotKey stays active while SettingsArcPages.swift:606-615 records)"
                                                if opened else ""))
        d.key(KEY_ESCAPE)
        r.ok("Esc: ⌘N unchanged", d.wait(lambda: d.exists("AXButton", "=⌘N", window=W), 3))
        r.ok("nothing saved", d_default("EarendelShortcuts") is None)
        r.note("a macOS shortcut is refused by the same rule (AppShortcuts.swift:108); not pressed: it would act on the Mac")
    finally:
        d.key(KEY_ESCAPE)
    return r.verdict()


def _quick_entry_keys() -> tuple[int, str]:
    """Quick Entry's global combination as (key code, driver modifiers): the operator's own when saved
    («control+option+40», QuickEntry.swift:39-42), else ⌃⌥Spazio."""
    stored = d_default("EarendelQuickEntryShortcut") or "control+option+49"
    parts = stored.split("+")
    names = {"control": "ctrl", "option": "opt", "shift": "shift", "command": "cmd"}
    try:
        return int(parts[-1]), ",".join(names[p] for p in parts[:-1] if p in names)
    except ValueError:
        return D_KEYS["space"], "ctrl,opt"


def d064(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    if _custom_shortcuts(ctx):
        return "NOT_RUN", "the operator changed some combinations (EarendelShortcuts): the check edits only the defaults"
    W = d_open(ctx, "Scorciatoie")
    try:
        _shortcut_search(ctx, L("Chiudi tab"))
        d.press("AXButton", "=" + L("Togli"), window=W)
        r.ok("the button says «Nessuna»", d.wait(lambda: d.exists("AXButton", "=" + L("Nessuna"), window=W), 3))
        r.ok("saved as no shortcut", d_wait_store(ctx, "defaults", "EarendelShortcuts", lambda v: v is not None and "closeTab" in v) is not None)
    finally:
        if d.exists("AXButton", "=" + L("Nessuna"), window=W):
            _record(ctx, L("Nessuna"), D_KEYS["w"], "cmd")
        _shortcut_search(ctx, "")
        r.ok("⌘W back", d_wait_store(ctx, "defaults", "EarendelShortcuts", lambda v: v is None) is None)
    return r.verdict()


def _import_file(ctx, path) -> bool:
    W = d_open(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Importa le impostazioni"), window=W)
    d_panel(ctx, path)
    return d_sheet_button(ctx, ctx.L("Importa e sostituisci"))


def d065(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    if _custom_shortcuts(ctx):
        return "NOT_RUN", "the operator changed some combinations (EarendelShortcuts): an import would have to replace them"
    data = _export(ctx, r)
    saved = ctx.run_dir / f"{TEST_PREFIX} prima-dei-doppioni.json"
    if _export_file(ctx).exists():
        shutil.copy2(_export_file(ctx), saved)
    dup = ctx.run_dir / f"{TEST_PREFIX} doppioni.json"
    data = data or {"format": "earendel-impostazioni", "version": 1, "settings": {}, "arc": {}}
    data.setdefault("settings", {})["EarendelShortcuts"] = {"closeTab": "command+45", "newSession": "command+45"}
    dup.write_text(json.dumps(data))
    try:
        r.ok("file with two commands on ⌘N imported", _import_file(ctx, dup))
        d_goto(ctx, "Scorciatoie")
        r.ok("«Usata due volte» under them", d_shows(ctx, L("Usata due volte: cambiane una."), 4))
    finally:
        _import_file(ctx, saved)
        d_goto(ctx, "Scorciatoie")
        if d_default("EarendelShortcuts") is not None:
            d.press("AXButton", "=" + L("Ripristina tutte"), window=d_settings_window(ctx))
            d_sheet_button(ctx, L("Ripristina tutte"))
        r.ok("shortcuts back to the defaults", d_wait_store(ctx, "defaults", "EarendelShortcuts", lambda v: v is None) is None)
    return r.verdict()


def d066(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Scorciatoie")
    if _custom_shortcuts(ctx):
        d.press("AXButton", "=" + L("Ripristina tutte"), window=W)
        r.ok("sheet «Ripristinare tutte le scorciatoie?»", d_dialog_text(ctx, L("Ripristinare tutte le scorciatoie?")))
        r.ok("Annulla", d_sheet_button(ctx, L("Annulla")))
        r.note("the operator has his own combinations: Ripristina tutte is not confirmed over them")
        return r.verdict()
    qe = d_default("EarendelQuickEntryShortcut")
    _record(ctx, "⌘N", D_KEYS["n"], "cmd,opt")
    r.ok("one shortcut changed first", d_wait_store(ctx, "defaults", "EarendelShortcuts", lambda v: v is not None) is not None)
    d.press("AXButton", "=" + L("Ripristina tutte"), window=W)
    r.ok("sheet «Ripristinare tutte le scorciatoie?»", d_dialog_text(ctx, L("Ripristinare tutte le scorciatoie?")))
    r.ok("confirmed", d_sheet_button(ctx, L("Ripristina tutte")))
    r.ok("every command back (⌘N)", d.wait(lambda: d.exists("AXButton", "=⌘N", window=W), 3))
    r.ok("nothing saved", d_wait_store(ctx, "defaults", "EarendelShortcuts", lambda v: v is None) is None)
    r.ok("Quick Entry unchanged", d_default("EarendelQuickEntryShortcut") == qe)
    return r.verdict()


# --- D.5 Chat ----------------------------------------------------------------------------------------

d067 = popup_round("Chat", "Personalità", "Personalità di Arc", ["Concisa", "Didattica"], "arc", "personality",
                   note="the «Tono: …» line in the next answer needs a model turn (part F)")
d068 = popup_round("Chat", "Fuso orario", "Fuso orario", ["Asia/Tokyo", "Europe/London"], "arc", "time_zone",
                   note="Arc's «oggi» in that zone needs a model turn (part F)")
d069 = not_run("requires the operator: making arc-settings.json unwritable means changing permissions on his Application Support folder")


# --- D.6 Sessioni ------------------------------------------------------------------------------------

d070 = not_run("needs the operator: any value but «Mai» archives his real inactive chats at the next sessions refresh "
               "(EarendelWindow.swift:1738-1746)")


def d071(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Sessioni", "Archiviate")
    empty, waiting = L("Nessuna chat archiviata."), L("La chat non è ancora pronta: l’elenco arriva appena risponde.")
    restores = d.find("AXButton", "=" + L("Ripristina"), window=W)
    line = d_shows(ctx, empty, 2) or d_shows(ctx, waiting, 2)
    r.ok("the list or its empty line", restores or line, f"{len(restores)} archived; «{line}»")
    r.ok("at most 50", len(restores) <= 50)
    return r.verdict()


def d072(ctx):
    """Archives a «[prova]» chat of its own from the sidebar (right click › Archivia), then restores
    it from Sessioni › Archiviate; the operator's archived chats are never touched."""
    r, d, L = DRun(ctx), ctx.d, ctx.L
    if not d.foreground:
        return "NOT_RUN", "needs --foreground: «Archivia» is in the session row's context menu (a real right click)"
    name = f"{TEST_PREFIX} archivio {ctx.run_id}"
    ctx.new_session()
    turn = ctx.send(f"rispondi solo con ok {ctx.run_id}", timeout=120)
    try:
        r.ok("renamed", ctx.rename_shown(name))
        d.right_click_element("AXButton", "^" + name, window=WORK)
        d.wait(lambda: d.find("AXMenuItem", "=" + L("Archivia"), limit=1), 3)
        d.press("AXMenuItem", "=" + L("Archivia"), required=False)
        r.ok("archived: it leaves the sidebar", d.wait(lambda: not d.find("AXButton", "^" + name, window=WORK, limit=1), 6))
        W = d_open(ctx, "Sessioni", "Archiviate")
        r.ok("listed in Archiviate", d.wait(lambda: d.find("AXButton", "=" + name, window=W, limit=1), 6))
        d.press("AXButton", "=" + name, window=W)
        r.ok("Ripristina: it leaves the list", d.wait(lambda: not d.find("AXButton", "=" + name, window=W, limit=1), 6))
        r.ok("it is back in the sidebar", d.wait(lambda: d.find("AXButton", "^" + name, window=WORK, limit=1), 8))
    finally:
        ctx.work_window()
        if d.find("AXButton", "^" + name, window=WORK, limit=1):
            d.press("AXButton", "^" + name, window=WORK, required=False)
            time.sleep(1.5)
        ctx.finish_session(turn.question, "archivio")
    r.note("one short chat turn (one model job)")
    return r.verdict()


def _folder_row(section, sub, title, key, line):
    """«Scegli…» with a folder panel: the run's folder, then the original back."""
    def run(ctx):
        r, d, L = DRun(ctx), ctx.d, ctx.L
        W = d_open(ctx, section, sub)
        original = d_default(key)
        target = ctx.run_dir
        try:
            r.ok("«Scegli…» of the row pressed", d_press_row(ctx, L(title), L("Scegli…"), W))
            d_panel(ctx, target)
            got = d_wait_store(ctx, "defaults", key, lambda v: v is not None and target.name in v)
            r.ok(f"{key} is the chosen folder", got is not None and target.name in got, f"{got!r}")
            r.ok("the row says where", d_shows(ctx, L(line), 3))
        finally:
            d_cancel_panel(ctx)
            if original and target.name not in original:
                d_press_row(ctx, L(title), L("Scegli…"), W)
                d_panel(ctx, original.replace("file://", ""))
            elif original is None and not r.dry:
                import subprocess
                subprocess.run(["defaults", "delete", "com.formray.earendel", key], capture_output=True)
                r.note(f"{key} was unset: removed with `defaults delete` (no control unsets it)")
            back = d_wait_store(ctx, "defaults", key, lambda v: v == original)
            r.ok(f"{key} back", back == original, f"{back!r}")
        return r.verdict()
    return run


d073 = _folder_row("Sessioni", "Progetti nuovi", "Cartella dei progetti nuovi", "EarendelProjectsFolder", "Si apre in")



# --- D.7 Modelli --------------------------------------------------------------------------------

def _local_model(title, purpose):
    """The role card names its model and purpose and filters the library when pressed."""
    def run(ctx):
        r, d, L = DRun(ctx), ctx.d, ctx.L
        window = d_open(ctx, "Modelli", "Sul Mac")
        match = "^" + title + ","
        cards = d.wait(lambda: d.find("AXButton", match, window=window, limit=1), 6) or []
        card = cards[0] if cards else {}
        label = card.get("desc") or card.get("title", "")
        parts = label.split(", ")
        r.ok("role, model and purpose", d.dry or (len(parts) >= 3 and parts[1] not in ("", "—") and L(purpose) in label), label)
        state = card.get("value", "")
        states = [L(x) for x in ("in memoria", "scaricato", "da scaricare", "scarico…")]
        r.ok("role shows the model state", d.dry or any(s in state for s in states), state)
        d.press("AXButton", match, window=window)
        try:
            r.ok("the card filters the library", d_shows(ctx, L("Libreria") + " · " + title.split()[-1], 3))
        finally:
            d.press("AXButton", match, window=window)
        r.ok("all levels restored", d_shows(ctx, L("Libreria dei modelli"), 3))
        r.changed(("role cards filter the model library on the same page", "LocalModelLibrary.swift", "private func roleCard"))
        return r.verdict()
    return run


d074 = _local_model("Arc Light", "Smistamento rapido")
d075 = _local_model("Arc Medium", "Lavori e chat lunghe")
d076 = not_run("requires the operator: «Scarica e configura» downloads a model (shown only when a download is paused, missing or failed)")


def d077(ctx):
    status, evidence = _local_model("Arc Heavy", "Lavori impegnativi")(ctx)
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_settings_window(ctx)
    r.ok("no «Scarica Arc Heavy…» button", d.dry or not d.find("AXButton", "^" + L("Scarica Arc Heavy"), window=W, limit=1))
    r.ok("no «Arc Heavy…» window button", d.dry or not d.find("AXButton", "=" + L("Arc Heavy…"), window=W, limit=1))
    r.changed(("Heavy has no window of its own: it is a card of «Arc oggi usa» like Light and Medium, «Cambia» picks its model",
               "SettingsSections.swift", "(\"heavy\", \"Arc Heavy\""))
    status2, evidence2 = r.verdict()
    return ("FAIL" if "FAIL" in (status, status2) else status), evidence + "; " + evidence2


def d078(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    d_open(ctx, "Modelli", "Fornitori cloud")
    name = L("Usa i modelli cloud")
    original, stored = d_switch(ctx, name), d_store("cloud", "enabled")
    # The master switch's own row text (CloudSettingsView.swift:186-189, masterDetail).
    lines = {"1": L("Accesi: ogni chat può scegliere un modello cloud nel selettore, nel gruppo «Nel cloud»."),
             "0": L("Spenti: tutto resta sul Mac finché non li accendi.")}
    try:
        now = d_flip(ctx, name)
        r.ok("switch flipped", now and now != original, f"{original} → {now}")
        r.ok("cloud.json enabled saved", d_wait_store(ctx, "cloud", "enabled", lambda v: v != stored) != stored)
        r.ok("the row says it", d_shows(ctx, lines.get(now, "?"), 4))
    finally:
        if d_switch(ctx, name) != original:
            d_flip(ctx, name)
        r.ok("cloud back", d_wait_store(ctx, "cloud", "enabled", lambda v: v == stored) == stored)
    r.changed(*("moved to Fornitori › Chiavi API; the row says «Accesi: ogni chat può scegliere un modello cloud nel selettore, nel gruppo «Nel cloud».» / «Spenti: tutto resta sul Mac finché non li accendi.»", "CloudSettingsView.swift", "private var masterDetail"))
    return r.verdict()


def d079(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    d_open(ctx, "Modelli", "Fornitori cloud")
    master = L("Usa i modelli cloud")
    master0 = d_switch(ctx, master)
    within = "=Anthropic"
    active = L("Attivo")
    original, stored = d_switch(ctx, active, within=within), d_store("cloud", "anthropic.enabled")
    try:
        if master0 == "0":
            d_flip(ctx, master)
        now = d_flip(ctx, active, within=within)
        r.ok("Anthropic «Attivo» flipped", now and now != original, f"{original} → {now}")
        r.ok("cloud.json anthropic.enabled saved", d_wait_store(ctx, "cloud", "anthropic.enabled", lambda v: v != stored) != stored)
    finally:
        if d_switch(ctx, active, within=within) != original:
            d_flip(ctx, active, within=within)
        if master0 == "0" and d_switch(ctx, master) == "1":
            d_flip(ctx, master)
        r.ok("Anthropic back", d_wait_store(ctx, "cloud", "anthropic.enabled", lambda v: v == stored) == stored)
        r.ok("cloud switch back", d.dry or d_switch(ctx, master) == master0)
    r.note("grey while the cloud is off: AXEnabled is not exposed by the driver")
    r.changed(*("moved to Fornitori › Chiavi API, one «Attivo» per provider", "CloudSettingsView.swift", "s.activeRow = SettingsRow(title: L(\"Attivo\")"))
    return r.verdict()


d080 = not_run("requires the operator: saving an API key (the check never types or reads keys)")


def d081(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Modelli", "Fornitori cloud")
    if not d.find("AXButton", "=" + L("Rimuovi"), window=W, within="=Anthropic", limit=1) and not r.dry:
        return "NOT_RUN", "no Anthropic key saved: «Rimuovi» shows only with a key"
    cloud = d_json("cloud.json")
    d_press_opening(ctx, "AXButton", "=" + L("Rimuovi"), window=W, within="=Anthropic")
    r.ok("sheet «Rimuovere la chiave di Anthropic?»", d_dialog_text(ctx, L("Rimuovere la chiave di Anthropic?")))
    r.ok("its «Rimuovi la chiave»", d.dry or d.find("AXButton", "=" + L("Rimuovi la chiave"), limit=1))
    r.ok("Annulla", d_sheet_button(ctx, L("Annulla")))
    time.sleep(1)
    r.ok("the key is still there (Rimuovi shown, cloud.json unchanged)", d.dry or (d.find("AXButton", "=" + L("Rimuovi"), window=W, within="=Anthropic", limit=1)
                                                                        and d_json("cloud.json") == cloud))
    r.changed(*("moved to Fornitori › Chiavi API", "CloudSettingsView.swift", "Chiave rimossa dal Portachiavi."))
    return r.verdict()


def _gone(control, change):
    def run(ctx):
        r, d, L = DRun(ctx), ctx.d, ctx.L
        W = d_open(ctx, "Modelli", "Fornitori cloud")
        r.ok(f"no «{control}»", d.dry or not d.find("*", "~" + L(control), window=W, limit=1))
        r.ok("«Collega» is there instead", d.exists("AXButton", "=" + L("Collega"), window=W))
        r.changed(change)
        return r.verdict()
    return run


d082 = _gone("Prezzi ufficiali", ("«Prezzi ufficiali» is gone: prices come from the engine's table after «Collega»",
                                  "CloudSettingsView.swift", "the key, «Collega», then its models to choose"))
d083 = _gone("Aggiungi un modello", ("hand-written models are gone: «Collega» asks the provider and lists its models with prices",
                                     "CloudSettingsView.swift", "the key, «Collega», then its models to choose"))


def _budget_popup(ctx):
    W = d_settings_window(ctx)
    rows = ctx.d.find("AXPopUpButton", "*", window=W)
    return next((x for x in rows if "$" in x.get("value", "") or x.get("value") in (ctx.L("Altro…"), "Altro…")), None)


def _budget_choose(ctx, pred) -> str:
    d, W = ctx.d, d_settings_window(ctx)
    pop = _budget_popup(ctx)
    if not pop and not d.dry:
        return ""
    d.press("AXPopUpButton", "v=" + (pop or {}).get("value", "?"), window=W)
    items = [x["title"] or x["desc"] for x in d.find("AXMenuItem", "*", window=W)]
    pick = next((t for t in items if pred(t)), "")
    if pick:
        d.press("AXMenuItem", "=" + pick, window=W)
    else:
        d.key(KEY_ESCAPE)
    time.sleep(0.8)
    return pick


def _dollars(v: float) -> str:
    return f"{v:.2f}".replace(".", ",")


def d084(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Modelli", "Fornitori cloud")
    budget0 = d_store("cloud", "daily_budget_usd")
    r.ok("the budget menu", _budget_popup(ctx), str(_budget_popup(ctx)))
    try:
        pick = _budget_choose(ctx, lambda t: "5,00" in t or "5.00" in t)
        r.ok("«5,00 $ al giorno» saves at once", pick and d_wait_store(ctx, "cloud", "daily_budget_usd", lambda v: v == 5) == 5, pick)
        r.ok("«Budget salvato.»", d_shows(ctx, L("Budget salvato."), 4))
        other = _budget_choose(ctx, lambda t: t in (L("Altro…"), "Altro…"))
        r.ok("«Altro…» shows the field", other)
        field = d.find("AXTextField", "v=" + _dollars(5), window=W, limit=1)
        r.ok("the field holds the budget", field)
        if field or d.dry:
            d.set("AXTextField", "v=" + _dollars(5), "600", window=W)
            d.press("AXButton", "=" + L("Salva"), window=W)
            r.ok("600 refused", d_shows(ctx, L("Scrivi un budget da 0 a 500 dollari, per esempio 2 o 2,50."), 4))
            d.set("AXTextField", "v=600", "2,50", window=W)
            d.press("AXButton", "=" + L("Salva"), window=W)
            r.ok("2,50 saved", d_wait_store(ctx, "cloud", "daily_budget_usd", lambda v: v == 2.5) == 2.5)
    finally:
        if budget0 is not None and d_store("cloud", "daily_budget_usd") != budget0:
            quick = budget0 in (1, 5, 20)
            if quick:
                _budget_choose(ctx, lambda t: _dollars(budget0) in t and t not in (L("Altro…"), "Altro…"))
            else:
                if not d.find("AXTextField", "v~,", window=W, limit=1):
                    _budget_choose(ctx, lambda t: t in (L("Altro…"), "Altro…"))
                shown = next((x["value"] for x in d.find("AXTextField", "v~,", window=W)), "")
                if shown:
                    d.set("AXTextField", "v=" + shown, _dollars(budget0), window=W)
                    d.press("AXButton", "=" + L("Salva"), window=W)
        back = d_wait_store(ctx, "cloud", "daily_budget_usd", lambda v: v == budget0)
        r.ok("budget back", back == budget0, f"{back!r}")
    r.changed(*("a menu 1/5/20 $ plus «Altro…» with a field, on Fornitori › Chiavi API", "CloudSettingsView.swift", "let budget = SettingsControl.popup(cloudBudgetChoices"))
    return r.verdict()


def d085(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Modelli", "Fornitori cloud")
    line = d.wait(lambda: next((l for l in d.texts(window=W) if "$" in l and (l.startswith("Oggi") or l.startswith("Today"))), ""), 4)
    r.ok("«Oggi X $ di Y $»", line, line or "")
    r.ok("the bar of today's spend", d.exists("AXProgressIndicator", "*", window=W) or d.exists("AXLevelIndicator", "*", window=W))
    r.note("the bar's fill after a cloud chat is part F's (a cloud chat spends from the budget)")
    r.changed(*("moved to Fornitori › Chiavi API", "CloudSettingsView.swift", "private let budgetBar"))
    return r.verdict()


d086 = popup_round("Modelli", "Riserva", "Modello di riserva", ["Arc Medium", "Arc Light"], "cloud", "fallback_model",
                   change=("a page of its own, Modelli › Riserva", "SettingsArcPages.swift", "func reservePage()"))
d087 = popup_round("Modelli", "Sotto-agenti", "Sotto-agenti in parallelo", ["1", "2"], "arc", "max_helpers",
                   note="how many run at once in the next job needs a model job (not run here)",
                   change=("Modelli › Sotto-agenti, row «Sotto-agenti in parallelo»", "SettingsArcPages.swift", "func helpersPage()"))


# --- D.8 Progetti ------------------------------------------------------------------------------------

PROJECTS_WINDOW = "Progetti · Earendel"


def _close_window(ctx, title):
    d = ctx.d
    for match in ("=" + ctx.L("chiudi"), "~close", "~chiud"):
        if d.press("AXButton", match, window=title, required=False):
            break
    d.wait(lambda: title not in d.windows(), 3)


def d088(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Progetti")
    d.press("AXButton", "=" + L("Progetti locali"), window=W)
    r.ok("the projects window opens", d.wait(lambda: PROJECTS_WINDOW in d.windows(), 6), ", ".join(d.windows()))
    _close_window(ctx, PROJECTS_WINDOW)
    r.note("«nothing while preparing» needs a fresh start (part E)")
    return r.verdict()


# --- D.9 Spazio di lavoro ----------------------------------------------------------------------------

d089 = _folder_row("Spazio di lavoro", "Cartella di lavoro", "Cartella di lavoro", "EarendelWorkFolder", "Il terminale si apre in")


def _roots() -> list[str]:
    return list(d_prefs().get("EarendelRepoRoots") or [])


def _put_roots(ctx, roots: list[str]) -> None:
    import subprocess
    if ctx.d.dry:
        return
    if roots:
        subprocess.run(["defaults", "write", "com.formray.earendel", "EarendelRepoRoots", "-array", *roots], capture_output=True)
    else:
        subprocess.run(["defaults", "delete", "com.formray.earendel", "EarendelRepoRoots"], capture_output=True)


def _scratch_repo(ctx):
    import subprocess
    root = ctx.run_dir / "prova-repos"
    repo = root / f"prova-demo-{ctx.run_id}"
    repo.mkdir(parents=True, exist_ok=True)
    subprocess.run(["git", "init", "-q", str(repo)], capture_output=True)
    (repo / "README.md").write_text("# prova\n")  # a repository with nothing in it has nothing to copy
    return root, repo


def _add_root(ctx, root) -> None:
    W = d_open(ctx, "Spazio di lavoro", "Repository")
    ctx.d.press("AXButton", "=" + ctx.L("Aggiungi…"), window=W)
    d_panel(ctx, root)


def _reopen_repos(ctx):
    d_goto(ctx, "Spazio di lavoro", "Cartella di lavoro")
    d_goto(ctx, "Spazio di lavoro", "Repository")


def d090(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    roots0 = _roots()
    root, repo = _scratch_repo(ctx)
    try:
        _add_root(ctx, root)
        r.ok("the folder is a root", d.dry or d.wait(lambda: str(root) in _roots(), 4), ", ".join(_roots()))
        r.ok("its repository is listed", d.wait(lambda: d.find("*", "~" + repo.name, window=d_settings_window(ctx), limit=1), 8))
        r.ok("«N trovati»", d_shows(ctx, L("trovati."), 3) or d_shows(ctx, L("1 trovato."), 1))
    finally:
        _put_roots(ctx, roots0)
        _reopen_repos(ctx)
        r.ok("roots back", d.dry or _roots() == roots0, ", ".join(_roots()))
    if roots0:
        r.note("the operator's roots were put back with `defaults write` (the page has no control to remove one root)")
    return r.verdict()


def d091(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    roots0 = _roots()
    root, _ = _scratch_repo(ctx)
    try:
        if not roots0:
            _add_root(ctx, root)
        W = d_open(ctx, "Spazio di lavoro", "Repository")
        d.press("AXButton", "=" + L("Svuota"), window=W)
        r.ok("emptied without a question", d.dry or d.wait(lambda: not _roots(), 3), ", ".join(_roots()))
        r.ok("«Aggiungi una cartella per cercarli.»", d_shows(ctx, L("Aggiungi una cartella per cercarli."), 3))
    finally:
        _put_roots(ctx, roots0)
        _reopen_repos(ctx)
        r.ok("roots back", d.dry or _roots() == roots0, ", ".join(_roots()))
    return r.verdict()


STANDARD_EXCLUDES = ["node_modules", ".build", "build", "target", "Library", ".Trash"]


def d092(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Spazio di lavoro", "Repository")
    field = "=" + L("Escludi")
    original = d.value("AXTextField", field, window=W)
    stored = d_prefs().get("EarendelRepoExcludes")
    try:
        d_fill(ctx, "AXTextField", field, (original + ", " if original else "") + "Formray")
        r.ok("«Formray» excluded", d.dry or d.wait(lambda: "Formray" in (d_prefs().get("EarendelRepoExcludes") or []), 3),
             str(d_prefs().get("EarendelRepoExcludes")))
    finally:
        d_fill(ctx, "AXTextField", field, original)
        # Unset means the standard list (ArcSettings.swift:152); the field writes it out when typed back.
        same = lambda v: v == stored or (stored is None and v == STANDARD_EXCLUDES)
        r.ok("excludes back", d.dry or d.wait(lambda: same(d_prefs().get("EarendelRepoExcludes")), 3), str(d_prefs().get("EarendelRepoExcludes")))
    r.note("the list's recount without those folders is read in D-090")
    return r.verdict()


def d093(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    roots0 = _roots()
    root, repo = _scratch_repo(ctx)
    try:
        _add_root(ctx, root)
        W = d_settings_window(ctx)
        d.wait(lambda: d.find("AXButton", "=" + repo.name, window=W, limit=1), 8)
        d.press("AXButton", "=" + repo.name, window=W)
        r.ok("the projects window opens", d.wait(lambda: PROJECTS_WINDOW in d.windows(), 6), ", ".join(d.windows()))
        # Importa… copies the folder at once (DeveloperWindow.swift:377-392): the status says so.
        before = set(d.texts(window=PROJECTS_WINDOW))
        status = lambda: next((l for l in d.texts(window=PROJECTS_WINDOW)
                               if l.startswith((L("Creazione della copia di lavoro…"), L("Copia pronta: "))) or repo.name in l), "")
        got = d.wait(status, 20)
        new_lines = [l for l in d.texts(window=PROJECTS_WINDOW) if l not in before][:6]
        r.ok("the copy of that folder starts", got, got or f"no copy status; new lines: {new_lines}")
        d.press("AXButton", "=" + L("Annulla"), window=PROJECTS_WINDOW, required=False)
    finally:
        if PROJECTS_WINDOW in d.windows():
            _close_window(ctx, PROJECTS_WINDOW)
        _put_roots(ctx, roots0)
        r.ok("roots back", d.dry or _roots() == roots0)
    r.note(f"if the import went through, the project is «{repo.name}» in the run's folder")
    return r.verdict()


def _env_area(ctx):
    return ctx.d.find("AXTextArea", "*", window=d_settings_window(ctx), limit=1)


def _type_lines(ctx, lines):
    d = ctx.d
    d.focus("AXTextArea", "*", window=d_settings_window(ctx))
    d.key(0, "cmd")  # ⌘A
    if not lines:
        d.key(51)
    for i, line in enumerate(lines):
        if i:
            d.key(KEY_RETURN)
        d.type(line)
    d.key(KEY_TAB)
    time.sleep(0.6)


def d094(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Spazio di lavoro", "Terminale")
    r.ok("the variables field", _env_area(ctx))
    original = d_default("EarendelTerminalEnv")
    try:
        _type_lines(ctx, ["FOO=1", "PATH=x", "MY_TOKEN=a", "DYLD_X=1", "riga"])
        r.ok("FOO saved", d.dry or d.wait(lambda: "FOO=1" in (d_default("EarendelTerminalEnv") or ""), 3))
        for text in ("PATH lo imposta Earendel.", "MY_TOKEN sembra un segreto", "DYLD_X fa eseguire programmi", "«riga»: manca ="):
            r.ok(f"«{text}…»", d_shows(ctx, L(text) if text.endswith(".") else text, 3))
    finally:
        _type_lines(ctx, (original or "").splitlines())
        back = d_default("EarendelTerminalEnv")
        r.ok("variables back", (back or "") == (original or ""), f"{back!r}")
    r.note("`echo $FOO` in a new terminal is part C's; the warnings start with «Non usate:» (SettingsArcPages.swift:553-554)")
    return r.verdict()


# --- D.10 Sicurezza ----------------------------------------------------------------------------------

def d095(ctx):
    r = DRun(ctx)
    d_open(ctx, "Sicurezza", "Comandi di Arc")
    r.ok("the programs are named", d_shows(ctx, "python3, node, rustc, ffmpeg, ffprobe"))
    return r.verdict()


d096 = popup_round("Sicurezza", "Comandi di Arc", "Approvazione dei comandi", ["Solo rischiosi (consigliato)", "Sempre"], "arc", "approval_mode",
                   note="the Consenti / Nega card on a real command needs a model job (part F)")
d097 = popup_round("Sicurezza", "Comandi di Arc", "Attesa dell’approvazione", ["2 minuti", "5 minuti"], "arc", "approval_minutes",
                   note="the expiry of a real request needs a model job (part F)")


def d098(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Sicurezza", "Comandi di Arc")
    allowed = d_json("arc-settings.json").get("allow_commands") or []
    if not allowed:
        r.ok("empty: «Nessuno: compaiono qui…»", d_shows(ctx, L("Nessuno: compaiono qui quando scegli «Consenti sempre».")))
    else:
        for command in allowed[:10]:
            r.ok(f"«{command[:40]}» listed", d_shows(ctx, command[:60], 2))
        r.ok("one «Togli» each", len(d.find("AXButton", "=" + L("Togli"), window=W)) >= min(len(allowed), 10))
    r.note("Togli is not pressed: the commands are the operator's own answers and «Consenti sempre» needs a model job to add one")
    return r.verdict()


_d099_switch = switch_round("Sicurezza", "Segreti", "Oscura i segreti", "arc", "redact_secrets",
                    note="«[segreto]» in a cloud request needs a cloud chat (spends from the budget, part F)",
                    change=("on by default (founder decision 2026-11-02); the file keeps only an «off»", "ArcSettings.swift", "founder decision 2026-11-02"))


def d099(ctx):
    """On by default: with no «redact_secrets» in arc-settings.json the switch is on."""
    r = DRun(ctx)
    d_open(ctx, "Sicurezza", "Segreti")
    stored, shown = d_store("arc", "redact_secrets"), d_switch(ctx, ctx.L("Oscura i segreti"))
    if stored is None:
        r.ok("unset in arc-settings.json → on", r.dry or shown == "1", shown)
    else:
        r.note(f"the operator's file holds redact_secrets={stored!r}: the default is not what is shown")
        r.ok("the switch follows the file", r.dry or shown == ("1" if stored else "0"), shown)
    status, evidence = _d099_switch(ctx)
    status2, evidence2 = r.verdict()
    return ("FAIL" if "FAIL" in (status, status2) else status), evidence2 + "; " + evidence


# --- D.11 Connessioni --------------------------------------------------------------------------------

SERVICES = ["GitHub", "Linear", "Jira e Confluence", "Sentry", "Notion"]
HOST_ENGLISH = {"Jira e Confluence": "Jira and Confluence"}  # the host names it (host/crates/i18n/src/en.rs), not en.lproj
APPS = ["Blender", "Unity"]


def _connectors(ctx):
    d_open(ctx, "Connessioni", "Connettori")
    ctx.d.wait(lambda: not d_shows(ctx, ctx.L("Caricamento…"), 0.1), 8)


def _connected(ctx) -> str:
    W = d_settings_window(ctx)
    for x in ctx.d.find("*", "~" + ctx.L("Collegato"), window=W):
        label = x.get("desc") or ""
        if label.endswith(ctx.L("Collegato")) and "." in label:
            return label.split(".")[0]
    return ""


def d100(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    _connectors(ctx)
    W = d_settings_window(ctx)
    login = d_shows(ctx, L("Accedi alla chat per vedere i connettori."), 1)
    r.ok("signed in to the chat", r.dry or not login, login)
    lower = [l.lower() for l in d.texts(window=W)]
    for head in ("Servizi", "App sul Mac"):
        r.ok(f"group «{head}»", d.dry or any(L(head).lower() == l for l in lower))
    for name in SERVICES + APPS:
        name = HOST_ENGLISH.get(name, name) if d.language == "en" else name
        r.ok(name, d.exists("AXCheckBox", "=" + name, window=W) or d_shows(ctx, name, 1))
    return r.verdict()


def d101(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    _connectors(ctx)
    W = d_settings_window(ctx)
    original = d_switch(ctx, "Linear")
    if original == "1" and not r.dry:
        return "NOT_RUN", "Linear is on (the operator's): turning it off could drop his connection"
    try:
        now = d_flip(ctx, "Linear")
        r.ok("Linear on", now == "1", now)
        r.ok("state «Da collegare» and «Collega»", d.wait(lambda: d.find("*", "~Linear. ", window=W, limit=1) and
                                                         d.exists("AXButton", "=" + L("Collega"), window=W), 4))
        r.ok("connectors.json enabled.linear", d_wait_store(ctx, "connectors", "enabled.linear", lambda v: v is True) is True)
    finally:
        if d_switch(ctx, "Linear") == "1":
            d_flip(ctx, "Linear")
        r.ok("Linear off again", d.dry or d_switch(ctx, "Linear") == "0")
        r.ok("stored off", d_wait_store(ctx, "connectors", "enabled.linear", lambda v: not v) in (None, False))
    return r.verdict()


d102 = not_run("requires the operator: «Collega» signs in to the service with his account (OAuth)")
d103 = not_run("requires the operator: a token is a credential (the check never types or reads one)")


def _with_connected(action):
    def run(ctx):
        _connectors(ctx)
        name = _connected(ctx)
        if not name and not ctx.d.dry:
            return "NOT_RUN", "no connected service: connecting one needs the operator's account"
        return action(ctx, name or "GitHub")
    return run


def _d104(ctx, name):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_settings_window(ctx)
    d_press_opening(ctx, "AXButton", "=" + L("Scollega"), window=W)
    r.ok(f"«Scollegare {name}?»", d_dialog_text(ctx, L(f"Scollegare {name}?")))
    r.ok("Annulla", d_sheet_button(ctx, L("Annulla")))
    time.sleep(1)
    r.ok(f"{name} still connected", d.dry or _connected(ctx) == name)
    r.changed(*("Scollega asks first «Scollegare …?»; the confirmed disconnect is the operator's", "ConnectorsPage.swift", "Scollegare \\(row.title)?"))
    return r.verdict()


def _d105(ctx, name):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    title = L("Modifiche permesse senza chiedere")
    original = d_switch(ctx, title)
    try:
        now = d_flip(ctx, title)
        r.ok(f"{name}: writes without asking flipped", now and now != original, f"{original} → {now}")
    finally:
        if d_switch(ctx, title) != original:
            d_flip(ctx, title)
        r.ok("back", d.dry or d_switch(ctx, title) == original)
    r.note("a write without the card needs a model job on the service (part B)")
    return r.verdict()


def _d106(ctx, name):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_settings_window(ctx)
    head = L("Strumenti che Arc può usare: ")
    before = {x["desc"] for x in d.find("AXCheckBox", "*", window=W)}
    d.press("*", "^" + head, window=W)
    d.wait(lambda: len(d.find("AXCheckBox", "*", window=W)) > len(before), 4)
    tools = [x for x in d.find("AXCheckBox", "*", window=W) if x["desc"] not in before]
    r.ok("one box per tool", tools, f"{len(tools)} tools")
    count = lambda: next((x["desc"] for x in d.find("*", "^" + head, window=W, limit=1)), "")
    if tools:
        box = next((t for t in tools if t.get("value") == "1"), tools[0])
        start = count()
        try:
            d_flip(ctx, box["desc"])
            r.ok("the count follows", d.wait(lambda: count() != start, 3), f"{start} → {count()}")
        finally:
            if d_switch(ctx, box["desc"]) != box.get("value"):
                d_flip(ctx, box["desc"])
            r.ok("tool back", d.wait(lambda: count() == start, 3), count())
        writing = [t for t in tools if L(", modifica dati") in t["desc"]]
        r.note(f"{sum(t.get('value') == '1' for t in writing)} of {len(writing)} writing tools on (they start off; the operator may have turned some on)")
    return r.verdict()


d104 = _with_connected(_d104)
d105 = _with_connected(_d105)
d106 = _with_connected(_d106)


def d107(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    _connectors(ctx)
    W = d_settings_window(ctx)
    install = next((x["title"] or x["desc"] for x in d.find("AXButton", "^" + L("Installa"), window=W)), "")
    uninstall = d.find("AXButton", "=" + L("Disinstalla"), window=W, limit=1)
    if install or d.dry:
        d_press_opening(ctx, "AXButton", "=" + (install or L("Installa")), window=W)
        r.ok(f"«{install}» asks first", d_dialog_text(ctx, L("Installare il connettore di")) or d_dialog_text(ctx, L("In quale progetto Unity?"), 1)
             or d_dialog_text(ctx, L("Aggiungere il connettore di Unity"), 1))
    elif uninstall:
        d_press_opening(ctx, "AXButton", "=" + L("Disinstalla"), window=W)
        r.ok("Disinstalla asks first", d_dialog_text(ctx, L("Disinstallare il connettore di")))
    else:
        return "NOT_RUN", "no app connector to install or uninstall on this Mac (Blender, Unity not found)"
    if not r.ok("Annulla", d_sheet_button(ctx, L("Annulla"))):
        d.key(KEY_ESCAPE)
    time.sleep(1)
    r.ok("nothing installed (no «Installazione…»)", d.dry or not d.find("AXButton", "=" + L("Installazione…"), window=W, limit=1))
    return r.verdict()


d108 = not_run("needs the operator: a pending write needs a connected service (his account) and a model job asking to write")


def d109(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Connessioni", "App collegate")
    r.ok("title «App collegate»", d_shows(ctx, L("App collegate")))
    from_engine = d.wait(lambda: d.find("AXButton", "=" + L("Revoca"), window=W, limit=1) or d_shows(ctx, L("Nessuna app collegata."), 0.1), 6)
    down = d_shows(ctx, L("Earendel non risponde: riprova tra poco."), 1)
    r.ok("the list or its empty line", from_engine, "")
    r.ok("the engine answered", r.dry or not down, down)
    return r.verdict()


def _host_binary() -> str:
    """The running app's earendel-host (its serving copy, not the resident hold)."""
    import subprocess
    out = subprocess.run(["ps", "-axo", "command="], capture_output=True, text=True).stdout
    return next((l.split(" ")[0] for l in out.splitlines() if l.split(" ")[0].endswith("/earendel-host") and "resident hold" not in l), "")


def _test_client(ctx, name):
    """`earendel-host mcp` introducing itself as `name`: the app asks ««name» vuole usare Arc»."""
    import subprocess
    binary = _host_binary()
    if not binary or ctx.d.dry:
        return None
    p = subprocess.Popen([binary, "mcp"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, text=True)
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                              "params": {"protocolVersion": "2025-06-18", "clientInfo": {"name": name}}}) + "\n")
    p.stdin.flush()
    return p


def _answer_client(ctx, name, button) -> bool:
    """Answers the app's question about the check's own client, never another's."""
    asked = d_dialog_text(ctx, ctx.L(f"«{name}» vuole usare Arc"), 20)
    return bool(asked) and d_sheet_button(ctx, ctx.L(button))


def _revoke_own(ctx, name, r) -> None:
    """Revoca on the check's own client: the confirmation must name it, else Annulla."""
    d, L = ctx.d, ctx.L
    W = d_open(ctx, "Connessioni", "App collegate")
    revokes = d.find("AXButton", "=" + L("Revoca"), window=W)
    for nth in range(1, len(revokes) + 1):
        d_press_opening(ctx, "AXButton", "=" + L("Revoca"), window=W, nth=nth)
        if d_dialog_text(ctx, f"«{name}»", 3):
            r.ok("Revoca asks «Revocare «…»?»", d_dialog_text(ctx, L("Revocare"), 1))
            r.ok("confirmed on the check's own client", d_sheet_button(ctx, L("Revoca")))
            r.ok("«… è stata revocata.»", d_shows(ctx, L(f"«{name}» è stata revocata."), 5))
            return
        d_sheet_button(ctx, L("Annulla"))
    r.ok("the check's own client had a Revoca", d.dry, f"{len(revokes)} Revoca buttons, none for «{name}»")


def d110(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    if not _host_binary() and not r.dry:
        return "NOT_RUN", "no running earendel-host to start a test client with"
    yes, no = f"{TEST_PREFIX} app {ctx.run_id}", f"{TEST_PREFIX} rifiutata {ctx.run_id}"
    clients = []
    try:
        clients.append(_test_client(ctx, yes))
        r.ok(f"«{yes} vuole usare Arc» → Consenti", _answer_client(ctx, yes, "Consenti"))
        W = d_open(ctx, "Connessioni", "App collegate")
        r.ok("it is in «Collegate» with Revoca", d.wait(lambda: d_shows(ctx, yes, 0.5) and d.find("AXButton", "=" + L("Revoca"), window=W, limit=1), 6))
        clients.append(_test_client(ctx, no))
        r.ok(f"«{no} vuole usare Arc» → Non consentire", _answer_client(ctx, no, "Non consentire"))
        d_goto(ctx, "Connessioni", "Connettori")
        d_goto(ctx, "Connessioni", "App collegate")
        r.ok("the refused one is not listed", d.dry or not d_shows(ctx, no, 3))
    finally:
        _revoke_own(ctx, yes, r)
        for p in clients:
            if p:
                p.terminate()
    r.note("two «[prova]» clients of `earendel-host mcp`, not an editor; the revoked ones stay in the host's list as revoked")
    return r.verdict()


def d111(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    if not _host_binary() and not r.dry:
        return "NOT_RUN", "no running earendel-host to start a test client with"
    name = f"{TEST_PREFIX} da revocare {ctx.run_id}"
    client = _test_client(ctx, name)
    try:
        r.ok("the test client allowed", _answer_client(ctx, name, "Consenti"))
        W = d_open(ctx, "Connessioni", "App collegate")
        d.wait(lambda: d_shows(ctx, name, 0.5), 6)
        # Annulla first: nothing changes.
        revokes = d.find("AXButton", "=" + L("Revoca"), window=W)
        if len(revokes) == 1 or r.dry:
            d_press_opening(ctx, "AXButton", "=" + L("Revoca"), window=W)
            r.ok("«Revocare «…»?» names it", d_dialog_text(ctx, f"«{name}»", 4))
            r.ok("Annulla", d_sheet_button(ctx, L("Annulla")))
            r.ok("still listed after Annulla", d.dry or d_shows(ctx, name, 2))
        _revoke_own(ctx, name, r)
        r.ok("gone from «Collegate»", d.dry or d.wait(lambda: not d.find("AXButton", "=" + L("Revoca"), window=W, limit=1) or not d_shows(ctx, name, 0.5), 6))
    finally:
        if client:
            client.terminate()
    return r.verdict()


# --- D.12 Voce ---------------------------------------------------------------------------------------

def d112(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    if _custom_shortcuts(ctx):
        return "NOT_RUN", "the operator changed some combinations (EarendelShortcuts): the check records only over the defaults"
    W = d_open(ctx, "Voce", "Dettatura")
    button = "=" + L("Scorciatoia della dettatura")
    shown = lambda: next((x["title"] for x in d.find("AXButton", button, window=W, limit=1)), "")
    r.ok("⌘D by default", d.dry or shown() == "⌘D", shown())
    try:
        d.press("AXButton", button, window=W)
        d.key(D_KEYS["d"], "cmd,shift")
        r.ok("⇧⌘D recorded", d.wait(lambda: shown() == "⇧⌘D", 3), f"{shown()} {d_shows(ctx, L('è già'), 0.5)}".strip())
        r.ok("saved", d.dry or d.wait(lambda: "dictation" in (d_default("EarendelShortcuts") or ""), 3))
    finally:
        if shown() != "⌘D" and not d.dry:
            d.press("AXButton", button, window=W)
            d.key(D_KEYS["d"], "cmd")
        r.ok("⌘D back", d_wait_store(ctx, "defaults", "EarendelShortcuts", lambda v: v is None) is None)
    r.note("starting and stopping dictation in Quick Entry needs the microphone (not run)")
    return r.verdict()


d113 = popup_round("Voce", "Dettatura", "Lingua della dettatura", ["English", "Italiano"], "defaults", "EarendelVoiceLanguage",
                   note="whisper receiving that language needs the microphone (not run)")
d114 = popup_round("Voce", "Dettatura", "Durata massima della registrazione", ["30 secondi", "1 minuto"], "defaults", "EarendelVoiceMaxSeconds",
                   note="the stop at the limit needs the microphone (not run)")
d115 = switch_round("Voce", "Lettura ad alta voce", "Leggi le risposte ad alta voce", "defaults", "EarendelVoiceReadAloud",
                    note="Kokoro reading an answer needs a model turn and is heard, not read (part F)")
d116 = popup_round("Voce", "Lettura ad alta voce", "Voce", ["Nicola, italiano", "Heart, inglese"], "defaults", "EarendelVoiceName",
                   note="the voice itself is heard, not read")


# --- D.13 Memoria e copia ----------------------------------------------------------------------------

def _memory(ctx):
    W = d_open(ctx, "Memoria e copia", "Memoria")
    ctx.d.wait(lambda: d_shows(ctx, ctx.L("Memoria: cosa Arc sa di te"), 0.1), 6)
    return W


def _memory_sweep(ctx) -> int:
    """Deletes the «[prova]» entries an earlier run left in Arc's memory (only the check's own: their
    text starts with the test prefix). Returns how many."""
    d, L = ctx.d, ctx.L
    W = _memory(ctx)
    gone = 0
    for row in d.find("AXButton", "^" + L("Elimina: ") + TEST_PREFIX, window=W)[:10]:
        if _memory_delete(ctx, row["desc"][len(L("Elimina: ")):]):
            gone += 1
    return gone


def _memory_add(ctx, text) -> bool:
    d, L = ctx.d, ctx.L
    W = _memory(ctx)
    d_fill(ctx, "AXTextField", "=" + L("Nuova voce della memoria"), text, end=None)
    d.press("AXButton", "=" + L("Aggiungi"), window=W)
    return bool(d.wait(lambda: d.find("AXButton", "=" + L("Modifica") + ": " + text, window=W, limit=1), 6))


def _memory_delete(ctx, text) -> bool:
    d, L = ctx.d, ctx.L
    W = _memory(ctx)
    if not d.dry and not d.find("AXButton", "=" + L("Elimina: ") + text, window=W, limit=1):
        return True
    d_press_opening(ctx, "AXButton", "=" + L("Elimina: ") + text, window=W)
    d_sheet_button(ctx, L("Elimina"))
    return bool(d.dry or d.wait(lambda: not d.find("AXButton", "=" + L("Elimina: ") + text, window=W, limit=1), 6))


def _memory_text(ctx, what):
    return f"{TEST_PREFIX} {what} {ctx.run_id}"


def d117(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = _memory(ctx)
    r.ok("heading", d_shows(ctx, L("Memoria: cosa Arc sa di te")))
    usage = d_shows(ctx, "1500", 3)
    r.ok("«N di 1500 caratteri usati»", usage, usage)
    lines = [l.upper() for l in d.texts(window=W)]
    empty = d_shows(ctx, L("Arc non sa ancora niente di te"), 1)
    r.ok("groups or the empty line", d.dry or empty or any(L("IN MEMORIA").upper() in l for l in lines))
    origins = [o for o in ("Dalla chat", "Scritta qui", "Proposta da Arc") if d_shows(ctx, L(o), 0.1)]
    r.ok("each entry with its origin", d.dry or empty or origins, ", ".join(origins))
    return r.verdict()


def d118(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    swept = _memory_sweep(ctx)
    if swept:
        r.note(f"{swept} «[prova]» entries of an earlier run deleted first")
    text = _memory_text(ctx, "Uso Rust")
    try:
        r.ok("added in IN MEMORIA", _memory_add(ctx, text))
        r.ok("origin «Scritta qui»", d_shows(ctx, L("Scritta qui"), 2))
        long = "a" * 301
        d_fill(ctx, "AXTextField", "=" + L("Nuova voce della memoria"), long, end=None)
        d.press("AXButton", "=" + L("Aggiungi"), window=d_settings_window(ctx))
        r.ok("301 characters refused", d_shows(ctx, "Una voce può avere al massimo 300 caratteri.", 4)
             or d_shows(ctx, L("Una voce può avere al massimo 300 caratteri."), 1))
    finally:
        d_fill(ctx, "AXTextField", "=" + L("Nuova voce della memoria"), "", end=None)
        r.ok("test entry deleted", _memory_delete(ctx, text))
    return r.verdict()


def d119(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    swept = _memory_sweep(ctx)
    if swept:
        r.note(f"{swept} «[prova]» entries of an earlier run deleted first")
    text = _memory_text(ctx, "da modificare")
    edited = text + " bis"
    try:
        _memory_add(ctx, text)
        W = d_settings_window(ctx)
        d.press("AXButton", "=" + L("Modifica") + ": " + text, window=W)
        r.ok("the text becomes a field", d.wait(lambda: d.find("AXTextField", "v=" + text, window=W, limit=1), 3))
        d.focus("AXTextField", "v=" + text, window=W)
        d.key(0, "cmd")
        d.type(edited)
        d.key(KEY_RETURN)
        r.ok("Return saves", d.wait(lambda: d.find("AXButton", "=" + L("Modifica") + ": " + edited, window=W, limit=1), 4))
        d.press("AXButton", "=" + L("Modifica") + ": " + edited, window=W)
        d.wait(lambda: d.find("AXTextField", "v=" + edited, window=W, limit=1), 3)
        d.focus("AXTextField", "v=" + edited, window=W)
        d.type(" no")
        d.key(KEY_ESCAPE)
        r.ok("Esc leaves it as it was", d.wait(lambda: d.find("AXButton", "=" + L("Modifica") + ": " + edited, window=W, limit=1), 4))
    finally:
        for t in (edited, text, edited + " no"):
            _memory_delete(ctx, t)
        r.ok("test entries deleted", d.dry or not d.find("*", "~" + ctx.run_id, window=d_settings_window(ctx), limit=1))
    return r.verdict()


def d120(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    swept = _memory_sweep(ctx)
    if swept:
        r.note(f"{swept} «[prova]» entries of an earlier run deleted first")
    text = _memory_text(ctx, "da eliminare")
    r.ok("test entry added", _memory_add(ctx, text))
    W = d_settings_window(ctx)
    d_press_opening(ctx, "AXButton", "=" + L("Elimina: ") + text, window=W)
    r.ok("«Eliminare questo ricordo?»", d_dialog_text(ctx, L("Eliminare questo ricordo?")))
    r.ok("Elimina confirmed", d_sheet_button(ctx, L("Elimina")))
    r.ok("the entry is gone", d.dry or d.wait(lambda: not d.find("*", "~" + text, window=W, limit=1), 4))
    r.changed(*("Elimina asks first: «Eliminare questo ricordo?»", "MemoryPage.swift", "Eliminare questo ricordo?"))
    return r.verdict()


def d121(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    swept = _memory_sweep(ctx)
    if swept:
        r.note(f"{swept} «[prova]» entries of an earlier run deleted first")
    marker = f"Swift-{ctx.run_id}"
    ctx.new_session()
    turn = ctx.send(f"ricorda che preferisco {marker}", timeout=180)
    r.ok("the chat turn ended", d.dry or turn.outcome is not None, turn.summary())
    W = _memory(ctx)
    confirm = lambda: next((x["desc"] for x in d.find("AXButton", "^" + L("Conferma") + ": ", window=W) if marker in x["desc"]), "")
    proposal = d.wait(confirm, 10)
    text = (proposal or "").split(": ", 1)[-1]
    try:
        r.ok("the proposal is in DA CONFERMARE", proposal, proposal or "no «Conferma» naming it")
        if proposal:
            d.press("AXButton", "=" + proposal, window=W)
            r.ok("Conferma moves it to IN MEMORIA", d.wait(lambda: d.find("AXButton", "=" + L("Modifica") + ": " + text, window=W, limit=1), 6))
    finally:
        if text:
            _memory_delete(ctx, text)
        ctx.work_window()
        ctx.finish_session(turn.question, "memoria")
    return r.verdict()


def d122(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    _memory(ctx)
    name = L("Memoria con modelli fuori da questo Mac")
    original = d_switch(ctx, name)
    r.ok("the switch", original in ("0", "1"), original)
    try:
        now = d_flip(ctx, name)
        r.ok("flipped", now and now != original, f"{original} → {now}")
        d_goto(ctx, "Memoria e copia", "Copia di sicurezza")
        _memory(ctx)
        r.ok("kept by the engine after reopening", d.wait(lambda: d_switch(ctx, name) == now, 6), d_switch(ctx, name))
    finally:
        if d_switch(ctx, name) != original:
            d_flip(ctx, name)
        r.ok("back", d.dry or d.wait(lambda: d_switch(ctx, name) == original, 4))
    stale = d_shows(ctx, L("oggi tutti i modelli sono locali"), 1)
    if stale:
        r.note(f"anomaly 6 still there: «{stale}» while cloud models exist")
    r.note("the memory inside cloud requests needs a cloud chat (part F)")
    return r.verdict()


def d123(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Memoria e copia", "Copia di sicurezza")
    backups = SUPPORT / "backups"
    before = sorted(p.name for p in backups.iterdir()) if backups.exists() else []
    r.ok("«Ultima copia: …» or «Nessuna copia ancora.»", d_shows(ctx, L("Ultima copia: "), 2) or d_shows(ctx, L("Nessuna copia ancora."), 1))
    d_press_opening(ctx, "AXButton", "=" + L("Fai una copia ora…"), window=W)
    r.ok("«Faccio una copia.»", d_dialog_text(ctx, L("Faccio una copia.")))
    r.ok("Annulla", d_sheet_button(ctx, L("Annulla")))
    time.sleep(2)
    after = sorted(p.name for p in backups.iterdir()) if backups.exists() else []
    r.ok("no archive made", after == before, f"{len(before)} → {len(after)}")
    r.note("the full copy (Continua) is the operator's")
    return r.verdict()


# --- D.14 Diagnostica --------------------------------------------------------------------------------

def d124(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Diagnostica", "Verifica")
    ready = ctx.ready()
    d.press("AXButton", "=" + L("Verifica…"), window=W)
    if ready or d.dry:
        title = L("Verifica Earendel")
        r.ok("the verification window opens", d.wait(lambda: title in d.windows(), 6), ", ".join(d.windows()))
        _close_window(ctx, title)
    else:
        r.ok("while preparing: «Attendi il termine della preparazione»", d_dialog_text(ctx, L("Attendi il termine della preparazione")))
        d_sheet_button(ctx, "OK")
        r.note("Earendel was not ready: the verification window itself was not reached")
    return r.verdict()


def d125(ctx):
    import zipfile
    r, d, L = DRun(ctx), ctx.d, ctx.L
    W = d_open(ctx, "Diagnostica", "Diagnostica runtime")
    before = set(ctx.run_dir.glob("Earendel-runtime-*.zip"))
    d.press("AXButton", "=" + L("Esporta…"), window=W)
    r.ok("save panel «Esporta diagnostica runtime»", d.wait(lambda: d.find("*", "*", window=W, sheet=True, limit=1), 4))
    d_panel(ctx, ctx.run_dir)
    made = d.wait(lambda: set(ctx.run_dir.glob("Earendel-runtime-*.zip")) - before, 60)
    r.ok("the zip arrives", made, ", ".join(p.name for p in made or []))
    if made:
        names = zipfile.ZipFile(next(iter(made))).namelist()
        chats = [n for n in names if any(x in n.lower() for x in ("webui.db", "open-webui/", "memory/", "chat-"))]
        r.ok("no conversations inside", not chats, f"{len(names)} files; {', '.join(chats[:5])}")
    d.key(KEY_RETURN)  # the result sheet
    r.note("nothing is sent: the export writes only the chosen file")
    return r.verdict()


# --- D.15 Avanzate -----------------------------------------------------------------------------------

def d126(ctx):
    r, d, L = DRun(ctx), ctx.d, ctx.L
    d_open(ctx, "Avanzate", "Motore dei progetti")
    name = L("Sviluppo con un piano per giro")
    original, stored = d_switch(ctx, name), d_store("dev", "engine")
    lines = {"1": L("Attivo dalla prossima richiesta di progetto."),
             "0": L("Spento: dalla prossima richiesta di progetto Arc lavora con gli strumenti.")}
    try:
        now = d_flip(ctx, name)
        r.ok("flipped", now and now != original, f"{original} → {now}")
        want = "plan" if now == "1" else "tools"
        r.ok(f"developer-settings.json engine: {want}", d_wait_store(ctx, "dev", "engine", lambda v: v == want) == want)
        r.ok("the row says it", d_shows(ctx, lines.get(now, "?"), 3))
    finally:
        if d_switch(ctx, name) != original:
            d_flip(ctx, name)
        back = d_store("dev", "engine")
        r.ok("engine back", back == stored or (stored is None and back == "tools"), f"{stored!r} → {back!r}")
    return r.verdict()


d127 = popup_round("Avanzate", "Limiti di Arc", "Passi massimi di un lavoro", ["20", "30"], "arc", "max_turns",
                   note="the stop after those steps needs a model job (not run here)")
d128 = popup_round("Avanzate", "Limiti di Arc", "Tentativi se il modello si interrompe", ["0", "2"], "arc", "generation_retries")
d129 = popup_round("Avanzate", "Limiti di Arc", "Lettura massima di un file (KB)", ["8", "16"], "arc", "read_limit_kb",
                   note="reading in pieces needs a model job (not run here)")
d130 = popup_round("Avanzate", "Limiti di Arc", "Uscita di un comando mostrata ad Arc (byte)", ["1024", "2048"], "arc", "output_excerpt_bytes")



# What a row may change for a moment but must leave as it found it (the next parts depend on it).
LANGUAGE_KEYS = ("appLanguage", "chatLocale", "AppleLanguages")
GLOBAL_PREFIX = ("Earendel", "notifyWhenArcFinishes", "keepMacAwakeWhileArcWorks") + LANGUAGE_KEYS
CHURN = ("EarendelSidebarWidth", "EarendelPanelWidth", "EarendelSession", "EarendelLast", "EarendelSeen",
         "EarendelUnread", "EarendelWindow", "EarendelOnboarding", "EarendelTab")
FILES = ("arc-settings.json", "developer-settings.json", "connectors.json", "language")


def _global_state() -> tuple[dict, dict]:
    prefs = {k: v for k, v in d_prefs().items() if k.startswith(GLOBAL_PREFIX) and not k.startswith(CHURN)}
    files = {}
    for name in FILES:
        path = SUPPORT / name
        files[name] = path.read_text() if path.exists() else None
    cloud = d_json("cloud.json")
    files["cloud.json"] = json.dumps({k: cloud.get(k) for k in ("enabled", "daily_budget_usd", "fallback_model")}
                                     | {p: (cloud.get(p) or {}).get("enabled") for p in ("anthropic", "openai", "xai", "custom")},
                                     sort_keys=True)
    return prefs, files


def _put_language_back(before: dict, files: dict) -> None:
    """appLanguage, chatLocale, AppleLanguages and the host's language file as they were: a row
    that left English behind made the next launch (part E) English (night run 2026-11-04, D-023)."""
    import plistlib
    import subprocess
    for key in LANGUAGE_KEYS:
        if key in before:
            subprocess.run(["defaults", "import", "com.formray.earendel", "-"], input=plistlib.dumps({key: before[key]}),
                           capture_output=True)
        else:
            subprocess.run(["defaults", "delete", "com.formray.earendel", key], capture_output=True)
    path = SUPPORT / "language"
    if files.get("language") is not None:
        path.write_text(files["language"])


def guarded(run):
    """The row, then «Annulla» on anything it left open (alerts, sheets, panels), even when it failed;
    then the app's settings must be as before the row: a difference is a FAIL naming the keys, and
    the language is written back at once."""
    def checked(ctx):
        before = None if ctx.d.dry else _global_state()
        try:
            status, evidence = run(ctx)
        finally:
            left = d_dismiss(ctx)
        if left:
            evidence += f"; closed after the row: {', '.join(left)}"
        if before is not None:
            prefs, files = _global_state()
            keys = d_pref_diff(before[0], prefs) + [n for n in files if files[n] != before[1].get(n)]
            if keys:
                if any(k in LANGUAGE_KEYS or k == "language" for k in keys):
                    _put_language_back(before[0], before[1])
                status = "FAIL" if status in ("PASS", "CHANGED", "NOT_RUN") else status
                evidence = f"NO: left changed after the row: {', '.join(keys)}; " + evidence
        return status, evidence
    return checked


CHECKS = [
    Row("D-001", "Impostazioni… (⌘,)", guarded(d001)),
    Row("D-002", "Elenco sezioni", guarded(d002)),
    Row("D-003", "Sottosezione", guarded(d003)),
    Row("D-004", "Percorso", guarded(d004)),
    Row("D-005", "Campo «Cerca (⌘F)»", guarded(d005)),
    Row("D-006", "Risultati", guarded(d006)),
    Row("D-007", "Salto alla voce", guarded(d007)),
    Row("D-008", "Voci del piè di pagina", guarded(d008)),
    Row("D-009", "Esporta le impostazioni…", guarded(d009)),
    Row("D-010", "Importa le impostazioni…", guarded(d010)),
    Row("D-011", "Ripristina i predefiniti…", guarded(d011)),
    Row("D-012", "Lingua", guarded(d012)),
    Row("D-013", "Copia di sicurezza", guarded(d013)),
    Row("D-014", "Scarica Arc Heavy…", guarded(d014)),
    Row("D-015", "Esporta diagnostica runtime (24 ore)…", guarded(d015)),
    Row("D-016", "Verifica Earendel…", guarded(d016)),
    Row("D-017", "Modelli cloud…", guarded(d017)),
    Row("D-018", "Progetti locali…", guarded(d018)),
    Row("D-019", "App collegate…", guarded(d019)),
    Row("D-020", "Sviluppo con un piano per giro…", guarded(d020)),
    Row("D-021", "Avvisa quando Arc finisce un lavoro…", guarded(d021)),
    Row("D-022", "Tieni sveglio il Mac mentre Arc lavora…", guarded(d022)),
    Row("D-023", "Lingua della chat", guarded(d023)),
    Row("D-024", "Tieni sveglio il Mac", guarded(d024)),
    Row("D-025", "Anteprima", guarded(d025)),
    Row("D-026", "Tipo di avatar", guarded(d026)),
    Row("D-027", "Nome", guarded(d027)),
    Row("D-028", "Iniziali", guarded(d028)),
    Row("D-029", "Immagine › Scegli…", guarded(d029)),
    Row("D-030", "Immagine › Rimuovi", guarded(d030)),
    Row("D-031", "Anteprima", guarded(d031)),
    Row("D-032", "Avatar di Arc", guarded(d032)),
    Row("D-033", "Apri Quick Entry da qualunque app con", guarded(d033)),
    Row("D-034", "Pulsante combinazione", guarded(d034)),
    Row("D-035", "Ripristina", guarded(d035)),
    Row("D-036", "Rifai la presentazione (Rifai…)", guarded(d036)),
    Row("D-037", "Anteprima dell’aspetto", guarded(d037)),
    Row("D-038", "Tema", guarded(d038)),
    Row("D-039", "Colore d’accento", guarded(d039)),
    Row("D-040", "Carattere dell’interfaccia", guarded(d040)),
    Row("D-041", "Scala dell’interfaccia", guarded(d041)),
    Row("D-042", "Testo della chat", guarded(d042)),
    Row("D-043", "Interlinea della chat", guarded(d043)),
    Row("D-044", "Carattere del codice", guarded(d044)),
    Row("D-045", "Dimensione del codice", guarded(d045)),
    Row("D-046", "Densità", guarded(d046)),
    Row("D-047", "Larghezza dei messaggi", guarded(d047)),
    Row("D-048", "Mostra il ragionamento aperto", guarded(d048)),
    Row("D-049", "Chiamate degli strumenti", guarded(d049)),
    Row("D-050", "Diff dei file", guarded(d050)),
    Row("D-051", "Riduci le animazioni", guarded(d051)),
    Row("D-052", "Disposizione della finestra", guarded(d052)),
    Row("D-053", "Notifiche di Earendel", guarded(d053)),
    Row("D-054", "Prova notifica", guarded(d054)),
    Row("D-055", "Approvazione richiesta", guarded(d055)),
    Row("D-056", "Arc ha bisogno di una risposta", guarded(d056)),
    Row("D-057", "Risposta pronta", guarded(d057)),
    Row("D-058", "Lavoro non riuscito", guarded(d058)),
    Row("D-059", "Lavoro in background finito", guarded(d059)),
    Row("D-060", "Cerca una scorciatoia", guarded(d060)),
    Row("D-061", "Elenco (21 comandi)", guarded(d061)),
    Row("D-062", "Pulsante combinazione di un comando", guarded(d062)),
    Row("D-063", "Registrazione rifiutata", guarded(d063)),
    Row("D-064", "Togli (x accanto)", guarded(d064)),
    Row("D-065", "Avviso doppione", guarded(d065)),
    Row("D-066", "Ripristina tutte", guarded(d066)),
    Row("D-067", "Personalità di Arc", guarded(d067)),
    Row("D-068", "Fuso orario", guarded(d068)),
    Row("D-069", "Errore di salvataggio", guarded(d069)),
    Row("D-070", "Archivia le chat inattive", guarded(d070)),
    Row("D-071", "Chat archiviate", guarded(d071)),
    Row("D-072", "Ripristina", guarded(d072)),
    Row("D-073", "Cartella dei progetti nuovi (Scegli…)", guarded(d073)),
    Row("D-074", "Arc Light", guarded(d074)),
    Row("D-075", "Arc Medium", guarded(d075)),
    Row("D-076", "Scarica e configura (Light/Medium)", guarded(d076)),
    Row("D-077", "Arc Heavy · Scarica Arc Heavy… / Arc Heavy…", guarded(d077)),
    Row("D-078", "Usa i modelli cloud", guarded(d078)),
    Row("D-079", "Attivo", guarded(d079)),
    Row("D-080", "Chiave API · Salva chiave", guarded(d080)),
    Row("D-081", "Chiave API · Rimuovi", guarded(d081)),
    Row("D-082", "Modelli · Prezzi ufficiali", guarded(d082)),
    Row("D-083", "Aggiungi un modello", guarded(d083)),
    Row("D-084", "Budget giornaliero · Salva", guarded(d084)),
    Row("D-085", "Speso oggi", guarded(d085)),
    Row("D-086", "Modello di riserva", guarded(d086)),
    Row("D-087", "Aiutanti in parallelo", guarded(d087)),
    Row("D-088", "Progetti locali (Apri…)", guarded(d088)),
    Row("D-089", "Cartella di lavoro (Scegli…)", guarded(d089)),
    Row("D-090", "Cerca repository in · Aggiungi…", guarded(d090)),
    Row("D-091", "Cerca repository in · Svuota", guarded(d091)),
    Row("D-092", "Escludi", guarded(d092)),
    Row("D-093", "Importa… (per repository)", guarded(d093)),
    Row("D-094", "Variabili del terminale", guarded(d094)),
    Row("D-095", "Comandi di Arc (testo)", guarded(d095)),
    Row("D-096", "Approvazione dei comandi", guarded(d096)),
    Row("D-097", "Attesa dell’approvazione", guarded(d097)),
    Row("D-098", "Comandi sempre permessi · Togli", guarded(d098)),
    Row("D-099", "Oscura i segreti", guarded(d099)),
    Row("D-100", "Elenco", guarded(d100)),
    Row("D-101", "Interruttore del servizio", guarded(d101)),
    Row("D-102", "Collega / Collega di nuovo", guarded(d102)),
    Row("D-103", "Incolla qui il token · Salva token · Crea un token (GitHub)", guarded(d103)),
    Row("D-104", "Scollega", guarded(d104)),
    Row("D-105", "Modifiche permesse senza chiedere", guarded(d105)),
    Row("D-106", "▸ Strumenti che Arc può usare: N di M", guarded(d106)),
    Row("D-107", "Installa… / Installa in un progetto Unity… / Aggiungi a un altro progetto… / Disinstalla", guarded(d107)),
    Row("D-108", "Consenti / Rifiuta (richiesta in attesa)", guarded(d108)),
    Row("D-109", "Elenco", guarded(d109)),
    Row("D-110", "Consenti / Non consentire", guarded(d110)),
    Row("D-111", "Revoca", guarded(d111)),
    Row("D-112", "Scorciatoia della dettatura", guarded(d112)),
    Row("D-113", "Lingua della dettatura", guarded(d113)),
    Row("D-114", "Durata massima della registrazione", guarded(d114)),
    Row("D-115", "Leggi le risposte ad alta voce", guarded(d115)),
    Row("D-116", "Voce", guarded(d116)),
    Row("D-117", "Elenco", guarded(d117)),
    Row("D-118", "Aggiungi qualcosa che Arc deve sapere di te · Aggiungi", guarded(d118)),
    Row("D-119", "Modifica · Salva / Annulla", guarded(d119)),
    Row("D-120", "Elimina", guarded(d120)),
    Row("D-121", "Conferma (proposta)", guarded(d121)),
    Row("D-122", "Usa la memoria anche con modelli fuori da questo Mac", guarded(d122)),
    Row("D-123", "Copia di sicurezza (Fai una copia ora…)", guarded(d123)),
    Row("D-124", "Verifica Earendel (Verifica…)", guarded(d124)),
    Row("D-125", "Diagnostica runtime (Esporta…)", guarded(d125)),
    Row("D-126", "Sviluppo con un piano per giro", guarded(d126)),
    Row("D-127", "Passi massimi di un lavoro", guarded(d127)),
    Row("D-128", "Tentativi se il modello si interrompe", guarded(d128)),
    Row("D-129", "Lettura massima di un file (KB)", guarded(d129)),
    Row("D-130", "Uscita di un comando mostrata ad Arc (byte)", guarded(d130)),
]
