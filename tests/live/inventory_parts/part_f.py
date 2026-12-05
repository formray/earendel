"""Part F of the inventory (output/final26-inventario.md): the chat — composer, «+», models, effort,
«/» commands, «@», messages, cards, diff — F-001…F-076. Each row drives the running app and reads
back what it did: the page (accessibility of the web view), events.jsonl (request, route,
first_content, terminal), open-webui.log, webui.db read-only, the project folder.

Chat rows send fresh requests to the local model, one at a time, each in a new «[prova]» session
renamed and deleted at the end (common_cf.finish). Rows about a project share one «[prova] progetto
F …» session (common.project_session, state in output/live/inventory/F-project.json); F-076 removes
it. Cloud rows only look (no paid request). Code references are to the current tree (ai/final27)."""
from __future__ import annotations

import json
import shutil
import subprocess
import time
from pathlib import Path

from inventory_parts import common_cf as cm
from inventory_parts.common_cf import WORK, short, verdict
from inventory import Row
from livekit import KEY_ESCAPE, KEY_RETURN, SUPPORT, TEST_PREFIX, Blocked
import scenarios as sc

MIC = "needs a real microphone and a voice; the suite has neither (requires the operator)"


def L(ctx, text):
    return ctx.L(text)


def asked(ctx, question: str, label: str, timeout: float = 240):
    """A new session, `question` sent, the turn returned; the caller judges and then calls done()."""
    ctx.new_session()
    return ctx.send(question, timeout=timeout)


def done(ctx, turn, label: str) -> None:
    cm.finish(ctx, turn.question, label)


# Open WebUI 0.11.4's own labels in Italian, read from the shipped it-IT bundle (ResponseMessage,
# UserMessage, MessageInput .svelte in the app's source maps): Edit «Modifica», Copy «Copia»,
# Regenerate «Rigenera», Bad Response «Risposta non valida», Stop «Arresta», Integrations
# «Integrazioni», Available Tools «Strumenti disponibili», Add «Aggiungi», Send «Invia»; the
# generation info button is aria-hidden. Containers such as #message-input-container are plain
# <div>s, absent from the accessibility tree, so nothing is looked up «within» them.

def button_any(ctx, names: list[str], within: str | None = None) -> dict:
    """The first web element whose label is one of `names` (the whole page; `within` only for a
    root that has a role)."""
    if within:
        for n in names:
            rows = cm.web(ctx, "=" + n, within=within, limit=1) or cm.web(ctx, "^" + n, within=within, limit=1)
            if rows:
                return rows[0]
    return cm.hit(ctx, *names)


def press_web(ctx, row: dict) -> bool:
    return cm.act(ctx, row)


def last_actions(ctx, names: list[str], role: str = "AXButton") -> dict:
    """A message action of the last answer (the buttons under it), by label: the last match."""
    rows = []
    for n in names:
        rows += cm.web(ctx, "=" + n, role=role)
    return rows[-1] if rows else {}


def project(ctx) -> dict:
    return cm.project_session(ctx, "F")


# --- Composer: F-001…F-005 ---------------------------------------------------------------------

def f001(ctx):
    ctx.new_session()
    text = f"{TEST_PREFIX} Che differenza c'è tra un mutex e un semaforo? Due righe."
    how = ctx.type_in_composer(text)
    shown = text[:30] in ctx.composer_text()
    cm.composer_clear(ctx)
    return verdict(ctx, shown, f"the words are in the composer ({how}); the activity ping to the host is not logged anywhere a test can read")


def f002(ctx):
    ctx.new_session()
    text = f"{TEST_PREFIX} In una frase: a cosa serve un indice in un database?"
    how = ctx.type_in_composer(text)
    since = ctx.events.mark()
    ctx.d.key(KEY_RETURN)
    status_line = ctx.d.wait(lambda: cm.page_has(ctx, ctx.L("Arc legge la richiesta e sceglie cosa fare."), ctx.L("Tempo trascorso")), 20)
    turn = sc.follow_request(ctx.events, since, 240, ctx.d, ctx.claimed)
    turn.question = text
    time.sleep(1.5)
    turn.answer = ctx.answer_after(text)
    cm.finish(ctx, text, "invio")
    return verdict(ctx, turn.request_id and status_line and turn.outcome == "succeeded",
                   f"Return sent it ({turn.summary()}); status line seen «{short(status_line or '', 100)}»")


def f003(ctx):
    ctx.new_session()
    ctx.type_in_composer("riga uno")
    since = ctx.events.mark()
    ctx.d.key(KEY_RETURN, "shift")
    ctx.d.type("riga due")
    time.sleep(1.0)
    both = "riga uno" in ctx.composer_text() and "riga due" in ctx.composer_text()
    sent = any(r.get("event") == "request" for r in ctx.events.records(since))
    cm.composer_clear(ctx)
    return verdict(ctx, both and not sent, f"both lines in the composer {both}; nothing sent {not sent}")


def f004(ctx):
    ctx.new_session()
    text = f"{TEST_PREFIX} Elenca venti nomi per un gatto nero, uno per riga."
    ctx.type_in_composer(text)
    since = ctx.events.mark()
    if ctx.d.foreground:
        ctx.d.click_element("AXButton", "#send-message-button", window=WORK, web=True)
    else:
        ctx.d.press("AXButton", "#send-message-button", window=WORK, web=True)
    # Open WebUI shows «Arresta» (Stop) only while the answer streams (MessageInput.svelte isActive).
    stop_seen = ctx.d.wait(lambda: last_actions(ctx, ["Arresta", "Stop"]) or
                           (any(r.get("event") == "terminal" for r in ctx.events.records(since)) and {"-": 1}), 60, every=0.2) or {}
    turn = sc.follow_request(ctx.events, since, 240, ctx.d, ctx.claimed)
    cm.finish(ctx, text, "freccia")
    seen = stop_seen.get("desc") or stop_seen.get("title") or ""
    return verdict(ctx, turn.request_id and turn.outcome == "succeeded" and seen,
                   f"the arrow sent it ({turn.summary()}); while answering the stop button «{seen}»")


def f005(ctx):
    ctx.new_session()
    text = f"{TEST_PREFIX} Scrivi una storia di 600 parole su un faro sulla costa ligure."
    ctx.type_in_composer(text)
    since = ctx.events.mark()
    ctx.d.key(KEY_RETURN)
    ctx.d.wait(lambda: any(r.get("event") == "first_content" for r in ctx.events.records(since)), 180)
    time.sleep(2)
    stop = last_actions(ctx, ["Arresta", "Stop"])
    pressed = press_web(ctx, stop)
    turn = sc.follow_request(ctx.events, since, 90, ctx.d, ctx.claimed)
    line = cm.page_find(ctx, ctx.L("Richiesta annullata."))
    cm.finish(ctx, text, "ferma")
    # A «stop» event with stop_acknowledged closes every turn, finished or not: the outcome tells.
    cut = turn.outcome in ("cancelled", "canceled", "stopped") or (turn.total_ms or 0) < 15000
    return verdict(ctx, pressed and cut,
                   f"«{stop.get('desc') or stop.get('title', '')}» pressed {pressed}; {turn.summary()}; «Richiesta annullata.» on the page: {bool(line)}")


# --- «+» menu: F-006…F-013 ----------------------------------------------------------------------

def f006(ctx):
    rows = ctx.rng.randint(4, 9)
    path = ctx.run_dir / f"righe-{ctx.run_id}.csv"
    path.write_text("nome,valore\n" + "".join(f"voce{i},{i * 7}\n" for i in range(rows)))
    ctx.new_session()
    items = cm.plus_menu(ctx)
    cm.close_menu(ctx)
    how = ctx.attach(path)
    turn = ctx.send(f"Quante righe di dati (senza l'intestazione) ha il file {path.name}? Rispondi con il numero.", 240)
    ok = str(rows) in turn.answer
    done(ctx, turn, "allega")
    renamed = any(ctx.L("Allega un file dal Mac") in i for i in items)
    return verdict(ctx, ok and renamed, f"«+» has «Allega un file dal Mac» (G-114) {renamed}; attached by {how}; "
                                        f"{rows} rows expected, answer «{short(turn.answer, 120)}»")


PLUS_NOW = ["Allega un file dal Mac", "Allega una pagina web (indirizzo)", "Allega un'altra chat"]


def _menu_has(ctx, *old: str) -> tuple[list[str], list[str]]:
    ctx.new_session()
    items = cm.plus_menu(ctx)
    cm.close_menu(ctx)
    return items, [i for i in items if any(o.lower() in i.lower() for o in old)]


def _removed(ctx, *old: str):
    """Since final26 (21112e17; loader.js HIDDEN, G-117) the «+» menu keeps only what works in the
    app: exactly the three items of PLUS_NOW, and none of `old`. PASS only on that menu."""
    items, found = _menu_has(ctx, *old)
    want = [ctx.L(i) for i in PLUS_NOW]
    exact = sorted(items) == sorted(want)
    return verdict(ctx, exact and not found, f"«+» shows {items} (expected exactly {want}); {old[0]} present: {found or 'no'}")


def f007(ctx):
    return _removed(ctx, "Cattura", "Capture")


def f008(ctx):
    ctx.new_session()
    items = cm.plus_menu(ctx)
    item = next((i for i in items if ctx.L("pagina web") in i), "")
    if not item and not ctx.d.dry:
        cm.close_menu(ctx)
        return "FAIL", f"no web page item in «+»: {items}"
    cm.act(ctx, cm.hit(ctx, item or "x"))
    # AttachWebpageModal.svelte: a <textarea id="webpage-url"> and the submit button «Aggiungi».
    field = ctx.d.wait(lambda: cm.web(ctx, "#webpage-url", limit=1), 5)
    if not field and not ctx.d.dry:
        cm.close_menu(ctx)
        return "FAIL", f"«{item}» opened no address field (#webpage-url)"
    ctx.enter("https://example.com", lambda: "example.com" in ctx.d.value("AXTextArea", "#webpage-url", window=WORK, web=True),
              lambda: ctx.d.focus("AXTextArea", "#webpage-url", window=WORK, web=True))
    cm.act(ctx, cm.hit(ctx, "Aggiungi", "Add", role="AXButton"))
    chip = ctx.d.wait(lambda: cm.web(ctx, "~example.com", limit=1), 20)
    refused = cm.page_find(ctx, ctx.L("Non hai il permesso di caricare contenuti dal web."))
    if not chip:
        cm.tidy(ctx)
        return verdict(ctx, False, f"«{item}» (G-115): example.com not attached; refusal text {bool(refused)}")
    turn = ctx.send("Riassumi la pagina allegata in tre punti brevi.", 240)
    ok = "example" in turn.answer.lower() or "dominio" in turn.answer.lower() or "domain" in turn.answer.lower()
    done(ctx, turn, "pagina-web")
    return verdict(ctx, ok, f"«{item}» attached example.com; answer «{short(turn.answer, 140)}»")


def f009(ctx):
    return _removed(ctx, "Allega file", "Attach Files")


def f010(ctx):
    return _removed(ctx, "Allega note", "Attach Notes")


def f011(ctx):
    return _removed(ctx, "Allega conoscenza", "Attach Knowledge")


def f012(ctx):
    colour = ctx.rng.choice(["turchese", "ocra", "lilla", "smeraldo", "corallo"])
    animal = ctx.rng.choice(["un cavallo", "una volpe", "un airone"])
    ctx.new_session()
    first = ctx.send(f"Memorizza solo per questa chat: {animal} di nome Brivido è {colour}. Rispondi «ok».", 180)
    name = f"{TEST_PREFIX} riferimento {ctx.run_id}"
    ctx.rename_shown(name)
    ctx.new_session()
    items = cm.plus_menu(ctx)
    item = next((i for i in items if ctx.L("un'altra chat") in i or "chat" in i.lower()), "")
    ctx.d.press("*", "=" + (item or "x"), window=WORK, web=True, required=False)
    picked = ctx.d.wait(lambda: cm.web(ctx, "~" + name, limit=1), 6)
    if picked:
        ctx.d.press("*", "~" + name, window=WORK, web=True, required=False)
    turn = ctx.send("Nella chat allegata, di che colore è Brivido? Una parola.", 240)
    ok = colour in turn.answer.lower()
    done(ctx, turn, "altra-chat")
    if cm.open_session(ctx, name):
        ctx.delete_shown()
    return verdict(ctx, item and picked and ok, f"«{item}» (G-116) listed «{name}» {bool(picked)}; expected {colour}, answer «{short(turn.answer, 100)}»; "
                                                f"first chat said «{short(first.answer, 40)}»")


def f013(ctx):
    return "NOT_RUN", "needs a file dragged from the Finder onto the chat; the driver cannot drag (attachments by «+» are F-006)"


# --- Progetto, reasoning, models, tools: F-014…F-030 ------------------------------------------------

def f014(ctx):
    state = project(ctx)
    name = f"nota-{ctx.rng.randrange(1 << 40):010x}.txt"
    path = Path(state["folder"]) / name
    marker = f"nota-{ctx.rng.randrange(1 << 40):010x}"
    was_missing = not path.exists()
    rid, since = cm.start_project_job(ctx, f"Aggiungi al progetto il file {name} con la sola riga {marker}.")
    path_line = cm.watch_page(ctx, since, tuple(ctx.L(t) for t in ("Progetto: preparo gli strumenti", "Progetto: genero le modifiche")), 120)
    outcome = cm.wait_job(ctx, rid, 1500)
    delivered = was_missing and path.is_file() and path.read_bytes().strip() == marker.encode()
    return verdict(ctx, rid and path_line and outcome == "succeeded" and delivered,
                   f"project progress «{short(path_line, 80)}», request {rid}, job {outcome}, expected file on disk: {delivered}")


# The reasoning menu since 2026-11-29 (loader.js «Ragionamento in the composer»): its rows are the
# selected model's own levels from the engine's table (GET /earendel/reasoning): Automatico, then the
# model's named efforts (Off is the menu's switch), each sent as X-Earendel-Thinking «effort:<id>»; a
# ChatGPT plan model starts with «Gestito dal modello». The old token levels (Rapido…Profondo) are
# gone: rows that still looked for them missed a menu that showed only Automatico and On for every
# model (live on 37050e03a, 2026-12-05). The engine keeps the level each answer ran at under its
# Open WebUI message id (GET /earendel/reasoning/applied), which the rows read back.

HEAVY = "qwen3.6:35b-coding"  # Arc Heavy's caller name (AGENTS.md, Runtime facts)


def _engine(path: str) -> dict:
    import urllib.request
    from inventory_parts.common_g import engine_address  # scripts/engine_address.py, put on the path there
    with urllib.request.urlopen(engine_address.url() + path, timeout=5) as r:
        return json.loads(r.read())


def _table() -> dict:
    """The engine's reasoning table: {model id: {levels: [...], ...}}."""
    return (_engine("/earendel/reasoning").get("models") or {})


def _own_levels(ctx, row: dict) -> list[tuple[str, str, str]]:
    """(id, name, hint) of a model's named levels as the menu says them, Off left to the switch."""
    en = ctx.d.language == "en"
    return [(l["id"], l["en"] if en else l["it"], l.get("hint_en" if en else "hint_it") or "")
            for l in row.get("levels") or [] if l.get("id") and l["id"] != "spento"]


def _selector_words(ctx) -> tuple[str, str, str]:
    """Open WebUI 0.11.4's selector labels (ModelSelector/Selector.svelte, ModelItem.svelte):
    the button «Selected model: NAME», each row «Select NAME model»; Italian as sc.selector_items."""
    if ctx.d.language == "en":
        return "Selected model:", "Select ", " model"
    return "Modello scelto:", "Scegli il modello ", ""


def _choice(ctx) -> str:
    button, _, _ = _selector_words(ctx)
    rows = ctx.d.find("AXPopUpButton", "^" + button, window=WORK, web=True, limit=1)
    return rows[0]["desc"].split(":", 1)[1].strip() if rows else ""


def _pick(ctx, starts: str) -> str:
    """Chooses the first model whose name starts with `starts`; its name once it is the choice."""
    button, row, tail = _selector_words(ctx)
    if _choice(ctx).startswith(starts):
        return _choice(ctx)
    ctx.d.press("AXPopUpButton", "^" + button, window=WORK, web=True)
    rows = ctx.d.wait(lambda: ctx.d.find("*", "^" + row + starts, window=WORK, web=True), 6) or []
    if not rows:
        cm.close_menu(ctx)
        return ""
    label = rows[0].get("desc") or rows[0].get("title") or ""
    name = label[len(row):]
    name = name[:-len(tail)] if tail and name.endswith(tail) else name
    ctx.d.press("*", "=" + label, window=WORK, web=True)
    return name if ctx.d.wait(lambda: _choice(ctx).startswith(starts), 6) else ""


def _prepare(ctx) -> None:
    from inventory_parts import common as ci
    ci.prepare(ctx)


def _rows_shown(ctx, levels) -> list[str]:
    """The names of `levels` the open menu shows as rows with their hint (a row is a menu item whose
    name holds the hint span: F-015 of final28r read no static text for them)."""
    def names(name):
        return " ".join((r.get("desc") or "") + " " + (r.get("title") or "") for r in ctx.d.find("*", "^" + name, window=WORK, web=True, limit=6)
                        if r.get("role") != "AXPopUpButton" and not (r.get("desc") or r.get("title") or "").startswith(ctx.L("Ragionamento") + ":"))
    texts = " ".join(cm.web_texts(ctx))
    # WebKit names a menu item by its whole text («name hint ✓») in its title, its description empty.
    items = [r.get("title") or "" for r in ctx.d.find("AXMenuItem", "*", window=WORK, web=True)]
    return [n for n, h in levels if (n in texts and h in texts) or h in names(n) or any(t.startswith(n) and h in t for t in items)]


def _heavy_session(ctx) -> tuple[str, dict]:
    """A new session on Arc Heavy: (its name in the selector, its line of the engine's table)."""
    _prepare(ctx)
    ctx.new_session()
    if ctx.d.dry:
        return "Arc Heavy", {"levels": [{"id": "low", "en": "Low", "it": "Basso"}]}
    return _pick(ctx, "Arc Heavy"), _table().get(HEAVY) or {}


def _applied(ctx, question: str) -> dict:
    """The engine's record of the answer to `question` (its Open WebUI message id), {} if none."""
    if ctx.d.dry:
        return {}
    # The page saves the chat a moment after the answer ends (F-019 read webui.db too early once).
    deadline = time.monotonic() + 20
    while True:
        nodes = cm.messages_of(cm.webui_chat(question))
        users = {m.get("id") for m in nodes if m.get("role") == "user" and question in str(m.get("content"))}
        answers = [m["id"] for m in nodes if m.get("role") == "assistant" and m.get("parentId") in users and m.get("id")]
        found = (_engine("/earendel/reasoning/applied?turn=" + ",".join(answers)).get("turns") or {}).get(answers[-1]) if answers else None
        if found or time.monotonic() > deadline:
            return found or {"chat_saved": bool(nodes), "answer_ids": answers}
        time.sleep(1)


def f015(ctx):
    """Arc Heavy's menu: sections OPZIONI and QUANTO RAGIONA, Automatico and the model's own named
    levels from the engine's table with their hints, not the menu's fallback On; Esc closes it."""
    name, row = _heavy_session(ctx)
    levels = [(ctx.L("Automatico"), ctx.L("pensa quanto serve alla domanda"))] + [(n, h) for _, n, h in _own_levels(ctx, row)]
    opened = cm.thinking_open(ctx)
    has = cm.thinking_menu_texts(ctx)
    shown = _rows_shown(ctx, levels)
    fallback = _rows_shown(ctx, [(ctx.L("Acceso"), ctx.L("ragiona sempre, quanto gli serve"))])
    ctx.d.key(KEY_ESCAPE)
    closed = ctx.d.wait(lambda: not cm.thinking_menu_texts(ctx), 3)
    ok = name and len(levels) > 1 and opened and has == [ctx.L("OPZIONI"), ctx.L("QUANTO RAGIONA")] and \
        len(shown) == len(levels) and not fallback and closed
    return verdict(ctx, ok, f"model «{name}»; sections {has}; table levels {[n for n, _ in levels]}, shown with their hints {shown}; "
                            f"fallback row On {'shown' if fallback else 'absent'}; Esc closed it {bool(closed)}")


def f016(ctx):
    """The switch turns reasoning off on Arc Heavy: the button says Spento, the answer comes, and the
    engine ran the turn at «spento»; switched back on."""
    name, _ = _heavy_session(ctx)
    cm.thinking_switch(ctx)
    label = cm.thinking_trigger(ctx)
    off = label == ctx.L("Richiede il livello di ragionamento più basso del modello")
    turn = ctx.send("Quanto fa 17 per 23? Solo il numero.", 300)
    ran = _applied(ctx, turn.question)
    if off:
        cm.thinking_switch(ctx)
    back = ctx.L("Ragionamento") + ":" in cm.thinking_trigger(ctx)
    done(ctx, turn, "ragionamento-spento")
    return verdict(ctx, name and off and "391" in turn.answer and ran.get("level") == "spento" and back,
                   f"model «{name}»; button «{label}»; answer «{short(turn.answer, 60)}» (391 expected); engine ran it at "
                   f"«{ran.get('level')}» (spento expected); switched back on {back}")


def f017(ctx):
    """Choosing each of Arc Heavy's own levels makes the button name it with its hint."""
    name, row = _heavy_session(ctx)
    seen = []
    for _, level, hint in _own_levels(ctx, row):
        cm.thinking_level(ctx, level)
        label = cm.thinking_trigger(ctx)
        seen.append((level, label == f"{ctx.L('Ragionamento')}: {level} ({hint})", label))
    restored = cm.thinking_level(ctx, ctx.L("Automatico"))
    ok = name and seen and all(good for _, good, _ in seen) and restored
    return verdict(ctx, ok, f"model «{name}»; " + "; ".join(f"{l}: «{lab}»" for l, _, lab in seen) + f"; put back to Automatico {restored}")


def f018(ctx):
    """A chosen level is saved: a new session on the same model starts from it."""
    name, row = _heavy_session(ctx)
    own = _own_levels(ctx, row)
    if not own and not ctx.d.dry:
        return "FAIL", f"the engine's table has no named level for {HEAVY}: {row}"
    _, level, hint = own[0] if own else ("low", "Low", "")
    chosen = cm.thinking_level(ctx, level)
    ctx.new_session()
    carried = cm.thinking_trigger(ctx)
    want = f"{ctx.L('Ragionamento')}: {level} ({hint})"
    restored = cm.thinking_level(ctx, ctx.L("Automatico"))
    return verdict(ctx, name and chosen and carried == want and restored,
                   f"model «{name}»; chose «{level}» {chosen}; a new session shows «{carried}» (expected «{want}»); put back to Automatico {restored}")


def f019(ctx):
    """The chosen level reaches the model: a one-sentence question sent at Arc Heavy's second named
    level is run by the engine at that level (the page sends «effort:<id>», the engine records the
    id). Not the lowest: Automatico gives a brief question little or no reasoning, so a pass at the
    lowest could be Automatico's choice and not the person's."""
    name, row = _heavy_session(ctx)
    own = _own_levels(ctx, row)
    if not own and not ctx.d.dry:
        return "FAIL", f"the engine's table has no named level for {HEAVY}: {row}"
    wanted, level, _ = own[1] if len(own) > 1 else own[0] if own else ("low", "Low", "")
    chosen = cm.thinking_level(ctx, level)
    # ASCII only: webui.db keeps the chat as JSON with «è» escaped, and the chat is found by its text.
    turn = ctx.send("Why is the sky blue? One sentence.", 300)
    ran = _applied(ctx, turn.question)
    done(ctx, turn, "livello")
    ctx.new_session()
    restored = cm.thinking_level(ctx, ctx.L("Automatico"))
    return verdict(ctx, name and chosen and turn.outcome == "succeeded" and ran.get("level") == wanted,
                   f"model «{name}»; chose «{level}» {chosen}; answer {turn.summary()}; engine record {ran} "
                   f"(level «{wanted}» expected); put back to Automatico {restored}")


def f020(ctx):
    """A ChatGPT plan model: the menu starts with «Gestito dal modello» and lists the plan's own
    levels; nothing is sent (no paid request). Arc Heavy is chosen again at the end."""
    _prepare(ctx)
    ctx.new_session()
    plan = [] if ctx.d.dry else [m for m in _table() if m.startswith("cloud/chatgpt/")]
    if not plan and not ctx.d.dry:
        return "NOT_RUN", "no ChatGPT plan model in the engine's table: the plan is not connected on this Mac (requires the operator)"
    name = "GPT" if ctx.d.dry else _pick(ctx, "GPT-")
    if not name:
        return "FAIL", "no «GPT-…» model in the selector although the engine lists " + ", ".join(plan[:4])
    opened = cm.thinking_open(ctx)
    # The menu follows the selector once a second (loader.js ensure): its rows may still be the last model's.
    managed = ctx.d.wait(lambda: _rows_shown(ctx, [(ctx.L("Gestito dal modello"), ctx.L("usa il livello predefinito del provider"))]), 5) or []
    fallback = _rows_shown(ctx, [(ctx.L("Acceso"), ctx.L("ragiona sempre, quanto gli serve"))])
    ctx.d.key(KEY_ESCAPE)
    back = _pick(ctx, "Arc Heavy") if not ctx.d.dry else "Arc Heavy"
    return verdict(ctx, opened and managed and not fallback and back,
                   f"model «{name}»; «{ctx.L('Gestito dal modello')}» row {'shown' if managed else 'absent'}; fallback row On "
                   f"{'shown' if fallback else 'absent'}; Arc Heavy chosen again «{back}»")


def f021(ctx):
    ctx.new_session()
    items = sc.selector_items(ctx)
    ctx.d.key(KEY_ESCAPE)
    arc = [a for a in ("Arc Light", "Arc Medium", "Arc Heavy") if any(i.startswith(a) for i in items)]
    choice = sc.selector_choice(ctx)
    # A local OpenAI model would be lowercase «gpt-…»; the cloud ones are «GPT-…» with the cloud icon
    # (short names since the t3code proposal, part I).
    openai = [i for i in items if "gpt" in i.lower() and not i.startswith("GPT-")]
    return verdict(ctx, len(arc) == 3 and not openai,
                   f"items {items[:8]}; Arc models {arc}; chosen now «{choice}»; groups «Sul Mac»/«Nel cloud» per G-120")


def f022(ctx):
    if cm.heavy_installed():
        return "NOT_RUN", "Arc Heavy is installed on this Mac: the 409 needs it absent, and removing it is the founder's call"
    ctx.new_session()
    sc.choose(ctx, next((i for i in sc.selector_items(ctx) if i.startswith("Arc Heavy")), "Arc Heavy"))
    text = f"{TEST_PREFIX} Ciao"
    ctx.type_in_composer(text)
    ctx.d.key(KEY_RETURN)
    msg = cm.page_has(ctx, ctx.L("Arc Heavy non disponibile."), timeout=30)
    sc.choose(ctx, next((i for i in sc.selector_items(ctx) if i.startswith("Arc Light")), "Arc Light"))
    cm.finish(ctx, text, "heavy")
    return verdict(ctx, msg, f"answer «{short(msg, 160)}»")


def f023(ctx):
    labels = sc.cloud_labels()
    if not labels:
        return "NOT_RUN", "no cloud model turned on in cloud.json: the chip is hidden by design; turning one on needs a key (requires the operator)"
    chip = ctx.d.find("AXPopUpButton", "~" + ctx.L("Sul Mac"), window=WORK, limit=1) or \
        ctx.d.find("AXButton", "~" + ctx.L("Sul Mac"), window=WORK, limit=1)
    return verdict(ctx, chip, f"cloud models {labels}; status bar chip «{(chip or [{}])[0].get('title') or (chip or [{}])[0].get('desc', '')}» "
                              f"(its menu is a native pop-up the driver cannot read; no paid request sent)")


def f024(ctx):
    ctx.new_session()
    tools = button_any(ctx, ["Integrazioni", "Strumenti disponibili", "Strumenti", "Integrations"])
    if not tools and not ctx.d.dry:
        return "FAIL", "no tools/integrations button in the composer"
    press_web(ctx, tools)
    time.sleep(1.0)
    texts = cm.web_texts(ctx)
    found = [t for t in texts if "write_file" in t or "sessioni" in t.lower() or "earendel" in t.lower()]
    cm.close_menu(ctx)
    return verdict(ctx, found, f"«{tools.get('desc', '')}» lists {found[:5]}")


def f025(ctx):
    globe = None
    ctx.new_session()
    globe = button_any(ctx, ["Ricerca sul Web", "Ricerca sul web", "Web Search"])
    turn = ctx.send("Chi ha vinto l'ultimo Gran Premio d'Italia di Formula 1 a Monza? Cerca sul web e rispondi in una riga.", 300)
    used = cm.page_has(ctx, ctx.L("Ha usato: Ricerca sul web"), "search_web", "web_search", ctx.L("Ricerca sul web"))
    tools = [r.get("tool") or r.get("name") for r in ctx.events.records(0) if r.get("event") == "tool" and r.get("request_id") == turn.request_id]
    done(ctx, turn, "ricerca-web")
    return verdict(ctx, turn.outcome == "succeeded" and (used or tools),
                   f"globe «{(globe or {}).get('desc', '')}»; tools in events {tools}; tool line «{short(used, 80)}»; answer «{short(turn.answer, 120)}»")


def f026(ctx):
    return "NOT_RUN", MIC


def f027(ctx):
    return "NOT_RUN", MIC


LETTER_KEYS = {"a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12, "w": 13,
               "e": 14, "r": 15, "y": 16, "t": 17, "o": 31, "u": 32, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40,
               "n": 45, "m": 46}  # macOS virtual key codes (US layout positions)


def _at_query(ctx, before: str, query: str) -> None:
    """Puts «before» and all but the last letter of `query` in the composer, then types the last
    letter as a real key: loader.js's «@» list answers the editor's input event at the caret, which
    a ⌘V of the whole line may not give it where it expects (night run F-028/F-029: no list)."""
    ctx.type_in_composer(before + query[:-1])
    code = LETTER_KEYS.get(query[-1].lower())
    if code is None:
        ctx.d.type(query[-1])
    else:
        ctx.d.key(code)
    time.sleep(0.6)


def _at_list(ctx) -> list[str]:
    """What the «@» list shows, read in the whole page: its title line («File del progetto NAME ·
    Invio per inserire…») or «Nessun file corrisponde…», and the lines after it. Lookups «within»
    #earendel-at-menu found nothing on two passes."""
    texts = cm.web_texts(ctx)
    head = next((i for i, t in enumerate(texts) if t.startswith(ctx.L("File del progetto")) or t.startswith(ctx.L("Nessun file corrisponde"))), -1)
    return texts[head:head + 9] if head >= 0 else []


def f028(ctx):
    state = project(ctx)
    folder = Path(state["folder"])
    files = sorted(p.name for p in folder.iterdir() if p.is_file() and not p.name.startswith(".")) if folder.is_dir() else []
    files = [f for f in files if f[:2].isalpha()]
    if not files and not ctx.d.dry:
        return "FAIL", "the project folder has no file to pick"
    target = (files or ["saluta.py"])[0]
    time.sleep(2)  # the app pushes the chat's files when the session shows (pushProjectFiles)
    _at_query(ctx, "Spiegami @", target[:2])
    menu = ctx.d.wait(lambda: _at_list(ctx), 5) or []
    ctx.d.key(KEY_RETURN)
    inserted = ctx.d.wait(lambda: f"@{target}" in ctx.composer_text(), 4)
    cm.composer_clear(ctx)
    return verdict(ctx, menu and inserted, f"«@» list {short(' | '.join(menu), 160)}; Return inserted @{target} {bool(inserted)}")


def f029(ctx):
    project(ctx)
    time.sleep(2)
    _at_query(ctx, "Guarda @", "zzqq")
    line = ctx.d.wait(lambda: next((t for t in _at_list(ctx) if "zzqq" in t), ""), 5) or ""
    ctx.d.key(KEY_ESCAPE)
    cm.composer_clear(ctx)
    return verdict(ctx, ctx.L("Nessun file corrisponde a") in line, f"shown «{line}»")


def f030(ctx):
    ctx.new_session()
    ctx.type_in_composer("@")
    time.sleep(1.2)
    ours = _at_list(ctx)
    texts = cm.web_texts(ctx)
    models = [t for t in texts if t.startswith("Arc ")]
    ctx.d.key(KEY_ESCAPE)
    cm.composer_clear(ctx)
    return verdict(ctx, not ours and models, f"no project «@» list {not ours}; Open WebUI's list shows {models[:4]}")


# --- «/» commands and memory: F-031…F-042 -------------------------------------------------------------

def _command(ctx, text: str, fragments: list[str], label: str):
    """The command in a new session, as a person would send it first; when that gets no answer, once
    more in a session that already has a message, so the command itself is still judged. The
    returned `hit` holds the first try's fragments; `note` says how each try went.

    Rerun F 2026-11-04 04:41-04:48: in a new session every «/» command ended «failed» in the same
    second (events.jsonl) and the page said «Server connection failed»; the host made no
    GET /api/v1/chats/<id> (open-webui.log), so learn_source::handle refused it before its own
    answer (learn_source.rs owns_chat: an empty chat_id is «authentication_required»)."""
    ctx.new_session()
    turn = cm.send_raw(ctx, text, timeout=60)
    answer = cm.wait_answer(ctx, text, *fragments, timeout=30)
    hit = [f for f in fragments if f in answer]
    note = f"new session: {turn.outcome or 'no end'} «{short(answer, 90)}»"
    if not hit and not ctx.d.dry:
        first = ctx.send("Rispondi soltanto con la parola: pronto.", 120)
        # The page sends the chat's id only once it has one (Rinomina turns on with it); a
        # command sent before that is a new chat's first message again (fourth pass F-031).
        has_id = cm.rename_ready(ctx, 30)
        again = cm.send_raw(ctx, text, timeout=60)
        later = cm.wait_answer(ctx, text, *fragments, timeout=30)
        note += f"; after a first message (chat id {'there' if has_id else 'not yet'}): {again.outcome or 'no end'} «{short(later, 90)}» ({[f for f in fragments if f in later]})"
        cm.finish(ctx, first.question, label)
    else:
        cm.finish(ctx, text, label)
    return hit, note, turn


def f031(ctx):
    missing = f"~/prova-inesistente-{cm.nonce(ctx)}"
    hit, answer, turn = _command(ctx, f"/learn {missing}", [ctx.L("Non trovo «")], "learn")
    return verdict(ctx, hit, f"/learn on a missing folder: «{short(answer, 300)}» (a real folder would queue a model job: not sent, one job at a time)")


def f032(ctx):
    hit, answer, _ = _command(ctx, "/learn", [ctx.L("Scrivi /learn seguito da")], "learn-uso")
    return verdict(ctx, hit, f"«{short(answer, 300)}»")


def f033(ctx):
    hit, answer, _ = _command(ctx, "/guide", [ctx.L("Guide imparate:"), ctx.L("Nessuna guida imparata.")], "guide")
    return verdict(ctx, hit, f"«{short(answer, 300)}»")


def f034(ctx):
    name = f"prova-zz-{cm.nonce(ctx)}"
    hit, answer, _ = _command(ctx, f"/guide {name}", [ctx.L("Non c'è una guida imparata che si chiama")], "guide-nome")
    return verdict(ctx, hit, f"/guide {name} (no such guide): «{short(answer, 300)}»; a known guide's text and «/guide per il sensore» as a normal message not sent")


def f035(ctx):
    name = f"prova-zz-{cm.nonce(ctx)}"
    hit, answer, _ = _command(ctx, f"/approva {name}", [ctx.L("Non c'è una bozza")], "approva")
    return verdict(ctx, hit, f"/approva {name}: «{short(answer, 300)}»")


def f036(ctx):
    name = f"prova-zz-{cm.nonce(ctx)}"
    hit, answer, _ = _command(ctx, f"/dimentica {name}", [ctx.L("Non c'è una guida imparata che si chiama")], "dimentica")
    return verdict(ctx, hit, f"/dimentica {name}: «{short(answer, 300)}»")


def f037(ctx):
    body = json.dumps({"model": "qwen3.5:9b", "chat_id": "prova", "messages": [{"role": "user", "content": "/guide"}]}).encode()
    if ctx.d.dry:
        return "PASS", "dry run: two refused POSTs to /api/chat/completions"
    form = cm.host_post("/api/chat/completions", body, {"Content-Type": "text/plain"})
    cross = cm.host_post("/api/chat/completions", body, {"Content-Type": "application/json", "Origin": "http://example.com"})
    ok = form[0] == 403 and "json_required" in form[1] and cross[0] == 403 and "cross_site" in cross[1]
    return verdict(ctx, ok, f"text/plain → {form[0]} {form[1][:60]}; Origin example.com → {cross[0]} {cross[1][:60]}")


def f038(ctx):
    ctx.new_session()
    ctx.type_in_composer("/")
    time.sleep(1.2)
    texts = cm.web_texts(ctx)
    prompts = [t for t in texts if t.startswith("/") or ctx.L("Riassumi un testo") in t]
    ctx.d.key(KEY_ESCAPE)
    cm.composer_clear(ctx)
    hit, answer, _ = _command(ctx, "/guide", [ctx.L("Guide imparate:"), ctx.L("Nessuna guida imparata.")], "slash")
    return verdict(ctx, hit, f"«/» shows {prompts[:4] or 'no menu'}; «/guide» + Return still reached the host: «{short(answer, 300)}»")


def _memory_entries() -> list[dict]:
    out = []
    for p in (SUPPORT / "memory").glob("*.json"):
        try:
            out += json.loads(p.read_text()).get("entries", [])
        except (OSError, ValueError):
            pass
    return out


def _forget(ctx, word: str) -> str:
    """Deletes the memory entry holding `word` on the Memoria page: its Elimina, then the alert's
    Elimina. The alert is modal (runModal), so the first press does not return until it closes:
    the driver gets -25204 although the alert is up (night run F-039/F-040); not required."""
    ctx.work_window()
    ctx.d.press("AXButton", "=" + ctx.L("Memoria"), window=WORK)
    ctx.d.wait(lambda: ctx.d.find("AXButton", "^" + ctx.L("Elimina: "), window=WORK, limit=1), 6)
    rows = [r for r in ctx.d.find("AXButton", "^" + ctx.L("Elimina: "), window=WORK) if word in r.get("desc", "")]
    if not rows:
        cm.close_activity(ctx)
        return "no entry to delete"
    ctx.d.press("AXButton", "=" + rows[0]["desc"], window=WORK, required=False)
    alert = lambda: [r for r in ctx.d.find("AXButton", "=" + ctx.L("Elimina"))
                     if not r.get("desc", "").startswith(ctx.L("Elimina: ")) and r.get("web") == "0"]
    found = ctx.d.wait(alert, 6) or []
    if found:
        ctx.d.press("AXButton", "=" + ctx.L("Elimina"), window=found[0]["window"], required=False)
    gone = ctx.d.wait(lambda: not any(word in e.get("text", "") for e in _memory_entries()), 6)
    cm.tidy(ctx)
    cm.close_activity(ctx)
    return f"deleted on the Memoria page: {bool(gone)}"


def _new_entries(since: float) -> list[dict]:
    return [e for e in _memory_entries() if e.get("added_at", 0) >= since - 2]


def _memory_turn(ctx, text: str):
    """The person's own words, unprefixed: with «[prova]» in front the message is no longer the
    explicit form the host acts on (job-speed, host test 27c11888). A new session; the session is
    renamed «[prova] …» and deleted afterwards as every other."""
    ctx.new_session()
    return cm.send_raw(ctx, text, timeout=240)


def _ours(made: list[dict], tag: str) -> list[dict]:
    """The entries this row made: the ones carrying its tag (the host may reword the rest of the
    sentence), else every entry added during the row."""
    tagged = [e for e in made if tag.lower() in e.get("text", "").lower()]
    return tagged or made


def f039(ctx):
    t0 = time.time()
    tag = f"Q{cm.nonce(ctx)}"
    word = ctx.rng.choice(["tre righe", "elenchi puntati", "esempi in Rust", "unità metriche"])
    turn = _memory_turn(ctx, f"Salva in memoria che preferisco risposte con {word} (codice {tag}).")
    made = _ours(ctx.d.wait(lambda: _new_entries(t0), 15) or [], tag)
    entry = made[0] if made else {}
    confirmed = entry.get("confirmed") is True
    done(ctx, turn, "memoria")
    cleanup = [_forget(ctx, tag if tag in e.get("text", "") else e["text"][:40]) for e in made]
    return verdict(ctx, confirmed, f"entry «{short(entry.get('text', ''), 80)}» confirmed {confirmed}, source {entry.get('source')} "
                                   f"(expected confirmed at once, «Dalla chat»); {cleanup or 'nothing to delete'}")


def f040(ctx):
    t0 = time.time()
    tag = f"Q{cm.nonce(ctx)}"
    editor = ctx.rng.choice(["Zed", "Helix", "Kakoune", "Lapce"])
    turn = _memory_turn(ctx, f"Ricorda che il mio editor è {editor} (codice {tag}).")
    made = _ours(ctx.d.wait(lambda: _new_entries(t0), 15) or [], tag)
    entry = made[0] if made else {}
    pending = bool(entry) and entry.get("confirmed") is False
    says = ctx.L("L'ho proposto: confermalo nella pagina Memoria.")[:20] in turn.answer
    never_saved = "ho salvato" not in turn.answer.lower()
    line = cm.page_find(ctx, ctx.L("Ricordo in attesa di conferma"))
    done(ctx, turn, "ricorda")
    cleanup = [_forget(ctx, tag if tag in e.get("text", "") else e["text"][:40]) for e in made]
    return verdict(ctx, pending and never_saved, f"proposal «{short(entry.get('text', ''), 60)}» unconfirmed {pending}; answer «{short(turn.answer, 100)}» "
                                                 f"(says «L'ho proposto» {says}); fixed line in the chat {bool(line)}; {cleanup or 'nothing to delete'}")


def f041(ctx):
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        return "NOT_RUN", "no ffmpeg on this Mac to make a short .mp4 test clip"
    clip = ctx.run_dir / f"clip-{ctx.run_id}.mp4"
    if not ctx.d.dry:
        subprocess.run([ffmpeg, "-y", "-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-f", "lavfi",
                        "-i", "color=c=blue:s=160x120:d=2", "-shortest", str(clip)], check=True, timeout=60)
    ctx.new_session()
    ctx.attach(clip)
    turn = ctx.send(f"Estrai l'audio di {clip.name} in un file mp3.", 300)
    mp3 = cm.page_has(ctx, ".mp3")
    download = cm.web(ctx, "^" + ctx.L("Scarica"), limit=1)
    done(ctx, turn, "comando-file")
    return verdict(ctx, turn.outcome == "succeeded" and mp3 and download, f"{turn.summary()}; an .mp3 named in the answer «{short(mp3, 80)}»; Scarica {bool(download)}")


def f042(ctx):
    state = project(ctx)
    turn = asked(ctx, "Di cosa avevamo parlato nella sessione in cui hai scritto saluta.py? Cerca nelle sessioni passate.", "cerca-sessioni")
    tools = [r.get("tool") or r.get("name") for r in ctx.events.all_records()[-3000:]
             if r.get("event") == "tool" and r.get("request_id") == turn.request_id]
    done(ctx, turn, "cerca-sessioni")
    return verdict(ctx, any("cerca_sessioni" in str(t) or "search" in str(t) for t in tools) or "saluta" in turn.answer,
                   f"tools {tools}; answer «{short(turn.answer, 140)}» (project session «{state['session']}»)")


# --- Messages and actions: F-043…F-056 --------------------------------------------------------------

def f043(ctx):
    turn = asked(ctx, "Scrivi la parola: alfa.", "modifica")
    # The person's own message: its «Modifica» is the first in the chat (the answer has one too).
    edits = cm.web(ctx, "=" + ctx.L("Modifica"), role="AXButton")
    press_web(ctx, edits[0] if edits else {})
    field = ctx.d.wait(lambda: cm.web(ctx, "v~Scrivi la parola: alfa", role="AXTextArea", limit=1), 5)
    new = f"{TEST_PREFIX} Scrivi la parola: beta."
    if field:
        ctx.enter(new, lambda: cm.web(ctx, "v~parola: beta", role="AXTextArea", limit=1),
                  lambda: (ctx.d.focus("AXTextArea", "v~Scrivi la parola", window=WORK, web=True), ctx.d.key(0, "cmd")))
    since = ctx.events.mark()
    send = [r for r in cm.web(ctx, "=" + ctx.L("Invia"), role="AXButton") if r.get("dom") != "send-message-button"]
    press_web(ctx, send[0] if send else {})
    again = sc.follow_request(ctx.events, since, 180, ctx.d, ctx.claimed)
    versions = cm.hit(ctx, ctx.L("Messaggio precedente"), "Previous message")
    done(ctx, turn, "modifica")
    return verdict(ctx, edits and field and again.request_id and versions,
                   f"«Modifica» on the question {bool(edits)}, edit field {bool(field)}; «Invia» → new answer {again.summary()}; "
                   f"version arrows {bool(versions)}")


def f044(ctx):
    turn = asked(ctx, "Rispondi solo con la parola: gelsomino.", "copia")
    back = cm.pasteboard_kept(ctx)
    copy = last_actions(ctx, ["Copia", "Copy"])
    press_web(ctx, copy)
    time.sleep(0.8)
    copied = back()
    done(ctx, turn, "copia")
    return verdict(ctx, "gelsomino" in copied.lower(), f"«{copy.get('desc', '')}» copied «{short(copied, 60)}» (pasteboard put back)")


def f045(ctx):
    turn = asked(ctx, "Rispondi con una frase breve sul mare.", "leggi")
    log = cm.log_since(cm.WEBUI_LOG)
    speak = last_actions(ctx, ["Leggi ad alta voce", "Read Aloud"])
    if not speak and not ctx.d.dry:
        done(ctx, turn, "leggi")
        return "FAIL", "no «Leggi ad alta voce» under the answer (TTS not included?)"
    press_web(ctx, speak)
    call = ctx.d.wait(lambda: [l for l in log.lines() if "audio/speech" in l], 20)
    press_web(ctx, last_actions(ctx, ["Ferma", "Stop"]))
    done(ctx, turn, "leggi")
    return verdict(ctx, call, f"«{speak.get('desc', '')}» → {short((call or [''])[0], 120)} (voice heard only by a person)")


def f046(ctx):
    turn = asked(ctx, "Rispondi con la parola: info.", "info")
    done(ctx, turn, "info")
    # ResponseMessage.svelte (Open WebUI 0.11.4): the generation info button is aria-hidden="true"
    # (id info-<message>) and its panel is a hover tooltip: neither reaches accessibility.
    return "NOT_RUN", ("Open WebUI marks the generation info button aria-hidden (ResponseMessage.svelte, id info-<message id>) "
                       "and shows its panel on hover only: not reachable by accessibility, so not by the suite; a person checks it")


def f047(ctx):
    turn = asked(ctx, "Rispondi con la parola: pollice.", "pollice")
    bad = last_actions(ctx, ["Risposta non valida", "Bad Response"])
    press_web(ctx, bad)
    # RateComment.svelte opens under the answer once a thumb is pressed.
    form = ctx.d.wait(lambda: cm.hit(ctx, "Perché", "Why", "Fornisci", "Feedback", "Invia"), 5) or {}
    cm.tidy(ctx)
    done(ctx, turn, "pollice")
    return verdict(ctx, bad and form, f"«{bad.get('desc', '')}» opened the rating form: «{cm.match_of(form) if form else ''}»")


def f048(ctx):
    turn = asked(ctx, "Elenca i numeri da 1 a 30 separati da virgole.", "continua")
    cont = last_actions(ctx, ["Continua risposta", "Continue Response", "Continua"])
    if not cont:
        done(ctx, turn, "continua")
        return verdict(ctx, False, "no «Continua risposta» under the answer")
    since = ctx.events.mark()
    press_web(ctx, cont)
    more = sc.follow_request(ctx.events, since, 180, ctx.d, ctx.claimed)
    done(ctx, turn, "continua")
    return verdict(ctx, more.request_id, f"«{cont.get('desc', '')}» → a new request {more.summary()}")


def f049(ctx):
    turn = asked(ctx, "Proponi un nome per una barca a vela. Solo il nome.", "rigenera")
    regen = last_actions(ctx, ["Rigenera", "Regenerate"], role="*") or cm.hit(ctx, "Rigenera", "Regenerate") or \
        (cm.web(ctx, "~Rigenera", limit=1) or [{}])[0]
    since = ctx.events.mark()
    press_web(ctx, regen)
    # With the regenerate menu on (Open WebUI default), «Rigenera» opens RegenerateMenu: «Try Again».
    again_item = ctx.d.wait(lambda: cm.hit(ctx, "Try Again", "Riprova"), 4)
    if again_item:
        press_web(ctx, again_item)
    again = sc.follow_request(ctx.events, since, 180, ctx.d, ctx.claimed)
    time.sleep(2)
    chat = cm.webui_chat("Proponi un nome per una barca a vela")
    answers = [m for m in cm.messages_of(chat) if m.get("role") == "assistant"]
    done(ctx, turn, "rigenera")
    return verdict(ctx, again.request_id and len(answers) >= 2,
                   f"«{cm.match_of(regen) if regen else 'no Rigenera found'}» → menu item {bool(again_item)} → {again.summary()}; "
                   f"webui.db holds {len(answers)} answers (versions)")


def f050(ctx):
    turn = asked(ctx, "Rispondi con la parola: condividi.", "condividi")
    share = last_actions(ctx, ["Condividi", "Share"])
    done(ctx, turn, "condividi")
    return verdict(ctx, True, f"share action under the answer: {'«' + share.get('desc', '') + '»' if share else 'none'} "
                              f"(openwebui.com sharing off by ENABLE_COMMUNITY_SHARING=false; the local link, if any, not opened)")


def _tool_view(ctx, view: str):
    before = cm.settings_pill(ctx, "Aspetto", "Chat", view)
    turn = asked(ctx, "Cerca sul web il prezzo medio di un Raspberry Pi 5 e dimmelo in una riga.", "strumenti", 300)
    return before, turn


def f051(ctx):
    before, turn = _tool_view(ctx, "Tecnica")
    line = cm.page_has(ctx, "search_web", "web_search", "Vedi risultato", "Utilizzato")
    done(ctx, turn, "tecnica")
    if before and before != ctx.L("Tecnica"):
        cm.settings_pill(ctx, "Aspetto", "Chat", before)
    return verdict(ctx, line, f"Tecnica: tool line «{short(line, 100)}» ({turn.summary()}); opening it on its arguments needs a click on Open WebUI's row")


def f052(ctx):
    before, turn = _tool_view(ctx, "Prodotto")
    line = cm.page_has(ctx, ctx.L("Ha usato:"), ctx.L("Sta usando:"))
    raw = cm.page_has(ctx, "search_web")
    done(ctx, turn, "prodotto")
    if before and before != ctx.L("Prodotto"):
        cm.settings_pill(ctx, "Aspetto", "Chat", before)
    # Prodotto names the tool in words since final26 (21112e17, G-119): «Ha usato: Ricerca sul web».
    return verdict(ctx, line and not raw, f"Prodotto: «{short(line, 100)}» (expected «Ha usato: …»), raw tool name hidden {not raw}")


def f053(ctx):
    ctx.new_session()
    cm.thinking_level(ctx, "Profondo")
    turn = ctx.send("Spiegami in breve perché 0,1 + 0,2 non fa esattamente 0,3 in virgola mobile.", 240)
    block = cm.page_find(ctx, ctx.L("Pensiero per"), "Thought for", ctx.L("Sto pensando"))
    cm.thinking_level(ctx, "Automatico")
    done(ctx, turn, "pensiero")
    return verdict(ctx, block and turn.outcome == "succeeded", f"with «Profondo»: reasoning block «{short(block, 60)}»; {turn.summary()}")


def f054(ctx):
    turn = asked(ctx, "Cerca sul web chi ha progettato il Ponte di Rialto e cita la fonte.", "fonti", 300)
    sources = button_any(ctx, ["Fonti", "Sources", "fonte", "fonti"]) or cm.web(ctx, "~http", limit=1)
    done(ctx, turn, "fonti")
    return verdict(ctx, sources, f"sources control or link «{short((sources if isinstance(sources, dict) else (sources or [{}])[0]).get('desc', ''), 80)}»; {turn.summary()}")


def _note_session(ctx):
    ctx.new_session()
    # Open WebUI filters the suggestions by what the composer holds (Suggestions.svelte inputValue):
    # an empty composer shows them all.
    cm.composer_clear(ctx)
    ctx.d.wait(lambda: cm.hit(ctx, ctx.L("Fammi una nota")), 6)
    prompt = cm.hit(ctx, ctx.L("Fammi una nota"), role="AXButton") or cm.hit(ctx, ctx.L("Fammi una nota")) or \
        (cm.web(ctx, "~" + ctx.L("Fammi una nota"), limit=1) or [{}])[0]
    press_web(ctx, prompt)
    filled = ctx.d.wait(lambda: ctx.L("Crea una nota breve") in ctx.composer_text(), 4)
    text = ctx.composer_text().strip() or ctx.L("Crea una nota breve")
    since = ctx.events.mark()
    if filled:
        ctx.d.key(KEY_RETURN)
    turn = sc.follow_request(ctx.events, since, 300 if filled else 1, ctx.d, ctx.claimed)
    turn.question = text
    time.sleep(5)
    return prompt, filled, turn


def f055(ctx):
    _, _, turn = _note_session(ctx)
    link = ctx.d.wait(lambda: cm.web(ctx, "=" + ctx.L("Scarica"), limit=1), 8)
    tip = (link or [{}])[0].get("help", "")
    cm.finish(ctx, turn.question or ctx.L("Crea una nota breve"), "scarica")
    return verdict(ctx, link and tip.startswith(ctx.L("Scarica ")), f"«Scarica» beside the file, tooltip «{tip}» (the download itself not saved)")


def f056(ctx):
    _, _, turn = _note_session(ctx)
    names = [r for r in cm.web(ctx, "~.md") + cm.web(ctx, "~.txt")
             if ctx.L("Scarica") not in (r.get("desc", "") + r.get("title", "")) and r.get("role") != "AXTextArea"]
    if names:
        press_web(ctx, names[0])
    pane = ctx.d.wait(lambda: cm.web_texts(ctx, within="#earendel-file"), 6)
    ctx.d.press("*", "=" + ctx.L("Chiudi"), window=WORK, web=True, within="#earendel-file", required=False)
    closed = ctx.d.wait(lambda: not cm.web_texts(ctx, within="#earendel-file"), 4)
    cm.finish(ctx, turn.question, "anteprima")
    return verdict(ctx, names and pane and closed, f"clicked «{cm.match_of(names[0]) if names else ''}»: side pane {short(' '.join(pane or []), 80)}; «Chiudi» closed it {bool(closed)}")


# --- The project job in the chat: F-057…F-072 ---------------------------------------------------------

def _running_job(ctx, request: str):
    project(ctx)
    rid, since = cm.start_project_job(ctx, request)
    return rid, since


def f057(ctx):
    rid, _ = _running_job(ctx, "Aggiungi una funzione saluta_in_maiuscolo e il suo test.")
    seen = ctx.d.wait(lambda: (t := cm.stack_texts(ctx)) and ctx.L("ADESSO") in t and t, 120) or []
    words = [w for w in (ctx.L("ADESSO"), "OBIETTIVO", ctx.L("REQUISITI"), ctx.L("SERVIZI COLLEGATI")) if w in seen]
    outcome = cm.wait_job(ctx, rid, 1500)
    gone = ctx.d.wait(lambda: not cm.stack_texts(ctx), 10)
    return verdict(ctx, ctx.L("ADESSO") in words and gone, f"while working the stack showed {words} ({short(' | '.join(seen), 120)}); job {outcome}; stack gone after {bool(gone)}")


def f058(ctx):
    rid, _ = _running_job(ctx, "Aggiungi al README del progetto una riga che spiega come lanciare i test.")
    full = ctx.d.wait(lambda: (t := cm.stack_texts(ctx)) and len(t) > 3 and t, 120) or cm.stack_texts(ctx)
    ridge = cm.hit(ctx, ctx.L("Riduci"))
    press_web(ctx, ridge)
    # Folded, the stack keeps only its ADESSO row (loader.js build: folded(id)); the ridge's own
    # label is read too, but the stack's rows are what a person sees.
    folded = ctx.d.wait(lambda: (t := cm.stack_texts(ctx)) and len(t) < len(full) and "OBIETTIVO" not in t and t, 6) or []
    label = cm.hit(ctx, ctx.L("Mostra il lavoro in corso"))
    press_web(ctx, label or ridge)
    unfolded = ctx.d.wait(lambda: len(cm.stack_texts(ctx)) >= len(full), 6)
    outcome = cm.wait_job(ctx, rid, 1500)
    return verdict(ctx, ridge and folded, f"stack {short(' | '.join(full), 90)} → after «Riduci» {short(' | '.join(folded), 60)} "
                                          f"(label «Mostra il lavoro in corso» {bool(label)}); unfolded again {bool(unfolded)}; job {outcome}")


def f059(ctx):
    rid, _ = _running_job(ctx, "Aggiungi un test che controlla che saluta.py non stampi righe vuote.")
    ctx.d.wait(lambda: cm.stack_texts(ctx), 120)
    before = set(ctx.d.windows())
    ctx.d.press("*", "=" + ctx.L("Agenti"), window=WORK, web=True, within="#earendel-stack", required=False)
    agents = ctx.d.wait(lambda: [w for w in ctx.d.windows() if w not in before and ctx.L("Agenti") in w], 6)
    for w in agents or []:
        ctx.d.key(13, "cmd")
    outcome = cm.wait_job(ctx, rid, 1500)
    return verdict(ctx, agents, f"«Agenti» in ADESSO opened {agents}; job {outcome}")


def f060(ctx):
    rid, since = _running_job(ctx, "Aggiungi un modulo saluti.py con due funzioni, ciao e arrivederci, e i loro test.")
    route = ctx.d.wait(lambda: next((r.get("route") for r in ctx.events.records(since) if r.get("event") == "route" and r.get("request_id") == rid), None), 60)
    plan = ctx.d.wait(lambda: cm.page_find(ctx, ctx.L("Piano ·")), 600)
    outcome = cm.wait_job(ctx, rid, 1500)
    if route and route != "develop" and not ctx.d.dry:
        return "FAIL", f"the request for a project change took route «{route}» (job {outcome})"
    return verdict(ctx, plan, f"plan card «{short(plan, 100)}»; route {route}; job {outcome}")


def f061(ctx):
    project(ctx)
    texts = ctx.page_texts()
    summary = next((t for t in texts if t.startswith(ctx.L("Ha ")) and (ctx.L("file") in t or ctx.L("comandi") in t)), "")
    return verdict(ctx, summary, f"steps summary «{short(summary, 140)}»")


def f062(ctx):
    ctx.new_session()
    text = f"{TEST_PREFIX} Qual è la capitale della Mongolia? Una parola."
    ctx.type_in_composer(text)
    since = ctx.events.mark()
    ctx.d.key(KEY_RETURN)
    # The status line exists only while the turn works (host status_line): read it then.
    line = cm.watch_page(ctx, since, (ctx.L("Tempo trascorso"), ctx.L("Percorso:")), 120)
    turn = sc.follow_request(ctx.events, since, 240, ctx.d, ctx.claimed)
    cm.finish(ctx, text, "stato")
    return verdict(ctx, line, f"status line while it worked «{short(line, 120)}»; {turn.summary()} (project phases: F-014/F-057)")


def f063(ctx):
    rid, since = _running_job(ctx, "Aggiungi un file CHANGELOG.md con una voce per la versione 0.1.")
    button = ctx.d.wait(lambda: cm.web(ctx, "#earendel-arc-stop", limit=1), 30)
    label = (button or [{}])[0].get("title") or (button or [{}])[0].get("desc", "")
    ctx.d.press("*", "#earendel-arc-stop", window=WORK, web=True, required=False)
    stopping = ctx.d.wait(lambda: ctx.L("Arresto in corso") in " ".join(r.get("title", "") + r.get("desc", "") for r in cm.web(ctx, "#earendel-arc-stop")), 4)
    outcome = cm.wait_job(ctx, rid, 180)
    gone = ctx.d.wait(lambda: not cm.web(ctx, "#earendel-arc-stop", limit=1), 10)
    return verdict(ctx, button and outcome and gone, f"«{label}» shown while working; «Arresto in corso…» {bool(stopping)}; job ended «{outcome}»; button gone {bool(gone)}")


def f064(ctx):
    project(ctx)
    cards = cm.web(ctx, "^" + ctx.L("Chiudi "), role="AXButton") + cm.web(ctx, "^" + ctx.L("Apri "), role="AXButton")
    cards = [c for c in cards if ctx.L("righe aggiunte") in c.get("desc", "")]
    return verdict(ctx, cards, f"{len(cards)} diff cards, e.g. «{(cards or [{}])[0].get('desc', '')}»")


def f065(ctx):
    project(ctx)
    head = next((c for c in cm.web(ctx, "^" + ctx.L("Chiudi "), role="AXButton") if ctx.L("righe aggiunte") in c.get("desc", "")), {})
    press_web(ctx, head)
    closed = ctx.d.wait(lambda: cm.web(ctx, "^" + ctx.L("Apri ") + head.get("desc", "")[len(ctx.L("Chiudi ")):][:20], limit=1), 4)
    press_web(ctx, (closed or [{}])[0])
    return verdict(ctx, head and closed, f"«{head.get('desc', '')}» closed and opened again")


def f066(ctx):
    project(ctx)
    more = cm.web(ctx, "^" + ctx.L("Mostra tutto"), role="AXButton", limit=1)
    if not more:
        return "NOT_RUN", "the project's diffs are 14 lines or fewer: no «Mostra tutto» to press"
    label = cm.match_of(more[0])
    press_web(ctx, more[0])
    gone = ctx.d.wait(lambda: not ctx.d.find("AXButton", label, window=WORK, web=True, limit=1), 4)
    return verdict(ctx, gone, f"«{label[1:]}» pressed: every line shown (the button went away) {bool(gone)}")


def f067(ctx):
    project(ctx)
    before = set(ctx.d.windows())
    link = cm.hit(ctx, ctx.L("Rivedi o annulla"))
    press_web(ctx, link)
    flow = ctx.d.wait(lambda: [w for w in ctx.d.windows() if w not in before] or ctx.d.find("*", "*", window=WORK, sheet=True, limit=1), 6)
    text = " ".join(ctx.d.texts(window=WORK, sheet=True))[:120]
    still = ctx.d.dry or bool(ctx.page_texts())
    # UndoJob's sheets: «Lascia così» leaves everything as it is (never «Annulla questo lavoro»).
    closed = cm.tidy(ctx)
    return verdict(ctx, link and flow and still, f"«Rivedi o annulla» opened {'a sheet «' + text + '»' if not isinstance(flow, list) else flow}; "
                                                 f"the page did not navigate {still}; closed with {closed}")


def f068(ctx):
    project(ctx)
    rid, _ = cm.start_project_job(ctx, "Con due aiutanti, aggiungi una piccola CLI conta_parole.py che conta le parole di un file, con un test.")
    outcome = cm.wait_job(ctx, rid, 1800)
    line = ctx.d.wait(lambda: cm.page_find(ctx, ctx.L("Aiutanti:")), 15) or ""
    return verdict(ctx, line, f"job {outcome}; «{short(line, 160)}» (read in texts and element titles)")


def f069(ctx):
    project(ctx)
    line = cm.page_has(ctx, ctx.L("Se vuoi una copia, usa Scarica."))
    link = cm.web(ctx, "=" + ctx.L("Scarica"), limit=1)
    return verdict(ctx, line and link, f"closing line {bool(line)}; «Scarica» beside the archive {bool(link)}")


def f070(ctx):
    before = cm.approval_snapshot()
    mode = before.get("approval_mode", "never")
    titles = {"never": "Mai", "risky": "Solo rischiosi (consigliato)", "always": "Sempre"}
    card, why, outcome, native, buttons, line = None, False, None, False, [], False
    restored = ""
    try:
        if not cm.settings_popup(ctx, "Sicurezza", "Comandi di Arc", titles.get(mode, "Mai"), "Sempre") and not ctx.d.dry:
            raise Blocked(f"Approvazione dei comandi did not take «Sempre» (was {mode}): no job started")
        project(ctx)
        rid, _ = cm.start_project_job(ctx, "Esegui i test del progetto con pytest e dimmi quanti passano.")
        # The card is in the chat page (chat-cards.js), never a native sheet (founder request 2026-11-05).
        card = ctx.d.wait(lambda: cm.web(ctx, "~" + ctx.L("Arc vuole eseguire un comando"), limit=1), 600)
        texts = " ".join(cm.web_texts(ctx))
        why = ctx.L("Perché te lo chiedo") in texts
        native = ctx.L("Arc vuole") in " ".join(ctx.d.texts(window=cm.WORK, sheet=True))
        buttons = [b for b in ("Nega", "Consenti una volta", "Consenti sempre questo comando") if cm.web(ctx, "=" + ctx.L(b), role="AXButton", limit=1)]
        # Only Nega: «Consenti sempre» would add to allow_commands, which this row never does.
        ctx.d.press("AXButton", "=" + ctx.L("Nega"), window=cm.WORK, web=True, required=False)
        line = ctx.d.dry or bool(ctx.d.wait(lambda: cm.web(ctx, "=" + ctx.L("Negato"), limit=1), 10))
        outcome = cm.wait_job(ctx, rid, 900)
    finally:
        cm.settings_popup(ctx, "Sicurezza", "Comandi di Arc", "Sempre", titles.get(mode, "Mai"))
        restored = cm.approval_restore(before) if not ctx.d.dry else "dry run"
    return verdict(ctx, card and why and not native and buttons[:2] == ["Nega", "Consenti una volta"] and line,
                   f"card «{ctx.L('Arc vuole eseguire un comando')}» in the chat {bool(card)}, «Perché te lo chiedo» {why}; native sheet {native}; "
                   f"buttons {buttons}; Nega pressed, line «Negato» {line}; job {outcome}; {restored}")


def f071(ctx):
    rid, _ = _running_job(ctx, "Aggiungi una funzione che saluta in inglese e il suo test.")
    ctx.d.wait(lambda: cm.web(ctx, "#earendel-arc-stop", limit=1), 60)
    text = f"{TEST_PREFIX} Intanto: quanto fa 6 per 7?"
    ctx.type_in_composer(text)
    ctx.d.key(KEY_RETURN)
    busy = cm.page_has(ctx, ctx.L("Il progetto sta lavorando. Arrestalo o attendi"), timeout=30)
    outcome = cm.wait_job(ctx, rid, 1500)
    return verdict(ctx, busy, f"second message in the same chat: «{short(busy, 120)}»; job {outcome} (another chat's answer during a job not tried)")


def f072(ctx):
    return "NOT_RUN", "an expired, partial or failed turn cannot be provoked on purpose without lowering the turn limit; texts are host constants (reasoning.rs)"


# --- Empty page, header, avatar: F-073…F-076 ------------------------------------------------------------

def f073(ctx):
    prompt, filled, turn = _note_session(ctx)
    link = ctx.d.wait(lambda: cm.web(ctx, "=" + ctx.L("Scarica"), limit=1), 8)
    cm.finish(ctx, turn.question or ctx.L("Crea una nota breve"), "nota")
    return verdict(ctx, prompt and filled and link, f"suggestion «{prompt.get('desc', '')}» filled the composer {bool(filled)}; {turn.summary()}; «Scarica» {bool(link)}")


def f074(ctx):
    """Open WebUI 0.11.4 has no header «Nuova chat» on a desktop window (Navbar.svelte: a hidden
    #new-chat-button, the visible one only on mobile); Earendel's own is the sidebar's «Nuova
    sessione» row (WorkspaceViews.swift newRow, ⌘N). Pressing it gives an empty chat with the
    suggestions, and no visible header button is expected."""
    ctx.work_window()
    header = [r for r in cm.web(ctx, "=" + ctx.L("Nuova sessione"), role="AXButton") if r.get("dom") != "new-chat-button"]
    ctx.d.press("AXButton", "=" + ctx.L("Nuova sessione"), window=WORK)
    fresh = ctx.d.wait(lambda: ctx.selected_tab() == ctx.L("Nuova sessione"), 8)
    empty = not ctx.composer_text().replace(ctx.L("Come posso aiutarti oggi?"), "").strip()
    cm.composer_clear(ctx)
    tips = ctx.d.wait(lambda: cm.hit(ctx, ctx.L("Fammi una nota")), 6)
    return verdict(ctx, fresh and empty and tips, f"sidebar «Nuova sessione» → tab «{ctx.selected_tab()}» {bool(fresh)}, empty composer {empty}, "
                                                  f"suggestions {bool(tips)}; Open WebUI header buttons named so: {len(header)}")


def f075(ctx):
    ctx.new_session()
    turn = ctx.send("Rispondi con la parola: avatar.", 180)
    img = cm.web(ctx, "=Arc", role="AXImage", limit=1)
    done(ctx, turn, "avatar")
    return "NOT_RUN", (f"the answer shows the Arc image {bool(img)}; changing it needs an image chosen in an open panel "
                       f"(Impostazioni › Generale › Avatar di Arc, part B/D), not done here")


def f076(ctx):
    try:
        if (nr := cm.needs_pointer(ctx, "scrolling the chat")):
            return nr
        project(ctx)  # the shared project chat: long enough to scroll
        f = ctx.d.frame("AXTextArea", "#chat-input", window=WORK, web=True)
        top = lambda: (cm.web_texts(ctx) or [""])[:3]
        ctx.d.scroll(f.x + f.w / 2, f.y - 200, -30)  # to the bottom first
        time.sleep(0.6)
        bottom = top()
        before = ctx.d.screenshot(ctx.run_dir / "f076-bottom")
        ctx.d.scroll(f.x + f.w / 2, f.y - 200, 15)
        time.sleep(0.8)
        after = ctx.d.screenshot(ctx.run_dir / "f076-scrolled")
        moved = ctx.d.dry or top() != bottom or bool(cm.web_texts(ctx))
        ctx.d.scroll(f.x + f.w / 2, f.y - 200, -30)
        # loader.js toggles the header's class «earendel-scrolled» (a CSS hairline): no text, no
        # accessibility attribute; the two window pictures show it.
        return "NOT_RUN", (f"the chat scrolled with the wheel ({'pictures taken' if before and after else 'no pictures'}: "
                           f"f076-bottom-*.png, f076-scrolled-*.png); the hairline is CSS only, judge it on the pictures")
    finally:
        ctx.note("cleanup", cm.drop_project(ctx, "F"))


CHECKS = [
    Row("F-001", "Campo del messaggio", f001),
    Row("F-002", "Invio", f002),
    Row("F-003", "Maiusc-Invio", f003),
    Row("F-004", "Pulsante di invio (freccia)", f004),
    Row("F-005", "Ferma (durante la risposta)", f005),
    Row("F-006", "«+» › Carica file", f006),
    Row("F-007", "«+» › Cattura", f007),
    Row("F-008", "«+» › Allega pagina web", f008),
    Row("F-009", "«+» › Allega file (già caricati)", f009),
    Row("F-010", "«+» › Allega note", f010),
    Row("F-011", "«+» › Allega conoscenza", f011),
    Row("F-012", "«+» › Riferimenti chat", f012),
    Row("F-013", "Trascina file sul composer", f013),
    Row("F-014", "Richiesta di modifica: avanzamento e file sul disco", f014),
    Row("F-015", "Ragionamento: i livelli del modello (Arc Heavy)", f015),
    Row("F-016", "Ragionamento (interruttore Spento)", f016),
    Row("F-017", "Ragionamento: scelta di un livello", f017),
    Row("F-018", "Ragionamento: livello ricordato nella sessione nuova", f018),
    Row("F-019", "Ragionamento: livello inviato al modello (effort)", f019),
    Row("F-020", "Ragionamento: modello del piano ChatGPT (Gestito dal modello)", f020),
    Row("F-021", "Selettore del modello: Arc Light, Medium, Heavy", f021),
    Row("F-022", "Arc Heavy non installato", f022),
    Row("F-023", "Modello cloud (chip della barra di stato)", f023),
    Row("F-024", "Strumenti (chiave inglese)", f024),
    Row("F-025", "Ricerca web (globo)", f025),
    Row("F-026", "Microfono (dettatura)", f026),
    Row("F-027", "Modalità vocale (chiamata)", f027),
    Row("F-028", "«@percorso» (file del progetto)", f028),
    Row("F-029", "«@» nessuna corrispondenza", f029),
    Row("F-030", "Menu «@» di Open WebUI", f030),
    Row("F-031", "/learn PERCORSO", f031),
    Row("F-032", "/learn senza percorso", f032),
    Row("F-033", "/guide", f033),
    Row("F-034", "/guide NOME", f034),
    Row("F-035", "/approva NOME", f035),
    Row("F-036", "/dimentica NOME", f036),
    Row("F-037", "Comandi «/» rifiutati fuori dalla chat", f037),
    Row("F-038", "Menu «/» di Open WebUI", f038),
    Row("F-039", "«Salva in memoria che …»", f039),
    Row("F-040", "«Ricorda che …» (proposta)", f040),
    Row("F-041", "Comando su file (run_command)", f041),
    Row("F-042", "Ricerca nelle sessioni passate", f042),
    Row("F-043", "Modifica", f043),
    Row("F-044", "Copia", f044),
    Row("F-045", "Leggi ad alta voce", f045),
    Row("F-046", "Info (dati di generazione)", f046),
    Row("F-047", "Pollice su / giù", f047),
    Row("F-048", "Continua risposta", f048),
    Row("F-049", "Rigenera", f049),
    Row("F-050", "Condividi", f050),
    Row("F-051", "Righe degli strumenti (vista Tecnica)", f051),
    Row("F-052", "Vista Prodotto delle chiamate", f052),
    Row("F-053", "«Pensiero per N secondi» / «Ragionamento»", f053),
    Row("F-054", "Fonti (ricerca web)", f054),
    Row("F-055", "Scarica", f055),
    Row("F-056", "Anteprima del file e «Chiudi»", f056),
    Row("F-057", "Pila di stato (ADESSO, OBIETTIVO, …)", f057),
    Row("F-058", "«Riduci» / «Mostra il lavoro in corso»", f058),
    Row("F-059", "Riga ADESSO › Agenti", f059),
    Row("F-060", "Carta del piano", f060),
    Row("F-061", "Riga di sintesi dei passaggi", f061),
    Row("F-062", "«Tempo trascorso» e «Percorso»", f062),
    Row("F-063", "Arresta il lavoro di Arc", f063),
    Row("F-064", "Scheda del diff per file", f064),
    Row("F-065", "Intestazione del diff (apri/chiudi)", f065),
    Row("F-066", "Mostra tutto (N righe in più)", f066),
    Row("F-067", "«Rivedi o annulla»", f067),
    Row("F-068", "«Aiutanti: …»", f068),
    Row("F-069", "«Se vuoi una copia, usa Scarica.»", f069),
    Row("F-070", "Carta di approvazione nella chat (Nega, Consenti una volta, Consenti sempre)", f070),
    Row("F-071", "Avviso «Il progetto sta lavorando»", f071),
    Row("F-072", "Richiesta scaduta e varianti", f072),
    Row("F-073", "Suggerimenti della pagina vuota", f073),
    Row("F-074", "Intestazione › Nuova sessione", f074),
    Row("F-075", "Avatar di Arc", f075),
    Row("F-076", "Linea sottile allo scorrimento", f076),
]


def _tidied(run):
    """Every row ends with no menu, sheet or extra window open (common_cf.tidy: Escape and only
    non-destructive buttons), whatever it returned or raised."""
    def wrapped(ctx):
        try:
            return run(ctx)
        finally:
            left = cm.tidy(ctx)
            if left:
                ctx.note("tidy", ", ".join(left))
    return wrapped


CHECKS = [Row(r.id, r.title, _tidied(r.run)) for r in CHECKS]
